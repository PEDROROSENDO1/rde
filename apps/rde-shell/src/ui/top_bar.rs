//! Headerbar do RocketDesktop.
//!
//! Estrutura (esquerda → direita):
//! - marca (foguete, abre o menu de energia) + nome do app em foco (apenas
//!   texto informativo, sem menu) + menus tradicionais (Arquivo, Editar,
//!   Exibir, Ajuda);
//! - relógio centralizado;
//! - status do sistema (Wi-Fi, volume, bateria) + Control Center.
//!
//! O popup dos menus tradicionais vive na superfície de overlay (ou no stack do
//! preview), posicionado pela mesma geometria fixa dos rótulos. Passar por
//! outro rótulo troca de menu; sair da barra/popup agenda o fechamento.
//! `FillPortion(1)` nas pontas mantém o relógio no centro.

use crate::ui::{MenuBar, Message, TopBarView, menu_bar, popups};
use iced::widget::{Space, column, container, mouse_area, row};
use iced::{Alignment, Background, Border, Element, Length, Padding};
use iced_shadcn::{PopoverProps, PopoverSize, popover};
use rde_core::TopBarConfig;
use rde_ui::icons;
use rde_ui::prelude::*;

const SIDE_PADDING: f32 = menu_bar::SIDE_PADDING;

pub fn view<'a>(
    theme: &'a RdeTheme,
    data: &TopBarView<'a>,
    config: &TopBarConfig,
) -> Element<'a, Message> {
    let bar = row![
        left_group(theme, data),
        center_group(theme, data, config),
        right_group(theme, data, config),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .height(Length::Fill);

    // Entrar/sair da barra alimenta o fechamento por hover dos menus.
    let bar = mouse_area(bar)
        .on_enter(Message::MenuBarHover)
        .on_exit(Message::MenuBarLeave);

    let hairline = container(Space::new())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(iced::Background::Color(theme.border())),
            ..container::Style::default()
        });

    container(column![
        container(bar)
            .padding(Padding::from([0.0, SIDE_PADDING]))
            .width(Length::Fill)
            .height(Length::Fill),
        hairline
    ])
    .width(Length::Fill)
    .height(Length::Fixed(config.height))
    .style(move |_| style::top_bar(theme))
    .into()
}

fn left_group<'a>(theme: &'a RdeTheme, data: &TopBarView<'a>) -> Element<'a, Message> {
    let app = menu_bar::app_label(data.active_app);

    let mark = container(icons::icon(icons::rocket().clone(), 13.0, theme.accent()))
        .width(Length::Fixed(menu_bar::MARK_WIDTH))
        .height(Length::Fixed(menu_bar::MARK_WIDTH))
        .center_x(Length::Fixed(menu_bar::MARK_WIDTH))
        .center_y(Length::Fixed(menu_bar::MARK_WIDTH));

    let mark = pressable(mark, Some(Message::TogglePowerMenu), move |hover, press| {
        container::Style {
            background: Some(Background::Color(alpha(
                theme.accent(),
                0.14 + hover * 0.10 + press * 0.06,
            ))),
            text_color: Some(theme.text_primary()),
            border: Border {
                color: alpha(theme.accent(), 0.22),
                width: 1.0,
                radius: 6.0.into(),
            },
            ..container::Style::default()
        }
    });

    // Apenas exibe o nome do app focado; sem botão, chevron ou menu.
    let name = strong(theme, app, menu_bar::NAME_FONT_SIZE, theme.text_primary());

    let mut group = row![mark, Space::new().width(menu_bar::MARK_GAP), name]
        .align_y(Alignment::Center)
        .spacing(0);

    // Menus tradicionais (Arquivo, Editar…): só com um app em foco. O rótulo
    // abre o menu na superfície de overlay; passar por outro rótulo com um
    // menu aberto troca para ele.
    if data.active_app.is_some() {
        group = group.push(Space::new().width(menu_bar::NAME_GAP));

        let mut menus = row![].align_y(Alignment::Center).spacing(0);
        for menu in MenuBar::ALL {
            let active = data.menu_bar_open == Some(menu);
            let label = container(text(theme, menu.label(), 12.0, theme.text_primary()))
                .width(Length::Fixed(
                    menu_bar::label_width(menu) - 2.0 * menu_bar::LABEL_PADDING,
                ))
                .align_y(Alignment::Center);
            let button = bar_content_button(
                theme,
                label,
                active,
                Some(Message::MenuBarOpen(menu)),
                menu_bar::LABEL_PADDING,
            );
            menus = menus.push(mouse_area(button).on_enter(Message::MenuBarEnter(menu)));
        }
        group = group.push(menus);
    }

    container(group)
        .width(Length::FillPortion(1))
        .align_x(Alignment::Start)
        .align_y(Alignment::Center)
        .into()
}

fn center_group<'a>(
    theme: &'a RdeTheme,
    data: &TopBarView<'a>,
    config: &TopBarConfig,
) -> Element<'a, Message> {
    let content: Element<'a, Message> = if config.show_clock {
        bar_content_button(
            theme,
            strong(theme, data.clock, 13.0, theme.text_primary()),
            data.calendar_open,
            Some(Message::ToggleCalendar),
            11.0,
        )
    } else {
        Space::new().into()
    };

    container(content)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
}

fn right_group<'a>(
    theme: &'a RdeTheme,
    data: &TopBarView<'a>,
    config: &TopBarConfig,
) -> Element<'a, Message> {
    let mut group = row![].align_y(Alignment::Center).spacing(2);

    if config.show_network && data.hardware.wifi_supported {
        if data.layer_shell {
            let connected = if data.wifi.available {
                data.wifi.enabled && data.wifi.connected.is_some()
            } else {
                data.hardware.network.connected
            };
            let icon = if connected {
                icons::wifi().clone()
            } else {
                icons::wifi_off().clone()
            };
            group = group.push(icon_pill(
                theme,
                icon,
                None,
                false,
                Message::ToggleControlCenter,
            ));
        } else {
            group = group.push(wifi_pill(theme, data));
        }
    }

    if config.show_volume {
        if data.layer_shell {
            let icon = if data.hardware.muted {
                icons::volume_mute().clone()
            } else if data.hardware.volume < 35 {
                icons::volume_low().clone()
            } else {
                icons::volume_high().clone()
            };
            group = group.push(icon_pill(
                theme,
                icon,
                None,
                data.hardware.muted,
                Message::ToggleControlCenter,
            ));
        } else {
            group = group.push(volume_pill(theme, data));
        }
    }

    if config.show_battery
        && let Some(battery) = &data.hardware.battery
    {
        let icon = if battery.charging {
            icons::battery_charging()
        } else {
            icons::battery()
        };
        group = group.push(status_pill(
            theme,
            icon.clone(),
            format!("{}%", battery.percent),
            Some(Message::ToggleBattery),
        ));
    }

    if data.clipboard_visible {
        group = group.push(icon_pill(
            theme,
            icons::clipboard().clone(),
            Some("Histórico da área de transferência"),
            data.clipboard_open,
            Message::ToggleClipboardHistory,
        ));
    }

    if data.recording || data.recording_starting {
        group = group.push(recording_pill(theme, data.recording));
    }

    if data.screenshot_pending {
        group = group.push(capturing_pill(theme));
    }

    if data.autoclick_visible {
        let label = if data.autoclick_active {
            "AutoClick (ativo)"
        } else {
            "AutoClick"
        };
        group = group.push(icon_pill(
            theme,
            icons::mouse_pointer_click().clone(),
            Some(label),
            data.autoclick_open || data.autoclick_active,
            Message::ToggleAutoClick,
        ));
    }

    group = group.push(divider(theme));
    group = group.push(icon_pill(
        theme,
        icons::sliders().clone(),
        (!data.control_center_open).then_some("Central de controle"),
        data.control_center_open,
        Message::ToggleControlCenter,
    ));

    container(group)
        .width(Length::FillPortion(1))
        .align_x(Alignment::End)
        .align_y(Alignment::Center)
        .into()
}

fn recording_pill<'a>(theme: &'a RdeTheme, active: bool) -> Element<'a, Message> {
    let foreground = if active {
        theme.danger()
    } else {
        alpha(theme.danger(), 0.72)
    };
    let dot = container(Space::new())
        .width(Length::Fixed(7.0))
        .height(Length::Fixed(7.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(if active {
                theme.danger()
            } else {
                alpha(theme.danger(), 0.55)
            })),
            border: Border {
                radius: 999.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        });
    let content = row![
        dot,
        Space::new().width(5),
        strong(theme, if active { "REC" } else { "REC…" }, 10.5, foreground),
    ]
    .align_y(Alignment::Center);

    let pill = container(content)
        .height(Length::Fixed(BAR_CONTROL_HEIGHT))
        .padding(Padding::from([0.0, 9.0]))
        .align_y(Alignment::Center);

    pressable(pill, Some(Message::ToggleRecording), move |hover, press| {
        container::Style {
            background: Some(Background::Color(alpha(
                theme.danger(),
                0.13 + 0.07 * hover + 0.05 * press,
            ))),
            text_color: Some(foreground),
            border: Border {
                color: alpha(theme.danger(), 0.30 + 0.15 * hover),
                width: 1.0,
                radius: 8.0.into(),
            },
            ..container::Style::default()
        }
    })
}

fn capturing_pill<'a>(theme: &'a RdeTheme) -> Element<'a, Message> {
    let content = row![
        icons::icon(icons::image().clone(), 13.0, theme.accent()),
        Space::new().width(5),
        text(theme, "Capturando…", 10.5, theme.accent()),
    ]
    .align_y(Alignment::Center);

    let pill = container(content)
        .height(Length::Fixed(BAR_CONTROL_HEIGHT))
        .padding(Padding::from([0.0, 9.0]))
        .align_y(Alignment::Center);

    pressable(pill, Some(Message::TakeScreenshot), move |hover, press| {
        container::Style {
            background: Some(Background::Color(alpha(
                theme.accent(),
                0.13 + 0.05 * hover + 0.04 * press,
            ))),
            text_color: Some(theme.accent()),
            border: Border {
                color: alpha(theme.accent(), 0.32 + 0.12 * hover),
                width: 1.0,
                radius: 8.0.into(),
            },
            ..container::Style::default()
        }
    })
}

fn wifi_pill<'a>(theme: &'a RdeTheme, data: &TopBarView<'a>) -> Element<'a, Message> {
    let wifi = data.wifi;

    let connected = if wifi.available {
        wifi.enabled && wifi.connected.is_some()
    } else {
        data.hardware.network.connected
    };

    let icon = if connected {
        icons::wifi().clone()
    } else {
        icons::wifi_off().clone()
    };

    let trigger = icon_pill(theme, icon, None, false, Message::WifiRefresh);
    let content = popups::wifi(theme, data.wifi, data.wifi_selected, data.wifi_password);

    popover(
        trigger,
        content,
        PopoverProps::new()
            .size(PopoverSize::Size1)
            .max_width(360)
            .offset(8.0),
        theme.shadcn(),
    )
    .into()
}

fn volume_pill<'a>(theme: &'a RdeTheme, data: &TopBarView<'a>) -> Element<'a, Message> {
    let icon = if data.hardware.muted {
        icons::volume_mute()
    } else if data.hardware.volume < 35 {
        icons::volume_low()
    } else {
        icons::volume_high()
    };

    let trigger = icon_pill(
        theme,
        icon.clone(),
        None,
        data.hardware.muted,
        Message::Noop,
    );
    let content = popups::volume(theme, data.hardware);

    popover(
        trigger,
        content,
        PopoverProps::new()
            .size(PopoverSize::Size1)
            .max_width(360)
            .offset(8.0),
        theme.shadcn(),
    )
    .into()
}
