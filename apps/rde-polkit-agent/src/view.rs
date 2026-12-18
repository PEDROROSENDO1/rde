//! View do diálogo de autenticação Polkit.

use crate::app::{AgentApp, Message, PASSWORD_INPUT_ID};
use iced::widget::{Space, column, container, row, text_input};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};
use rde_ui::icons;
use rde_ui::prelude::*;

/// Janela comum (fallback em X11/sem layer-shell): janela sem bordas com o
/// diálogo centralizado.
pub(crate) fn view_window(app: &AgentApp, _window: iced::window::Id) -> Element<'_, Message> {
    let theme = &app.theme;
    let body: Element<'_, Message> = match app.active() {
        Some(session) => dialog(theme, app, session),
        None => Space::new().into(),
    };

    container(body)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .padding(Padding::from(18.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(color_rgba(
                theme.tokens.surfaces.window_bg_rgba,
            ))),
            text_color: Some(theme.text_primary()),
            ..container::Style::default()
        })
        .into()
}

/// Overlay layer-shell: superfície transparente sobre todas as janelas, sem
/// decoração nem entrada na dock; cobre a tela com um scrim e centraliza o
/// diálogo enquanto há autenticação pendente.
pub(crate) fn view_layer(app: &AgentApp, _window: iced::window::Id) -> Element<'_, Message> {
    let theme = &app.theme;
    let Some(session) = app.active() else {
        return Space::new().width(Length::Fill).height(Length::Fill).into();
    };
    let dialog = container(dialog(theme, app, session))
        .width(Length::Fixed(500.0))
        .height(Length::Shrink)
        .center_x(Length::Fill)
        .center_y(Length::Fill);

    container(dialog)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .padding(Padding::from(18.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(Color::BLACK, 0.45))),
            text_color: Some(theme.text_primary()),
            ..container::Style::default()
        })
        .into()
}

fn dialog<'a>(
    theme: &'a RdeTheme,
    app: &'a AgentApp,
    session: &'a crate::app::AuthSession,
) -> Element<'a, Message> {
    let header = row![
        icon_badge(theme, icons::lock().clone(), true, 40.0),
        Space::new().width(12),
        column![
            strong(theme, "Autenticação necessária", 16.0, theme.text_primary()),
            text(
                theme,
                format!("Autenticando como {}", session.username),
                11.5,
                theme.text_muted(),
            ),
        ]
        .spacing(2)
        .width(Length::Fill),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let message = container(text(
        theme,
        session.message.clone(),
        12.5,
        theme.text_secondary(),
    ))
    .width(Length::Fill)
    .padding(Padding::from([10.0, 12.0]))
    .style(move |_| container::Style {
        background: Some(Background::Color(alpha(theme.text_primary(), 0.04))),
        text_color: Some(theme.text_primary()),
        border: Border {
            color: alpha(theme.text_primary(), 0.09),
            width: 1.0,
            radius: theme.radius_button().into(),
        },
        ..container::Style::default()
    });

    let input = text_input("Digite sua senha", &session.password)
        .id(PASSWORD_INPUT_ID)
        .secure(!session.echo)
        .on_input(Message::Input)
        .on_submit(Message::Submit)
        .padding(Padding::from([9.0, 11.0]))
        .size(13.5)
        .width(Length::Fill)
        .style(move |_, status| {
            let mut style = style::text_input(theme, 9.0);
            if matches!(status, text_input::Status::Focused { .. }) {
                style.border.color = alpha(theme.accent(), 0.6);
            }
            style
        });

    let mut field = column![
        text(theme, session.prompt.clone(), 12.0, theme.text_secondary()),
        Space::new().height(2),
        input,
    ]
    .spacing(6)
    .width(Length::Fill);

    if let Some(error) = &session.error {
        field = field.push(text(theme, error.clone(), 11.5, theme.danger()));
    }
    if let Some(info) = &session.info {
        field = field.push(text(theme, info.clone(), 11.5, theme.text_muted()));
    }

    let status: Element<'a, Message> = if session.waiting {
        text(theme, "Verificando…", 11.5, theme.text_muted())
    } else {
        Space::new().into()
    };

    let actions = row![
        status,
        Space::new().width(Length::Fill),
        text_button(theme, "Cancelar", ButtonTone::Ghost, Some(Message::Cancel),),
        Space::new().width(8),
        text_button(
            theme,
            "Autenticar",
            ButtonTone::Primary,
            (!session.waiting).then_some(Message::Submit),
        ),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let mut details = column![text(
        theme,
        format!("ação: {}", session.action_id),
        10.5,
        theme.text_muted(),
    ),]
    .spacing(2)
    .width(Length::Fill);
    for (key, value) in session.details.iter().take(3) {
        if key.starts_with("polkit.") {
            continue;
        }
        details = details.push(text(
            theme,
            format!("{key}: {value}"),
            10.5,
            theme.text_muted(),
        ));
    }

    let card = column![
        subtle_card(theme, message),
        Space::new().height(12),
        field,
        Space::new().height(14),
        actions,
        Space::new().height(2),
        details,
    ]
    .width(Length::Fill);

    let _ = app;
    panel(
        theme,
        column![header, Space::new().height(14), card].width(Length::Fill),
        Padding::from(20.0),
    )
    .width(Length::Fill)
    .into()
}
