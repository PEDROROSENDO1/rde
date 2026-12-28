//! Diálogos informativos do shell (Sobre e Atalhos), o menu de energia e as
//! confirmações das ações do sistema.

use crate::system::HardwareStatus;
use crate::ui::{InfoPage, Message, PowerAction};
use iced::widget::svg;
use iced::widget::{Space, column, container, mouse_area, row};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};
use rde_platform::update::{UpdateInfo, UpdateProgress};
use rde_ui::icons;
use rde_ui::prelude::*;

pub fn view<'a>(theme: &'a RdeTheme, page: InfoPage, appear: f32) -> Element<'a, Message> {
    let appear = appear.clamp(0.0, 1.0);
    let content: Element<'a, Message> = match page {
        InfoPage::About => about(theme),
        InfoPage::Shortcuts => shortcuts(theme),
    };

    let card = container(
        column![
            header(theme, page),
            Space::new().height(14),
            content,
            Space::new().height(18),
            row![
                Space::new().width(Length::Fill),
                text_button(
                    theme,
                    "Fechar",
                    ButtonTone::Primary,
                    Some(Message::CloseOverlays)
                ),
            ]
            .align_y(Alignment::Center),
        ]
        .width(Length::Fill),
    )
    .width(Length::Fixed(430.0))
    .padding(Padding::from([20.0, 20.0]))
    .style(move |_| style::popover(theme));

    let card = mouse_area(card).on_press(Message::Noop);

    let center = container(card)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        // Sobe alguns pixels ao abrir; o scrim permanece parado.
        .padding(Padding {
            top: (1.0 - appear) * 32.0,
            right: 0.0,
            bottom: 0.0,
            left: 0.0,
        });

    mouse_area(scrim(center))
        .on_press(Message::CloseOverlays)
        .into()
}

/// Menu de energia ancorado na marca da headerbar.
///
/// Vive na superfície de overlay (e não num `dropdown_menu` da barra), porque
/// a superfície da headerbar tem a altura exata da barra e cortaria o menu.
pub fn power_menu<'a>(
    theme: &'a RdeTheme,
    hardware: &'a HardwareStatus,
    top_bar_height: f32,
    appear: f32,
) -> Element<'a, Message> {
    let appear = appear.clamp(0.0, 1.0);
    let mut items = column![].spacing(2).width(Length::Fill);

    items = items.push(power_item(
        theme,
        icons::lock().clone(),
        PowerAction::Lock,
    ));
    if hardware.power.suspend
        || hardware.power.hibernate
        || hardware.power.reboot
        || hardware.power.power_off
    {
        items = items.push(Space::new().height(4));
        items = items.push(menu_divider(theme));
        items = items.push(Space::new().height(4));
    }

    if hardware.power.suspend {
        items = items.push(power_item(
            theme,
            icons::moon().clone(),
            PowerAction::Suspend,
        ));
    }
    if hardware.power.hibernate {
        items = items.push(power_item(
            theme,
            icons::hibernate().clone(),
            PowerAction::Hibernate,
        ));
    }
    if (hardware.power.suspend || hardware.power.hibernate)
        && (hardware.power.reboot || hardware.power.power_off)
    {
        items = items.push(Space::new().height(4));
        items = items.push(menu_divider(theme));
        items = items.push(Space::new().height(4));
    }
    if hardware.power.reboot {
        items = items.push(power_item(
            theme,
            icons::rotate_cw().clone(),
            PowerAction::Reboot,
        ));
    }
    if hardware.power.power_off {
        items = items.push(power_item(
            theme,
            icons::download().clone(),
            PowerAction::UpdateAndPowerOff,
        ));
        items = items.push(power_item(
            theme,
            icons::power().clone(),
            PowerAction::PowerOff,
        ));
    }

    items = items.push(Space::new().height(4));
    items = items.push(menu_divider(theme));
    items = items.push(Space::new().height(4));
    items = items.push(action_item(
        theme,
        icons::settings().clone(),
        "Configurações",
        false,
        Message::LaunchSettings,
    ));
    items = items.push(action_item(
        theme,
        icons::terminal().clone(),
        "Atalhos de teclado",
        false,
        Message::ShowInfo(InfoPage::Shortcuts),
    ));
    items = items.push(action_item(
        theme,
        icons::rocket().clone(),
        "Sobre o RocketDesktop",
        false,
        Message::ShowInfo(InfoPage::About),
    ));

    let card = container(
        column![
            text(theme, "Energia", 10.5, theme.text_muted()),
            Space::new().height(6),
            items,
        ]
        .width(Length::Fill),
    )
    .width(Length::Fixed(224.0))
    .padding(Padding::from([8.0, 8.0]))
    .style(move |_| style::popover(theme));

    // O cartão absorve o clique; clicar fora fecha o menu.
    let card = mouse_area(card).on_press(Message::Noop);

    let layer = container(card)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Start)
        .align_y(Alignment::Start)
        .padding(Padding {
            // Só o cartão anima; o fundo que fecha o menu fica parado.
            top: top_bar_height + 6.0 + (1.0 - appear) * 10.0,
            right: 0.0,
            bottom: 0.0,
            left: 12.0,
        });

    mouse_area(layer).on_press(Message::CloseOverlays).into()
}

fn power_item<'a>(
    theme: &'a RdeTheme,
    icon: svg::Handle,
    action: PowerAction,
) -> Element<'a, Message> {
    let danger = matches!(action, PowerAction::PowerOff | PowerAction::UpdateAndPowerOff);
    action_item(theme, icon, action.title(), danger, Message::Power(action))
}

fn action_item<'a>(
    theme: &'a RdeTheme,
    icon: iced::widget::svg::Handle,
    label: &'a str,
    danger: bool,
    message: Message,
) -> Element<'a, Message> {
    menu_item(
        theme,
        MenuItemProps::new(label, Some(message))
            .icon(icon)
            .danger(danger)
            .height(34.0)
            .icon_size(15.0)
            .horizontal_padding(10.0),
    )
}

/// Notificação de atualização disponível com as opções Sim e Não.
pub fn update_prompt<'a>(
    theme: &'a RdeTheme,
    info: &'a UpdateInfo,
    appear: f32,
) -> Element<'a, Message> {
    let appear = appear.clamp(0.0, 1.0);
    let icon = container(icons::icon(
        icons::download().clone(),
        24.0,
        theme.accent(),
    ))
    .width(Length::Fixed(46.0))
    .height(Length::Fixed(46.0))
    .center_x(Length::Fixed(46.0))
    .center_y(Length::Fixed(46.0))
    .style(move |_| container::Style {
        background: Some(Background::Color(alpha(theme.accent(), 0.12))),
        border: Border {
            color: alpha(theme.accent(), 0.28),
            width: 1.0,
            radius: 14.0.into(),
        },
        ..container::Style::default()
    });

    let summary = info.summary_lines().join("\n");

    let card = container(
        column![
            row![
                icon,
                Space::new().width(14),
                column![
                    strong(theme, "Atualização disponível", 16.0, theme.text_primary()),
                    Space::new().height(3),
                    text(
                        theme,
                        "Uma nova versão do RocketDesktop está disponível.",
                        12.0,
                        theme.text_secondary()
                    ),
                ]
                .spacing(0)
                .width(Length::Fill),
            ]
            .align_y(Alignment::Center),
            Space::new().height(14),
            text(theme, summary, 11.5, theme.text_secondary()),
            Space::new().height(6),
            text(
                theme,
                "Deseja baixar e instalar a atualização agora? O computador será reiniciado ao final.",
                12.0,
                theme.text_primary()
            ),
            Space::new().height(18),
            row![
                Space::new().width(Length::Fill),
                text_button(
                    theme,
                    "Não",
                    ButtonTone::Ghost,
                    Some(Message::UpdatePromptResponse(false)),
                ),
                Space::new().width(8),
                text_button(
                    theme,
                    "Sim",
                    ButtonTone::Primary,
                    Some(Message::UpdatePromptResponse(true)),
                ),
            ]
            .align_y(Alignment::Center),
        ]
        .width(Length::Fill),
    )
    .width(Length::Fixed(450.0))
    .padding(Padding::from([20.0, 20.0]))
    .style(move |_| style::popover(theme));

    let card = mouse_area(card).on_press(Message::Noop);
    let center = container(card)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .padding(Padding {
            top: (1.0 - appear) * 32.0,
            right: 0.0,
            bottom: 0.0,
            left: 0.0,
        });

    mouse_area(scrim(center))
        .on_press(Message::UpdatePromptResponse(false))
        .into()
}

/// Tela preta exibida durante o download/instalação: texto com progresso,
/// tempo decorrido, spinner giratório e, quando disponível, barra de progresso.
pub fn updating_screen<'a>(
    theme: &'a RdeTheme,
    progress: &'a UpdateProgress,
) -> Element<'a, Message> {
    let text_block = text(theme, progress.screen_text(), 18.0, Color::WHITE);
    let mut content = column![]
        .align_x(Alignment::Center)
        .spacing(16)
        .max_width(720.0);
    if progress.stage.is_running() {
        let angle = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| (duration.as_secs_f64() % 1.1 / 1.1 * std::f64::consts::TAU) as f32)
            .unwrap_or(0.0);
        content = content.push(icons::icon_rotated(
            icons::spinner().clone(),
            48.0,
            Color::WHITE,
            angle,
        ));
    }
    content = content.push(text_block);
    if progress.stage.is_running()
        && let Some(percent) = progress.percent
    {
        content = content.push(
            container(progress_bar(theme, f32::from(percent) / 100.0, Color::WHITE, 6.0))
                .width(Length::Fixed(360.0)),
        );
    }
    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(Color::BLACK)),
            ..container::Style::default()
        })
        .into()
}

pub fn confirm_power<'a>(
    theme: &'a RdeTheme,
    action: PowerAction,
    appear: f32,
) -> Element<'a, Message> {
    let appear = appear.clamp(0.0, 1.0);
    let icon_handle = if matches!(action, PowerAction::UpdateAndPowerOff) {
        icons::download().clone()
    } else {
        icons::power().clone()
    };
    let icon = container(icons::icon(icon_handle, 24.0, theme.danger()))
        .width(Length::Fixed(46.0))
        .height(Length::Fixed(46.0))
        .center_x(Length::Fixed(46.0))
        .center_y(Length::Fixed(46.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(theme.danger(), 0.12))),
            border: Border {
                color: alpha(theme.danger(), 0.28),
                width: 1.0,
                radius: 14.0.into(),
            },
            ..container::Style::default()
        });

    let card = container(
        column![
            row![
                icon,
                Space::new().width(14),
                column![
                    strong(theme, action.title(), 16.0, theme.text_primary()),
                    Space::new().height(3),
                    text(theme, action.question(), 12.0, theme.text_secondary()),
                ]
                .spacing(0),
            ]
            .align_y(Alignment::Center),
            Space::new().height(18),
            row![
                Space::new().width(Length::Fill),
                text_button(
                    theme,
                    "Cancelar",
                    ButtonTone::Ghost,
                    Some(Message::CancelPower),
                ),
                Space::new().width(8),
                text_button(
                    theme,
                    action.confirm_label(),
                    ButtonTone::Danger,
                    Some(Message::ConfirmPower),
                ),
            ]
            .align_y(Alignment::Center),
        ]
        .width(Length::Fill),
    )
    .width(Length::Fixed(430.0))
    .padding(Padding::from([20.0, 20.0]))
    .style(move |_| style::popover(theme));

    let card = mouse_area(card).on_press(Message::Noop);

    let center = container(card)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        // Sobe alguns pixels ao abrir; o scrim permanece parado.
        .padding(Padding {
            top: (1.0 - appear) * 32.0,
            right: 0.0,
            bottom: 0.0,
            left: 0.0,
        });

    mouse_area(scrim(center))
        .on_press(Message::CancelPower)
        .into()
}

fn header<'a>(theme: &'a RdeTheme, page: InfoPage) -> Element<'a, Message> {
    row![
        strong(theme, page.title(), 15.0, theme.text_primary()),
        Space::new().width(Length::Fill),
        icon_pill(
            theme,
            icons::x().clone(),
            Some("Fechar"),
            false,
            Message::CloseOverlays,
        ),
    ]
    .align_y(Alignment::Center)
    .into()
}

fn about<'a>(theme: &'a RdeTheme) -> Element<'a, Message> {
    let badge = container(icons::icon(icons::rocket().clone(), 34.0, theme.accent()))
        .width(Length::Fixed(64.0))
        .height(Length::Fixed(64.0))
        .center_x(Length::Fixed(64.0))
        .center_y(Length::Fixed(64.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(theme.accent(), 0.12))),
            border: Border {
                color: alpha(theme.accent(), 0.28),
                width: 1.0,
                radius: 18.0.into(),
            },
            ..container::Style::default()
        });

    column![
        row![
            badge,
            Space::new().width(16),
            column![
                strong(theme, theme.tokens.name.as_str(), 19.0, theme.text_primary()),
                text(
                    theme,
                    "Um desktop leve, consistente e feito em Rust.",
                    12.0,
                    theme.text_secondary()
                ),
            ]
            .spacing(4),
        ]
        .align_y(Alignment::Center),
        Space::new().height(16),
        text(
            theme,
            "Shell, Launchpad, dock e Control Center compartilham o mesmo tema e os mesmos componentes.",
            12.0,
            theme.text_muted()
        ),
        Space::new().height(14),
        row![
            badge_pill(theme, "Rust"),
            badge_pill(theme, "Iced 0.14"),
            badge_pill(theme, "Wayland / X11"),
            Space::new().width(Length::Fill),
            text(
                theme,
                format!("v{}", env!("CARGO_PKG_VERSION")),
                11.0,
                theme.text_muted()
            ),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    ]
    .into()
}

fn shortcuts<'a>(theme: &'a RdeTheme) -> Element<'a, Message> {
    column![
        shortcut(
            theme,
            "Esc",
            "Fecha o Launchpad, o Control Center e os diálogos."
        ),
        shortcut(
            theme,
            "Enter",
            "Abre o primeiro resultado da busca do Launchpad."
        ),
        shortcut(
            theme,
            "Botão direito",
            "Fixa ou desafixa um aplicativo na dock."
        ),
        shortcut(
            theme,
            "Clique",
            "Abre um app na grade do Launchpad ou na dock."
        ),
    ]
    .spacing(9)
    .into()
}

fn shortcut<'a>(theme: &'a RdeTheme, keys: &'a str, description: &'a str) -> Element<'a, Message> {
    row![
        container(text(theme, keys, 11.0, theme.text_primary()))
            .padding(Padding::from([3.0, 8.0]))
            .style(move |_| container::Style {
                background: Some(Background::Color(alpha(theme.text_primary(), 0.08))),
                border: Border {
                    color: alpha(theme.text_primary(), 0.14),
                    width: 1.0,
                    radius: 6.0.into(),
                },
                ..container::Style::default()
            }),
        Space::new().width(10),
        text(theme, description, 12.0, theme.text_secondary()),
    ]
    .align_y(Alignment::Center)
    .into()
}

fn badge_pill<'a>(theme: &'a RdeTheme, label: &'a str) -> Element<'a, Message> {
    container(text(theme, label, 10.5, theme.text_secondary()))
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
