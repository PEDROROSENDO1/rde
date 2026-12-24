//! Conteúdo dos popovers da headerbar: Wi-Fi e volume.
//!
//! Eles são anexados aos ícones pelo widget `popover` do `iced-shadcn`, que já
//! cuida do posicionamento, do clique fora e do Esc.

use crate::system::HardwareStatus;
use crate::system::battery::{BatteryHistory, BatterySample, BatteryStatus, format_minutes};
use crate::system::network::{WifiNetwork, WifiState};
use crate::ui::Message;
use iced::widget::{Space, column, container, mouse_area, row, text_input};
use iced::{Alignment, Background, Border, Element, Length, Padding};
use iced_shadcn::{AccentColor, SwitchProps, SwitchSize, switch};
use rde_platform::power::{PowerProfile, PowerState};
use rde_ui::icons;
use rde_ui::prelude::*;

const POPUP_WIDTH: f32 = 300.0;

/// ID do campo de senha do Wi-Fi (focado ao escolher uma rede protegida).
pub const WIFI_PASSWORD_ID: &str = "rde_wifi_password";

/// Popover de Wi-Fi: estado, lista de redes e formulário de senha.
pub fn wifi<'a>(
    theme: &'a RdeTheme,
    wifi: &'a WifiState,
    selected: Option<&'a str>,
    password: &'a str,
) -> Element<'a, Message> {
    let status = match (&wifi.connected, &wifi.interface) {
        (Some(ssid), Some(iface)) => format!("{ssid} · {iface}"),
        (Some(ssid), None) => ssid.clone(),
        _ => wifi.status_label().to_string(),
    };

    let header = popover_header(
        theme,
        if wifi.enabled {
            icons::wifi().clone()
        } else {
            icons::wifi_off().clone()
        },
        wifi.enabled,
        "Wi-Fi",
        status,
        switch(
            wifi.enabled,
            Some(|_checked: bool| Message::ToggleWifi),
            SwitchProps::new()
                .size(SwitchSize::Size1)
                .color(AccentColor::Blue),
            theme.shadcn(),
        )
        .into(),
    );

    let body: Element<'a, Message> = if !wifi.available {
        notice(
            theme,
            icons::wifi_off().clone(),
            "NetworkManager não encontrado",
            "Instale o NetworkManager (nmcli) para listar e trocar de rede por aqui.",
        )
    } else if !wifi.enabled {
        notice(
            theme,
            icons::wifi_off().clone(),
            "Wi-Fi desativado",
            "Ative a chave acima para procurar redes disponíveis.",
        )
    } else if let Some(ssid) = selected {
        password_form(theme, ssid, password, wifi.scanning, wifi.error.as_deref())
    } else {
        network_list(theme, wifi)
    };

    column![header, Space::new().height(10), body,]
        .width(Length::Fixed(POPUP_WIDTH))
        .spacing(0)
        .into()
}

/// Popover de áudio: volume do sink padrão, mudo e atalhos.
pub fn volume<'a>(theme: &'a RdeTheme, hardware: &'a HardwareStatus) -> Element<'a, Message> {
    let icon = if hardware.muted {
        icons::volume_mute().clone()
    } else if hardware.volume < 35 {
        icons::volume_low().clone()
    } else {
        icons::volume_high().clone()
    };

    let value = if hardware.muted {
        "Mudo".to_string()
    } else {
        format!("{}%", hardware.volume)
    };

    let header = popover_header(
        theme,
        icon,
        !hardware.muted,
        "Som",
        "Saída padrão do sistema",
        strong(theme, value, 12.0, theme.text_secondary()),
    );

    let mute_icon = if hardware.muted {
        icons::volume_mute().clone()
    } else {
        icons::volume_high().clone()
    };

    let slider = row![
        icon_pill(
            theme,
            mute_icon,
            Some(if hardware.muted {
                "Ativar som"
            } else {
                "Silenciar"
            }),
            hardware.muted,
            Message::ToggleMute,
        ),
        Space::new().width(10),
        level_slider(
            theme,
            hardware.volume,
            150,
            Message::VolumeSet,
            Message::VolumeApply,
        ),
    ]
    .align_y(Alignment::Center);

    let presets = row![
        quick_button(theme, "25%", Message::VolumeQuick(25)),
        quick_button(theme, "50%", Message::VolumeQuick(50)),
        quick_button(theme, "75%", Message::VolumeQuick(75)),
        quick_button(theme, "100%", Message::VolumeQuick(100)),
        quick_button(theme, "150%", Message::VolumeQuick(150)),
    ]
    .spacing(4)
    .align_y(Alignment::Center);

    column![
        header,
        Space::new().height(14),
        slider,
        Space::new().height(10),
        presets,
    ]
    .width(Length::Fixed(POPUP_WIDTH - 20.0))
    .into()
}

/// Popup de bateria e perfis de energia aberto pelo ícone na headerbar.
#[allow(clippy::too_many_arguments)]
pub fn battery_popup<'a>(
    theme: &'a RdeTheme,
    battery: Option<&'a BatteryStatus>,
    history: &'a BatteryHistory,
    graph_points: &'a [BatterySample],
    power: Option<&'a PowerState>,
    power_busy: bool,
    power_error: Option<&'a str>,
    top_bar_height: f32,
    appear: f32,
) -> Element<'a, Message> {
    let appear = appear.clamp(0.0, 1.0);

    let mut content = column![].spacing(12).width(Length::Fill);

    if let Some(battery) = battery {
        let icon = if battery.charging {
            icons::battery_charging().clone()
        } else {
            icons::battery().clone()
        };

        let header = popover_header(
            theme,
            icon,
            true,
            "Bateria",
            battery.state.label(),
            strong(
                theme,
                format!("{}%", battery.percent),
                20.0,
                theme.text_primary(),
            ),
        );

        let color = if battery.charging {
            theme.success()
        } else if battery.percent <= 15 {
            theme.danger()
        } else {
            theme.accent()
        };
        let bar = progress_bar(theme, battery.percent as f32 / 100.0, color, 6.0);
        let graph = battery_graph(theme, history, graph_points);

        let mut details = column![].spacing(4);
        let time_label = if battery.charging {
            "Tempo para carregar"
        } else {
            "Tempo restante"
        };
        if let Some(value) = battery.time_label() {
            details = details.push(detail_row(theme, time_label, value));
        }
        if let Some(value) = battery.power_label() {
            details = details.push(detail_row(theme, "Potência", value));
        }
        if let Some(value) = battery.voltage_label() {
            details = details.push(detail_row(theme, "Tensão", value));
        }
        if let Some(value) = battery.capacity_label() {
            details = details.push(detail_row(theme, "Capacidade", value));
        }
        if let Some(value) = battery.health_percent() {
            details = details.push(detail_row(theme, "Saúde", format!("{value}%")));
        }
        if let Some(value) = battery.cycle_count {
            details = details.push(detail_row(theme, "Ciclos", value.to_string()));
        }
        if let Some(value) = &battery.technology {
            details = details.push(detail_row(theme, "Tecnologia", value.clone()));
        }
        if let Some(value) = battery.device_label() {
            details = details.push(detail_row(theme, "Dispositivo", value));
        }

        content = content
            .push(header)
            .push(bar)
            .push(graph)
            .push(subtle_card(theme, details));
    } else {
        content = content.push(
            column![
                strong(theme, "Bateria", 15.0, theme.text_primary()),
                text(
                    theme,
                    "Nenhuma bateria detectada neste computador.",
                    11.0,
                    theme.text_muted(),
                ),
            ]
            .spacing(2)
            .width(Length::Fill),
        );
    }

    content = content.push(power_profiles(theme, power, power_busy, power_error));

    let panel = panel(theme, content, Padding::from([14.0, 14.0])).width(Length::Fixed(360.0));
    let panel = mouse_area(panel).on_press(Message::Noop);

    let layer = container(panel)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::End)
        .align_y(Alignment::Start)
        .padding(Padding {
            top: top_bar_height + 8.0,
            right: 56.0 + (1.0 - appear) * 10.0,
            bottom: 0.0,
            left: 0.0,
        });

    mouse_area(layer).on_press(Message::CloseOverlays).into()
}

fn power_profiles<'a>(
    theme: &'a RdeTheme,
    power: Option<&'a PowerState>,
    busy: bool,
    error: Option<&'a str>,
) -> Element<'a, Message> {
    let mut body = column![].spacing(8).width(Length::Fill);
    body = body.push(
        row![
            section_label(theme, "PERFIL DE ENERGIA"),
            Space::new().width(Length::Fill),
            if busy {
                text(theme, "Aplicando…", 10.0, theme.accent())
            } else {
                text(theme, "", 10.0, theme.text_muted())
            },
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    );

    if let Some(power) = power
        && power.profiles_available
    {
        let mut buttons = row![].spacing(6).width(Length::Fill);
        for profile in &power.profiles {
            buttons = buttons.push(profile_button(
                theme,
                *profile,
                power.active_profile == Some(*profile),
                !busy,
            ));
        }
        body = body.push(buttons);
        if let Some(active) = power.active_profile {
            body = body.push(text(theme, active.description(), 10.5, theme.text_muted()));
        }
    } else if power.is_some() {
        body = body.push(text(
            theme,
            "Perfis indisponíveis: instale power-profiles-daemon (powerprofilesctl).",
            10.5,
            theme.text_muted(),
        ));
    } else {
        body = body.push(text(
            theme,
            "Carregando perfis de energia…",
            10.5,
            theme.text_muted(),
        ));
    }

    if let Some(error) = error {
        body = body.push(text(theme, error, 10.5, theme.danger()));
    }

    subtle_card(theme, body)
}

fn profile_button<'a>(
    theme: &'a RdeTheme,
    profile: PowerProfile,
    active: bool,
    enabled: bool,
) -> Element<'a, Message> {
    let foreground = if !enabled {
        alpha(theme.text_muted(), 0.6)
    } else if active {
        readable_on(theme.accent())
    } else {
        theme.text_primary()
    };
    let content = container(text(theme, profile.short_label(), 11.0, foreground))
        .width(Length::Fill)
        .padding(Padding::from([7.0, 4.0]))
        .center_x(Length::Fill);
    pressable(
        content,
        enabled.then_some(Message::SetPowerProfile(profile)),
        move |hover, press| {
            let background = if active {
                alpha(theme.accent(), 0.90 + 0.10 * hover)
            } else {
                alpha(theme.text_primary(), 0.05 + 0.05 * hover + 0.04 * press)
            };
            container::Style {
                background: Some(Background::Color(background)),
                text_color: Some(foreground),
                border: Border {
                    color: if active {
                        alpha(theme.accent(), 0.9)
                    } else {
                        alpha(theme.text_primary(), 0.10 + 0.06 * hover)
                    },
                    width: 1.0,
                    radius: 8.0.into(),
                },
                ..container::Style::default()
            }
        },
    )
}

fn battery_graph<'a>(
    theme: &'a RdeTheme,
    history: &'a BatteryHistory,
    points: &'a [BatterySample],
) -> Element<'a, Message> {
    let span = history
        .span_minutes()
        .map(format_minutes)
        .unwrap_or_else(|| "coletando…".to_string());

    let title = row![
        text(
            theme,
            "Desde o último carregamento",
            11.0,
            theme.text_muted()
        ),
        Space::new().width(Length::Fill),
        text(theme, span, 10.5, theme.text_muted()),
    ]
    .align_y(Alignment::Center);

    let chart: Element<'a, Message> = if points.is_empty() {
        container(text(
            theme,
            "O gráfico começa após a primeira amostra.",
            11.0,
            theme.text_muted(),
        ))
        .width(Length::Fill)
        .height(Length::Fixed(58.0))
        .center_x(Length::Fill)
        .center_y(Length::Fixed(58.0))
        .into()
    } else {
        let mut bars = row![]
            .spacing(1)
            .align_y(Alignment::End)
            .width(Length::Fill)
            .height(Length::Fixed(58.0));

        for point in points {
            let height = 3.0 + (point.percent as f32 / 100.0) * 53.0;
            let color = if point.charging {
                theme.success()
            } else {
                theme.accent()
            };
            bars = bars.push(
                container(Space::new())
                    .width(Length::FillPortion(1))
                    .height(Length::Fixed(height))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(alpha(color, 0.9))),
                        border: Border {
                            radius: 2.0.into(),
                            ..Border::default()
                        },
                        ..container::Style::default()
                    }),
            );
        }

        container(bars)
            .width(Length::Fill)
            .height(Length::Fixed(58.0))
            .padding(Padding::from([6.0, 7.0]))
            .style(move |_| container::Style {
                background: Some(Background::Color(alpha(theme.text_primary(), 0.04))),
                border: Border {
                    color: alpha(theme.text_primary(), 0.08),
                    width: 1.0,
                    radius: 9.0.into(),
                },
                ..container::Style::default()
            })
            .into()
    };

    let has_charge = history.samples.iter().any(|sample| sample.charging);
    let mut legend = row![
        legend_dot(theme.accent()),
        Space::new().width(5),
        text(theme, "Uso", 10.5, theme.text_muted()),
    ]
    .align_y(Alignment::Center);
    if has_charge {
        legend = legend
            .push(Space::new().width(12))
            .push(legend_dot(theme.success()))
            .push(Space::new().width(5))
            .push(text(theme, "Carga", 10.5, theme.text_muted()));
    }

    column![
        title,
        Space::new().height(6),
        chart,
        Space::new().height(6),
        legend
    ]
    .width(Length::Fill)
    .into()
}

fn detail_row<'a>(theme: &'a RdeTheme, label: &'a str, value: String) -> Element<'a, Message> {
    row![
        text(theme, label, 10.5, theme.text_muted()),
        Space::new().width(Length::Fill),
        strong(theme, value, 10.5, theme.text_secondary()),
    ]
    .align_y(Alignment::Center)
    .into()
}

fn legend_dot<'a>(color: iced::Color) -> Element<'a, Message> {
    container(Space::new())
        .width(Length::Fixed(6.0))
        .height(Length::Fixed(6.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(color)),
            border: Border {
                radius: 999.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

fn network_list<'a>(theme: &'a RdeTheme, wifi: &'a WifiState) -> Element<'a, Message> {
    let title = row![
        text(theme, "Redes disponíveis", 11.0, theme.text_muted()),
        Space::new().width(Length::Fill),
        icon_pill(
            theme,
            icons::rotate_cw().clone(),
            Some("Procurar novamente"),
            false,
            Message::WifiRefresh,
        ),
    ]
    .align_y(Alignment::Center);

    let list: Element<'a, Message> = if wifi.scanning {
        container(
            row![
                icons::icon(icons::rotate_cw().clone(), 13.0, theme.text_muted()),
                Space::new().width(7),
                text(theme, "Procurando redes…", 12.0, theme.text_muted()),
            ]
            .align_y(Alignment::Center),
        )
        .padding(Padding::from([12.0, 4.0]))
        .into()
    } else if wifi.networks.is_empty() {
        container(
            column![
                text(
                    theme,
                    "Nenhuma rede encontrada",
                    12.0,
                    theme.text_secondary()
                ),
                text(
                    theme,
                    "Clique em atualizar para procurar novamente.",
                    11.0,
                    theme.text_muted()
                ),
            ]
            .spacing(2),
        )
        .padding(Padding::from([10.0, 4.0]))
        .into()
    } else {
        let mut list = column![].spacing(2);
        for network in wifi.networks.iter().take(6) {
            list = list.push(network_row(theme, network));
        }
        list.into()
    };

    let disconnect: Element<'a, Message> = match (&wifi.connected, &wifi.interface) {
        (Some(_), Some(iface)) => row![
            Space::new().width(Length::Fill),
            text_button(
                theme,
                format!("Desconectar {iface}"),
                ButtonTone::Danger,
                Some(Message::WifiDisconnect),
            ),
        ]
        .padding(Padding::from([4.0, 2.0]))
        .into(),
        _ => Space::new().height(Length::Fixed(0.0)).into(),
    };

    column![title, Space::new().height(6), list, disconnect].into()
}

fn password_form<'a>(
    theme: &'a RdeTheme,
    ssid: &'a str,
    password: &'a str,
    busy: bool,
    error: Option<&'a str>,
) -> Element<'a, Message> {
    let input = text_input("Senha da rede", password)
        .id(WIFI_PASSWORD_ID)
        .font(ui_font(&theme.tokens))
        .secure(true)
        .size(style::INPUT_TEXT_SIZE)
        .line_height(style::INPUT_LINE_HEIGHT)
        .padding(style::INPUT_PADDING_COMPACT)
        .width(Length::Fill)
        .on_input(Message::WifiPasswordChanged)
        .on_submit(Message::WifiConnect)
        .style(style::text_input_status(theme, 9.0));

    let connect = text_button(
        theme,
        if busy { "Conectando…" } else { "Conectar" },
        ButtonTone::Primary,
        (!busy).then_some(Message::WifiConnect),
    );
    let cancel = text_button(
        theme,
        "Cancelar",
        ButtonTone::Ghost,
        Some(Message::WifiCancel),
    );

    let error_line: Element<'a, Message> = match error {
        Some(error) => text(theme, error, 11.0, theme.danger()),
        None => Space::new().height(Length::Fixed(0.0)).into(),
    };

    column![
        row![
            icons::icon(icons::lock().clone(), 13.0, theme.text_secondary()),
            Space::new().width(7),
            strong(theme, ssid, 12.5, theme.text_primary()),
        ]
        .align_y(Alignment::Center),
        Space::new().height(8),
        input,
        Space::new().height(4),
        error_line,
        Space::new().height(6),
        row![
            Space::new().width(Length::Fill),
            cancel,
            Space::new().width(6),
            connect
        ]
        .align_y(Alignment::Center),
    ]
    .into()
}

fn network_row<'a>(theme: &'a RdeTheme, network: &'a WifiNetwork) -> Element<'a, Message> {
    let signal_color = if network.signal >= 55 {
        theme.accent()
    } else {
        theme.text_secondary()
    };

    let name = row![
        text(theme, network.ssid.as_str(), 12.0, theme.text_primary()),
        Space::new().width(6),
        if network.secured {
            icons::icon(icons::lock().clone(), 10.0, theme.text_muted())
        } else {
            Space::new().width(Length::Fixed(0.0)).into()
        },
    ]
    .align_y(Alignment::Center);

    let details = if network.active {
        "Conectada".to_string()
    } else {
        format!(
            "{} · {}%",
            if network.secured {
                "Protegida"
            } else {
                "Aberta"
            },
            network.signal
        )
    };

    let content = row![
        signal_bars(theme, network.signal, signal_color),
        Space::new().width(9),
        column![name, text(theme, details, 10.5, theme.text_muted()),].spacing(1),
        Space::new().width(Length::Fill),
        if network.active {
            icons::icon(icons::check().clone(), 13.0, theme.accent())
        } else {
            Space::new().width(Length::Fixed(13.0)).into()
        },
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let active = network.active;
    let message = (!active).then(|| Message::WifiChoose {
        ssid: network.ssid.clone(),
        secured: network.secured,
    });

    let item = container(content)
        .width(Length::Fill)
        .padding(Padding::from([6.0, 7.0]));

    pressable(item, message, move |hover, press| {
        let background = if active {
            alpha(theme.accent(), 0.10 + hover * 0.06 + press * 0.04)
        } else {
            alpha(theme.text_primary(), 0.07 * hover + 0.05 * press)
        };
        container::Style {
            background: Some(Background::Color(background)),
            text_color: Some(theme.text_primary()),
            border: Border {
                radius: 9.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        }
    })
}

fn signal_bars<'a>(theme: &RdeTheme, signal: u8, color: iced::Color) -> Element<'a, Message> {
    let level = ((signal as f32 / 100.0) * 4.0).ceil().clamp(1.0, 4.0) as usize;
    let mut bars = row![].spacing(2).align_y(Alignment::End);

    for index in 0..4 {
        let height = 4.0 + index as f32 * 3.0;
        let bar_color = if index < level {
            color
        } else {
            alpha(theme.text_primary(), 0.18)
        };
        bars = bars.push(
            container(Space::new())
                .width(Length::Fixed(2.5))
                .height(Length::Fixed(height))
                .style(move |_| container::Style {
                    background: Some(Background::Color(bar_color)),
                    border: Border {
                        radius: 999.0.into(),
                        ..Border::default()
                    },
                    ..container::Style::default()
                }),
        );
    }

    container(bars)
        .height(Length::Fixed(14.0))
        .align_y(Alignment::End)
        .into()
}

fn notice<'a>(
    theme: &'a RdeTheme,
    icon: iced::widget::svg::Handle,
    title: &'a str,
    description: &'a str,
) -> Element<'a, Message> {
    container(
        row![
            icons::icon(icon, 16.0, theme.text_muted()),
            Space::new().width(9),
            column![
                text(theme, title, 12.0, theme.text_secondary()),
                text(theme, description, 11.0, theme.text_muted()),
            ]
            .spacing(2),
        ]
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([10.0, 11.0]))
    .style(move |_| container::Style {
        background: Some(Background::Color(alpha(theme.text_primary(), 0.04))),
        border: Border {
            color: alpha(theme.text_primary(), 0.08),
            width: 1.0,
            radius: 10.0.into(),
        },
        ..container::Style::default()
    })
    .into()
}

fn quick_button<'a>(theme: &'a RdeTheme, label: &'a str, message: Message) -> Element<'a, Message> {
    let content = container(text(theme, label, 11.0, theme.text_secondary()))
        .width(Length::FillPortion(1))
        .padding(Padding::from([5.0, 0.0]));

    pressable(content, Some(message), move |hover, press| {
        container::Style {
            background: Some(Background::Color(alpha(
                theme.text_primary(),
                0.05 + hover * 0.05 + press * 0.04,
            ))),
            text_color: Some(theme.text_primary()),
            border: Border {
                radius: 7.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        }
    })
}
