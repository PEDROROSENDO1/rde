//! Assinaturas dos watchers no iced. A descoberta de diretórios, o `notify` e
//! o debounce vivem em `rde-platform`; aqui só emitimos as mensagens do shell.

use crate::ui::Message;
use iced::futures::channel::mpsc;
use iced::futures::{Stream, StreamExt};

/// Assinatura que emite `Message::ConfigChanged`.
pub fn config_watch() -> iced::Subscription<Message> {
    iced::Subscription::run(watch_config)
}

/// Escuta comandos externos (`rde toggle-launcher`) enviados por socket Unix.
pub fn launcher_watch() -> iced::Subscription<Message> {
    iced::Subscription::run(watch_launcher_commands)
}

fn watch_launcher_commands() -> impl Stream<Item = Message> {
    let (tx, rx) = mpsc::unbounded();
    let _ = std::thread::Builder::new()
        .name("rde-ipc".to_string())
        .spawn(move || {
            let listener = match rde_platform::ipc::CommandListener::bind() {
                Ok(listener) => listener,
                Err(err) => {
                    tracing::warn!(%err, "não foi possível iniciar o IPC do shell");
                    return;
                }
            };
            while let Some(command) = listener.next_command() {
                let message = match command.as_str() {
                    rde_platform::ipc::TOGGLE_LAUNCHER_COMMAND => Message::ToggleLauncher,
                    other => {
                        tracing::debug!(command = other, "comando IPC desconhecido");
                        continue;
                    }
                };
                if tx.unbounded_send(message).is_err() {
                    break;
                }
            }
        });
    iced::futures::stream::unfold(rx, |mut rx| async move {
        rx.next().await.map(|message| (message, rx))
    })
}

/// Assinatura que emite `Message::AppsChanged` quando o conjunto de
/// aplicativos instalados muda.
pub fn apps_watch() -> iced::Subscription<Message> {
    iced::Subscription::run(watch_apps)
}

/// Estado do compositor via `pila msg --json subscribe`. Emite
/// `CompositorEvent(Some(estado))` nas mudanças e `CompositorEvent(None)` se o
/// stream terminar/sumir (o shell volta ao fallback lento).
pub fn compositor_watch() -> iced::Subscription<Message> {
    iced::Subscription::run(watch_compositor)
}

/// Mudanças de `recording.state`/`recording.stop` para o indicador de gravação.
pub fn recording_watch() -> iced::Subscription<Message> {
    iced::Subscription::run(watch_recording)
}

/// Mudanças no arquivo de progresso da atualização do sistema.
pub fn update_watch() -> iced::Subscription<Message> {
    iced::Subscription::run(watch_update)
}

/// Mudanças em `$XDG_RUNTIME_DIR/rde/lock.state` (bloqueador nativo).
pub fn lock_watch() -> iced::Subscription<Message> {
    iced::Subscription::run(watch_lock)
}

fn watch_compositor() -> impl Stream<Item = Message> {
    rde_platform::session::subscribe().map(Message::CompositorEvent)
}

fn watch_recording() -> impl Stream<Item = Message> {
    rde_platform::watch::recording_watch().map(|()| Message::CaptureStatusTick)
}

fn watch_update() -> impl Stream<Item = Message> {
    rde_platform::watch::update_watch().map(|()| Message::UpdateStateFileChanged)
}

fn watch_lock() -> impl Stream<Item = Message> {
    rde_platform::watch::lock_watch().map(|()| Message::LockStateChanged)
}

fn watch_config() -> impl Stream<Item = Message> {
    rde_platform::watch::config_watch().map(|()| Message::ConfigChanged)
}

fn watch_apps() -> impl Stream<Item = Message> {
    rde_platform::watch::apps_watch().map(|()| Message::AppsChanged)
}
