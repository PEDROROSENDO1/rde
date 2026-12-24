//! Toast de notificações do gerenciador de tarefas.

use crate::app::{Message, TasksApp, ToastKind, TOAST_LIFETIME};
use crate::view::common::icon_tile;
use iced::widget::text::Wrapping;
use iced::widget::{Space, column, container, mouse_area, row, text as iced_text};
use iced::{Alignment, Element, Length, Padding};
use rde_ui::icons;
use rde_ui::prelude::*;

/// Cartão flutuante no canto inferior direito, dispensado ao clique ou quando
/// o tempo de vida termina.
pub fn view<'a>(theme: &'a RdeTheme, app: &'a TasksApp) -> Option<Element<'a, Message>> {
    let toast = app.toast.as_ref()?;
    let elapsed = toast.created.elapsed().as_secs_f32();
    let remaining = (1.0 - elapsed / TOAST_LIFETIME.as_secs_f32()).clamp(0.0, 1.0);
    if remaining <= 0.001 {
        return None;
    }

    let (icon, label) = match toast.kind {
        ToastKind::Info => (icons::info().clone(), "Informação"),
        ToastKind::Success => (icons::check().clone(), "Concluído"),
        ToastKind::Error => (icons::warning().clone(), "Erro"),
    };
    let accent = match toast.kind {
        ToastKind::Info => theme.accent(),
        ToastKind::Success => theme.success(),
        ToastKind::Error => theme.danger(),
    };

    let body = row![
        icon_tile(theme, icon, accent, 34.0),
        column![
            strong(theme, label, 10.0, accent),
            iced_text(toast.message.as_str())
                .size(12.0)
                .font(ui_font(&theme.tokens))
                .color(theme.text_primary())
                .width(Length::Fill)
                .wrapping(Wrapping::WordOrGlyph),
        ]
        .spacing(3)
        .width(Length::Fill),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let card = panel(
        theme,
        column![
            body,
            Space::new().height(Length::Fixed(2.0)),
            progress_bar(theme, remaining, accent, 3.0),
        ]
        .spacing(8)
        .width(Length::Fill),
        Padding::from([12.0, 12.0]),
    )
    .width(Length::Fixed(372.0));

    let card = mouse_area(card).on_press(Message::DismissToast);

    Some(
        container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::End)
            .align_y(Alignment::End)
            .padding(Padding {
                top: 0.0,
                right: 18.0,
                bottom: 44.0,
                left: 0.0,
            })
            .into(),
    )
}
