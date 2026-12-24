//! Popup do histórico de clipboard aberto pelo ícone da headerbar.
//!
//! Mostra no máximo 10 itens mantidos em memória pelo shell. Quando o usuário
//! habilitou explicitamente a persistência nas Configurações, cada item ganha
//! um botão de fixar que grava apenas aquele item em arquivo.

use crate::ui::{ClipboardEntry, Message};
use iced::widget::{Space, column, container, mouse_area, row, scrollable};
use iced::{Alignment, Background, Border, Element, Length, Padding};
use rde_ui::icons;
use rde_ui::prelude::*;

const PANEL_WIDTH: f32 = 392.0;
const LIST_MAX_HEIGHT: f32 = 348.0;

pub fn view<'a>(
    theme: &'a RdeTheme,
    entries: &'a [ClipboardEntry],
    allow_pins: bool,
    error: Option<&'a str>,
    top_bar_height: f32,
    appear: f32,
) -> Element<'a, Message> {
    let appear = appear.clamp(0.0, 1.0);

    let header = row![
        icon_badge(theme, icons::clipboard().clone(), true, 30.0),
        Space::new().width(10),
        column![
            strong(theme, "Área de transferência", 15.0, theme.text_primary()),
            text(
                theme,
                "Histórico em memória · até 10 itens",
                10.5,
                theme.text_muted(),
            ),
        ]
        .spacing(1)
        .width(Length::Fill),
        text_button(
            theme,
            "Limpar",
            ButtonTone::Ghost,
            (!entries.is_empty()).then_some(Message::ClipboardClear),
        ),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let body: Element<'a, Message> = if entries.is_empty() {
        subtle_card(
            theme,
            row![
                icon_badge(theme, icons::clipboard().clone(), false, 34.0),
                Space::new().width(11),
                column![
                    strong(theme, "Nada copiado ainda", 12.5, theme.text_primary()),
                    text(
                        theme,
                        "Os textos copiados aparecem aqui e ficam somente na memória desta sessão.",
                        11.0,
                        theme.text_muted(),
                    ),
                ]
                .spacing(2)
                .width(Length::Fill),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
        )
    } else {
        let mut list = column![].spacing(6).width(Length::Fill);
        for (index, entry) in entries.iter().enumerate() {
            list = list.push(entry_row(theme, index, entry, allow_pins));
        }
        if entries.len() > 5 {
            scrollable(list)
                .direction(style::thin_scrollbar())
                .style(style::scrollbar(theme))
                .height(Length::Fixed(LIST_MAX_HEIGHT))
                .into()
        } else {
            list.into()
        }
    };

    let footer: Element<'a, Message> = if let Some(error) = error {
        row![
            icons::icon(icons::x().clone(), 12.0, theme.danger()),
            Space::new().width(6),
            text(theme, error, 10.5, theme.danger()),
        ]
        .align_y(Alignment::Center)
        .into()
    } else if allow_pins {
        row![
            icons::icon(icons::lock().clone(), 11.0, theme.text_muted()),
            Space::new().width(6),
            text(
                theme,
                "Itens fixados são salvos em disco (permissão 0600).",
                10.5,
                theme.text_muted(),
            ),
        ]
        .align_y(Alignment::Center)
        .into()
    } else {
        row![
            icons::icon(icons::lock().clone(), 11.0, theme.text_muted()),
            Space::new().width(6),
            text(
                theme,
                "Apenas em memória · fixar itens está desativado nas Configurações.",
                10.5,
                theme.text_muted(),
            ),
        ]
        .align_y(Alignment::Center)
        .into()
    };

    let content = column![
        header,
        Space::new().height(12),
        body,
        Space::new().height(10),
        footer,
    ]
    .spacing(0)
    .width(Length::Fill);

    let panel =
        panel(theme, content, Padding::from([14.0, 14.0])).width(Length::Fixed(PANEL_WIDTH));
    let panel = mouse_area(panel).on_press(Message::Noop);

    let layer = container(panel)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::End)
        .align_y(Alignment::Start)
        .padding(Padding {
            top: top_bar_height + 8.0,
            right: 58.0 + (1.0 - appear) * 10.0,
            bottom: 0.0,
            left: 0.0,
        });

    mouse_area(layer).on_press(Message::CloseOverlays).into()
}

fn entry_row<'a>(
    theme: &'a RdeTheme,
    index: usize,
    entry: &'a ClipboardEntry,
    allow_pins: bool,
) -> Element<'a, Message> {
    let preview = preview_text(&entry.text);
    let mut subtitle = row![].spacing(5).align_y(Alignment::Center);
    if entry.pinned {
        subtitle = subtitle
            .push(icons::icon(icons::pin().clone(), 10.0, theme.accent()))
            .push(text(theme, "Fixado · salvo em disco", 9.5, theme.accent()));
    } else {
        subtitle = subtitle.push(text(
            theme,
            "Clique para copiar novamente",
            9.5,
            theme.text_muted(),
        ));
    }

    let main_content = container(
        column![text(theme, preview, 11.5, theme.text_primary()), subtitle,]
            .spacing(3)
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(Padding::from([8.0, 10.0]));

    let main = pressable(
        main_content,
        Some(Message::ClipboardSelect(index)),
        move |hover, press| container::Style {
            background: Some(Background::Color(alpha(
                theme.accent(),
                0.06 * hover + 0.05 * press,
            ))),
            text_color: Some(theme.text_primary()),
            border: Border {
                radius: 9.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        },
    );

    let mut actions = row![].spacing(2).align_y(Alignment::Center);
    if allow_pins {
        actions = actions.push(icon_button(
            theme,
            icons::pin().clone(),
            Some(if entry.pinned {
                "Deixar de fixar (não salvar em disco)"
            } else {
                "Fixar e salvar para a próxima sessão"
            }),
            entry.pinned,
            Some(Message::ClipboardTogglePin(index)),
            28.0,
        ));
    }
    actions = actions.push(icon_button(
        theme,
        icons::trash().clone(),
        Some("Remover do histórico"),
        false,
        Some(Message::ClipboardDelete(index)),
        28.0,
    ));

    let line = row![container(main).width(Length::Fill), actions]
        .align_y(Alignment::Center)
        .width(Length::Fill);

    container(line)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(if entry.pinned {
                alpha(theme.accent(), 0.055)
            } else {
                alpha(theme.text_primary(), 0.03)
            })),
            border: Border {
                color: if entry.pinned {
                    alpha(theme.accent(), 0.26)
                } else {
                    alpha(theme.text_primary(), 0.08)
                },
                width: 1.0,
                radius: 11.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

fn preview_text(text: &str) -> String {
    const MAX_CHARS: usize = 140;
    let mut preview = String::with_capacity(MAX_CHARS.min(text.len()) + 4);
    let mut chars = text.chars();
    let mut count = 0usize;
    for ch in chars.by_ref() {
        if count >= MAX_CHARS {
            preview.push('…');
            return preview;
        }
        preview.push(match ch {
            '\n' | '\r' | '\t' => ' ',
            ch if ch.is_control() => ' ',
            ch => ch,
        });
        count += 1;
    }
    preview
}
