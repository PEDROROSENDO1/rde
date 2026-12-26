//! Painel do AutoClick aberto pelo botão da headerbar.
//!
//! O cartão vive na superfície de overlay. Em layer-shell a região de input
//! cobre só o cartão (`popup_rect`), então o restante da tela continua
//! clicável e o ponteiro virtual consegue atingir o alvo com o painel aberto.
//! No modo de captura a região vira tela cheia temporariamente para registrar
//! a coordenada clicada e voltar ao editor.

use crate::ui::{CaptureKind, Message};
use iced::widget::slider::{self, Handle, HandleShape, Rail};
use iced::widget::text::IntoFragment;
use iced::widget::{
    Space, column, container, mouse_area, row, stack, text as iced_text, text_editor, text_input,
};
use iced::{Alignment, Background, Border, Color, Element, Font, Length, Padding, Point};
use rde_core::{
    AutoClickButton, AutoClickConfig, AutoClickMode, ScriptSummary, format_script_duration,
    parse_script_detailed,
};
use rde_platform::autoclick::{AutoClickPhase, AutoClickStatus};
use rde_ui::icons;
use rde_ui::prelude::*;

pub const PANEL_WIDTH: f32 = 368.0;
pub const PANEL_HEIGHT: f32 = 598.0;
pub const SCRIPT_PANEL_WIDTH: f32 = 440.0;
pub const SCRIPT_PANEL_HEIGHT: f32 = 696.0;
pub const SCRIPT_EDITOR_ID: &str = "rde_autoclick_script";

const POPUP_GAP: f32 = 6.0;
const POPUP_RIGHT: f32 = 12.0;

/// Dimensões do cartão conforme o modo ativo.
pub fn panel_size(mode: AutoClickMode) -> (f32, f32) {
    match mode {
        AutoClickMode::Continuous => (PANEL_WIDTH, PANEL_HEIGHT),
        AutoClickMode::Script => (SCRIPT_PANEL_WIDTH, SCRIPT_PANEL_HEIGHT),
    }
}

/// Retângulo do painel (x, y, largura, altura) para a região de input da
/// superfície de overlay. `output_width` é a largura lógica do monitor focado.
pub fn popup_rect(
    output_width: f32,
    top_bar_height: f32,
    mode: AutoClickMode,
) -> (f32, f32, f32, f32) {
    let (panel_width, panel_height) = panel_size(mode);
    let width = output_width.max(panel_width + POPUP_RIGHT * 2.0);
    (
        width - panel_width - POPUP_RIGHT,
        top_bar_height + POPUP_GAP,
        panel_width,
        panel_height + 8.0,
    )
}

pub fn view<'a>(
    theme: &'a RdeTheme,
    config: &'a AutoClickConfig,
    script_editor: &'a text_editor::Content,
    delay_input: &'a str,
    limit_input: &'a str,
    status: &AutoClickStatus,
    top_bar_height: f32,
    appear: f32,
) -> Element<'a, Message> {
    let appear = appear.clamp(0.0, 1.0);
    let active = status.phase.is_active();
    let (panel_width, panel_height) = panel_size(config.mode);

    let header = popover_header(
        theme,
        icons::mouse_pointer_click().clone(),
        active,
        "AutoClick",
        match config.mode {
            AutoClickMode::Continuous => "Cliques automáticos em Wayland",
            AutoClickMode::Script => "Cliques programados em Wayland",
        },
        icon_pill(
            theme,
            icons::x().clone(),
            Some("Fechar"),
            false,
            Message::CloseOverlays,
        ),
    );

    let mode_toggle = row![
        mode_tab(theme, AutoClickMode::Continuous, config.mode),
        mode_tab(theme, AutoClickMode::Script, config.mode),
    ]
    .spacing(4)
    .width(Length::Fill);

    let (title, description) = status_summary(status, config.mode);
    let status_color = if status.error.is_some() {
        theme.danger()
    } else {
        theme.text_primary()
    };
    let dot_color = if active {
        theme.accent()
    } else if status.error.is_some() {
        theme.danger()
    } else if status.completed {
        theme.accent()
    } else {
        theme.text_muted()
    };
    let status_card = subtle_card(
        theme,
        row![
            container(Space::new())
                .width(Length::Fixed(8.0))
                .height(Length::Fixed(8.0))
                .style(move |_| container::Style {
                    background: Some(Background::Color(dot_color)),
                    border: Border {
                        radius: 999.0.into(),
                        ..Border::default()
                    },
                    ..container::Style::default()
                }),
            Space::new().width(10),
            column![
                strong(theme, title, 12.5, status_color),
                text(theme, description, 10.5, theme.text_secondary()),
            ]
            .spacing(2)
            .width(Length::Fill),
        ]
        .align_y(Alignment::Start)
        .width(Length::Fill),
    );

    let script_valid =
        config.mode == AutoClickMode::Continuous || parse_script_detailed(&config.script).is_ok();
    let action_label = if active {
        "Parar"
    } else if config.mode == AutoClickMode::Script {
        "Executar"
    } else {
        "Iniciar"
    };
    let action = if active {
        text_button(
            theme,
            action_label,
            ButtonTone::Danger,
            Some(Message::AutoClickStop),
        )
    } else {
        text_button(
            theme,
            action_label,
            ButtonTone::Primary,
            script_valid.then_some(Message::AutoClickStart),
        )
    };
    let actions = row![
        text_button(
            theme,
            "Zerar contador",
            ButtonTone::Ghost,
            Some(Message::AutoClickReset),
        ),
        Space::new().width(Length::Fill),
        action,
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let content: Element<'a, Message> = match config.mode {
        AutoClickMode::Continuous => {
            let controls = continuous_controls(theme, config, delay_input, limit_input);
            column![
                header,
                Space::new().height(8),
                mode_toggle,
                Space::new().height(8),
                status_card,
                Space::new().height(8),
                actions,
                Space::new().height(8),
                controls,
                Space::new().height(Length::Fill),
                text(
                    theme,
                    "Ponteiro virtual via /dev/uinput — funciona em Wayland.",
                    10.0,
                    theme.text_muted(),
                ),
            ]
            .spacing(0)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        }
        AutoClickMode::Script => {
            let editor_card = script_editor_card(theme, config, script_editor, active);
            let options = script_options(theme, config, delay_input, limit_input);
            let help = subtle_card(
                theme,
                column![
                    mono(
                        "move X Y · click [left|right|middle] [N] · key [combo] [N] · wait 500ms|1s · repeat N { ... }",
                        10.0,
                        theme.text_primary(),
                    ),
                    text(
                        theme,
                        "Use # para comentários. Ex.: key enter, key ctrl+c, key f5.",
                        10.0,
                        theme.text_muted(),
                    ),
                ]
                .spacing(3)
                .width(Length::Fill),
            );
            column![
                header,
                Space::new().height(8),
                mode_toggle,
                Space::new().height(8),
                status_card,
                Space::new().height(8),
                actions,
                Space::new().height(8),
                editor_card,
                Space::new().height(8),
                options,
                Space::new().height(8),
                help,
                Space::new().height(Length::Fill),
                text(
                    theme,
                    "Coordenadas em pixels da tela (monitor principal). Salvo automaticamente.",
                    10.0,
                    theme.text_muted(),
                ),
            ]
            .spacing(0)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        }
    };

    let card = container(content)
        .width(Length::Fixed(panel_width))
        .height(Length::Fixed(panel_height))
        .padding(Padding::from([14.0, 14.0]))
        .style(move |_| style::popover(theme));

    // O cartão absorve os cliques; em layer-shell a região de input cobre só
    // ele, então cliques fora seguem para o aplicativo de baixo.
    let card = mouse_area(card).on_press(Message::Noop);

    let layer = container(card)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::End)
        .align_y(Alignment::Start)
        .padding(Padding {
            top: top_bar_height + POPUP_GAP + (1.0 - appear) * 8.0,
            right: POPUP_RIGHT,
            bottom: 0.0,
            left: 0.0,
        });

    mouse_area(layer).on_press(Message::CloseOverlays).into()
}

/// Overlay de tela cheia exibido enquanto o usuário escolhe uma coordenada.
pub fn capture_view<'a>(
    theme: &'a RdeTheme,
    kind: CaptureKind,
    cursor: Option<Point>,
    top_bar_height: f32,
) -> Element<'a, Message> {
    let (title, subtitle) = match kind {
        CaptureKind::Move => (
            "Capturar posição",
            "Clique no ponto desejado para adicionar um comando move ao final do script.",
        ),
        CaptureKind::Click => (
            "Capturar clique",
            "Clique no ponto desejado para adicionar move e click ao final do script.",
        ),
    };
    let cursor_text = cursor
        .map(|point| {
            format!(
                "x: {}  y: {}",
                point.x.round().max(0.0) as i32,
                point.y.round().max(0.0) as i32
            )
        })
        .unwrap_or_else(|| "Mova o ponteiro sobre a tela".to_string());

    let banner = container(
        column![
            strong(theme, title, 14.0, theme.text_primary()),
            text(theme, subtitle, 11.5, theme.text_secondary()),
            Space::new().height(2),
            row![
                mono(cursor_text, 12.0, theme.accent()),
                Space::new().width(Length::Fill),
                text(
                    theme,
                    "Esc ou botão direito cancela",
                    10.5,
                    theme.text_muted()
                ),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
        ]
        .spacing(3)
        .width(Length::Fill),
    )
    .width(Length::Fixed(440.0))
    .padding(Padding::from([12.0, 14.0]))
    .style(move |_| style::popover(theme));

    let banner_layer = container(banner)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Start)
        .padding(Padding {
            top: top_bar_height + 14.0,
            right: 0.0,
            bottom: 0.0,
            left: 0.0,
        });

    let tint = container(Space::new())
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(Color::BLACK, 0.22))),
            ..container::Style::default()
        });

    let marker: Element<'a, Message> = match cursor {
        Some(point) => {
            let accent = theme.accent();
            let ring = container(Space::new())
                .width(Length::Fixed(22.0))
                .height(Length::Fixed(22.0))
                .style(move |_| container::Style {
                    background: Some(Background::Color(alpha(accent, 0.12))),
                    border: Border {
                        color: accent,
                        width: 1.5,
                        radius: 999.0.into(),
                    },
                    ..container::Style::default()
                });
            container(ring)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Start)
                .align_y(Alignment::Start)
                .padding(Padding {
                    top: (point.y - 11.0).max(0.0),
                    right: 0.0,
                    bottom: 0.0,
                    left: (point.x - 11.0).max(0.0),
                })
                .into()
        }
        None => Space::new().into(),
    };

    stack![tint, marker, banner_layer]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn mode_tab<'a>(
    theme: &'a RdeTheme,
    mode: AutoClickMode,
    current: AutoClickMode,
) -> Element<'a, Message> {
    let selected = mode == current;
    let foreground = if selected {
        readable_on(theme.accent())
    } else {
        theme.text_secondary()
    };
    let content = container(text(theme, mode.label(), 11.5, foreground))
        .width(Length::Fill)
        .height(Length::Fixed(28.0))
        .center_x(Length::Fill)
        .center_y(Length::Fixed(28.0));

    pressable(
        content,
        Some(Message::AutoClickSetMode(mode)),
        move |hover, press| {
            if selected {
                container::Style {
                    background: Some(Background::Color(mix(
                        theme.accent(),
                        Color::WHITE,
                        hover * 0.12 + press * 0.08,
                    ))),
                    text_color: Some(foreground),
                    border: Border {
                        color: Color::TRANSPARENT,
                        width: 0.0,
                        radius: 9.0.into(),
                    },
                    ..container::Style::default()
                }
            } else {
                container::Style {
                    background: Some(Background::Color(alpha(
                        theme.text_primary(),
                        0.05 + hover * 0.07 + press * 0.05,
                    ))),
                    text_color: Some(foreground),
                    border: Border {
                        color: alpha(theme.text_primary(), 0.10),
                        width: 1.0,
                        radius: 9.0.into(),
                    },
                    ..container::Style::default()
                }
            }
        },
    )
    .into()
}

fn continuous_controls<'a>(
    theme: &'a RdeTheme,
    config: &'a AutoClickConfig,
    delay_input: &'a str,
    limit_input: &'a str,
) -> Element<'a, Message> {
    let jitter_max = 200u16.min(config.interval_ms.saturating_sub(1).min(200) as u16);

    let mut button_chips = row![].spacing(6).align_y(Alignment::Center);
    for button in AutoClickButton::ALL {
        button_chips = button_chips.push(choice_chip(
            theme,
            button.label(),
            config.button == button,
            Message::AutoClickSetButton(button),
        ));
    }

    let mut cycle_chips = row![].spacing(6).align_y(Alignment::Center);
    for clicks in 1..=3u8 {
        cycle_chips = cycle_chips.push(choice_chip(
            theme,
            format!("{clicks}×"),
            config.clicks_per_cycle == clicks,
            Message::AutoClickSetClicksPerCycle(clicks),
        ));
    }

    let delay_label = if config.start_delay_secs == 0 {
        "Imediato".to_string()
    } else {
        format!("{} s", config.start_delay_secs)
    };

    let limit_controls = limit_controls(theme, config.click_limit, limit_input);
    let limit_text = match config.click_limit {
        0 => "Ilimitado".to_string(),
        1 => "1 clique".to_string(),
        n => format!("{n} cliques"),
    };

    subtle_card(
        theme,
        column![
            delay_slider_row(theme, config.start_delay_secs, delay_label, delay_input),
            range_slider(
                theme,
                "Intervalo",
                format!("{} ms", config.interval_ms),
                10,
                2_000,
                config.interval_ms.min(2_000) as u16,
                5,
                Message::AutoClickSetInterval,
                Message::AutoClickCommit,
            ),
            range_slider(
                theme,
                "Variação (jitter)",
                format!("± {} ms", config.jitter_ms),
                0,
                jitter_max,
                config.jitter_ms.min(u32::from(jitter_max)) as u16,
                1,
                Message::AutoClickSetJitter,
                Message::AutoClickCommit,
            ),
            menu_divider(theme),
            column![
                text(theme, "Botão", 11.5, theme.text_secondary()),
                button_chips,
            ]
            .spacing(4)
            .width(Length::Fill),
            column![
                text(theme, "Cliques por ciclo", 11.5, theme.text_secondary()),
                cycle_chips,
            ]
            .spacing(4)
            .width(Length::Fill),
            column![
                row![
                    text(theme, "Limite", 11.5, theme.text_secondary()),
                    Space::new().width(Length::Fill),
                    text(theme, limit_text, 10.5, theme.text_muted()),
                ]
                .align_y(Alignment::Center)
                .width(Length::Fill),
                limit_controls,
            ]
            .spacing(4)
            .width(Length::Fill),
        ]
        .spacing(9)
        .width(Length::Fill),
    )
}

fn script_editor_card<'a>(
    theme: &'a RdeTheme,
    config: &'a AutoClickConfig,
    script_editor: &'a text_editor::Content,
    active: bool,
) -> Element<'a, Message> {
    let (validation_text, validation_color) = match parse_script_detailed(&config.script) {
        Ok(parsed) => validation_summary(theme, parsed.summary),
        Err(err) => {
            if config.script.trim().is_empty() {
                (
                    "Digite comandos ou use o exemplo para começar.".to_string(),
                    theme.text_muted(),
                )
            } else {
                (err.to_string(), theme.danger())
            }
        }
    };

    let editor = text_editor(script_editor)
        .id(SCRIPT_EDITOR_ID)
        .placeholder("# move 500 300\n# click left\n# wait 1s")
        .font(Font::MONOSPACE)
        .size(12.0)
        .line_height(1.35)
        .padding(Padding::from([8.0, 10.0]))
        .height(Length::Fixed(160.0))
        .on_action(Message::AutoClickScriptAction)
        .style(move |_, status| {
            let focused = matches!(status, text_editor::Status::Focused { .. });
            text_editor::Style {
                background: Background::Color(alpha(theme.text_primary(), 0.035)),
                border: Border {
                    color: if focused {
                        alpha(theme.accent(), 0.55)
                    } else {
                        alpha(theme.text_primary(), 0.12)
                    },
                    width: 1.0,
                    radius: 8.0.into(),
                },
                placeholder: theme.text_muted(),
                value: theme.text_primary(),
                selection: alpha(theme.accent(), 0.35),
            }
        });

    let empty = config.script.trim().is_empty();
    let capture_enabled = !active;
    let capture_buttons = row![
        text_button(
            theme,
            "Capturar posição",
            ButtonTone::Ghost,
            capture_enabled.then_some(Message::AutoClickCaptureStart(CaptureKind::Move)),
        ),
        text_button(
            theme,
            "Capturar clique",
            ButtonTone::Ghost,
            capture_enabled.then_some(Message::AutoClickCaptureStart(CaptureKind::Click)),
        ),
        Space::new().width(Length::Fill),
        if empty {
            text_button(
                theme,
                "Usar exemplo",
                ButtonTone::Ghost,
                Some(Message::AutoClickScriptExample),
            )
        } else {
            Space::new().into()
        },
    ]
    .spacing(4)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    subtle_card(
        theme,
        column![
            row![
                text(theme, "Script", 11.5, theme.text_secondary()),
                Space::new().width(Length::Fill),
                text(
                    theme,
                    if active {
                        "Alterações valem para a próxima execução"
                    } else {
                        "move, click, key, wait, repeat"
                    },
                    10.0,
                    theme.text_muted(),
                ),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
            editor,
            text(theme, validation_text, 10.0, validation_color),
            capture_buttons,
        ]
        .spacing(6)
        .width(Length::Fill),
    )
}

fn validation_summary(theme: &RdeTheme, summary: ScriptSummary) -> (String, Color) {
    if summary.clicks == 0 && summary.keys == 0 {
        (
            format!(
                "Nenhum clique ou tecla no script · {} comando(s) · ~{}",
                summary.commands,
                format_script_duration(summary.estimated_duration_ms())
            ),
            theme.text_secondary(),
        )
    } else {
        let mut actions = Vec::new();
        if summary.clicks > 0 {
            actions.push(format!("{} clique(s)", summary.clicks));
        }
        if summary.keys > 0 {
            actions.push(format!("{} tecla(s)", summary.keys));
        }
        (
            format!(
                "{} · {} comando(s) · ~{}",
                actions.join(" · "),
                summary.commands,
                format_script_duration(summary.estimated_duration_ms())
            ),
            theme.text_muted(),
        )
    }
}

fn script_options<'a>(
    theme: &'a RdeTheme,
    config: &'a AutoClickConfig,
    delay_input: &'a str,
    limit_input: &'a str,
) -> Element<'a, Message> {
    let mut button_chips = row![].spacing(5).align_y(Alignment::Center);
    for button in AutoClickButton::ALL {
        button_chips = button_chips.push(choice_chip(
            theme,
            button.label(),
            config.button == button,
            Message::AutoClickSetButton(button),
        ));
    }

    subtle_card(
        theme,
        column![
            row![
                text(theme, "Botão padrão", 10.5, theme.text_secondary()),
                Space::new().width(Length::Fill),
                button_chips,
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
            row![
                text(theme, "Espera", 10.5, theme.text_secondary()),
                Space::new().width(Length::Fill),
                delay_controls(theme, config.start_delay_secs, delay_input),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
            row![
                text(theme, "Limite", 10.5, theme.text_secondary()),
                Space::new().width(Length::Fill),
                limit_controls(theme, config.click_limit, limit_input),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
        ]
        .spacing(6)
        .width(Length::Fill),
    )
}

fn delay_slider_row<'a>(
    theme: &'a RdeTheme,
    current_secs: u32,
    delay_label: String,
    delay_input: &'a str,
) -> Element<'a, Message> {
    column![
        row![
            text(theme, "Espera inicial", 11.5, theme.text_secondary()),
            Space::new().width(Length::Fill),
            mono(delay_label, 11.0, theme.text_muted()),
            Space::new().width(8),
            text_input("Seg.", delay_input)
                .on_input(Message::AutoClickSetStartDelayInput)
                .on_submit(Message::AutoClickCommit)
                .width(Length::Fixed(64.0))
                .size(11.5)
                .padding([3, 8])
                .style(rde_ui::style::text_input_status(theme, 8.0)),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
        styled_slider(
            theme,
            0,
            60,
            current_secs.min(60) as u16,
            1,
            Message::AutoClickSetStartDelay,
            Message::AutoClickCommit,
        ),
    ]
    .spacing(4)
    .width(Length::Fill)
    .into()
}

fn delay_controls<'a>(
    theme: &'a RdeTheme,
    current: u32,
    delay_input: &'a str,
) -> Element<'a, Message> {
    let mut controls = row![].spacing(5).align_y(Alignment::Center);
    for secs in [0u32, 2, 5, 10] {
        controls = controls.push(choice_chip(
            theme,
            format!("{secs}s"),
            current == secs,
            Message::AutoClickSelectStartDelay(secs),
        ));
    }
    controls = controls.push(
        text_input("Seg.", delay_input)
            .on_input(Message::AutoClickSetStartDelayInput)
            .on_submit(Message::AutoClickCommit)
            .width(Length::Fixed(64.0))
            .size(11.5)
            .padding([4, 8])
            .style(rde_ui::style::text_input_status(theme, 8.0)),
    );
    controls.into()
}

fn limit_controls<'a>(
    theme: &'a RdeTheme,
    current: u32,
    limit_input: &'a str,
) -> Element<'a, Message> {
    let mut controls = row![].spacing(5).align_y(Alignment::Center);
    for limit in [1u32, 10, 50, 100, 0] {
        let label = match limit {
            0 => "∞".to_string(),
            1 => "1×".to_string(),
            n => n.to_string(),
        };
        controls = controls.push(choice_chip(
            theme,
            label,
            current == limit,
            Message::AutoClickSetLimit(limit),
        ));
    }
    controls = controls.push(
        text_input("Qtd.", limit_input)
            .on_input(Message::AutoClickSetLimitInput)
            .on_submit(Message::AutoClickCommit)
            .width(Length::Fixed(60.0))
            .size(11.5)
            .padding([4, 8])
            .style(rde_ui::style::text_input_status(theme, 8.0)),
    );
    controls.into()
}

fn mono<'a>(value: impl IntoFragment<'a>, size: f32, color: Color) -> Element<'a, Message> {
    iced_text(value)
        .font(Font::MONOSPACE)
        .size(size)
        .color(color)
        .into()
}

fn status_summary(status: &AutoClickStatus, mode: AutoClickMode) -> (String, String) {
    if let Some(error) = &status.error {
        return ("Erro".to_string(), error.clone());
    }
    match status.phase {
        AutoClickPhase::Stopped if status.limit_reached => (
            "Limite atingido".to_string(),
            format!(
                "{} clique(s) enviados. Ajuste o limite ou inicie novamente.",
                status.clicks
            ),
        ),
        AutoClickPhase::Stopped if status.completed => (
            "Script concluído".to_string(),
            format!("{} clique(s) enviados até o fim do script.", status.clicks),
        ),
        AutoClickPhase::Stopped => (
            "Parado".to_string(),
            match mode {
                AutoClickMode::Continuous => {
                    if status.clicks > 0 {
                        format!("{} clique(s) enviados desde o início.", status.clicks)
                    } else {
                        "Mova o ponteiro até o alvo e clique em Iniciar.".to_string()
                    }
                }
                AutoClickMode::Script => {
                    if status.clicks > 0 {
                        format!("{} clique(s) enviados desde o início.", status.clicks)
                    } else {
                        "Edite o script e clique em Executar.".to_string()
                    }
                }
            },
        ),
        AutoClickPhase::Countdown => (
            format!("Contagem regressiva ({:.1} s)", status.countdown_ms as f32 / 1000.0),
            match mode {
                AutoClickMode::Continuous => format!(
                    "O primeiro clique acontece em {:.1} s. Mova o ponteiro até o alvo.",
                    status.countdown_ms as f32 / 1000.0
                ),
                AutoClickMode::Script => format!(
                    "O script começa em {:.1} s. Clique em Parar para cancelar.",
                    status.countdown_ms as f32 / 1000.0
                ),
            },
        ),
        AutoClickPhase::Running => match mode {
            AutoClickMode::Continuous => (
                "Clicando".to_string(),
                format!("{} clique(s) enviados.", status.clicks),
            ),
            AutoClickMode::Script => (
                "Executando script".to_string(),
                match &status.step {
                    Some(step) => format!("{step} · {} clique(s)", status.clicks),
                    None => format!("{} clique(s) enviados.", status.clicks),
                },
            ),
        },
    }
}

fn choice_chip<'a>(
    theme: &'a RdeTheme,
    label: impl IntoFragment<'a>,
    selected: bool,
    on_press: Message,
) -> Element<'a, Message> {
    let foreground = if selected {
        readable_on(theme.accent())
    } else {
        theme.text_secondary()
    };
    let content = container(text(theme, label, 11.0, foreground))
        .height(Length::Fixed(26.0))
        .align_y(Alignment::Center)
        .padding(Padding::from([0.0, 9.0]));

    pressable(content, Some(on_press), move |hover, press| {
        if selected {
            container::Style {
                background: Some(Background::Color(mix(
                    theme.accent(),
                    Color::WHITE,
                    hover * 0.12 + press * 0.08,
                ))),
                text_color: Some(foreground),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 8.0.into(),
                },
                ..container::Style::default()
            }
        } else {
            container::Style {
                background: Some(Background::Color(alpha(
                    theme.text_primary(),
                    0.05 + hover * 0.07 + press * 0.05,
                ))),
                text_color: Some(foreground),
                border: Border {
                    color: alpha(theme.text_primary(), 0.10),
                    width: 1.0,
                    radius: 8.0.into(),
                },
                ..container::Style::default()
            }
        }
    })
}

#[allow(clippy::too_many_arguments)]
fn styled_slider<'a>(
    theme: &'a RdeTheme,
    min: u16,
    max: u16,
    value: u16,
    step: u16,
    on_change: impl Fn(u16) -> Message + 'a,
    on_release: Message,
) -> Element<'a, Message> {
    let max = max.max(min);
    let value = value.clamp(min, max);
    let accent = theme.accent();
    let track = alpha(theme.text_primary(), 0.14);

    iced::widget::slider(min..=max, value, on_change)
        .width(Length::Fill)
        .step(step)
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
                    shape: HandleShape::Circle { radius: 6.5 },
                    background: Background::Color(theme.text_primary()),
                    border_width: 2.0,
                    border_color: accent,
                },
            }
        })
        .into()
}

#[allow(clippy::too_many_arguments)]
fn range_slider<'a>(
    theme: &'a RdeTheme,
    label: &'a str,
    value_text: String,
    min: u16,
    max: u16,
    value: u16,
    step: u16,
    on_change: impl Fn(u16) -> Message + 'a,
    on_release: Message,
) -> Element<'a, Message> {
    column![
        row![
            text(theme, label, 11.5, theme.text_secondary()),
            Space::new().width(Length::Fill),
            text(theme, value_text, 10.5, theme.text_primary()),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
        styled_slider(theme, min, max, value, step, on_change, on_release),
    ]
    .spacing(3)
    .width(Length::Fill)
    .into()
}
