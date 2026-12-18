//! Control Center: ajustes rápidos do sistema.
//!
//! O painel é organizado em seções curtas — rede/som, dispositivos e atalhos —
//! com tipografia hierárquica e controles de altura uniforme. Tudo é desenhado
//! em cartões sobre a mesma superfície de overlay da headerbar.

use crate::system::HardwareStatus;
use crate::system::network::WifiState;
use crate::ui::Message;
use iced::widget::{Space, column, container, mouse_area, row};
use iced::{Alignment, Background, Border, Element, Length, Padding};
use rde_core::{ThemeMode, TopBarConfig};
use rde_ui::icons;
use rde_ui::prelude::*;

const PANEL_WIDTH: f32 = 380.0;

pub fn view<'a>(
    theme: &'a RdeTheme,
    hardware: &'a HardwareStatus,
    wifi: &'a WifiState,
    config: &TopBarConfig,
    mode: ThemeMode,
    top_bar_height: f32,
    appear: f32,
) -> Element<'a, Message> {
    let appear = appear.clamp(0.0, 1.0);
    let mut content = column![header(theme, mode)].spacing(12).width(Length::Fill);

    // -- Rede e som ---------------------------------------------------------
    let mut toggles = column![].width(Length::Fill);
    let mut has_toggles = false;

    if hardware.wifi_supported {
        toggles = toggles.push(toggle_row(
            theme,
            icons::wifi().clone(),
            "Wi-Fi",
            wifi_subtitle(wifi),
            wifi.enabled,
            Message::ToggleWifi,
        ));
        has_toggles = true;
    }

    if config.show_volume {
        let icon = if hardware.muted {
            icons::volume_mute().clone()
        } else if hardware.volume < 35 {
            icons::volume_low().clone()
        } else {
            icons::volume_high().clone()
        };
        if has_toggles {
            toggles = toggles.push(menu_divider(theme));
        }
        toggles = toggles.push(toggle_row(
            theme,
            icon,
            "Som",
            if hardware.muted {
                "Mudo".to_string()
            } else {
                format!("{}%", hardware.volume)
            },
            !hardware.muted,
            Message::ToggleMute,
        ));
        has_toggles = true;
    }

    if has_toggles {
        content = content.push(
            column![
                section_label(theme, "REDE E SOM"),
                subtle_card(theme, toggles),
            ]
            .spacing(6)
            .width(Length::Fill),
        );
    }

    // -- Dispositivos -------------------------------------------------------
    let mut devices = column![].spacing(10).width(Length::Fill);
    let mut has_devices = false;

    if config.show_volume {
        devices = devices.push(volume_card(theme, hardware));
        devices = devices.push(mic_card(theme, hardware));
        has_devices = true;
    }

    if hardware.brightness_supported {
        devices = devices.push(brightness_card(theme, hardware));
        has_devices = true;
    }

    if config.show_battery
        && let Some(battery) = &hardware.battery
    {
        devices = devices.push(battery_card(theme, battery));
        has_devices = true;
    }

    if has_devices {
        content = content.push(
            column![section_label(theme, "DISPOSITIVOS"), devices,]
                .spacing(6)
                .width(Length::Fill),
        );
    }

    // -- Atalhos ------------------------------------------------------------
    content = content.push(
        row![
            wide_action_button(
                theme,
                icons::grid_apps().clone(),
                "Aplicativos",
                Message::OpenLauncher,
            ),
            wide_action_button(
                theme,
                icons::settings().clone(),
                "Configurações",
                Message::LaunchSettings,
            ),
        ]
        .spacing(8)
        .width(Length::Fill),
    );

    let panel =
        panel(theme, content, Padding::from([16.0, 16.0])).width(Length::Fixed(PANEL_WIDTH));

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
            strong(theme, "Central de controle", 13.0, theme.text_primary()),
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
        .padding(Padding::from([3.0, 8.0]))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(theme.text_primary(), 0.06))),
            border: Border {
                color: alpha(theme.text_primary(), 0.10),
                width: 1.0,
                radius: 999.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

fn wifi_subtitle(wifi: &WifiState) -> String {
    if !wifi.available {
        "Indisponível".to_string()
    } else if !wifi.enabled {
        "Desativado".to_string()
    } else if let Some(ssid) = &wifi.connected {
        ssid.clone()
    } else {
        "Sem conexão".to_string()
    }
}

fn toggle_row<'a>(
    theme: &'a RdeTheme,
    icon: iced::widget::svg::Handle,
    title: &'a str,
    subtitle: String,
    active: bool,
    message: Message,
) -> Element<'a, Message> {
    let content = row![
        icon_badge(theme, icon, active, 32.0),
        Space::new().width(10),
        column![
            strong(theme, title, 12.0, theme.text_primary()),
            text(theme, subtitle, 10.5, theme.text_muted()),
        ]
        .spacing(1),
        Space::new().width(Length::Fill),
        toggle_switch(theme, active),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let item = container(button_align(content, Alignment::Start))
        .width(Length::Fill)
        .height(Length::Fixed(48.0))
        .padding(Padding::from([0.0, 4.0]));

    pressable(item, Some(message), move |hover, press| container::Style {
        background: Some(Background::Color(alpha(
            theme.text_primary(),
            0.05 * hover + 0.04 * press,
        ))),
        text_color: Some(theme.text_primary()),
        border: Border {
            radius: theme.radius_button().into(),
            ..Border::default()
        },
        ..container::Style::default()
    })
}

fn volume_card<'a>(theme: &'a RdeTheme, hardware: &'a HardwareStatus) -> Element<'a, Message> {
    let icon = if hardware.muted {
        icons::volume_mute().clone()
    } else if hardware.volume < 35 {
        icons::volume_low().clone()
    } else {
        icons::volume_high().clone()
    };

    subtle_card(
        theme,
        column![
            slider_header(
                theme,
                icon,
                "Volume",
                if hardware.muted {
                    "Mudo".to_string()
                } else {
                    format!("{}%", hardware.volume)
                },
            ),
            Space::new().height(8),
            level_slider(
                theme,
                hardware.volume,
                150,
                Message::VolumeSet,
                Message::VolumeApply,
            ),
        ]
        .width(Length::Fill),
    )
}

fn mic_card<'a>(theme: &'a RdeTheme, hardware: &'a HardwareStatus) -> Element<'a, Message> {
    let value = if hardware.mic_muted {
        "Mudo".to_string()
    } else {
        format!("{}%", hardware.mic_volume)
    };

    subtle_card(
        theme,
        column![
            slider_header(theme, icons::mic().clone(), "Microfone", value,),
            Space::new().height(8),
            row![
                icon_pill(
                    theme,
                    icons::mic().clone(),
                    Some(if hardware.mic_muted {
                        "Ativar microfone"
                    } else {
                        "Silenciar microfone"
                    }),
                    hardware.mic_muted,
                    Message::ToggleMicMute,
                ),
                Space::new().width(8),
                icon_pill(
                    theme,
                    icons::volume_low().clone(),
                    Some("Diminuir microfone (-5%)"),
                    false,
                    Message::MicVolumeStep(-5),
                ),
                Space::new().width(4),
                level_slider(
                    theme,
                    hardware.mic_volume,
                    150,
                    Message::MicVolumeSet,
                    Message::MicVolumeApply,
                ),
                Space::new().width(4),
                icon_pill(
                    theme,
                    icons::volume_high().clone(),
                    Some("Aumentar microfone (+5%)"),
                    false,
                    Message::MicVolumeStep(5),
                ),
            ]
            .align_y(Alignment::Center),
        ]
        .width(Length::Fill),
    )
}

fn brightness_card<'a>(theme: &'a RdeTheme, hardware: &'a HardwareStatus) -> Element<'a, Message> {
    subtle_card(
        theme,
        column![
            slider_header(
                theme,
                icons::sun().clone(),
                "Brilho",
                format!("{}%", hardware.brightness),
            ),
            Space::new().height(8),
            level_slider(
                theme,
                hardware.brightness,
                100,
                Message::BrightnessSet,
                Message::BrightnessApply,
            ),
        ]
        .width(Length::Fill),
    )
}

fn battery_card<'a>(
    theme: &'a RdeTheme,
    battery: &crate::system::battery::BatteryStatus,
) -> Element<'a, Message> {
    let icon = if battery.charging {
        icons::battery_charging().clone()
    } else {
        icons::battery().clone()
    };

    subtle_card(
        theme,
        column![
            row![
                icon_badge(theme, icon, battery.charging, 30.0),
                Space::new().width(10),
                column![
                    strong(theme, "Bateria", 12.0, theme.text_primary()),
                    text(
                        theme,
                        if battery.charging {
                            "Carregando"
                        } else {
                            "Na bateria"
                        },
                        10.5,
                        theme.text_muted(),
                    ),
                ]
                .spacing(1),
                Space::new().width(Length::Fill),
                strong(
                    theme,
                    format!("{}%", battery.percent),
                    12.5,
                    theme.text_primary()
                ),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
            Space::new().height(10),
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
        .width(Length::Fill),
    )
}

fn slider_header<'a>(
    theme: &'a RdeTheme,
    icon: iced::widget::svg::Handle,
    label: &'a str,
    value: String,
) -> Element<'a, Message> {
    row![
        icons::icon(icon, 14.0, theme.text_secondary()),
        Space::new().width(7),
        text(theme, label, 11.5, theme.text_muted()),
        Space::new().width(Length::Fill),
        strong(theme, value, 11.5, theme.text_secondary()),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}
