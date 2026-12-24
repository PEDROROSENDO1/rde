//! Componentes visuais compartilhados pelo shell e pelos apps.
//!
//! Todos os controles interativos passam pelo `iced-shadcn`, então hover,
//! foco, raio e contraste seguem o mesmo tema. O que é específico do RDE
//! (pílulas da barra, tiles da dock, superfícies de vidro) fica aqui para não
//! ser reescrito em cada superfície.

use crate::fonts::{bold_font, ui_font};
use crate::icons;
use crate::style;
use crate::theme::{RdeTheme, alpha, mix, readable_on};
use crate::widgets::Pressable;
use iced::widget::slider::{self, Handle, HandleShape, Rail};
use iced::widget::text::IntoFragment;
use iced::widget::{Space, container, row, svg, text as iced_text};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};
use iced_shadcn::{SeparatorProps, TooltipPosition, TooltipProps, separator, tooltip};

/// Superfície clicável com hover/press interpolados.
///
/// Use nos controles desenhados pelo próprio RDE; os widgets do `iced-shadcn`
/// continuam disponíveis para formulários e overlays internos.
pub fn pressable<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    on_press: Option<Message>,
    style: impl Fn(f32, f32) -> container::Style + 'a,
) -> Element<'a, Message> {
    Pressable::new(content, on_press, style).into()
}

/// Texto padrão do RDE.
pub fn text<'a, Message: 'a>(
    theme: &RdeTheme,
    value: impl IntoFragment<'a>,
    size: f32,
    color: Color,
) -> Element<'a, Message> {
    iced_text(value)
        .size(size)
        .font(ui_font(&theme.tokens))
        .color(color)
        .into()
}

/// Texto em semibold (títulos curtos, nome do app focado).
pub fn strong<'a, Message: 'a>(
    theme: &RdeTheme,
    value: impl IntoFragment<'a>,
    size: f32,
    color: Color,
) -> Element<'a, Message> {
    iced_text(value)
        .size(size)
        .font(bold_font(&theme.tokens))
        .color(color)
        .into()
}

/// Superfície de painel com padding e raio do tema.
pub fn panel<'a, Message: 'a>(
    theme: &RdeTheme,
    content: impl Into<Element<'a, Message>>,
    padding: impl Into<Padding>,
) -> container::Container<'a, Message> {
    let style = style::popover(theme);
    container(content).padding(padding).style(move |_| style)
}

/// Cartão sutil usado dentro de popovers e do Control Center.
pub fn subtle_card<'a, Message: 'a>(
    theme: &'a RdeTheme,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    container(content)
        .width(Length::Fill)
        .padding(Padding::from([10.0, 12.0]))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(theme.text_primary(), 0.035))),
            border: Border {
                color: alpha(theme.text_primary(), 0.08),
                width: 1.0,
                radius: theme.radius_card().into(),
            },
            ..container::Style::default()
        })
        .into()
}

/// Scrim escuro para diálogos e overlays.
pub fn scrim<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    scrim_alpha(content, 0.38)
}

/// Scrim com opacidade controlada (usado durante a abertura/fechamento).
pub fn scrim_alpha<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    opacity: f32,
) -> Element<'a, Message> {
    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(Color::BLACK, opacity))),
            ..container::Style::default()
        })
        .into()
}

/// Badge quadrado com ícone, usado nos cabeçalhos de popover e cartões.
pub fn icon_badge<'a, Message: 'a>(
    theme: &'a RdeTheme,
    icon: svg::Handle,
    active: bool,
    size: f32,
) -> Element<'a, Message> {
    let icon_size = (size * 0.47).round();
    let radius = (size * 0.30).round();
    let color = if active {
        theme.accent()
    } else {
        theme.text_secondary()
    };

    container(icons::icon(icon, icon_size, color))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .center_x(Length::Fixed(size))
        .center_y(Length::Fixed(size))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(
                if active {
                    theme.accent()
                } else {
                    theme.text_primary()
                },
                if active { 0.14 } else { 0.06 },
            ))),
            border: Border {
                color: alpha(
                    if active {
                        theme.accent()
                    } else {
                        theme.text_primary()
                    },
                    if active { 0.28 } else { 0.10 },
                ),
                width: 1.0,
                radius: radius.into(),
            },
            ..container::Style::default()
        })
        .into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonTone {
    Primary,
    Ghost,
    Danger,
}

/// Botão de ação compacto (diálogos, popovers e formulários).
pub fn text_button<'a, Message: Clone + 'a>(
    theme: &'a RdeTheme,
    label: impl IntoFragment<'a>,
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

    let content = container(text(theme, label, 12.0, foreground))
        .height(Length::Fixed(style::CONTROL_HEIGHT))
        .padding(Padding::from([0.0, 12.0]))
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

/// Envolve o conteúdo de um botão de altura fixa para centralizá-lo.
///
/// O `iced` posiciona o conteúdo de um `button` com altura explícita no canto
/// superior esquerdo; sem este `container` o texto/ícone fica desalinhado.
pub fn button_align<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    horizontal: Alignment,
) -> Element<'a, Message> {
    container(content.into())
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(horizontal)
        .align_y(Alignment::Center)
        .into()
}

/// Botão largo de ação com ícone + rótulo (atalhos do Control Center).
pub fn wide_action_button<'a, Message: Clone + 'a>(
    theme: &'a RdeTheme,
    icon: svg::Handle,
    label: impl IntoFragment<'a>,
    on_press: Message,
) -> Element<'a, Message> {
    let content = row![
        icons::icon(icon, 14.0, theme.text_secondary()),
        Space::new().width(7),
        text(theme, label, 11.5, theme.text_primary()),
    ]
    .align_y(Alignment::Center);

    let content = container(button_align(content, Alignment::Start))
        .width(Length::FillPortion(1))
        .height(Length::Fixed(34.0))
        .padding(Padding::from([0.0, 10.0]));

    pressable(content, Some(on_press), move |hover, press| {
        let emphasis = hover * 0.05 + press * 0.05;
        container::Style {
            background: Some(Background::Color(alpha(
                theme.text_primary(),
                0.05 + emphasis,
            ))),
            text_color: Some(theme.text_primary()),
            border: Border {
                color: alpha(theme.text_primary(), 0.10),
                width: 1.0,
                radius: theme.radius_button().into(),
            },
            ..container::Style::default()
        }
    })
}

/// Barra de progresso fina com preenchimento proporcional.
pub fn progress_bar<'a, Message: 'a>(
    theme: &'a RdeTheme,
    ratio: f32,
    fill: Color,
    height: f32,
) -> Element<'a, Message> {
    let filled = (ratio.clamp(0.0, 1.0) * 100.0).round() as u16;
    let remaining = 100u16.saturating_sub(filled);
    let track = alpha(theme.text_primary(), 0.10);

    let mut segments = row![].width(Length::Fill).height(Length::Fixed(height));
    if filled > 0 {
        segments = segments.push(
            container(Space::new())
                .width(Length::FillPortion(filled))
                .height(Length::Fixed(height))
                .style(move |_| container::Style {
                    background: Some(Background::Color(fill)),
                    border: Border {
                        radius: theme.radius_pill().into(),
                        ..Border::default()
                    },
                    ..container::Style::default()
                }),
        );
    }
    if remaining > 0 {
        segments = segments.push(
            container(Space::new())
                .width(Length::FillPortion(remaining))
                .height(Length::Fixed(height)),
        );
    }

    container(segments)
        .width(Length::Fill)
        .height(Length::Fixed(height))
        .style(move |_| container::Style {
            background: Some(Background::Color(track)),
            border: Border {
                radius: theme.radius_pill().into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

/// Altura padrão de todos os controles da headerbar. Manter uma única medida
/// evita ícones/texto desalinhados entre botões vizinhos.
pub const BAR_CONTROL_HEIGHT: f32 = 26.0;

fn bar_button_style(theme: &RdeTheme, active: bool, hover: f32, press: f32) -> container::Style {
    let emphasis = hover * 0.08 + press * 0.07;
    let background = if active {
        alpha(theme.accent(), 0.16 + press * 0.06)
    } else {
        alpha(theme.text_primary(), emphasis)
    };

    container::Style {
        background: Some(Background::Color(background)),
        text_color: Some(theme.text_primary()),
        border: Border {
            color: if active {
                alpha(theme.accent(), 0.30)
            } else {
                Color::TRANSPARENT
            },
            width: if active { 1.0 } else { 0.0 },
            radius: 8.0.into(),
        },
        ..container::Style::default()
    }
}

/// Botão de conteúdo livre da headerbar, com altura e padding consistentes.
///
/// O `iced-shadcn` aplica padding vertical sobre uma altura fixa, o que
/// empurrava o conteúdo para fora do centro; aqui o padding é só horizontal e
/// o `container` interno centraliza verticalmente de forma explícita.
pub fn bar_content_button<'a, Message: Clone + 'a>(
    theme: &'a RdeTheme,
    content: impl Into<Element<'a, Message>>,
    active: bool,
    on_press: Option<Message>,
    horizontal_padding: f32,
) -> Element<'a, Message> {
    let content = container(content.into())
        .height(Length::Fixed(BAR_CONTROL_HEIGHT))
        .align_y(Alignment::Center)
        .padding(Padding::from([0.0, horizontal_padding]));

    pressable(content, on_press, move |hover, press| {
        bar_button_style(theme, active, hover, press)
    })
}

/// Pílula de texto da headerbar (relógio, rótulos).
pub fn bar_pill<'a, Message: Clone + 'a>(
    theme: &'a RdeTheme,
    label: impl IntoFragment<'a>,
    active: bool,
    on_press: Message,
) -> Element<'a, Message> {
    bar_content_button(
        theme,
        text(theme, label, 12.5, theme.text_primary()),
        active,
        Some(on_press),
        10.0,
    )
}

/// Pílula de ícone + texto (bateria na headerbar).
pub fn status_pill<'a, Message: Clone + 'a>(
    theme: &'a RdeTheme,
    icon: svg::Handle,
    label: impl IntoFragment<'a>,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let content = row![
        icons::icon(icon, 14.0, theme.text_secondary()),
        Space::new().width(5),
        text(theme, label, 11.5, theme.text_secondary()),
    ]
    .align_y(Alignment::Center);

    bar_content_button(theme, content, false, on_press, 8.0)
}

/// Botão só de ícone, quadrado, com tooltip opcional.
pub fn icon_pill<'a, Message: Clone + 'a>(
    theme: &'a RdeTheme,
    icon: svg::Handle,
    tooltip_label: Option<&'a str>,
    active: bool,
    on_press: Message,
) -> Element<'a, Message> {
    let color = if active {
        theme.accent()
    } else {
        theme.text_secondary()
    };
    let content = container(icons::icon(icon, 15.0, color))
        .width(Length::Fixed(BAR_CONTROL_HEIGHT))
        .height(Length::Fixed(BAR_CONTROL_HEIGHT))
        .center_x(Length::Fixed(BAR_CONTROL_HEIGHT))
        .center_y(Length::Fixed(BAR_CONTROL_HEIGHT));

    let widget = pressable(content, Some(on_press), move |hover, press| {
        bar_button_style(theme, active, hover, press)
    });

    match tooltip_label {
        Some(label) => tooltip(
            widget,
            text(theme, label, 11.5, theme.text_primary()),
            TooltipProps::new()
                .position(TooltipPosition::Bottom)
                .gap(6.0)
                .max_width(240),
            theme.shadcn(),
        ),
        None => widget,
    }
}

/// Botão de ícone quadrado para barras de ferramentas de apps.
///
/// `on_press: None` desenha o botão desabilitado (sem hover/clique).
pub fn icon_button<'a, Message: Clone + 'a>(
    theme: &'a RdeTheme,
    icon: svg::Handle,
    tooltip_label: Option<&'a str>,
    active: bool,
    on_press: Option<Message>,
    size: f32,
) -> Element<'a, Message> {
    let enabled = on_press.is_some();
    let color = if !enabled {
        alpha(theme.text_muted(), 0.55)
    } else if active {
        theme.accent()
    } else {
        theme.text_secondary()
    };
    let icon_size = (size * 0.45).round().clamp(12.0, 18.0);

    let content = container(icons::icon(icon, icon_size, color))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .center_x(Length::Fixed(size))
        .center_y(Length::Fixed(size));

    let widget = pressable(content, on_press, move |hover, press| {
        if enabled {
            bar_button_style(theme, active, hover, press)
        } else {
            container::Style::default()
        }
    });

    match tooltip_label {
        Some(label) if enabled => tooltip(
            widget,
            text(theme, label, 11.5, theme.text_primary()),
            TooltipProps::new()
                .position(TooltipPosition::Bottom)
                .gap(6.0)
                .max_width(260),
            theme.shadcn(),
        ),
        _ => widget,
    }
}

/// Divisor vertical compacto entre grupos da barra.
pub fn divider<'a, Message: 'a>(theme: &RdeTheme) -> Element<'a, Message> {
    divider_sized(theme, 14.0)
}

/// Divisor vertical com altura explícita (ex.: dock com ícones maiores).
pub fn divider_sized<'a, Message: 'a>(theme: &RdeTheme, height: f32) -> Element<'a, Message> {
    container(
        separator(
            SeparatorProps::new()
                .orientation(iced_shadcn::SeparatorOrientation::Vertical)
                .length(height)
                .thickness(1.0),
            theme.shadcn(),
        )
        .center_y(Length::Fixed(height)),
    )
    .padding([0, 4])
    .into()
}
/// Rótulo curto de seção em maiúsculas (Control Center, Settings, cartões).
pub fn section_label<'a, Message: 'a>(theme: &'a RdeTheme, label: &'a str) -> Element<'a, Message> {
    container(text(theme, label, 9.5, theme.text_muted()))
        .padding(Padding {
            top: 0.0,
            right: 2.0,
            bottom: 0.0,
            left: 2.0,
        })
        .into()
}

/// Interruptor desenhado (o `iced` não traz um widget de switch).
///
/// É um controle passivo: quem o usa envolve a linha inteira com [`pressable`]
/// para que qualquer ponto do item alterne o estado.
pub fn toggle_switch<'a, Message: 'a>(theme: &'a RdeTheme, active: bool) -> Element<'a, Message> {
    const TRACK_W: f32 = 32.0;
    const TRACK_H: f32 = 18.0;
    const KNOB: f32 = 12.0;

    let track = if active {
        theme.accent()
    } else {
        alpha(theme.text_primary(), 0.14)
    };
    let knob = if active {
        readable_on(theme.accent())
    } else {
        theme.text_secondary()
    };

    let knob_el = container(Space::new())
        .width(Length::Fixed(KNOB))
        .height(Length::Fixed(KNOB))
        .style(move |_| container::Style {
            background: Some(Background::Color(knob)),
            border: Border {
                radius: 999.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        });

    // Ativo: o knob fica à direita e o espaço variável é o da esquerda.
    let left = if active {
        Length::Fill
    } else {
        Length::Fixed(0.0)
    };
    let right = if active {
        Length::Fixed(0.0)
    } else {
        Length::Fill
    };

    container(
        row![Space::new().width(left), knob_el, Space::new().width(right)]
            .align_y(Alignment::Center),
    )
    .width(Length::Fixed(TRACK_W))
    .height(Length::Fixed(TRACK_H))
    .padding(Padding::from([3.0, 3.0]))
    .style(move |_| container::Style {
        background: Some(Background::Color(track)),
        border: Border {
            radius: 999.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    })
    .into()
}

/// Cartão de status para o Control Center (rótulo + valor + ícone).
pub fn metric<'a, Message: 'a>(
    theme: &'a RdeTheme,
    icon: svg::Handle,
    label: impl IntoFragment<'a>,
    value: impl IntoFragment<'a>,
    ratio: f32,
) -> Element<'a, Message> {
    let accent = theme.accent();
    let track = alpha(theme.text_primary(), 0.12);
    let fill = mix(track, accent, ratio.clamp(0.0, 1.0));

    let header = row![
        icons::icon(icon, 14.0, theme.text_secondary()),
        Space::new().width(6),
        text(theme, label, 11.5, theme.text_muted()),
        Space::new().width(Length::Fill),
        strong(theme, value, 11.5, theme.text_secondary()),
    ]
    .align_y(Alignment::Center);

    let bar = progress_bar(theme, ratio, fill, 3.0);

    iced::widget::column![header, bar].spacing(5).into()
}

/// Slider horizontal com a paleta do RDE (volume, brilho, etc.).
///
/// O valor exibido é atualizado em `on_change` (a cada frame do arrasto) e o
/// sistema só é acionado em `on_release`, evitando dezenas de processos.
pub fn level_slider<'a, Message: Clone + 'a>(
    theme: &'a RdeTheme,
    value: u8,
    max: u8,
    on_change: impl Fn(u8) -> Message + 'a,
    on_release: Message,
) -> Element<'a, Message> {
    level_slider_range(theme, value, 0, max, on_change, on_release)
}

/// Como [`level_slider`], mas com valor mínimo explícito (ex.: 36–54 px).
pub fn level_slider_range<'a, Message: Clone + 'a>(
    theme: &'a RdeTheme,
    value: u8,
    min: u8,
    max: u8,
    on_change: impl Fn(u8) -> Message + 'a,
    on_release: Message,
) -> Element<'a, Message> {
    let accent = theme.accent();
    let track = alpha(theme.text_primary(), 0.14);
    let max = max.max(min);
    let value = value.clamp(min, max);

    iced::widget::slider(min..=max, value, on_change)
        .width(Length::Fill)
        .on_release(on_release)
        .style(move |_, status| {
            let fill = match status {
                slider::Status::Hovered | slider::Status::Dragged => {
                    mix(accent, Color::WHITE, 0.16)
                }
                slider::Status::Active => accent,
            };
            slider::Style {
                rail: Rail {
                    backgrounds: (Background::Color(fill), Background::Color(track)),
                    width: 4.0,
                    border: Border {
                        radius: 999.0.into(),
                        ..Border::default()
                    },
                },
                handle: Handle {
                    shape: HandleShape::Circle { radius: 7.0 },
                    background: Background::Color(theme.text_primary()),
                    border_width: 2.0,
                    border_color: accent,
                },
            }
        })
        .into()
}
