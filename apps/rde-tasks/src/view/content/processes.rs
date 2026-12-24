//! Aba de processos: busca, ordenação, tabela e painel de detalhes/ações.

use crate::app::{Message, ProcessSort, TasksApp, PROCESS_SEARCH_INPUT};
use crate::sys::format_bytes;
use crate::sys::procfs::{ProcessInfo, StateKind};
use crate::view::common::{
    action_button, empty_state, hairline, meta, option_chip, search_box, selectable_row,
};
use iced::widget::text::Wrapping;
use iced::widget::{Space, column, container, row, scrollable, text as iced_text};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};
use rde_ui::icons;
use rde_ui::prelude::*;

const COL_PID: f32 = 64.0;
const COL_USER: f32 = 96.0;
const COL_STATE: f32 = 100.0;
const COL_MEM: f32 = 88.0;
const COL_CPU: f32 = 72.0;
const ROW_HEIGHT: f32 = 34.0;
const DETAILS_HEIGHT: f32 = 104.0;

pub fn view<'a>(theme: &'a RdeTheme, app: &'a TasksApp) -> Element<'a, Message> {
    let rows = app.visible_processes();

    let toolbar = container(
        row![
            container(search_box(
                theme,
                PROCESS_SEARCH_INPUT,
                "Buscar por nome, comando, usuário ou PID…",
                &app.process_search,
                Message::ProcessSearchChanged,
                if app.process_search.is_empty() {
                    None
                } else {
                    Some(Message::ClearProcessSearch)
                },
            ))
            .width(Length::Fill),
            Space::new().width(Length::Fixed(8.0)),
            row![
                text(theme, "ORDENAR", 10.0, theme.text_muted()),
                sort_chip(theme, app, ProcessSort::Cpu),
                sort_chip(theme, app, ProcessSort::Memory),
                sort_chip(theme, app, ProcessSort::Name),
                sort_chip(theme, app, ProcessSort::Pid),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        ]
        .spacing(0)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding(Padding::from([6.0, 12.0]))
    .width(Length::Fill)
    .height(Length::Fixed(46.0))
    .align_y(Alignment::Center);

    let header = table_header(theme, app);

    let body: Element<'a, Message> = if !app.has_sample && rows.is_empty() {
        empty_state(
            theme,
            icons::activity().clone(),
            "Lendo processos…",
            "O primeiro snapshot de /proc está sendo coletado em segundo plano.",
        )
    } else if rows.is_empty() {
        empty_state(
            theme,
            icons::search().clone(),
            "Nenhum processo encontrado",
            "Tente outro termo de busca ou limpe o filtro atual.",
        )
    } else {
        let mut list = column![].spacing(2).width(Length::Fill);
        for proc_info in rows {
            list = list.push(process_row(theme, app, proc_info));
        }
        container(
            scrollable(container(list).padding(Padding::from([6.0, 10.0])))
                .width(Length::Fill)
                .height(Length::Fill)
                .direction(style::thin_scrollbar())
                .style(style::scrollbar(theme)),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    };

    let details = details_panel(theme, app);

    column![
        toolbar,
        hairline(theme),
        header,
        hairline(theme),
        body,
        hairline(theme),
        details,
    ]
    .spacing(0)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn sort_chip<'a>(
    theme: &'a RdeTheme,
    app: &'a TasksApp,
    key: ProcessSort,
) -> Element<'a, Message> {
    let active = app.process_sort == key;
    let label = if active {
        format!("{} {}", key.label(), if app.sort_desc { "↓" } else { "↑" })
    } else {
        key.label().to_string()
    };
    option_chip(theme, label, active, Message::SortProcesses(key))
}

fn table_header<'a>(theme: &'a RdeTheme, app: &'a TasksApp) -> Element<'a, Message> {
    let sortable = |key: ProcessSort, label: &'static str, width: Length, align: Alignment| {
        let active = app.process_sort == key;
        let arrow = if active {
            if app.sort_desc { " ↓" } else { " ↑" }
        } else {
            ""
        };
        let label = format!("{label}{arrow}");
        let content = container(iced_text(label).size(10.5).font(bold_font(&theme.tokens)).color(
            if active {
                theme.text_primary()
            } else {
                theme.text_muted()
            },
        ))
        .width(width)
        .height(Length::Fill)
        .align_x(align)
        .align_y(Alignment::Center);
        pressable(content, Some(Message::SortProcesses(key)), move |hover, press| {
            container::Style {
                background: Some(Background::Color(alpha(
                    theme.text_primary(),
                    hover * 0.05 + press * 0.04,
                ))),
                text_color: Some(theme.text_primary()),
                ..container::Style::default()
            }
        })
    };

    let plain = |label: &'static str, width: Length, align: Alignment| -> Element<'a, Message> {
        container(
            iced_text(label)
                .size(10.5)
                .font(bold_font(&theme.tokens))
                .color(theme.text_muted()),
        )
        .width(width)
        .height(Length::Fill)
        .align_x(align)
        .align_y(Alignment::Center)
        .into()
    };

    container(
        row![
            sortable(ProcessSort::Name, "NOME", Length::Fill, Alignment::Start),
            sortable(ProcessSort::Pid, "PID", Length::Fixed(COL_PID), Alignment::Center),
            plain("USUÁRIO", Length::Fixed(COL_USER), Alignment::Start),
            plain("ESTADO", Length::Fixed(COL_STATE), Alignment::Start),
            sortable(
                ProcessSort::Memory,
                "MEMÓRIA",
                Length::Fixed(COL_MEM),
                Alignment::Center,
            ),
            sortable(
                ProcessSort::Cpu,
                "CPU",
                Length::Fixed(COL_CPU),
                Alignment::Center,
            ),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .padding(Padding::from([0.0, 18.0])),
    )
    .width(Length::Fill)
    .height(Length::Fixed(30.0))
    .style(move |_| container::Style {
        background: Some(Background::Color(alpha(theme.text_primary(), 0.025))),
        ..container::Style::default()
    })
    .into()
}

fn state_color(theme: &RdeTheme, kind: StateKind) -> Color {
    match kind {
        StateKind::Active => theme.accent(),
        StateKind::Warning => color(theme.tokens.surfaces.warning_rgb),
        StateKind::Danger => theme.danger(),
        StateKind::Normal => theme.text_muted(),
    }
}

fn process_row<'a>(
    theme: &'a RdeTheme,
    app: &'a TasksApp,
    proc_info: &'a ProcessInfo,
) -> Element<'a, Message> {
    let selected = app.selected_pid == Some(proc_info.pid);
    let state = state_color(theme, proc_info.state_color_kind());
    let cpu_color = if proc_info.cpu_pct >= 50.0 {
        theme.danger()
    } else if proc_info.cpu_pct >= 20.0 {
        color(theme.tokens.surfaces.warning_rgb)
    } else {
        theme.text_secondary()
    };

    let dot = container(Space::new())
        .width(Length::Fixed(7.0))
        .height(Length::Fixed(7.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(state)),
            border: Border {
                radius: 999.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        });

    let name = row![
        dot,
        iced_text(crate::sys::elide(&proc_info.name, 42))
            .size(12.5)
            .font(if selected {
                bold_font(&theme.tokens)
            } else {
                ui_font(&theme.tokens)
            })
            .color(if selected {
                theme.accent()
            } else {
                theme.text_primary()
            })
            .width(Length::Fill)
            .wrapping(Wrapping::None),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let cell = |value: String, width: f32, align: Alignment, color: Color| -> Element<'a, Message> {
        container(
            iced_text(value)
                .size(11.5)
                .font(ui_font(&theme.tokens))
                .color(color)
                .width(Length::Fill)
                .align_x(align),
        )
        .width(Length::Fixed(width))
        .align_y(Alignment::Center)
        .into()
    };

    let content = container(
        row![
            name,
            cell(
                proc_info.pid.to_string(),
                COL_PID,
                Alignment::Center,
                theme.text_muted()
            ),
            cell(
                crate::sys::elide(&proc_info.user, 12),
                COL_USER,
                Alignment::Start,
                theme.text_secondary()
            ),
            cell(
                proc_info.state_label().to_string(),
                COL_STATE,
                Alignment::Start,
                if selected {
                    theme.text_primary()
                } else {
                    theme.text_secondary()
                }
            ),
            cell(
                format_bytes(proc_info.mem_bytes),
                COL_MEM,
                Alignment::Center,
                theme.text_secondary()
            ),
            cell(
                format!("{:.1}%", proc_info.cpu_pct),
                COL_CPU,
                Alignment::Center,
                cpu_color
            ),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .height(Length::Fixed(ROW_HEIGHT))
    .align_y(Alignment::Center);

    selectable_row(
        theme,
        content,
        selected,
        Message::SelectProcess(proc_info.pid),
    )
}

fn details_panel<'a>(theme: &'a RdeTheme, app: &'a TasksApp) -> Element<'a, Message> {
    let body: Element<'a, Message> = match app.selected_process() {
        Some(proc_info) => {
            let state = state_color(theme, proc_info.state_color_kind());
            let left = column![
                row![
                    strong(
                        theme,
                        crate::sys::elide(&proc_info.name, 40),
                        13.5,
                        theme.text_primary(),
                    ),
                    text(
                        theme,
                        format!("PID {}", proc_info.pid),
                        11.5,
                        theme.text_muted(),
                    ),
                    text(theme, proc_info.state_label(), 11.0, state),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                iced_text(crate::sys::elide(&proc_info.cmdline, 140))
                    .size(11.5)
                    .font(ui_font(&theme.tokens))
                    .color(theme.text_secondary())
                    .wrapping(Wrapping::None),
                row![
                    meta(theme, "PPID", proc_info.ppid.to_string()),
                    meta(
                        theme,
                        "Usuário",
                        format!("{} ({})", proc_info.user, proc_info.uid),
                    ),
                    meta(theme, "Threads", proc_info.threads.to_string()),
                    meta(theme, "Memória", format!("{:.1}%", proc_info.mem_pct)),
                    meta(
                        theme,
                        "RSS",
                        format!("{:.1} MiB", proc_info.rss_kib as f32 / 1024.0),
                    ),
                    meta(theme, "CPU", format!("{:.1}%", proc_info.cpu_pct)),
                ]
                .spacing(16)
                .align_y(Alignment::Center),
            ]
            .spacing(4)
            .width(Length::Fill);

            let buttons = row![
                action_button(
                    theme,
                    "Encerrar",
                    Some(icons::stop().clone()),
                    ButtonTone::Ghost,
                    Some(Message::RequestKill {
                        pid: proc_info.pid,
                        name: proc_info.name.clone(),
                        force: false,
                    }),
                ),
                action_button(
                    theme,
                    "Forçar término",
                    Some(icons::warning().clone()),
                    ButtonTone::Danger,
                    Some(Message::RequestKill {
                        pid: proc_info.pid,
                        name: proc_info.name.clone(),
                        force: true,
                    }),
                ),
            ]
            .spacing(6)
            .align_y(Alignment::Center);

            row![left, Space::new().width(Length::Fixed(12.0)), buttons]
                .align_y(Alignment::Center)
                .width(Length::Fill)
                .into()
        }
        None => row![
            icons::icon(icons::info().clone(), 15.0, theme.text_muted()),
            text(
                theme,
                "Selecione um processo na lista para ver detalhes e encerrá-lo.",
                12.0,
                theme.text_secondary(),
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into(),
    };

    container(body)
        .width(Length::Fill)
        .height(Length::Fixed(DETAILS_HEIGHT))
        .align_y(Alignment::Center)
        .padding(Padding::from([10.0, 14.0]))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(theme.text_primary(), 0.025))),
            ..container::Style::default()
        })
        .into()
}
