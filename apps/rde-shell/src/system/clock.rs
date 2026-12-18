//! Assinatura do relógio no iced. A lógica de alinhamento vive em
//! `rde-platform`; aqui só convertemos os ticks em `Message::Tick`.

use crate::ui::Message;
use iced::futures::{Stream, StreamExt};

pub fn clock_watch(show_seconds: bool) -> iced::Subscription<Message> {
    // Funções distintas dão identidades distintas à subscription, então
    // alternar `show_seconds` reinicia o stream no modo correto.
    if show_seconds {
        iced::Subscription::run(watch_clock_seconds)
    } else {
        iced::Subscription::run(watch_clock_minutes)
    }
}

fn watch_clock_seconds() -> impl Stream<Item = Message> {
    rde_platform::clock::clock_watch(true).map(|()| Message::Tick)
}

fn watch_clock_minutes() -> impl Stream<Item = Message> {
    rde_platform::clock::clock_watch(false).map(|()| Message::Tick)
}
