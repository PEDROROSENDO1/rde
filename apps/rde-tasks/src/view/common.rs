//! Helpers visuais do gerenciador de tarefas sobre o design system do RDE.
//!
//! Toda cor, raio, tipografia e superfície vem de [`RdeTheme`]/`style`; nada
//! aqui define paleta própria.

use iced::widget::text::IntoFragment;
use iced::widget::{Space, column, container, row, svg, text_input};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};
use rde_ui::icons;
use rde_ui::prelude::*;
use rde_ui::theme::{alpha, color, mix, readable_on};

pub fn warning(theme: &RdeTheme) -> Color {
    color(theme.tokens.surfaces.warning_rgb)
}

pub fn hairline<'a, Message: 'a>(theme: &'a RdeTheme) -> Element<'a, Message> {
    container(Space::new())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(theme.text_primary(), 0.08))),
            ..container::Style::default()
        })
        .into()
}

pub fn badge<'a, Message: 'a>(
    theme: &'a RdeTheme,
    color: Color,
    label: impl IntoFragment<'a>,
) -> Element<'a, Message> {
    container(text(theme, label, 10.0, color))
        .padding(Padding::from([2.0, 6.0]))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(color, 0.12))),
            border: Border {
                color: alpha(color, 0.24),
                width: 1.0,
                radius: theme.radius_pill().into(),
            },
            ..container::Style::default()
        })
        .into()
}

pub fn icon_tile<'a, Message: 'a>(
    _theme: &'a RdeTheme,
    icon: svg::Handle,
    color: Color,
    size: f32,
) -> Element<'a, Message> {
    let icon_size = (size * 0.47).round();
    let radius = (size * 0.30).round();
    container(icons::icon(icon, icon_size, color))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .center_x(Length::Fixed(size))
        .center_y(Length::Fixed(size))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(color, 0.12))),
            border: Border {
                color: alpha(color, 0.24),
                width: 1.0,
                radius: radius.into(),
            },
            ..container::Style::default()
        })
        .into()
}

pub fn search_box<'a, Message: Clone + 'a>(
    theme: &'a RdeTheme,
    id: &'static str,
    placeholder: &'a str,
    value: &'a str,
    on_input: impl Fn(String) -> Message + 'a,
    clear: Option<Message>,
) -> Element<'a, Message> {
    let input = text_input(placeholder, value)
        .id(id)
        .font(ui_font(&theme.tokens))
        .size(style::INPUT_TEXT_SIZE)
        .on_input(on_input)
        .line_height(style::INPUT_LINE_HEIGHT)
        .padding(Padding::from([0.0, 3.0]))
        .width(Length::Fill)
        .style(move |_, _| style::search_input(theme));

    let mut contents = row![
        icons::icon(icons::search().clone(), 14.0, theme.text_muted()),
        Space::new().width(6),
        input,
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if let Some(message) = clear {
        contents = contents.push(icon_button(
            theme,
            icons::x().clone(),
            Some("Limpar busca (Esc)"),
            false,
            Some(message),
            24.0,
        ));
    }

    container(contents)
        .width(Length::Fill)
        .height(Length::Fixed(style::SEARCH_BAR_HEIGHT))
        .padding(Padding::from([0.0, 8.0]))
        .align_y(Alignment::Center)
        .style(move |_| style::search_box(theme))
        .into()
}

pub fn empty_state<'a, Message: 'a>(
    theme: &'a RdeTheme,
    icon: svg::Handle,
    title: &'a str,
    detail: &'a str,
) -> Element<'a, Message> {
    container(
        column![
            icon_tile(theme, icon, theme.text_muted(), 44.0),
            strong(theme, title, 13.0, theme.text_primary()),
            container(text(theme, detail, 11.5, theme.text_secondary()))
                .width(Length::Fill)
                .align_x(Alignment::Center),
        ]
        .spacing(8)
        .align_x(Alignment::Center)
        .width(Length::Fill)
        .max_width(420.0),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .align_x(Alignment::Center)
    .align_y(Alignment::Center)
    .padding(24)
    .into()
}

pub fn action_button<'a, Message: Clone + 'a>(
    theme: &'a RdeTheme,
    label: impl IntoFragment<'a>,
    icon: Option<svg::Handle>,
    tone: ButtonTone,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let enabled = on_press.is_some();
    let foreground = if !enabled {
        alpha(theme.text_muted(), 0.55)
    } else {
        match tone {
            ButtonTone::Primary => readable_on(theme.accent()),
            ButtonTone::Danger => readable_on(theme.danger()),
            ButtonTone::Ghost => theme.text_primary(),
        }
    };
    let icon_color = match tone {
        ButtonTone::Ghost => {
            if enabled {
                theme.text_secondary()
            } else {
                foreground
            }
        }
        _ => foreground,
    };

    let mut line = row![].spacing(6).align_y(Alignment::Center);
    if let Some(icon) = icon {
        line = line.push(icons::icon(icon, 13.0, icon_color));
    }
    line = line.push(text(theme, label, 11.5, foreground));

    let content = container(line)
        .height(Length::Fixed(style::CONTROL_HEIGHT))
        .padding(Padding::from([0.0, 10.0]))
        .align_y(Alignment::Center);

    pressable(content, on_press, move |hover, press| {
        if !enabled {
            return container::Style {
                background: Some(Background::Color(alpha(theme.text_primary(), 0.035))),
                text_color: Some(foreground),
                border: Border {
                    color: alpha(theme.text_primary(), 0.07),
                    width: 1.0,
                    radius: 9.0.into(),
                },
                ..container::Style::default()
            };
        }
        let emphasis = hover * 0.12 + press * 0.08;
        let (background, border) = match tone {
            ButtonTone::Primary => (
                mix(theme.accent(), Color::WHITE, emphasis),
                Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 9.0.into(),
                },
            ),
            ButtonTone::Danger => (
                mix(theme.danger(), Color::WHITE, emphasis),
                Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 9.0.into(),
                },
            ),
            ButtonTone::Ghost => (
                alpha(theme.text_primary(), 0.07 + emphasis),
                Border {
                    color: alpha(theme.text_primary(), 0.12),
                    width: 1.0,
                    radius: 9.0.into(),
                },
            ),
        };
        container::Style {
            background: Some(Background::Color(background)),
            text_color: Some(foreground),
            border,
            ..container::Style::default()
        }
    })
}

pub fn option_chip<'a, Message: Clone + 'a>(
    theme: &'a RdeTheme,
    label: impl IntoFragment<'a>,
    active: bool,
    on_press: Message,
) -> Element<'a, Message> {
    let fg = if active {
        theme.accent()
    } else {
        theme.text_secondary()
    };
    let content = container(text(theme, label, 11.0, fg)).padding(Padding::from([4.0, 8.0]));
    pressable(content, Some(on_press), move |hover, press| container::Style {
        background: Some(Background::Color(if active {
            alpha(theme.accent(), 0.15 + press * 0.05)
        } else {
            alpha(theme.text_primary(), hover * 0.06 + press * 0.05)
        })),
        text_color: Some(fg),
        border: Border {
            color: if active {
                alpha(theme.accent(), 0.32)
            } else if hover > 0.0 {
                alpha(theme.text_primary(), 0.12 * hover)
            } else {
                Color::TRANSPARENT
            },
            width: 1.0,
            radius: theme.radius_button().into(),
        },
        ..container::Style::default()
    })
}

pub fn meter<'a, Message: 'a>(
    theme: &'a RdeTheme,
    pct: f32,
    color: Color,
    height: f32,
) -> Element<'a, Message> {
    progress_bar(theme, (pct / 100.0).clamp(0.0, 1.0), color, height)
}

/// Histórico como barras finas, alinhadas à direita para que novas amostras
/// entrem pela direita. Amostras ausentes viram marcas basais discretas.
pub fn sparkline<'a, Message: 'a>(
    theme: &'a RdeTheme,
    history: &[f32],
    max_height: f32,
    slots: usize,
    color: Color,
) -> Element<'a, Message> {
    let slots = slots.max(1);
    let missing = slots.saturating_sub(history.len());
    let baseline = alpha(theme.text_primary(), 0.06);
    let track = alpha(color, 0.55);

    let mut bars = row![]
        .spacing(2)
        .align_y(Alignment::End)
        .height(Length::Fixed(max_height));
    for _ in 0..missing {
        bars = bars.push(
            container(Space::new())
                .width(Length::FillPortion(1))
                .height(Length::Fixed(2.0))
                .style(move |_| container::Style {
                    background: Some(Background::Color(baseline)),
                    border: Border {
                        radius: 1.0.into(),
                        ..Border::default()
                    },
                    ..container::Style::default()
                }),
        );
    }
    let len = history.len();
    for (index, value) in history.iter().enumerate() {
        let pct = value.clamp(0.0, 100.0) / 100.0;
        let height = 2.0 + pct * (max_height - 2.0);
        let bar_color = if index + 1 == len { color } else { track };
        bars = bars.push(
            container(Space::new())
                .width(Length::FillPortion(1))
                .height(Length::Fixed(height))
                .style(move |_| container::Style {
                    background: Some(Background::Color(bar_color)),
                    border: Border {
                        radius: 1.5.into(),
                        ..Border::default()
                    },
                    ..container::Style::default()
                }),
        );
    }

    container(bars)
        .width(Length::Fill)
        .height(Length::Fixed(max_height))
        .into()
}

pub fn section_title<'a, Message: 'a>(
    theme: &'a RdeTheme,
    title: &'a str,
    subtitle: &'a str,
) -> Element<'a, Message> {
    container(
        column![
            strong(theme, title.to_uppercase(), 10.5, theme.text_muted()),
            text(theme, subtitle, 11.5, theme.text_secondary()),
        ]
        .spacing(2),
    )
    .padding(Padding {
        top: 14.0,
        right: 0.0,
        bottom: 6.0,
        left: 0.0,
    })
    .width(Length::Fill)
    .into()
}

pub fn meta<'a, Message: 'a>(
    theme: &'a RdeTheme,
    label: &'a str,
    value: impl IntoFragment<'a>,
) -> Element<'a, Message> {
    row![
        text(theme, label, 11.0, theme.text_muted()),
        strong(theme, value, 11.0, theme.text_secondary()),
    ]
    .spacing(4)
    .align_y(Alignment::Center)
    .into()
}

/// Linha selecionável com hover/press (tabelas de processos e serviços).
pub fn selectable_row<'a, Message: Clone + 'a>(
    theme: &'a RdeTheme,
    content: impl Into<Element<'a, Message>>,
    selected: bool,
    on_press: Message,
) -> Element<'a, Message> {
    let content = container(content)
        .width(Length::Fill)
        .padding(Padding::from([0.0, 10.0]));
    pressable(content, Some(on_press), move |hover, press| container::Style {
        background: Some(Background::Color(if selected {
            alpha(theme.accent(), 0.13 + press * 0.04)
        } else {
            alpha(theme.text_primary(), hover * 0.045 + press * 0.035)
        })),
        text_color: Some(theme.text_primary()),
        border: Border {
            color: if selected {
                alpha(theme.accent(), 0.30)
            } else {
                Color::TRANSPARENT
            },
            width: 1.0,
            radius: theme.radius_button().into(),
        },
        ..container::Style::default()
    })
}
