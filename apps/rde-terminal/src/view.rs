//! Views do terminal do RocketDesktop.
//!
//! As funções aqui são puras sobre `TerminalApp`: nenhuma executa comandos ou
//! altera o filesystem. A barra de abas vem do componente compartilhado
//! `rde_ui::tab_bar`; o restante usa os widgets e tokens do design system.

use crate::app::{
    LineKind, Message, OutputLine, RENAME_INPUT_ID, RenameDialog, TERMINAL_INPUT_ID, TabAction,
    TerminalAction, TerminalApp, scroll_id,
};
use iced::widget::text::Wrapping;
use iced::widget::{
    Space, column, container, opaque, row, scrollable, stack, text as iced_text, text_input,
};
use iced::{Alignment, Background, Element, Font, Length, Padding};
use rde_core::ThemeMode;
use rde_ui::icons;
use rde_ui::prelude::*;

pub fn view(app: &TerminalApp) -> Element<'_, Message> {
    let theme = &app.theme;

    // CSD: barra de título própria no topo; o cwd e os botões da antiga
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

    let base: Element<'_, Message> = container(
        column![header, tabs(theme, app), terminal_body(theme, app)]
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(color_rgba(
            theme.tokens.surfaces.window_bg_rgba,
        ))),
        text_color: Some(theme.text_primary()),
        ..container::Style::default()
    })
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

/// Conteúdo do slot central da HeaderBar: cwd + ações da antiga toolbar.
fn toolbar<'a>(theme: &'a RdeTheme, app: &'a TerminalApp) -> Element<'a, Message> {
    let cwd = app.active_tab().map(|tab| tab.cwd.as_str()).unwrap_or("/");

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
            icons::eraser().clone(),
            Some("Limpar aba (Ctrl+L)"),
            false,
            Some(Message::Terminal(TerminalAction::Clear)),
            30.0,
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
            text(
                theme,
                format!("user@virtual · {cwd}"),
                11.0,
                theme.text_muted()
            ),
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
                "Fechar aba (Ctrl+W)"
            } else {
                "A última aba não pode ser fechada"
            }),
        })
        .collect();

    tab_bar(
        theme,
        TabBarProps {
            items,
            on_new: Some(Message::Tab(TabAction::New)),
            new_tooltip: Some("Nova aba (Ctrl+T)"),
        },
    )
}

fn terminal_body<'a>(theme: &'a RdeTheme, app: &'a TerminalApp) -> Element<'a, Message> {
    let Some(tab) = app.active_tab() else {
        return container(text(
            theme,
            "Nenhuma aba aberta. Use Ctrl+T para criar uma.",
            13.0,
            theme.text_muted(),
        ))
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into();
    };

    let mut output = column![]
        .spacing(2)
        .width(Length::Fill)
        .padding(Padding::from([12.0, 14.0]));
    for line in &tab.lines {
        output = output.push(output_line(theme, line));
    }

    let tab_id = tab.id;
    let scroll = scrollable(output)
        .id(scroll_id(tab.id))
        .width(Length::Fill)
        .height(Length::Fill)
        .on_scroll(move |viewport| {
            let y = viewport.relative_offset().y;
            Message::Terminal(TerminalAction::Scrolled {
                tab_id,
                y: if y.is_finite() { y } else { 1.0 },
            })
        })
        .direction(style::thin_scrollbar())
        .style(terminal_scroll_style(theme));

    let input = text_input("Digite um comando…", &tab.input)
        .id(TERMINAL_INPUT_ID)
        .font(Font::MONOSPACE)
        .size(style::INPUT_TEXT_SIZE)
        .line_height(style::INPUT_LINE_HEIGHT)
        .padding(style::INPUT_PADDING_COMPACT)
        .width(Length::Fill)
        .on_input(|value| Message::Terminal(TerminalAction::InputChanged(value)))
        .on_submit(Message::Terminal(TerminalAction::Submit))
        .style(style::text_input_status(theme, 8.0));

    let input_bar = container(
        row![
            iced_text(tab.prompt())
                .font(Font::MONOSPACE)
                .size(style::INPUT_TEXT_SIZE)
                .color(theme.accent()),
            Space::new().width(4),
            input,
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(Padding::from([10.0, 12.0]))
    .style(move |_| container::Style {
        background: Some(Background::Color(theme.panel())),
        text_color: Some(theme.text_primary()),
        ..container::Style::default()
    });

    column![scroll, input_bar]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn output_line<'a>(theme: &'a RdeTheme, line: &'a OutputLine) -> Element<'a, Message> {
    let color = match line.kind {
        LineKind::Command => theme.accent(),
        LineKind::Output => theme.text_primary(),
        LineKind::Error => theme.danger(),
        LineKind::Info => theme.text_muted(),
    };

    iced_text(line.text.as_str())
        .font(Font::MONOSPACE)
        .size(13.5)
        .color(color)
        .wrapping(Wrapping::WordOrGlyph)
        .into()
}

fn terminal_scroll_style<'a>(
    theme: &'a RdeTheme,
) -> impl Fn(&iced::Theme, scrollable::Status) -> scrollable::Style + 'a {
    let scrollbar = style::scrollbar(theme);
    move |iced_theme, status| {
        let mut style = scrollbar(iced_theme, status);
        style.container = container::Style {
            background: Some(Background::Color(color_rgba(
                theme.tokens.surfaces.window_bg_rgba,
            ))),
            text_color: Some(theme.text_primary()),
            ..container::Style::default()
        };
        style
    }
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
