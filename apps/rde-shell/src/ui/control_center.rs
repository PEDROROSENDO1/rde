//! Control Center: ajustes rápidos do sistema.
//!
//! O painel segue uma hierarquia compacta e escaneável:
//! 1. cabeçalho com tema e atalho para Configurações;
//! 2. um único cartão de dispositivos com sliders de volume, microfone,
//!    brilho e bateria separados por divisores finos;
//! 3. captura de tela/gravação em destaque, com ações rápidas e acesso ao
//!    diálogo de opções (tela inteira, região ou janela).

use crate::system::HardwareStatus;
use crate::ui::Message;
use iced::widget::{Space, column, container, mouse_area, row, svg};
use iced::{Alignment, Background, Border, Element, Length, Padding};
use rde_core::{ThemeMode, TopBarConfig};
use rde_ui::icons;
use rde_ui::prelude::*;

const PANEL_WIDTH: f32 = 404.0;

#[derive(Clone, Copy)]
enum ActionTone {
    Accent,
    Danger,
}

#[allow(clippy::too_many_arguments)]
pub fn view<'a>(
    theme: &'a RdeTheme,
    hardware: &'a HardwareStatus,
    config: &'a TopBarConfig,
    mode: ThemeMode,
    top_bar_height: f32,
    appear: f32,
    recording: bool,
    recording_starting: bool,
    record_pending: bool,
    screenshot_pending: bool,
) -> Element<'a, Message> {
    let appear = appear.clamp(0.0, 1.0);
    let mut content = column![header(theme, mode)].spacing(13).width(Length::Fill);

    // -- Dispositivos --------------------------------------------------------
    let mut device_items = column![].spacing(0).width(Length::Fill);
    let mut has_devices = false;

    if config.show_volume {
        let icon = if hardware.muted {
            icons::volume_mute().clone()
        } else if hardware.volume < 35 {
            icons::volume_low().clone()
        } else {
            icons::volume_high().clone()
        };
        device_items = device_items.push(slider_block(
            theme,
            icon,
            "Volume",
            if hardware.muted {
                "Mudo".to_string()
            } else {
                format!("{}%", hardware.volume)
            },
            None,
            level_slider(
                theme,
                hardware.volume,
                150,
                Message::VolumeSet,
                Message::VolumeApply,
            ),
        ));
        has_devices = true;

        device_items = device_items.push(device_divider(theme));
        device_items = device_items.push(slider_block(
            theme,
            icons::mic().clone(),
            "Microfone",
            if hardware.mic_muted {
                "Mudo".to_string()
            } else {
                format!("{}%", hardware.mic_volume)
            },
            Some(mute_chip(theme, hardware.mic_muted)),
            level_slider(
                theme,
                hardware.mic_volume,
                150,
                Message::MicVolumeSet,
                Message::MicVolumeApply,
            ),
        ));
    }

    if hardware.brightness_supported {
        if has_devices {
            device_items = device_items.push(device_divider(theme));
        }
        device_items = device_items.push(slider_block(
            theme,
            icons::sun().clone(),
            "Brilho",
            format!("{}%", hardware.brightness),
            None,
            level_slider(
                theme,
                hardware.brightness,
                100,
                Message::BrightnessSet,
                Message::BrightnessApply,
            ),
        ));
        has_devices = true;
    }

    if config.show_battery
        && let Some(battery) = &hardware.battery
    {
        if has_devices {
            device_items = device_items.push(device_divider(theme));
        }
        device_items = device_items.push(battery_row(theme, battery));
        has_devices = true;
    }

    if has_devices {
        content = content.push(
            column![
                section_label(theme, "DISPOSITIVOS"),
                subtle_card(theme, device_items)
            ]
            .spacing(6)
            .width(Length::Fill),
        );
    }

    // -- Captura de tela e gravação -----------------------------------------
    content = content.push(
        column![capture_controls(
            theme,
            recording,
            recording_starting,
            record_pending,
            screenshot_pending,
        )]
        .spacing(6)
        .width(Length::Fill),
    );

    let panel =
        panel(theme, content, Padding::from([14.0, 14.0])).width(Length::Fixed(PANEL_WIDTH));

    // O painel absorve o clique; o fundo fecha o Control Center.
    let panel = mouse_area(panel).on_press(Message::Noop);

    let layer = container(panel)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::End)
        .align_y(Alignment::Start)
        .padding(Padding {
            top: top_bar_height + 8.0,
            // Anima só o painel: ele entra deslizando da borda direita
            // (encostado na borda em `appear = 0`, recuado no repouso). O fundo
            // transparente que fecha o painel permanece parado.
            right: 12.0 * appear,
            bottom: 0.0,
            left: 0.0,
        });

    mouse_area(layer).on_press(Message::CloseOverlays).into()
}

fn header<'a>(theme: &'a RdeTheme, mode: ThemeMode) -> Element<'a, Message> {
    row![
        column![
            strong(theme, "Central de controle", 15.0, theme.text_primary()),
            text(theme, "Sistema e dispositivos", 10.5, theme.text_muted()),
        ]
        .spacing(1),
        Space::new().width(Length::Fill),
        theme_badge(theme, mode.label()),
        Space::new().width(8),
        icon_pill(
            theme,
            icons::settings().clone(),
            Some("Configurações"),
            false,
            Message::LaunchSettings,
        ),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

fn theme_badge<'a>(theme: &'a RdeTheme, label: &'a str) -> Element<'a, Message> {
    container(text(theme, label, 10.0, theme.text_secondary()))
        .padding(Padding::from([4.0, 9.0]))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(theme.text_primary(), 0.055))),
            border: Border {
                color: alpha(theme.text_primary(), 0.09),
                width: 1.0,
                radius: 999.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

fn device_divider<'a>(theme: &'a RdeTheme) -> Element<'a, Message> {
    column![
        Space::new().height(8),
        menu_divider(theme),
        Space::new().height(8),
    ]
    .width(Length::Fill)
    .into()
}

fn slider_block<'a>(
    theme: &'a RdeTheme,
    icon: svg::Handle,
    label: &'a str,
    value: String,
    trailing: Option<Element<'a, Message>>,
    slider: Element<'a, Message>,
) -> Element<'a, Message> {
    let mut header = row![
        icon_badge(theme, icon, false, 26.0),
        Space::new().width(9),
        strong(theme, label, 12.0, theme.text_primary()),
        Space::new().width(Length::Fill),
    ]
    .align_y(Alignment::Center);

    if let Some(extra) = trailing {
        header = header.push(extra).push(Space::new().width(8));
    }
    header = header.push(strong(theme, value, 11.5, theme.text_secondary()));

    column![header.width(Length::Fill), Space::new().height(7), slider]
        .width(Length::Fill)
        .into()
}

fn mute_chip<'a>(theme: &'a RdeTheme, muted: bool) -> Element<'a, Message> {
    let icon = if muted {
        icons::volume_mute().clone()
    } else {
        icons::mic().clone()
    };
    let label = if muted { "Ativar" } else { "Silenciar" };
    let foreground = if muted {
        theme.danger()
    } else {
        theme.text_secondary()
    };

    let content = row![
        icons::icon(icon, 11.0, foreground),
        Space::new().width(4),
        text(theme, label, 9.5, foreground),
    ]
    .align_y(Alignment::Center);

    let chip = container(content)
        .height(Length::Fixed(23.0))
        .padding(Padding::from([0.0, 8.0]))
        .align_y(Alignment::Center);

    pressable(chip, Some(Message::ToggleMicMute), move |hover, press| {
        let background = if muted {
            alpha(theme.danger(), 0.14 + 0.05 * hover + 0.03 * press)
        } else {
            alpha(theme.text_primary(), 0.055 + 0.04 * hover + 0.03 * press)
        };
        let border = if muted {
            alpha(theme.danger(), 0.30 + 0.12 * hover)
        } else {
            alpha(theme.text_primary(), 0.10 + 0.07 * hover)
        };
        container::Style {
            background: Some(Background::Color(background)),
            text_color: Some(foreground),
            border: Border {
                color: border,
                width: 1.0,
                radius: 999.0.into(),
            },
            ..container::Style::default()
        }
    })
}

fn battery_row<'a>(
    theme: &'a RdeTheme,
    battery: &'a crate::system::battery::BatteryStatus,
) -> Element<'a, Message> {
    let icon = if battery.charging {
        icons::battery_charging().clone()
    } else {
        icons::battery().clone()
    };

    column![
        row![
            icon_badge(theme, icon, battery.charging, 26.0),
            Space::new().width(9),
            column![
                strong(theme, "Bateria", 12.0, theme.text_primary()),
                text(
                    theme,
                    if battery.charging {
                        "Carregando"
                    } else {
                        "Na bateria"
                    },
                    10.0,
                    theme.text_muted()
                ),
            ]
            .spacing(0),
            Space::new().width(Length::Fill),
            strong(
                theme,
                format!("{}%", battery.percent),
                12.0,
                theme.text_primary()
            ),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
        Space::new().height(7),
        progress_bar(
            theme,
            battery.percent as f32 / 100.0,
            if battery.charging {
                theme.success()
            } else {
                theme.accent()
            },
            4.0,
        ),
    ]
    .width(Length::Fill)
    .into()
}

fn capture_controls<'a>(
    theme: &'a RdeTheme,
    recording: bool,
    recording_starting: bool,
    record_pending: bool,
    screenshot_pending: bool,
) -> Element<'a, Message> {
    let status_right = if recording {
        text(theme, "Gravação ativa", 9.5, theme.danger())
    } else if recording_starting {
        text(theme, "Aguardando portal", 9.5, theme.danger())
    } else {
        text(theme, "WebP · WebM", 9.5, theme.text_muted())
    };

    let section_header = row![
        section_label(theme, "CAPTURA"),
        Space::new().width(Length::Fill),
        container(status_right).padding(Padding {
            top: 0.0,
            right: 2.0,
            bottom: 0.0,
            left: 0.0,
        }),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let mut body = column![].spacing(8).width(Length::Fill);

    if recording || recording_starting {
        let (title, subtitle) = if recording_starting {
            (
                "Aguardando seleção no portal…",
                "Escolha a tela, região ou janela no seletor do Pila.",
            )
        } else {
            (
                "Gravação em andamento",
                "O vídeo será finalizado em ~/Vídeos ao parar.",
            )
        };

        let badge = container(icons::icon(icons::video().clone(), 15.0, theme.danger()))
            .width(Length::Fixed(34.0))
            .height(Length::Fixed(34.0))
            .center_x(Length::Fixed(34.0))
            .center_y(Length::Fixed(34.0))
            .style(move |_| container::Style {
                background: Some(Background::Color(alpha(theme.danger(), 0.14))),
                border: Border {
                    color: alpha(theme.danger(), 0.32),
                    width: 1.0,
                    radius: 10.0.into(),
                },
                ..container::Style::default()
            });

        body = body.push(
            row![
                badge,
                Space::new().width(10),
                column![
                    row![
                        strong(theme, title, 12.0, theme.text_primary()),
                        Space::new().width(6),
                        rec_pill(theme),
                    ]
                    .align_y(Alignment::Center),
                    text(theme, subtitle, 10.5, theme.text_muted()),
                ]
                .spacing(1),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
        );

        let label = if record_pending {
            "Parando gravação…"
        } else if recording_starting {
            "Cancelar gravação"
        } else {
            "Parar gravação"
        };
        body = body.push(action_button(
            theme,
            icons::x().clone(),
            label,
            ActionTone::Danger,
            None,
            (!record_pending).then_some(Message::ToggleRecording),
        ));
    } else {
        let mut actions = row![].spacing(8).width(Length::Fill);
        actions = actions.push(
            container(capture_tile(
                theme,
                icons::image().clone(),
                "Capturar tela",
                if screenshot_pending {
                    "Capturando…"
                } else {
                    "WebP · Imagens"
                },
                !screenshot_pending,
                Some(Message::TakeScreenshot),
            ))
            .width(Length::FillPortion(1)),
        );
        actions = actions.push(
            container(capture_tile(
                theme,
                icons::video().clone(),
                "Gravar tela",
                if record_pending {
                    "Aguardando…"
                } else {
                    "WebM · Vídeos"
                },
                !record_pending,
                (!record_pending).then_some(Message::ToggleRecording),
            ))
            .width(Length::FillPortion(1)),
        );
        body = body.push(actions);

        body = body.push(action_button(
            theme,
            icons::monitor().clone(),
            "Tela inteira, região ou janela…",
            ActionTone::Accent,
            Some(icons::chevron_right().clone()),
            (!screenshot_pending && !record_pending).then_some(Message::OpenCaptureOptions),
        ));
    }

    column![
        section_header,
        container(body)
            .width(Length::Fill)
            .padding(Padding::from([11.0, 11.0]))
            .style(move |_| container::Style {
                background: Some(Background::Color(if recording || recording_starting {
                    alpha(theme.danger(), 0.075)
                } else {
                    alpha(theme.text_primary(), 0.03)
                })),
                border: Border {
                    color: if recording || recording_starting {
                        alpha(theme.danger(), 0.26)
                    } else {
                        alpha(theme.text_primary(), 0.085)
                    },
                    width: 1.0,
                    radius: 13.0.into(),
                },
                ..container::Style::default()
            },),
    ]
    .spacing(6)
    .width(Length::Fill)
    .into()
}

fn rec_pill<'a>(theme: &'a RdeTheme) -> Element<'a, Message> {
    let dot = container(Space::new())
        .width(Length::Fixed(6.0))
        .height(Length::Fixed(6.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(theme.danger())),
            border: Border {
                radius: 999.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        });
    row![
        dot,
        Space::new().width(4),
        text(theme, "REC", 9.0, theme.danger())
    ]
    .align_y(Alignment::Center)
    .into()
}

fn capture_tile<'a>(
    theme: &'a RdeTheme,
    icon: svg::Handle,
    title: &'a str,
    subtitle: &'a str,
    enabled: bool,
    message: Option<Message>,
) -> Element<'a, Message> {
    let foreground = if enabled {
        theme.text_primary()
    } else {
        alpha(theme.text_primary(), 0.45)
    };
    let muted = if enabled {
        theme.text_muted()
    } else {
        alpha(theme.text_muted(), 0.55)
    };

    let content = row![
        icon_badge(theme, icon, enabled, 30.0),
        Space::new().width(9),
        column![
            strong(theme, title, 11.5, foreground),
            text(theme, subtitle, 10.0, muted),
        ]
        .spacing(1),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let item = container(content)
        .width(Length::Fill)
        .height(Length::Fixed(60.0))
        .padding(Padding::from([8.0, 8.0]));

    pressable(item, message, move |hover, press| {
        let background = if enabled {
            alpha(theme.text_primary(), 0.04 + 0.05 * hover + 0.04 * press)
        } else {
            alpha(theme.text_primary(), 0.02)
        };
        container::Style {
            background: Some(Background::Color(background)),
            text_color: Some(foreground),
            border: Border {
                color: if enabled {
                    alpha(theme.text_primary(), 0.09 + 0.08 * hover)
                } else {
                    alpha(theme.text_primary(), 0.06)
                },
                width: 1.0,
                radius: 11.0.into(),
            },
            ..container::Style::default()
        }
    })
}

fn action_button<'a>(
    theme: &'a RdeTheme,
    icon: svg::Handle,
    label: &'a str,
    tone: ActionTone,
    trailing: Option<svg::Handle>,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let enabled = on_press.is_some();
    let foreground = if !enabled {
        alpha(theme.text_muted(), 0.60)
    } else {
        match tone {
            ActionTone::Accent => theme.accent(),
            ActionTone::Danger => theme.danger(),
        }
    };
    let icon_color = if !enabled {
        alpha(theme.text_muted(), 0.60)
    } else {
        match tone {
            ActionTone::Accent => theme.accent(),
            ActionTone::Danger => theme.danger(),
        }
    };

    let mut content = row![
        icons::icon(icon, 14.0, icon_color),
        Space::new().width(7),
        text(theme, label, 11.5, foreground),
        Space::new().width(Length::Fill),
    ]
    .align_y(Alignment::Center);
    if let Some(trailing) = trailing {
        content = content.push(icons::icon(trailing, 13.0, icon_color));
    }

    let item = container(button_align(content, Alignment::Start))
        .width(Length::Fill)
        .height(Length::Fixed(36.0))
        .padding(Padding::from([0.0, 10.0]));

    pressable(item, on_press, move |hover, press| {
        if !enabled {
            return container::Style {
                background: Some(Background::Color(alpha(theme.text_primary(), 0.02))),
                text_color: Some(foreground),
                border: Border {
                    color: alpha(theme.text_primary(), 0.06),
                    width: 1.0,
                    radius: 10.0.into(),
                },
                ..container::Style::default()
            };
        }
        let emphasis = hover * 0.06 + press * 0.05;
        let (background, border_color) = match tone {
            ActionTone::Accent => (
                alpha(theme.accent(), 0.11 + emphasis),
                alpha(theme.accent(), 0.26 + hover * 0.14),
            ),
            ActionTone::Danger => (
                alpha(theme.danger(), 0.12 + emphasis),
                alpha(theme.danger(), 0.28 + hover * 0.14),
            ),
        };
        container::Style {
            background: Some(Background::Color(background)),
            text_color: Some(foreground),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: 10.0.into(),
            },
            ..container::Style::default()
        }
    })
}
