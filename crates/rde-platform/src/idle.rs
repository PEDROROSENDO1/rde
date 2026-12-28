//! Detecção de inatividade via `ext-idle-notify-v1` do compositor.
//!
//! O shell mantém uma única conexão Wayland dedicada em uma thread própria.
//! Para cada prazo ativo (escurecer e bloquear) é criada uma notificação
//! independente no compositor, que respeita inibidores (`idle-inhibit` e
//! `org.freedesktop.ScreenSaver.Inhibit`) e envia `idled`/`resumed` quando o
//! usuário para ou volta a interagir. Alterar os tempos em tempo real apenas
//! recria as notificações cujo prazo mudou.

use std::time::Duration;

use futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use sctk::reexports::calloop::{
    self,
    channel::{Channel, Event as ChannelEvent, Sender as ChannelSender},
    EventLoop,
};
use sctk::reexports::calloop_wayland_source::WaylandSource;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notification_v1::{
    self, ExtIdleNotificationV1,
};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notifier_v1::ExtIdleNotifierV1;

/// Tempos de inatividade em segundos. `None` desliga o comportamento.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IdleTimeouts {
    pub dim_after: Option<u32>,
    pub lock_after: Option<u32>,
}

impl IdleTimeouts {
    pub fn from_secs(dim_after_secs: u32, lock_after_secs: u32) -> Self {
        Self {
            dim_after: (dim_after_secs > 0).then_some(dim_after_secs),
            lock_after: (lock_after_secs > 0).then_some(lock_after_secs),
        }
    }

    pub fn is_inactive(&self) -> bool {
        self.dim_after.is_none() && self.lock_after.is_none()
    }
}

/// Eventos enviados pelo compositor (ou falha ao negociar o protocolo).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdleEvent {
    /// A tela ficou ociosa pelo prazo de escurecimento.
    DimReached,
    /// A sessão ficou ociosa pelo prazo de bloqueio.
    LockReached,
    /// Houve atividade do usuário; escurecimento deve ser revertido.
    Resumed,
    /// O compositor não oferece `ext-idle-notify-v1` (ou não há Wayland).
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NotificationKind {
    Dim,
    Lock,
}

impl NotificationKind {
    fn event(self) -> IdleEvent {
        match self {
            Self::Dim => IdleEvent::DimReached,
            Self::Lock => IdleEvent::LockReached,
        }
    }
}

enum IdleCommand {
    Set(IdleTimeouts),
    /// Recria as notificações para reiniciar a contagem (ex.: ao desbloquear).
    Reset,
}

/// Controle do shell para atualizar os prazos do worker de inatividade.
pub struct IdleHandle {
    sender: ChannelSender<IdleCommand>,
}

impl IdleHandle {
    pub fn set_timeouts(&self, timeouts: IdleTimeouts) {
        let _ = self.sender.send(IdleCommand::Set(timeouts));
    }

    pub fn reset(&self) {
        let _ = self.sender.send(IdleCommand::Reset);
    }
}

/// Inicia o worker de inatividade. O receptor deve ser consumido como stream
/// na assinatura do shell.
pub fn spawn(initial: IdleTimeouts) -> (IdleHandle, UnboundedReceiver<IdleEvent>) {
    let (sender, channel) = calloop::channel::channel::<IdleCommand>();
    let (event_tx, mut event_rx) = mpsc::unbounded::<IdleEvent>();

    let spawned = std::thread::Builder::new()
        .name("rde-idle".to_string())
        .spawn(move || idle_worker(initial, channel, event_tx));
    if let Err(err) = spawned {
        tracing::warn!(%err, "não foi possível iniciar o worker de inatividade");
        event_rx.close();
    }

    (IdleHandle { sender }, event_rx)
}

struct ActiveNotification {
    proxy: ExtIdleNotificationV1,
    timeout_ms: u32,
}

struct IdleState {
    qh: QueueHandle<IdleState>,
    conn: Connection,
    notifier: ExtIdleNotifierV1,
    seat: wl_seat::WlSeat,
    timeouts: IdleTimeouts,
    dim: Option<ActiveNotification>,
    lock: Option<ActiveNotification>,
    events: UnboundedSender<IdleEvent>,
    exit: bool,
}

impl IdleState {
    fn rebuild(&mut self, reset: bool) {
        let dim_ms = timeout_ms(self.timeouts.dim_after);
        let lock_ms = timeout_ms(self.timeouts.lock_after);
        let qh = self.qh.clone();
        sync_notification(
            &self.notifier,
            &self.seat,
            &qh,
            &mut self.dim,
            dim_ms,
            NotificationKind::Dim,
            reset,
        );
        sync_notification(
            &self.notifier,
            &self.seat,
            &qh,
            &mut self.lock,
            lock_ms,
            NotificationKind::Lock,
            reset,
        );
    }

    fn apply(&mut self, command: IdleCommand) {
        match command {
            IdleCommand::Set(timeouts) => {
                if self.timeouts != timeouts {
                    self.timeouts = timeouts;
                    self.rebuild(false);
                    let _ = self.conn.flush();
                }
            }
            IdleCommand::Reset => {
                self.rebuild(true);
                let _ = self.conn.flush();
            }
        }
    }
}

fn timeout_ms(seconds: Option<u32>) -> Option<u32> {
    seconds.map(|secs| {
        u64::from(secs.max(1))
            .saturating_mul(1000)
            .min(u64::from(u32::MAX)) as u32
    })
}

fn sync_notification(
    notifier: &ExtIdleNotifierV1,
    seat: &wl_seat::WlSeat,
    qh: &QueueHandle<IdleState>,
    slot: &mut Option<ActiveNotification>,
    desired_ms: Option<u32>,
    kind: NotificationKind,
    reset: bool,
) {
    if !reset && slot.as_ref().map(|active| active.timeout_ms) == desired_ms {
        return;
    }
    if let Some(old) = slot.take() {
        old.proxy.destroy();
    }
    if let Some(timeout_ms) = desired_ms {
        let proxy = notifier.get_idle_notification(timeout_ms, seat, qh, kind);
        *slot = Some(ActiveNotification { proxy, timeout_ms });
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for IdleState {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for IdleState {
    fn event(
        _: &mut Self,
        _: &wl_seat::WlSeat,
        _: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtIdleNotifierV1, ()> for IdleState {
    fn event(
        _: &mut Self,
        _: &ExtIdleNotifierV1,
        _: <ExtIdleNotifierV1 as wayland_client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtIdleNotificationV1, NotificationKind> for IdleState {
    fn event(
        state: &mut Self,
        _: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        kind: &NotificationKind,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_idle_notification_v1::Event::Idled => {
                let _ = state.events.unbounded_send(kind.event());
            }
            ext_idle_notification_v1::Event::Resumed => {
                let _ = state.events.unbounded_send(IdleEvent::Resumed);
            }
            _ => {}
        }
    }
}

fn idle_worker(
    initial: IdleTimeouts,
    channel: Channel<IdleCommand>,
    events: UnboundedSender<IdleEvent>,
) {
    let connection = match Connection::connect_to_env() {
        Ok(connection) => connection,
        Err(err) => {
            tracing::debug!(%err, "ext-idle-notify indisponível (sem Wayland)");
            let _ = events.unbounded_send(IdleEvent::Unavailable);
            return;
        }
    };
    let (globals, event_queue) = match registry_queue_init::<IdleState>(&connection) {
        Ok(pair) => pair,
        Err(err) => {
            tracing::warn!(%err, "falha ao inicializar o registro Wayland do idle");
            let _ = events.unbounded_send(IdleEvent::Unavailable);
            return;
        }
    };
    let qh = event_queue.handle();
    let notifier = match globals.bind::<ExtIdleNotifierV1, IdleState, _>(&qh, 1..=2, ()) {
        Ok(notifier) => notifier,
        Err(_) => {
            tracing::warn!(
                "o compositor não oferece ext-idle-notify-v1; escurecimento/bloqueio automáticos desativados"
            );
            let _ = events.unbounded_send(IdleEvent::Unavailable);
            return;
        }
    };
    let seat = match globals.bind::<wl_seat::WlSeat, IdleState, _>(&qh, 1..=9, ()) {
        Ok(seat) => seat,
        Err(_) => {
            tracing::warn!("wl_seat indisponível para o monitor de inatividade");
            let _ = events.unbounded_send(IdleEvent::Unavailable);
            return;
        }
    };

    let mut state = IdleState {
        qh,
        conn: connection.clone(),
        notifier,
        seat,
        timeouts: initial,
        dim: None,
        lock: None,
        events,
        exit: false,
    };
    state.rebuild(false);
    let _ = state.conn.flush();

    let mut event_loop: EventLoop<'static, IdleState> = match EventLoop::try_new() {
        Ok(event_loop) => event_loop,
        Err(err) => {
            tracing::warn!(%err, "não foi possível criar o loop do monitor de inatividade");
            return;
        }
    };
    let loop_handle = event_loop.handle();
    if let Err(err) = loop_handle.insert_source(channel, |event, _, state: &mut IdleState| {
        match event {
            ChannelEvent::Msg(command) => state.apply(command),
            ChannelEvent::Closed => state.exit = true,
        }
    }) {
        tracing::warn!(%err, "não foi possível registrar o canal de inatividade");
        return;
    }
    if let Err(err) = WaylandSource::new(connection, event_queue).insert(loop_handle) {
        tracing::warn!(%err, "não foi possível registrar o Wayland do idle");
        return;
    }

    while !state.exit {
        if state.events.is_closed() {
            break;
        }
        if let Err(err) = event_loop.dispatch(Some(Duration::from_millis(500)), &mut state) {
            tracing::debug!(%err, "monitor de inatividade encerrado");
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_timeout_means_disabled() {
        let timeouts = IdleTimeouts::from_secs(0, 300);
        assert_eq!(timeouts.dim_after, None);
        assert_eq!(timeouts.lock_after, Some(300));
        assert!(!timeouts.is_inactive());
        assert!(IdleTimeouts::from_secs(0, 0).is_inactive());
    }

    #[test]
    fn timeout_conversion_clamps_to_milliseconds() {
        assert_eq!(timeout_ms(None), None);
        assert_eq!(timeout_ms(Some(0)), Some(1000));
        assert_eq!(timeout_ms(Some(120)), Some(120_000));
        assert_eq!(timeout_ms(Some(u32::MAX)), Some(u32::MAX));
    }
}
