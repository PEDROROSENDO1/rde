//! Aba de desempenho: CPU, memória RAM, swap, núcleos, discos e sistema.

use crate::app::{Message, TasksApp, HISTORY_CAP};
use crate::sys::procfs::DiskUsage;
use crate::sys::{elide, format_bytes, format_kib, format_uptime};
use crate::view::common::{meter, section_title, sparkline, warning};
use iced::widget::{Space, column, container, row, scrollable};
use iced::{Alignment, Color, Element, Length, Padding};
use rde_ui::icons;
use rde_ui::prelude::*;

pub fn view<'a>(theme: &'a RdeTheme, app: &'a TasksApp) -> Element<'a, Message> {
    let stats = &app.stats;
    let cpu_history: Vec<f32> = app.cpu_history.iter().copied().collect();
    let mem_history: Vec<f32> = app.mem_history.iter().copied().collect();

    let cpu_color = if stats.cpu_pct >= 85.0 {
        theme.danger()
    } else if stats.cpu_pct >= 60.0 {
        warning(theme)
    } else {
        theme.accent()
    };

    let cards = row![
        cpu_card(theme, app, cpu_color, &cpu_history),
        memory_card(theme, app, &mem_history),
        swap_card(theme, app),
    ]
    .spacing(12)
    .width(Length::Fill);

    let cores_section = column![
        section_title(
            theme,
            "Por núcleo",
            "Carga individual de cada thread lógica do processador.",
        ),
        padded_card(theme, cores_grid(theme, app)),
    ]
    .spacing(0)
    .width(Length::Fill);

    let disks_section = column![
        section_title(
            theme,
            "Armazenamento",
            "Uso das partições montadas no sistema.",
        ),
        padded_card(
            theme,
            if stats.disks.is_empty() {
                text(theme, "Nenhum sistema de arquivos legível encontrado.", 11.5, theme.text_secondary())
            } else {
                let mut list = column![].spacing(10).width(Length::Fill);
                for disk in &stats.disks {
                    list = list.push(disk_row(theme, disk));
                }
                list.into()
            },
        ),
    ]
    .spacing(0)
    .width(Length::Fill);

    let info_section = column![
        section_title(
            theme,
            "Sistema",
            "Identificação do host e do ambiente em execução.",
        ),
        padded_card(theme, system_info(theme, app)),
    ]
    .spacing(0)
    .width(Length::Fill);

    let content = column![
        Space::new().height(Length::Fixed(14.0)),
        container(cards).padding(Padding::from([0.0, 14.0])),
        cores_section,
        disks_section,
        info_section,
        Space::new().height(Length::Fixed(16.0)),
    ]
    .spacing(0)
    .width(Length::Fill);

    container(
        scrollable(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .direction(style::thin_scrollbar())
            .style(style::scrollbar(theme)),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn fixed_text<'a>(
    theme: &'a RdeTheme,
    value: impl iced::widget::text::IntoFragment<'a>,
    size: f32,
    color: Color,
    width: f32,
) -> Element<'a, Message> {
    container(text(theme, value, size, color))
        .width(Length::Fixed(width))
        .into()
}

fn padded_card<'a>(
    theme: &'a RdeTheme,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    container(content)
        .padding(Padding::from(14.0))
        .width(Length::Fill)
        .style(move |_| style::card(theme))
        .into()
}

fn metric_card<'a>(
    theme: &'a RdeTheme,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    container(content)
        .padding(Padding::from(13.0))
        .width(Length::FillPortion(1))
        .style(move |_| style::card(theme))
        .into()
}

fn card_header<'a>(
    theme: &'a RdeTheme,
    label: &'a str,
    icon: iced::widget::svg::Handle,
) -> Element<'a, Message> {
    row![
        text(theme, label, 10.0, theme.text_muted()),
        Space::new().width(Length::Fill),
        icons::icon(icon, 13.0, theme.text_muted()),
    ]
    .align_y(Alignment::Center)
    .into()
}

fn cpu_card<'a>(
    theme: &'a RdeTheme,
    app: &'a TasksApp,
    color: iced::Color,
    history: &[f32],
) -> Element<'a, Message> {
    let stats = &app.stats;
    let load = format!(
        "{:.2}  {:.2}  {:.2}",
        stats.load_avg[0], stats.load_avg[1], stats.load_avg[2]
    );
    metric_card(
        theme,
        column![
            card_header(theme, "PROCESSADOR", icons::cpu().clone()),
            row![
                strong(theme, format!("{:.1}%", stats.cpu_pct), 24.0, color),
                Space::new().width(Length::Fill),
                text(
                    theme,
                    format!("{} núcleos", stats.cpu_cores()),
                    11.0,
                    theme.text_secondary(),
                ),
            ]
            .align_y(Alignment::End),
            meter(theme, stats.cpu_pct, color, 6.0),
            sparkline(theme, history, 26.0, HISTORY_CAP, color),
            text(
                theme,
                format!("Load avg  {load}"),
                10.5,
                theme.text_muted(),
            ),
        ]
        .spacing(7)
        .width(Length::Fill),
    )
}

fn memory_card<'a>(
    theme: &'a RdeTheme,
    app: &'a TasksApp,
    history: &[f32],
) -> Element<'a, Message> {
    let stats = &app.stats;
    let color = if stats.mem_pct() >= 90.0 {
        theme.danger()
    } else if stats.mem_pct() >= 75.0 {
        warning(theme)
    } else {
        theme.success()
    };
    metric_card(
        theme,
        column![
            card_header(theme, "MEMÓRIA RAM", icons::sliders().clone()),
            row![
                strong(theme, format!("{:.1}%", stats.mem_pct()), 24.0, color),
                Space::new().width(Length::Fill),
                text(
                    theme,
                    format_kib(stats.mem_total_kib),
                    11.0,
                    theme.text_secondary(),
                ),
            ]
            .align_y(Alignment::End),
            meter(theme, stats.mem_pct(), color, 6.0),
            sparkline(theme, history, 26.0, HISTORY_CAP, color),
            text(
                theme,
                format!(
                    "{} em uso · {} livres",
                    format_kib(stats.mem_used_kib),
                    format_kib(stats.mem_total_kib.saturating_sub(stats.mem_used_kib))
                ),
                10.5,
                theme.text_muted(),
            ),
        ]
        .spacing(7)
        .width(Length::Fill),
    )
}

fn swap_card<'a>(theme: &'a RdeTheme, app: &'a TasksApp) -> Element<'a, Message> {
    let stats = &app.stats;
    let color = warning(theme);
    let swap_total = stats.swap_total_kib;
    let detail = if swap_total == 0 {
        "Sem área de swap configurada".to_string()
    } else {
        format!(
            "{} usados de {}",
            format_kib(stats.swap_used_kib),
            format_kib(swap_total)
        )
    };
    metric_card(
        theme,
        column![
            card_header(theme, "SWAP", icons::hard_drive().clone()),
            row![
                strong(
                    theme,
                    if swap_total == 0 {
                        "—".to_string()
                    } else {
                        format!("{:.1}%", stats.swap_pct())
                    },
                    24.0,
                    color,
                ),
                Space::new().width(Length::Fill),
                text(
                    theme,
                    format!("Uptime {}", format_uptime(stats.uptime_secs)),
                    11.0,
                    theme.text_secondary(),
                ),
            ]
            .align_y(Alignment::End),
            meter(theme, stats.swap_pct(), color, 6.0),
            Space::new().height(Length::Fixed(26.0)),
            text(theme, detail, 10.5, theme.text_muted()),
        ]
        .spacing(7)
        .width(Length::Fill),
    )
}

fn cores_grid<'a>(theme: &'a RdeTheme, app: &'a TasksApp) -> Element<'a, Message> {
    let per_core = &app.stats.per_core_pct;
    if per_core.is_empty() {
        return text(
            theme,
            "Aguardando a primeira amostra de CPU…",
            11.5,
            theme.text_secondary(),
        )
        .into();
    }
    let mut grid = column![].spacing(8).width(Length::Fill);
    for (chunk_index, chunk) in per_core.chunks(2).enumerate() {
        let mut line = row![].spacing(18).width(Length::Fill);
        for (offset, &pct) in chunk.iter().enumerate() {
            let core_index = chunk_index * 2 + offset;
            line = line.push(core_cell(theme, core_index, pct));
        }
        if chunk.len() == 1 {
            line = line.push(Space::new().width(Length::FillPortion(1)));
        }
        grid = grid.push(line);
    }
    grid.into()
}

fn core_cell<'a>(theme: &'a RdeTheme, index: usize, pct: f32) -> Element<'a, Message> {
    let color = if pct >= 85.0 {
        theme.danger()
    } else if pct >= 60.0 {
        warning(theme)
    } else {
        theme.accent()
    };
    row![
        fixed_text(theme, format!("Núcleo {index}"), 11.0, theme.text_secondary(), 74.0),
        container(meter(theme, pct, color, 6.0)).width(Length::Fill),
        fixed_text(theme, format!("{pct:5.1}%"), 11.0, color, 48.0),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::FillPortion(1))
    .into()
}

fn disk_row<'a>(theme: &'a RdeTheme, disk: &'a DiskUsage) -> Element<'a, Message> {
    let pct = if disk.total_bytes == 0 {
        0.0
    } else {
        disk.used_bytes as f32 / disk.total_bytes as f32 * 100.0
    };
    let color = if pct >= 90.0 {
        theme.danger()
    } else if pct >= 75.0 {
        warning(theme)
    } else {
        theme.accent()
    };
    row![
        column![
            strong(theme, disk.label.as_str(), 12.0, theme.text_primary()),
            text(
                theme,
                format!(
                    "{:.1}% de {} · {}",
                    pct,
                    format_bytes(disk.total_bytes),
                    disk.mount
                ),
                10.5,
                theme.text_muted(),
            ),
        ]
        .spacing(2)
        .width(Length::Fixed(150.0)),
        container(meter(theme, pct, color, 7.0)).width(Length::Fill),
        fixed_text(
            theme,
            format!("{} livres", format_bytes(disk.avail_bytes)),
            11.0,
            theme.text_secondary(),
            110.0,
        ),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

fn system_info<'a>(theme: &'a RdeTheme, app: &'a TasksApp) -> Element<'a, Message> {
    let stats = &app.stats;
    column![
        info_row(theme, "Hostname", stats.hostname.clone()),
        info_row(theme, "Kernel", stats.kernel.clone()),
        info_row(
            theme,
            "Processador",
            if stats.cpu_model.is_empty() {
                "Desconhecido".to_string()
            } else {
                elide(&stats.cpu_model, 72)
            },
        ),
        info_row(theme, "Núcleos lógicos", stats.cpu_cores().to_string()),
        info_row(theme, "Arquitetura", std::env::consts::ARCH.to_string()),
        info_row(theme, "Tempo ligado", format_uptime(stats.uptime_secs)),
    ]
    .spacing(8)
    .width(Length::Fill)
    .into()
}

fn info_row<'a>(theme: &'a RdeTheme, label: &'a str, value: String) -> Element<'a, Message> {
    row![
        fixed_text(theme, label, 11.5, theme.text_muted(), 150.0),
        strong(theme, value, 11.5, theme.text_primary()),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}
