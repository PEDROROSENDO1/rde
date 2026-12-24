//! Acesso ao clipboard do Wayland.
//!
//! O `window_clipboard`/`smithay-clipboard` usado pelos apps iced abre uma
//! conexão Wayland própria, separada da janela. No protocolo `wl_data_device`,
//! o compositor só entrega ofertas de seleção ao cliente com foco de teclado —
//! e essa conexão auxiliar nunca tem foco. Por isso cópia/colagem ficava sem
//! efeito em apps iced (editor, terminal, campos de texto etc.).
//!
//! Aqui usamos `ext_data_control_v1`, que o Pila expõe para clientes sem
//! foco (o mesmo mecanismo de gerenciadores de clipboard e `wl-paste`). A
//! conexão auxiliar recebe as seleções sem depender do foco e consegue ler e
//! definir o clipboard. Se o compositor não oferecer o protocolo, o chamador
//! pode cair no `smithay-clipboard` tradicional.

use std::collections::HashMap;
use std::ffi::c_void;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::sync::mpsc::{self, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use sctk::reexports::calloop::channel::{self, Channel, Event as ChannelEvent};
use sctk::reexports::calloop::{EventLoop, LoopHandle};
use sctk::reexports::calloop_wayland_source::WaylandSource;
use sctk::reexports::client::backend::{Backend, ObjectId};
use sctk::reexports::client::globals::{GlobalListContents, registry_queue_init};
use sctk::reexports::client::protocol::wl_registry::{self, WlRegistry};
use sctk::reexports::client::protocol::wl_seat::WlSeat;
use sctk::reexports::client::{Connection, Dispatch, Proxy, QueueHandle, event_created_child};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1::{self, ExtDataControlDeviceV1},
    ext_data_control_manager_v1::ExtDataControlManagerV1,
    ext_data_control_offer_v1::{self, ExtDataControlOfferV1},
    ext_data_control_source_v1::{self, ExtDataControlSourceV1},
};

/// Tamanho máximo de um item guardado pelo histórico em memória do shell.
/// Itens maiores continuam no clipboard do sistema, só não entram no histórico.
pub const MAX_HISTORY_ITEM_BYTES: usize = 256 * 1024;

/// Ofertas de texto aceitas, na ordem de preferência.
const TEXT_MIME_TYPES: [&str; 4] = [
    "text/plain;charset=utf-8",
    "text/plain;charset=UTF-8",
    "text/plain",
    "UTF8_STRING",
];

/// Ofertas publicadas quando o RDE passa a ser dono da seleção.
const OFFERED_MIME_TYPES: [&str; 4] = [
    "text/plain;charset=utf-8",
    "text/plain;charset=UTF-8",
    "text/plain",
    "UTF8_STRING",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardTarget {
    Clipboard,
    Primary,
}

/// Eventos entregues ao observador do histórico do shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipboardEvent {
    /// Novo texto no clipboard padrão (`None` quando a seleção foi limpa).
    Text(Option<String>),
    /// Novo texto na seleção primária (`None` quando foi limpa).
    Primary(Option<String>),
}

enum Command {
    Read {
        target: ClipboardTarget,
        reply: SyncSender<Result<String, String>>,
    },
    Write {
        target: ClipboardTarget,
        text: String,
        reply: Option<SyncSender<Result<(), String>>>,
    },
    Watch(bool),
    Exit,
}

/// Cliente `ext_data_control_v1` em uma thread própria.
///
/// Os métodos de leitura/escrita são síncronos e seguros para rodar fora da
/// thread da UI; o worker mantém a fonte de seleção viva enquanto outro app
/// pede os dados copiados.
pub struct ExtClipboard {
    commands: channel::Sender<Command>,
    thread: Option<JoinHandle<()>>,
    watching: bool,
}

impl ExtClipboard {
    /// Conecta ao Wayland atual e sobe o worker. Devolve `None` quando o
    /// compositor não anuncia `ext_data_control_manager_v1` ou não há seat.
    pub fn connect() -> Option<Self> {
        Self::spawn(None, None)
    }

    /// Igual a [`connect`](Self::connect), mas reaproveita um `wl_display`
    /// já aberto (usado pelo shim de `clipboard_wayland`).
    ///
    /// # Safety
    /// `display` deve ser um `wl_display*` válido enquanto o cliente existir.
    pub unsafe fn connect_foreign(display: *mut c_void) -> Option<Self> {
        if display.is_null() {
            return None;
        }
        Self::spawn(Some(display), None)
    }

    /// Sobe um observador que também publica cada novo texto do clipboard em
    /// `events` (usado pelo histórico do shell).
    pub fn connect_watching(
        events: futures::channel::mpsc::UnboundedSender<ClipboardEvent>,
    ) -> Option<Self> {
        Self::spawn(None, Some(events))
    }

    fn spawn(
        foreign_display: Option<*mut c_void>,
        events: Option<futures::channel::mpsc::UnboundedSender<ClipboardEvent>>,
    ) -> Option<Self> {
        let (command_tx, command_rx) = channel::channel();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<bool>(1);
        let display_addr = foreign_display.map(|ptr| ptr as usize);
        let thread = thread::Builder::new()
            .name("rde-clipboard".to_string())
            .spawn(move || {
                let foreign_display = display_addr.map(|addr| addr as *mut c_void);
                worker_main(foreign_display, events, command_rx, ready_tx)
            })
            .ok()?;

        match ready_rx.recv_timeout(Duration::from_secs(2)) {
            Ok(true) => Some(Self {
                commands: command_tx,
                thread: Some(thread),
                watching: false,
            }),
            _ => {
                let _ = command_tx.send(Command::Exit);
                let _ = thread.join();
                None
            }
        }
    }

    /// Lê texto do clipboard padrão.
    pub fn read_text(&self) -> Result<String, String> {
        self.read(ClipboardTarget::Clipboard)
    }

    /// Lê texto da seleção primária.
    pub fn read_primary(&self) -> Result<String, String> {
        self.read(ClipboardTarget::Primary)
    }

    fn read(&self, target: ClipboardTarget) -> Result<String, String> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.commands
            .send(Command::Read {
                target,
                reply: reply_tx,
            })
            .map_err(|_| "worker do clipboard encerrado".to_string())?;
        reply_rx
            .recv_timeout(Duration::from_secs(3))
            .map_err(|_| "tempo esgotado lendo o clipboard".to_string())?
    }

    /// Define o texto do clipboard padrão.
    pub fn write_text(&mut self, text: String) -> Result<(), String> {
        self.write(ClipboardTarget::Clipboard, text)
    }

    /// Define o texto da seleção primária.
    pub fn write_primary(&mut self, text: String) -> Result<(), String> {
        self.write(ClipboardTarget::Primary, text)
    }

    fn write(&mut self, target: ClipboardTarget, text: String) -> Result<(), String> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.commands
            .send(Command::Write {
                target,
                text,
                reply: Some(reply_tx),
            })
            .map_err(|_| "worker do clipboard encerrado".to_string())?;
        reply_rx
            .recv_timeout(Duration::from_secs(3))
            .map_err(|_| "tempo esgotado gravando o clipboard".to_string())?
    }

    /// Liga/desliga a publicação de eventos do observador.
    pub fn set_watching(&mut self, enabled: bool) {
        if self.watching == enabled {
            return;
        }
        self.watching = enabled;
        let _ = self.commands.send(Command::Watch(enabled));
    }
}

impl Drop for ExtClipboard {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Exit);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Worker {
    conn: Connection,
    manager: ExtDataControlManagerV1,
    device: ExtDataControlDeviceV1,
    qh: QueueHandle<Worker>,
    offers: HashMap<ObjectId, Vec<String>>,
    clipboard_offer: Option<ExtDataControlOfferV1>,
    primary_offer: Option<ExtDataControlOfferV1>,
    /// Fontes que este cliente publicou, mantidas vivas até o `cancelled`
    /// para continuar respondendo a pedidos de leitura de outros apps.
    sources: HashMap<ObjectId, (ExtDataControlSourceV1, std::sync::Arc<Vec<u8>>)>,
    events: Option<futures::channel::mpsc::UnboundedSender<ClipboardEvent>>,
    watching: bool,
    exit: bool,
}

impl Worker {
    fn send_event(&self, event: ClipboardEvent) {
        if let Some(events) = &self.events {
            let _ = events.unbounded_send(event);
        }
    }

    fn offer_for(&self, target: ClipboardTarget) -> Option<&ExtDataControlOfferV1> {
        match target {
            ClipboardTarget::Clipboard => self.clipboard_offer.as_ref(),
            ClipboardTarget::Primary => self.primary_offer.as_ref(),
        }
    }

    fn choose_mime(&self, offer: &ExtDataControlOfferV1) -> Option<String> {
        let mimes = self.offers.get(&offer.id())?;
        TEXT_MIME_TYPES
            .iter()
            .find(|wanted| mimes.iter().any(|mime| mime.eq_ignore_ascii_case(wanted)))
            .map(|mime| (*mime).to_string())
            .or_else(|| mimes.iter().find(|mime| mime.starts_with("text/")).cloned())
    }

    /// Responder com erro sem deixar o chamador esperando até o timeout.
    fn fail_read(
        reply: Option<SyncSender<Result<String, String>>>,
        message: String,
    ) -> Result<(), String> {
        if let Some(reply) = reply {
            let _ = reply.send(Err(message.clone()));
        }
        Err(message)
    }

    /// Configura a leitura de uma oferta e dispara a thread que lê o pipe.
    fn start_read(
        &self,
        target: ClipboardTarget,
        reply: Option<SyncSender<Result<String, String>>>,
        watch: bool,
    ) -> Result<(), String> {
        let Some(offer) = self.offer_for(target) else {
            return Self::fail_read(reply, "clipboard vazio".to_string());
        };
        let Some(mime) = self.choose_mime(offer) else {
            return Self::fail_read(reply, "nenhum formato de texto disponível".to_string());
        };

        let (read_fd, write_fd) = match make_pipe() {
            Ok(pipe) => pipe,
            Err(err) => return Self::fail_read(reply, err.to_string()),
        };
        offer.receive(mime.clone(), write_fd.as_fd());
        // O pedido `receive` precisa chegar ao compositor antes de alguém ler
        // do pipe; sem o flush a leitura bloquearia até o próximo roundtrip.
        let _ = self.conn.flush();
        drop(write_fd);

        let events = self.events.clone();
        let spawn_reply = reply.clone();
        thread::Builder::new()
            .name("rde-clipboard-read".to_string())
            .spawn(move || {
                let mut file = File::from(read_fd);
                let mut bytes = Vec::new();
                let limit = if watch {
                    MAX_HISTORY_ITEM_BYTES.saturating_add(1)
                } else {
                    usize::MAX
                };
                let read_result = (&mut file).take(limit as u64).read_to_end(&mut bytes);
                let text = if read_result.is_ok() {
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    let text = normalize_line_endings(text);
                    if watch {
                        if bytes.len() > MAX_HISTORY_ITEM_BYTES {
                            None
                        } else {
                            Some(text)
                        }
                    } else {
                        Some(text)
                    }
                } else {
                    None
                };

                if let Some(reply) = reply {
                    let result = text.ok_or_else(|| {
                        if read_result.is_err() {
                            "falha ao ler o clipboard".to_string()
                        } else {
                            "texto do clipboard grande demais".to_string()
                        }
                    });
                    let _ = reply.send(result);
                } else if watch && let Some(text) = text {
                    if let Some(events) = events {
                        let event = match target {
                            ClipboardTarget::Clipboard => ClipboardEvent::Text(Some(text)),
                            ClipboardTarget::Primary => ClipboardEvent::Primary(Some(text)),
                        };
                        let _ = events.unbounded_send(event);
                    }
                }
            })
            .map_err(|err| {
                if let Some(reply) = spawn_reply {
                    let _ = reply.send(Err(err.to_string()));
                }
                err.to_string()
            })?;
        Ok(())
    }

    fn publish_selection(&mut self, target: ClipboardTarget, text: String) -> Result<(), String> {
        let source = self.manager.create_data_source(&self.qh, ());
        for mime in OFFERED_MIME_TYPES {
            source.offer(mime.to_string());
        }
        let id = source.id();
        self.sources
            .insert(id, (source.clone(), std::sync::Arc::new(text.into_bytes())));
        match target {
            ClipboardTarget::Clipboard => self.device.set_selection(Some(&source)),
            ClipboardTarget::Primary => self.device.set_primary_selection(Some(&source)),
        }
        let _ = self.conn.flush();
        // A fonte fica viva na lista do compositor até ser substituída; o
        // evento `cancelled` remove o conteúdo daqui.
        Ok(())
    }

    fn handle_command(&mut self, command: Command) {
        match command {
            Command::Read { target, reply } => {
                let result = self.start_read(target, Some(reply), false);
                if let Err(err) = result {
                    // O reply já pode ter sido consumido por start_read; se o
                    // erro aconteceu antes de criar a thread, avisa aqui.
                    tracing::debug!(%err, "leitura de clipboard indisponível");
                }
            }
            Command::Write {
                target,
                text,
                reply,
            } => {
                let result = self.publish_selection(target, text);
                if let Some(reply) = reply {
                    let _ = reply.send(result);
                }
            }
            Command::Watch(enabled) => {
                self.watching = enabled;
                if enabled {
                    match self.clipboard_offer.clone() {
                        Some(_) => {
                            if let Err(err) =
                                self.start_read(ClipboardTarget::Clipboard, None, true)
                            {
                                tracing::debug!(%err, "não foi possível observar o clipboard");
                            }
                        }
                        None => self.send_event(ClipboardEvent::Text(None)),
                    }
                }
            }
            Command::Exit => self.exit = true,
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Worker {
    fn event(
        _state: &mut Self,
        _proxy: &WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlSeat, ()> for Worker {
    fn event(
        _state: &mut Self,
        _proxy: &WlSeat,
        _event: <WlSeat as Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtDataControlManagerV1, ()> for Worker {
    fn event(
        _state: &mut Self,
        _proxy: &ExtDataControlManagerV1,
        _event: <ExtDataControlManagerV1 as Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        unreachable!("ext_data_control_manager_v1 não tem eventos")
    }
}

impl Dispatch<ExtDataControlDeviceV1, ()> for Worker {
    event_created_child!(Worker, ExtDataControlDeviceV1, [
        0 => (ExtDataControlOfferV1, ())
    ]);

    fn event(
        state: &mut Self,
        _device: &ExtDataControlDeviceV1,
        event: ext_data_control_device_v1::Event,
        _data: &(),
        conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            ext_data_control_device_v1::Event::DataOffer { .. } => {}
            ext_data_control_device_v1::Event::Selection { id } => {
                if let Some(old) = state.clipboard_offer.take() {
                    state.offers.remove(&old.id());
                    old.destroy();
                }
                state.clipboard_offer = id;
                if state.watching {
                    match state.clipboard_offer.clone() {
                        Some(offer) => {
                            if let Some(mime) = state.choose_mime(&offer) {
                                if let Ok((read_fd, write_fd)) = make_pipe() {
                                    offer.receive(mime, write_fd.as_fd());
                                    let _ = conn.flush();
                                    drop(write_fd);
                                    let events = state.events.clone();
                                    spawn_watch_reader(read_fd, ClipboardEvent::Text, events);
                                }
                            }
                        }
                        None => state.send_event(ClipboardEvent::Text(None)),
                    }
                }
            }
            ext_data_control_device_v1::Event::PrimarySelection { id } => {
                if let Some(old) = state.primary_offer.take() {
                    state.offers.remove(&old.id());
                    old.destroy();
                }
                state.primary_offer = id;
                if state.watching {
                    match state.primary_offer.clone() {
                        Some(offer) => {
                            if let Some(mime) = state.choose_mime(&offer) {
                                if let Ok((read_fd, write_fd)) = make_pipe() {
                                    offer.receive(mime, write_fd.as_fd());
                                    let _ = conn.flush();
                                    drop(write_fd);
                                    let events = state.events.clone();
                                    spawn_watch_reader(read_fd, ClipboardEvent::Primary, events);
                                }
                            }
                        }
                        None => state.send_event(ClipboardEvent::Primary(None)),
                    }
                }
            }
            ext_data_control_device_v1::Event::Finished => {
                state.exit = true;
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtDataControlOfferV1, ()> for Worker {
    fn event(
        state: &mut Self,
        offer: &ExtDataControlOfferV1,
        event: ext_data_control_offer_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            ext_data_control_offer_v1::Event::Offer { mime_type } => {
                state.offers.entry(offer.id()).or_default().push(mime_type);
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtDataControlSourceV1, ()> for Worker {
    fn event(
        state: &mut Self,
        source: &ExtDataControlSourceV1,
        event: ext_data_control_source_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            ext_data_control_source_v1::Event::Send { mime_type: _, fd } => {
                if let Some((_, contents)) = state.sources.get(&source.id()).cloned() {
                    thread::Builder::new()
                        .name("rde-clipboard-write".to_string())
                        .spawn(move || {
                            let mut file = File::from(fd);
                            let _ = file.write_all(&contents);
                        })
                        .ok();
                }
            }
            ext_data_control_source_v1::Event::Cancelled => {
                state.sources.remove(&source.id());
                source.destroy();
            }
            _ => {}
        }
    }
}

fn spawn_watch_reader(
    read_fd: OwnedFd,
    kind: fn(Option<String>) -> ClipboardEvent,
    events: Option<futures::channel::mpsc::UnboundedSender<ClipboardEvent>>,
) {
    let _ = thread::Builder::new()
        .name("rde-clipboard-watch".to_string())
        .spawn(move || {
            let mut file = File::from(read_fd);
            let mut bytes = Vec::new();
            let limit = MAX_HISTORY_ITEM_BYTES.saturating_add(1);
            if (&mut file)
                .take(limit as u64)
                .read_to_end(&mut bytes)
                .is_err()
            {
                return;
            }
            if bytes.len() > MAX_HISTORY_ITEM_BYTES {
                return;
            }
            let text = normalize_line_endings(String::from_utf8_lossy(&bytes).into_owned());
            if let Some(events) = events {
                let _ = events.unbounded_send(kind(Some(text)));
            }
        });
}

fn normalize_line_endings(text: String) -> String {
    if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        text
    }
}

fn make_pipe() -> std::io::Result<(OwnedFd, OwnedFd)> {
    let mut fds = [0 as libc::c_int; 2];
    // SAFETY: `fds` tem espaço para dois descritores e a chamada não retém
    // ponteiros após retornar.
    let result = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) };
    if result != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: pipe2 devolveu descritores válidos e únicos.
    let read = unsafe { OwnedFd::from_raw_fd(fds[0]) };
    let write = unsafe { OwnedFd::from_raw_fd(fds[1]) };
    Ok((read, write))
}

fn worker_main(
    foreign_display: Option<*mut c_void>,
    events: Option<futures::channel::mpsc::UnboundedSender<ClipboardEvent>>,
    command_rx: Channel<Command>,
    ready_tx: SyncSender<bool>,
) {
    let connection = match foreign_display {
        Some(display) => {
            // SAFETY: o chamador garante que o wl_display segue válido.
            let backend = unsafe { Backend::from_foreign_display(display.cast()) };
            Connection::from_backend(backend)
        }
        None => match Connection::connect_to_env() {
            Ok(connection) => connection,
            Err(_) => {
                let _ = ready_tx.send(false);
                return;
            }
        },
    };

    let (globals, event_queue) = match registry_queue_init::<Worker>(&connection) {
        Ok(data) => data,
        Err(_) => {
            let _ = ready_tx.send(false);
            return;
        }
    };
    let qh = event_queue.handle();

    let manager = match globals.bind::<ExtDataControlManagerV1, Worker, _>(&qh, 1..=1, ()) {
        Ok(manager) => manager,
        Err(_) => {
            let _ = ready_tx.send(false);
            return;
        }
    };
    let seat = match globals.bind::<WlSeat, Worker, _>(&qh, 1..=1, ()) {
        Ok(seat) => seat,
        Err(_) => {
            let _ = ready_tx.send(false);
            return;
        }
    };
    let device = manager.get_data_device(&seat, &qh, ());

    let mut event_loop: EventLoop<Worker> = match EventLoop::try_new() {
        Ok(event_loop) => event_loop,
        Err(_) => {
            let _ = ready_tx.send(false);
            return;
        }
    };
    let loop_handle: LoopHandle<'static, Worker> = event_loop.handle();
    let mut state = Worker {
        conn: connection.clone(),
        manager,
        device,
        qh,
        offers: HashMap::new(),
        clipboard_offer: None,
        primary_offer: None,
        sources: HashMap::new(),
        events,
        watching: false,
        exit: false,
    };
    // O data device só recebe a seleção inicial depois de um roundtrip.
    // Fazer isso antes de anunciar o worker pronto evita que uma leitura
    // imediata encontre o clipboard "vazio" por corrida com o evento inicial.
    let mut event_queue = event_queue;
    if event_queue.roundtrip(&mut state).is_err() {
        let _ = ready_tx.send(false);
        return;
    }

    let inserted = loop_handle.insert_source(command_rx, |event, _, state: &mut Worker| {
        if let ChannelEvent::Msg(command) = event {
            state.handle_command(command);
        }
    });
    if inserted.is_err() {
        let _ = ready_tx.send(false);
        return;
    }
    if WaylandSource::new(connection, event_queue)
        .insert(loop_handle)
        .is_err()
    {
        let _ = ready_tx.send(false);
        return;
    }
    let _ = ready_tx.send(true);

    while !state.exit {
        if event_loop.dispatch(None, &mut state).is_err() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::normalize_line_endings;

    #[test]
    fn normalizes_windows_line_endings() {
        assert_eq!(normalize_line_endings("a\r\nb\rc".into()), "a\nb\nc");
        assert_eq!(normalize_line_endings("sem quinas".into()), "sem quinas");
    }
}
