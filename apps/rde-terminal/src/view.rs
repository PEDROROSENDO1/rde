//! Views do terminal do RocketDesktop.
//!
//! As funções aqui são puras sobre `TerminalApp`: o widget `iced_term`
//! desenha o grid e trata teclado/mouse; a barra de abas vem do componente
//! compartilhado `rde_ui::tab_bar`.

use crate::app::{Message, RENAME_INPUT_ID, RenameDialog, TabAction, TerminalApp};
use iced::widget::{Space, column, container, opaque, row, stack, text_input};
use iced::{Alignment, Background, Element, Length, Padding};
use rde_core::ThemeMode;
use rde_ui::icons;
use rde_ui::prelude::*;

pub fn view(app: &TerminalApp) -> Element<'_, Message> {
    let theme = &app.theme;

    // CSD: barra de título própria no topo; o shell e os botões da antiga
    // toolbar do app ficam no slot central da HeaderBar.
    let header = header_bar(
        theme,
        HeaderBarProps {
            title: std::borrow::Cow::Borrowed("Terminal"),
            icon: Some(icons::terminal().clone()),
            content: Some(toolbar(theme, app)),
            focused: app.window_focused,
            on_drag: Message::HeaderBar(HeaderBarAction::Drag),
            on_minimize: Message::HeaderBar(HeaderBarAction::Minimize),
            on_toggle_maximize: Message::HeaderBar(HeaderBarAction::ToggleMaximize),
            on_close: Message::HeaderBar(HeaderBarAction::Close),
        },
    );

    let body = container(column![tabs(theme, app), terminal_body(theme, app)])
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(color_rgba(
                theme.tokens.surfaces.window_bg_rgba,
            ))),
            text_color: Some(theme.text_primary()),
            ..container::Style::default()
        });

    let base: Element<'_, Message> = column![header, body]
        .width(Length::Fill)
        .height(Length::Fill)
        .into();

    match &app.rename {
        Some(dialog) => {
            let overlay = opaque(scrim(
                container(rename_dialog(theme, dialog))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
            ));
            stack([base, overlay]).into()
        }
        None => base,
    }
}

/// Conteúdo do slot central da HeaderBar: shell ativo + ações da toolbar.
fn toolbar<'a>(theme: &'a RdeTheme, app: &'a TerminalApp) -> Element<'a, Message> {
    let shell_label = app
        .active_tab()
        .map(|tab| {
            let shell = tab
                .shell
                .rsplit('/')
                .next()
                .filter(|name| !name.is_empty())
                .unwrap_or(&tab.shell);
            format!("{shell} · PTY")
        })
        .unwrap_or_else(|| "Nenhuma sessão".to_string());

    let theme_icon = if app.theme_mode == ThemeMode::Dark {
        icons::sun()
    } else {
        icons::moon()
    };

    let right = row![
        text_button(
            theme,
            "+ Nova aba",
            ButtonTone::Ghost,
            Some(Message::Tab(TabAction::New)),
        ),
        icon_button(
            theme,
            theme_icon.clone(),
            Some("Alternar tema claro/escuro"),
            false,
            Some(Message::ThemeToggled),
            30.0,
        ),
    ]
    .align_y(Alignment::Center)
    .spacing(4);

    container(
        row![
            text(theme, shell_label, 11.0, theme.text_muted()),
            Space::new().width(Length::Fill),
            right,
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .align_y(Alignment::Center)
    .into()
}

fn tabs<'a>(theme: &'a RdeTheme, app: &'a TerminalApp) -> Element<'a, Message> {
    let active_id = app.active_tab().map(|tab| tab.id);
    let can_close = app.tabs.len() > 1;

    let items = app
        .tabs
        .iter()
        .map(|tab| TabItem {
            label: tab.title.as_str(),
            active: Some(tab.id) == active_id,
            dirty: false,
            on_select: Message::Tab(TabAction::Select(tab.id)),
            on_rename: Some(Message::Tab(TabAction::RenameStart(tab.id))),
            on_close: can_close.then(|| Message::Tab(TabAction::Close(tab.id))),
            rename_tooltip: Some("Renomear aba (F2)"),
            close_tooltip: Some(if can_close {
                "Fechar aba (Ctrl+Shift+W)"
            } else {
                "A última aba fecha com a janela"
            }),
        })
        .collect();

    tab_bar(
        theme,
        TabBarProps {
            items,
            on_new: Some(Message::Tab(TabAction::New)),
            new_tooltip: Some("Nova aba (Ctrl+Shift+T)"),
        },
    )
}

fn terminal_body<'a>(theme: &'a RdeTheme, app: &'a TerminalApp) -> Element<'a, Message> {
    let Some(tab) = app.active_tab() else {
        return container(text(
            theme,
            "Nenhuma aba aberta. Use Ctrl+Shift+T para iniciar um shell.",
            13.0,
            theme.text_muted(),
        ))
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into();
    };

    container(iced_term::TerminalView::show(&tab.term).map(Message::TerminalEvent))
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding::from(6.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(color_rgba(
                theme.tokens.surfaces.window_bg_rgba,
            ))),
            ..container::Style::default()
        })
        .into()
}

fn rename_dialog<'a>(theme: &'a RdeTheme, dialog: &'a RenameDialog) -> Element<'a, Message> {
    let input = text_input("Nome da aba", &dialog.value)
        .id(RENAME_INPUT_ID)
        .font(ui_font(&theme.tokens))
        .size(style::INPUT_TEXT_SIZE)
        .on_input(|value| Message::Tab(TabAction::RenameInput(value)))
        .on_submit(Message::Tab(TabAction::RenameSubmit))
        .line_height(style::INPUT_LINE_HEIGHT)
        .padding(style::INPUT_PADDING_COMPACT)
        .width(Length::Fill)
        .style(style::text_input_status(theme, 9.0));

    let mut body = column![
        row![
            icon_badge(theme, icons::pencil().clone(), true, 34.0),
            Space::new().width(10),
            column![
                strong(theme, "Renomear aba", 15.0, theme.text_primary()),
                text(
                    theme,
                    "Escolha um nome curto para identificar esta sessão.",
                    11.5,
                    theme.text_muted()
                ),
            ]
            .spacing(2)
            .width(Length::Fill),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
        Space::new().height(14),
        text(theme, "Nome da aba", 11.5, theme.text_secondary()),
        Space::new().height(6),
        input,
    ]
    .width(Length::Fill);

    if let Some(error) = dialog.error.as_deref() {
        body = body
            .push(Space::new().height(6))
            .push(text(theme, error, 11.5, theme.danger()));
    }

    body = body.push(Space::new().height(16)).push(
        row![
            Space::new().width(Length::Fill),
            text_button(
                theme,
                "Cancelar",
                ButtonTone::Ghost,
                Some(Message::Tab(TabAction::RenameCancel))
            ),
            Space::new().width(8),
            text_button(
                theme,
                "Renomear",
                ButtonTone::Primary,
                Some(Message::Tab(TabAction::RenameSubmit))
            ),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    );

    panel(theme, body, Padding::from(20.0))
        .width(Length::Fixed(420.0))
        .into()
}
