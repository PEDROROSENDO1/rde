//! Views do gerenciador de tarefas do RocketDesktop.
//!
//! Toda a aparência vem do design system (`rde-ui`): `header_bar` CSD,
//! `sidebar`, `panel`, `pressable`, `text_button`, `icon_button`, `badge` e os
//! tokens de `RdeTheme`. As funções aqui são puras sobre [`TasksApp`].

pub mod common;
mod content;
mod modals;
mod sidebar;
mod toast;

use crate::app::{Message, TasksApp};
use crate::sys::{elide, format_uptime};
use iced::widget::{column, container, row, stack};
use iced::{Alignment, Background, Element, Length, Padding};
use rde_ui::icons;
use rde_ui::prelude::*;
use std::borrow::Cow;

pub fn view(app: &TasksApp) -> Element<'_, Message> {
    let theme = &app.theme;

    // CSD: barra de título própria no topo; o breadcrumb e os botões de
    // pausar/atualizar ficam no slot central da HeaderBar.
    let header = header_bar(
        theme,
        HeaderBarProps {
            title: Cow::Borrowed("Tarefas — RocketDesktop"),
            icon: Some(icons::activity().clone()),
            content: Some(toolbar(theme, app)),
            focused: app.window_focused,
            on_drag: Message::HeaderBar(HeaderBarAction::Drag),
            on_minimize: Message::HeaderBar(HeaderBarAction::Minimize),
            on_toggle_maximize: Message::HeaderBar(HeaderBarAction::ToggleMaximize),
            on_close: Message::HeaderBar(HeaderBarAction::Close),
        },
    );

    let main_content = container(content::view(theme, app))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(color_rgba(
                theme.tokens.surfaces.window_bg_rgba,
            ))),
            text_color: Some(theme.text_primary()),
            ..container::Style::default()
        });

    let body = row![sidebar::view(theme, app), main_content]
        .width(Length::Fill)
        .height(Length::Fill);

    let footer = container(status_bar(theme, app))
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(color_rgba(
                theme.tokens.surfaces.window_bg_rgba,
            ))),
            text_color: Some(theme.text_primary()),
            ..container::Style::default()
        });

    let base: Element<'_, Message> = column![header, body, footer]
        .width(Length::Fill)
        .height(Length::Fill)
        .into();

    if let Some(overlay) = modals::view(theme, app) {
        return stack([base, overlay]).into();
    }
    if let Some(toast) = toast::view(theme, app) {
        return stack([base, toast]).into();
    }
    base
}

fn tab_info(tab: crate::app::Tab) -> (&'static iced::widget::svg::Handle, &'static str) {
    use crate::app::Tab;
    match tab {
        Tab::Processes => (icons::activity(), "Processos"),
        Tab::Performance => (icons::cpu(), "Desempenho"),
        Tab::Autostart => (icons::grid_apps(), "Apps de Inicialização"),
        Tab::Services => (icons::server(), "Serviços systemd"),
        Tab::About => (icons::rocket(), "Sobre"),
    }
}

fn toolbar<'a>(theme: &'a RdeTheme, app: &'a TasksApp) -> Element<'a, Message> {
    let (tab_icon, tab_label) = tab_info(app.active_tab);

    let crumb = row![
        icons::icon(tab_icon.clone(), 13.0, theme.text_muted()),
        text(theme, "Sistema", 12.0, theme.text_secondary()),
        icons::icon(icons::chevron_right().clone(), 12.0, theme.text_muted()),
        strong(theme, tab_label, 12.0, theme.text_primary()),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let show_pause = matches!(
        app.active_tab,
        crate::app::Tab::Processes | crate::app::Tab::Performance
    );
    let mut actions = row![].spacing(4).align_y(Alignment::Center);
    if show_pause {
        actions = actions.push(icon_button(
            theme,
            if app.paused {
                icons::play().clone()
            } else {
                icons::pause().clone()
            },
            Some(if app.paused {
                "Retomar atualização automática"
            } else {
                "Pausar atualização automática"
            }),
            app.paused,
            Some(Message::TogglePaused),
            28.0,
        ));
    }
    actions = actions.push(icon_button(
        theme,
        icons::refresh().clone(),
        Some("Atualizar agora (F5)"),
        false,
        Some(Message::RefreshNow),
        28.0,
    ));

    container(
        row![crumb, iced::widget::Space::new().width(Length::Fill), actions]
            .align_y(Alignment::Center)
            .padding(Padding::from([0.0, 6.0])),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .align_y(Alignment::Center)
    .into()
}

fn status_bar<'a>(theme: &'a RdeTheme, app: &'a TasksApp) -> Element<'a, Message> {
    use crate::app::Tab;

    let mut left = row![].spacing(16).align_y(Alignment::Center);
    let mut right = row![].spacing(16).align_y(Alignment::Center);

    match app.active_tab {
        Tab::Processes => {
            let total = app.processes.len();
            let visible = app.visible_processes().len();
            left = left
                .push(chip(
                    theme,
                    icons::activity().clone(),
                    if app.has_sample {
                        format!("{visible} de {total} processos")
                    } else {
                        "Lendo /proc…".to_string()
                    },
                ))
                .push(chip(
                    theme,
                    icons::cpu().clone(),
                    format!("CPU {:.1}%", app.stats.cpu_pct),
                ))
                .push(chip(
                    theme,
                    icons::sliders().clone(),
                    format!("RAM {:.1}%", app.stats.mem_pct()),
                ));
            right = right.push(chip(
                theme,
                icons::info().clone(),
                if app.paused {
                    "Atualização pausada".to_string()
                } else {
                    "Atualizando a cada 1 s".to_string()
                },
            ));
        }
        Tab::Performance => {
            left = left
                .push(chip(
                    theme,
                    icons::cpu().clone(),
                    format!("{} núcleos", app.stats.cpu_cores()),
                ))
                .push(chip(
                    theme,
                    icons::hard_drive().clone(),
                    format!("Swap {:.1}%", app.stats.swap_pct()),
                ));
            right = right.push(chip(
                theme,
                icons::refresh().clone(),
                format!("Uptime {}", format_uptime(app.stats.uptime_secs)),
            ));
        }
        Tab::Autostart => {
            let enabled = app
                .autostart_entries
                .iter()
                .filter(|entry| entry.enabled)
                .count();
            left = left
                .push(chip(
                    theme,
                    icons::grid_apps().clone(),
                    format!("{} entradas", app.autostart_entries.len()),
                ))
                .push(chip(
                    theme,
                    icons::check().clone(),
                    format!("{enabled} ativas"),
                ));
            right = right.push(chip(
                theme,
                icons::folder().clone(),
                "XDG Autostart · systemd".to_string(),
            ));
        }
        Tab::Services => {
            let active = app.services.iter().filter(|svc| svc.is_active()).count();
            let failed = app.services.iter().filter(|svc| svc.is_failed()).count();
            left = left
                .push(chip(
                    theme,
                    icons::server().clone(),
                    format!("{} unidades", app.services.len()),
                ))
                .push(chip(
                    theme,
                    icons::play().clone(),
                    format!("{active} ativas"),
                ));
            if failed > 0 {
                left = left.push(chip(
                    theme,
                    icons::warning().clone(),
                    format!("{failed} com falha"),
                ));
            }
            right = right.push(chip(
                theme,
                icons::shield().clone(),
                format!("Escopo: {}", app.service_scope.label()),
            ));
        }
        Tab::About => {
            left = left.push(chip(
                theme,
                icons::rocket().clone(),
                "Gerenciador de Tarefas do RocketDesktop".to_string(),
            ));
            right = right.push(chip(
                theme,
                icons::cpu().clone(),
                elide(&app.stats.cpu_model, 44),
            ));
        }
    }

    let bar = container(
        row![left, iced::widget::Space::new().width(Length::Fill), right]
            .align_y(Alignment::Center)
            .padding(Padding::from([0.0, 14.0])),
    )
    .width(Length::Fill)
    .height(Length::Fixed(28.0))
    .align_y(Alignment::Center)
    .style(move |_| container::Style {
        background: Some(Background::Color(alpha(theme.text_primary(), 0.02))),
        ..container::Style::default()
    });

    column![common::hairline(theme), bar]
        .width(Length::Fill)
        .height(Length::Fixed(29.0))
        .into()
}

fn chip<'a>(
    theme: &'a RdeTheme,
    icon: iced::widget::svg::Handle,
    label: impl iced::widget::text::IntoFragment<'a>,
) -> Element<'a, Message> {
    row![
        icons::icon(icon, 13.0, theme.text_muted()),
        text(theme, label, 11.0, theme.text_muted()),
    ]
    .spacing(5)
    .align_y(Alignment::Center)
    .into()
}
