//! Aba Sobre do gerenciador de tarefas.

use crate::app::{Message, TasksApp};
use crate::sys::format_uptime;
use crate::view::common::{hairline, icon_tile, section_title};
use iced::widget::{Space, column, container, row, scrollable};
use iced::{Alignment, Element, Length, Padding};
use rde_ui::icons;
use rde_ui::prelude::*;

pub fn view<'a>(theme: &'a RdeTheme, app: &'a TasksApp) -> Element<'a, Message> {
    let stats = &app.stats;

    let hero = row![
        icon_tile(theme, icons::activity().clone(), theme.accent(), 44.0),
        column![
            strong(
                theme,
                "Gerenciador de Tarefas · RocketDesktop",
                14.0,
                theme.text_primary(),
            ),
            text(
                theme,
                format!(
                    "Versão {} · Monitor de processos, desempenho, inicialização e serviços systemd",
                    env!("CARGO_PKG_VERSION")
                ),
                11.5,
                theme.text_secondary(),
            ),
        ]
        .spacing(2),
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    let note = text(
        theme,
        "Leitura direta de /proc, statvfs e D-Bus via systemctl, com tarefas bloqueantes executadas fora da thread da interface. Apps de inicialização seguem o padrão XDG Autostart e aparecem como unidades geradas pelo systemd --user.",
        11.5,
        theme.text_secondary(),
    );

    let hostname = if stats.hostname.is_empty() {
        "—".to_string()
    } else {
        stats.hostname.clone()
    };
    let kernel = if stats.kernel.is_empty() {
        "—".to_string()
    } else {
        stats.kernel.clone()
    };
    let cpu_model = if stats.cpu_model.is_empty() {
        "—".to_string()
    } else {
        stats.cpu_model.clone()
    };

    let body = column![
        Space::new().height(Length::Fixed(14.0)),
        padded(
            theme,
            section_title(
                theme,
                "Sobre o RocketDesktop",
                "Informações desta build e do ambiente em execução.",
            ),
        ),
        padded(
            theme,
            container(hero)
                .padding(Padding::from(14.0))
                .width(Length::Fill)
                .style(move |_| style::card(theme)),
        ),
        hairline(theme),
        setting_row(
            theme,
            "Versão",
            "Versão atual do aplicativo",
            env!("CARGO_PKG_VERSION").to_string(),
        ),
        hairline(theme),
        setting_row(
            theme,
            "Stack",
            "Linguagem e toolkit da interface",
            "Rust 2024 · Iced 0.14".to_string(),
        ),
        hairline(theme),
        setting_row(theme, "Host", "Nome do computador em execução", hostname),
        hairline(theme),
        setting_row(theme, "Kernel", "Versão do kernel Linux", kernel),
        hairline(theme),
        setting_row(
            theme,
            "Processador",
            "Modelo da CPU detectado em /proc/cpuinfo",
            cpu_model,
        ),
        hairline(theme),
        setting_row(
            theme,
            "Núcleos",
            "Threads lógicas disponíveis",
            stats.cpu_cores().to_string(),
        ),
        hairline(theme),
        setting_row(
            theme,
            "Tempo ligado",
            "Uptime atual do sistema",
            format_uptime(stats.uptime_secs),
        ),
        padded(
            theme,
            section_title(
                theme,
                "Arquitetura",
                "Decisões que mantêm o gerenciador leve e previsível.",
            ),
        ),
        padded(
            theme,
            container(note)
                .padding(Padding::from(14.0))
                .width(Length::Fill)
                .style(move |_| style::card(theme)),
        ),
        Space::new().height(Length::Fixed(16.0)),
    ]
    .spacing(0)
    .width(Length::Fill);

    container(
        scrollable(body)
            .width(Length::Fill)
            .height(Length::Fill)
            .direction(style::thin_scrollbar())
            .style(style::scrollbar(theme)),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn padded<'a>(
    _theme: &'a RdeTheme,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    container(content)
        .padding(Padding {
            top: 0.0,
            right: 14.0,
            bottom: 0.0,
            left: 14.0,
        })
        .width(Length::Fill)
        .into()
}

fn setting_row<'a>(
    theme: &'a RdeTheme,
    label: &'a str,
    description: &'a str,
    value: String,
) -> Element<'a, Message> {
    container(
        row![
            column![
                strong(theme, label, 12.5, theme.text_primary()),
                text(theme, description, 11.5, theme.text_secondary()),
            ]
            .spacing(2)
            .width(Length::Fill),
            strong(theme, value, 11.5, theme.text_secondary()),
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding(Padding::from([11.0, 14.0]))
    .width(Length::Fill)
    .into()
}
