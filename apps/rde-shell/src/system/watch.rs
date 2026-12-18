//! Assinaturas dos watchers no iced. A descoberta de diretórios, o `notify` e
//! o debounce vivem em `rde-platform`; aqui só emitimos as mensagens do shell.

use crate::ui::Message;
use iced::futures::{Stream, StreamExt};

/// Assinatura que emite `Message::ConfigChanged`.
pub fn config_watch() -> iced::Subscription<Message> {
    iced::Subscription::run(watch_config)
}

/// Assinatura que emite `Message::AppsChanged` quando o conjunto de
/// aplicativos instalados muda.
pub fn apps_watch() -> iced::Subscription<Message> {
    iced::Subscription::run(watch_apps)
}

fn watch_config() -> impl Stream<Item = Message> {
    rde_platform::watch::config_watch().map(|()| Message::ConfigChanged)
}

fn watch_apps() -> impl Stream<Item = Message> {
    rde_platform::watch::apps_watch().map(|()| Message::AppsChanged)
}
