//! Views do editor de texto do RocketDesktop.
//!
//! Funções puras sobre [`EditorApp`]: montam toolbar, barra de abas
//! compartilhada (`rde_ui::tab_bar`), editor `text_editor`, barra de busca,
//! barra de status e diálogos modais. Nenhuma altera o estado.

use crate::app::{
    AppAction, Dialog, DocumentAction, EDITOR_ID, EditorApp, FIND_INPUT_ID, Message, OPEN_INPUT_ID,
    RENAME_INPUT_ID, REPLACE_INPUT_ID, SAVEAS_INPUT_ID, TabAction,
};
use iced::widget::text::Wrapping;
use iced::widget::{
    Space, column, container, opaque, row, stack, text as iced_text, text_editor, text_input,
};
use iced::{Alignment, Background, Border, Color, Element, Font, Length, Padding};
use rde_core::ThemeMode;
use rde_ui::prelude::*;

pub fn view(app: &EditorApp) -> Element<'_, Message> {
    let theme = &app.theme;

    // CSD: barra de título própria no topo; o subtítulo do documento e os
    // botões da antiga toolbar do app ficam no slot central da HeaderBar.
    let header = header_bar(
        theme,
        HeaderBarProps {
            title: std::borrow::Cow::Borrowed("Editor de Texto"),
            icon: Some(icons::file_text().clone()),
            content: Some(toolbar(theme, app)),
            focused: app.window_focused,
            on_drag: Message::App(AppAction::HeaderBar(HeaderBarAction::Drag)),
            on_minimize: Message::App(AppAction::HeaderBar(HeaderBarAction::Minimize)),
            on_toggle_maximize: Message::App(AppAction::HeaderBar(HeaderBarAction::ToggleMaximize)),
            on_close: Message::App(AppAction::HeaderBar(HeaderBarAction::Close)),
        },
    );

    let mut layout = column![tabs(theme, app)];
    if app.find.visible {
        layout = layout.push(find_bar(theme, app));
    }
    layout = layout
        .push(editor_area(theme, app))
        .push(status_bar(theme, app));

    let body = container(layout)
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

    match &app.dialog {
        Some(dialog) => {
            let overlay = opaque(scrim(
                container(dialog_view(theme, app, dialog))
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

/// Conteúdo do slot central da HeaderBar: subtítulo do documento + ações que
/// antes ficavam na toolbar do app.
fn toolbar<'a>(theme: &'a RdeTheme, app: &'a EditorApp) -> Element<'a, Message> {
    let active = app.active_tab();
    let subtitle = active
        .map(|tab| {
            let dirty = if tab.is_dirty() {
                " · ● alterações não salvas"
            } else {
                ""
            };
            format!("{}{}", tab.file_label(), dirty)
        })
        .unwrap_or_else(|| "Nenhum documento".to_string());

    let theme_icon = if app.theme_mode == ThemeMode::Dark {
        icons::sun()
    } else {
        icons::moon()
    };

    let right = row![
        text_button(
            theme,
            "Novo",
            ButtonTone::Ghost,
            Some(Message::Tab(TabAction::New)),
        ),
        text_button(
            theme,
            "Abrir",
            ButtonTone::Ghost,
            Some(Message::Document(DocumentAction::OpenStart)),
        ),
        text_button(
            theme,
            "Salvar",
            ButtonTone::Primary,
            Some(Message::Document(DocumentAction::Save)),
        ),
        text_button(
            theme,
            "Salvar como",
            ButtonTone::Ghost,
            Some(Message::Document(DocumentAction::SaveAsStart)),
        ),
        text_button(
            theme,
            "Buscar",
            ButtonTone::Ghost,
            Some(Message::Document(DocumentAction::FindOpen)),
        ),
        icon_button(
            theme,
            theme_icon.clone(),
            Some("Alternar tema claro/escuro"),
            false,
            Some(Message::Document(DocumentAction::ThemeToggled)),
            30.0,
        ),
    ]
    .align_y(Alignment::Center)
    .spacing(4);

    container(
        row![
            text(theme, subtitle, 11.0, theme.text_muted()),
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

fn tabs<'a>(theme: &'a RdeTheme, app: &'a EditorApp) -> Element<'a, Message> {
    let active_id = app.active_tab().map(|tab| tab.id);
    let items = app
        .tabs
        .iter()
        .map(|tab| TabItem {
            label: tab.title.as_str(),
            active: Some(tab.id) == active_id,
            dirty: tab.is_dirty(),
            on_select: Message::Tab(TabAction::Select(tab.id)),
            on_rename: Some(Message::Tab(TabAction::RenameStart(tab.id))),
            on_close: Some(Message::Tab(TabAction::Close(tab.id))),
            rename_tooltip: Some("Renomear aba (F2)"),
            close_tooltip: Some("Fechar aba (Ctrl+W)"),
        })
        .collect();

    tab_bar(
        theme,
        TabBarProps {
            items,
            on_new: Some(Message::Tab(TabAction::New)),
            new_tooltip: Some("Nova aba (Ctrl+N)"),
        },
    )
}

fn find_bar<'a>(theme: &'a RdeTheme, app: &'a EditorApp) -> Element<'a, Message> {
    let find = &app.find;
    let status = match &find.message {
        Some(message) => text(theme, message.as_str(), 11.5, theme.accent()),
        None if find.query.is_empty() => {
            text(theme, "Digite para buscar", 11.5, theme.text_muted())
        }
        None => text(
            theme,
            format!("{} ocorrência(s)", find.match_count),
            11.5,
            if find.match_count == 0 {
                theme.danger()
            } else {
                theme.text_secondary()
            },
        ),
    };

    let query_input = text_input("Buscar…", &find.query)
        .id(FIND_INPUT_ID)
        .font(ui_font(&theme.tokens))
        .size(style::INPUT_TEXT_SIZE)
        .line_height(style::INPUT_LINE_HEIGHT)
        .padding(style::INPUT_PADDING_COMPACT)
        .width(Length::Fill)
        .on_input(|value| Message::Document(DocumentAction::FindQueryChanged(value)))
        .on_submit(Message::Document(DocumentAction::FindNext))
        .style(field_style(theme));

    let case_label = if find.match_case { "Aa ✓" } else { "Aa" };
    let case_tone = if find.match_case {
        ButtonTone::Primary
    } else {
        ButtonTone::Ghost
    };

    let first_row = row![
        icon_badge(theme, icons::search().clone(), false, 24.0),
        query_input,
        Space::new().width(8),
        status,
        text_button(
            theme,
            case_label,
            case_tone,
            Some(Message::Document(DocumentAction::FindToggleCase)),
        ),
        text_button(
            theme,
            "Anterior",
            ButtonTone::Ghost,
            Some(Message::Document(DocumentAction::FindPrevious)),
        ),
        text_button(
            theme,
            "Próximo",
            ButtonTone::Ghost,
            Some(Message::Document(DocumentAction::FindNext)),
        ),
        icon_button(
            theme,
            icons::x().clone(),
            Some("Fechar busca (Esc)"),
            false,
            Some(Message::Document(DocumentAction::FindClose)),
            26.0,
        ),
    ]
    .align_y(Alignment::Center)
    .spacing(4)
    .width(Length::Fill);

    let replace_input = text_input("Substituir por…", &find.replacement)
        .id(REPLACE_INPUT_ID)
        .font(ui_font(&theme.tokens))
        .size(style::INPUT_TEXT_SIZE)
        .line_height(style::INPUT_LINE_HEIGHT)
        .padding(style::INPUT_PADDING_COMPACT)
        .width(Length::Fill)
        .on_input(|value| Message::Document(DocumentAction::FindReplacementChanged(value)))
        .on_submit(Message::Document(DocumentAction::FindReplace))
        .style(field_style(theme));

    let second_row = row![
        Space::new().width(28),
        replace_input,
        Space::new().width(8),
        text_button(
            theme,
            "Substituir",
            ButtonTone::Ghost,
            Some(Message::Document(DocumentAction::FindReplace)),
        ),
        text_button(
            theme,
            "Substituir tudo",
            ButtonTone::Ghost,
            Some(Message::Document(DocumentAction::FindReplaceAll)),
        ),
    ]
    .align_y(Alignment::Center)
    .spacing(4)
    .width(Length::Fill);

    container(
        column![first_row, second_row]
            .spacing(6)
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(Padding::from([8.0, 12.0]))
    .style(move |_| container::Style {
        background: Some(Background::Color(theme.panel())),
        text_color: Some(theme.text_primary()),
        border: Border {
            color: theme.border(),
            width: 1.0,
            radius: 0.0.into(),
        },
        ..container::Style::default()
    })
    .into()
}

fn editor_area<'a>(theme: &'a RdeTheme, app: &'a EditorApp) -> Element<'a, Message> {
    let Some(tab) = app.active_tab() else {
        return container(text(
            theme,
            "Nenhum documento aberto. Use Ctrl+N para criar um.",
            13.0,
            theme.text_muted(),
        ))
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into();
    };

    let editor = text_editor(&tab.content)
        .id(EDITOR_ID)
        .placeholder("Comece a digitar…")
        .font(Font::MONOSPACE)
        .size(14.0)
        .line_height(1.45)
        .padding(Padding::from([14.0, 16.0]))
        .height(Length::Fill)
        .on_action(|action| Message::Document(DocumentAction::EditorAction(action)))
        .style(move |_, status| {
            let focused = matches!(status, text_editor::Status::Focused { .. });
            text_editor::Style {
                background: Background::Color(color_rgba(theme.tokens.surfaces.window_bg_rgba)),
                border: Border {
                    color: if focused {
                        alpha(theme.accent(), 0.45)
                    } else {
                        Color::TRANSPARENT
                    },
                    width: 0.0,
                    radius: 0.0.into(),
                },
                placeholder: theme.text_muted(),
                value: theme.text_primary(),
                selection: alpha(theme.accent(), 0.35),
            }
        });

    container(editor)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding::from(0.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(color_rgba(
                theme.tokens.surfaces.window_bg_rgba,
            ))),
            text_color: Some(theme.text_primary()),
            ..container::Style::default()
        })
        .into()
}

fn status_bar<'a>(theme: &'a RdeTheme, app: &'a EditorApp) -> Element<'a, Message> {
    let Some(tab) = app.active_tab() else {
        return Space::new().into();
    };

    let cursor = tab.content.cursor();
    let line = cursor.position.line + 1;
    let column = tab
        .content
        .line(cursor.position.line)
        .map(|content_line| {
            content_line
                .text
                .char_indices()
                .filter(|(index, _)| *index < cursor.position.column)
                .count()
                + 1
        })
        .unwrap_or(1);

    let content = tab.content.text();
    let words = content.split_whitespace().count();
    let chars = content.chars().count();
    let dirty = tab.is_dirty();

    let left = row![
        text(
            theme,
            format!("Ln {line}, Col {column}"),
            11.5,
            theme.text_secondary()
        ),
        text(theme, "·", 11.5, theme.text_muted()),
        text(
            theme,
            format!("{words} palavra(s)"),
            11.5,
            theme.text_secondary()
        ),
        text(theme, "·", 11.5, theme.text_muted()),
        text(
            theme,
            format!("{chars} caractere(s)"),
            11.5,
            theme.text_secondary()
        ),
        text(theme, "·", 11.5, theme.text_muted()),
        text(
            theme,
            if dirty { "● Não salvo" } else { "Salvo" },
            11.5,
            if dirty {
                theme.accent()
            } else {
                theme.text_muted()
            },
        ),
    ]
    .align_y(Alignment::Center)
    .spacing(6);

    let right_label = match &app.status_note {
        Some(note) => note.clone(),
        None => tab.file_label(),
    };

    container(
        row![
            left,
            Space::new().width(Length::Fill),
            text(theme, right_label, 11.5, theme.text_muted()),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fixed(26.0))
    .align_y(Alignment::Center)
    .padding(Padding::from([0.0, 12.0]))
    .style(move |_| container::Style {
        background: Some(Background::Color(theme.panel())),
        text_color: Some(theme.text_primary()),
        border: Border {
            color: theme.border(),
            width: 1.0,
            radius: 0.0.into(),
        },
        ..container::Style::default()
    })
    .into()
}

fn dialog_view<'a>(
    theme: &'a RdeTheme,
    app: &'a EditorApp,
    dialog: &'a Dialog,
) -> Element<'a, Message> {
    match dialog {
        Dialog::Open { value, error } => open_dialog(theme, value, error.as_deref()),
        Dialog::SaveAs {
            value,
            error,
            close_after,
            ..
        } => save_as_dialog(theme, value, error.as_deref(), *close_after),
        Dialog::Rename { value, error, .. } => rename_dialog(theme, value, error.as_deref()),
        Dialog::ConfirmClose { tab_id } => confirm_close_dialog(theme, app, *tab_id),
    }
}

fn open_dialog<'a>(
    theme: &'a RdeTheme,
    value: &'a str,
    error: Option<&'a str>,
) -> Element<'a, Message> {
    let input = text_input("Ex.: ~/Documentos/notas.txt", value)
        .id(OPEN_INPUT_ID)
        .font(ui_font(&theme.tokens))
        .size(style::INPUT_TEXT_SIZE)
        .line_height(style::INPUT_LINE_HEIGHT)
        .padding(style::INPUT_PADDING_COMPACT)
        .width(Length::Fill)
        .on_input(|value| Message::Document(DocumentAction::OpenInput(value)))
        .on_submit(Message::Document(DocumentAction::OpenSubmit))
        .style(field_style(theme));

    let mut body = column![
        dialog_header(
            theme,
            icon_badge(theme, icons::folder_open().clone(), true, 34.0),
            "Abrir arquivo",
            "Digite o caminho de um arquivo existente (use ~ para o diretório inicial).",
        ),
        Space::new().height(14),
        text(theme, "Caminho do arquivo", 11.5, theme.text_secondary()),
        Space::new().height(6),
        input,
    ]
    .width(Length::Fill);

    if let Some(error) = error {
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
                Some(Message::Document(DocumentAction::OpenCancel)),
            ),
            Space::new().width(8),
            text_button(
                theme,
                "Abrir",
                ButtonTone::Primary,
                Some(Message::Document(DocumentAction::OpenSubmit)),
            ),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    );

    panel(theme, body, Padding::from(20.0))
        .width(Length::Fixed(460.0))
        .into()
}

fn save_as_dialog<'a>(
    theme: &'a RdeTheme,
    value: &'a str,
    error: Option<&'a str>,
    close_after: bool,
) -> Element<'a, Message> {
    let input = text_input("Ex.: ~/documento.txt", value)
        .id(SAVEAS_INPUT_ID)
        .font(ui_font(&theme.tokens))
        .size(style::INPUT_TEXT_SIZE)
        .line_height(style::INPUT_LINE_HEIGHT)
        .padding(style::INPUT_PADDING_COMPACT)
        .width(Length::Fill)
        .on_input(|value| Message::Document(DocumentAction::SaveAsInput(value)))
        .on_submit(Message::Document(DocumentAction::SaveAsSubmit))
        .style(field_style(theme));

    let subtitle = if close_after {
        "Escolha onde salvar. A aba será fechada em seguida."
    } else {
        "Escolha o caminho de destino (diretórios são criados se necessário)."
    };

    let mut body = column![
        dialog_header(
            theme,
            icon_badge(theme, icons::save().clone(), true, 34.0),
            "Salvar como",
            subtitle,
        ),
        Space::new().height(14),
        text(theme, "Caminho de destino", 11.5, theme.text_secondary()),
        Space::new().height(6),
        input,
    ]
    .width(Length::Fill);

    if let Some(error) = error {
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
                Some(Message::Document(DocumentAction::SaveAsCancel)),
            ),
            Space::new().width(8),
            text_button(
                theme,
                "Salvar",
                ButtonTone::Primary,
                Some(Message::Document(DocumentAction::SaveAsSubmit)),
            ),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    );

    panel(theme, body, Padding::from(20.0))
        .width(Length::Fixed(480.0))
        .into()
}

fn rename_dialog<'a>(
    theme: &'a RdeTheme,
    value: &'a str,
    error: Option<&'a str>,
) -> Element<'a, Message> {
    let input = text_input("Nome da aba", value)
        .id(RENAME_INPUT_ID)
        .font(ui_font(&theme.tokens))
        .size(style::INPUT_TEXT_SIZE)
        .line_height(style::INPUT_LINE_HEIGHT)
        .padding(style::INPUT_PADDING_COMPACT)
        .width(Length::Fill)
        .on_input(|value| Message::Tab(TabAction::RenameInput(value)))
        .on_submit(Message::Tab(TabAction::RenameSubmit))
        .style(field_style(theme));

    let mut body = column![
        dialog_header(
            theme,
            icon_badge(theme, icons::pencil().clone(), true, 34.0),
            "Renomear aba",
            "Escolha um nome curto para identificar este documento.",
        ),
        Space::new().height(14),
        text(theme, "Nome da aba", 11.5, theme.text_secondary()),
        Space::new().height(6),
        input,
    ]
    .width(Length::Fill);

    if let Some(error) = error {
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
                Some(Message::Tab(TabAction::RenameCancel)),
            ),
            Space::new().width(8),
            text_button(
                theme,
                "Renomear",
                ButtonTone::Primary,
                Some(Message::Tab(TabAction::RenameSubmit)),
            ),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    );

    panel(theme, body, Padding::from(20.0))
        .width(Length::Fixed(420.0))
        .into()
}

fn confirm_close_dialog<'a>(
    theme: &'a RdeTheme,
    app: &'a EditorApp,
    tab_id: u64,
) -> Element<'a, Message> {
    let tab_label = app
        .tabs
        .iter()
        .find(|tab| tab.id == tab_id)
        .map(|tab| format!("Aba: {}", tab.title))
        .unwrap_or_else(|| {
            "A aba será fechada e as alterações não salvas serão perdidas.".to_string()
        });
    let body = column![
        dialog_header(
            theme,
            icon_badge(theme, icons::file_text().clone(), false, 34.0),
            "Fechar aba sem salvar?",
            "Esta aba tem alterações que ainda não foram gravadas em disco.",
        ),
        Space::new().height(12),
        text(theme, tab_label, 12.5, theme.text_primary()),
        Space::new().height(18),
        row![
            Space::new().width(Length::Fill),
            text_button(
                theme,
                "Cancelar",
                ButtonTone::Ghost,
                Some(Message::Document(DocumentAction::DialogCancel)),
            ),
            Space::new().width(8),
            text_button(
                theme,
                "Descartar",
                ButtonTone::Danger,
                Some(Message::Document(DocumentAction::ConfirmDiscard)),
            ),
            Space::new().width(8),
            text_button(
                theme,
                "Salvar",
                ButtonTone::Primary,
                Some(Message::Document(DocumentAction::ConfirmSave)),
            ),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    ]
    .width(Length::Fill);

    panel(theme, body, Padding::from(20.0))
        .width(Length::Fixed(480.0))
        .into()
}

fn dialog_header<'a>(
    theme: &'a RdeTheme,
    badge: Element<'a, Message>,
    title: &'a str,
    subtitle: &'a str,
) -> Element<'a, Message> {
    row![
        badge,
        Space::new().width(10),
        column![
            strong(theme, title, 15.0, theme.text_primary()),
            iced_text(subtitle)
                .size(11.5)
                .font(ui_font(&theme.tokens))
                .color(theme.text_muted())
                .wrapping(Wrapping::Word),
        ]
        .spacing(2)
        .width(Length::Fill),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

fn field_style<'a>(
    theme: &'a RdeTheme,
) -> impl Fn(&iced::Theme, text_input::Status) -> text_input::Style + 'a {
    style::text_input_status(theme, 9.0)
}
