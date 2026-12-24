//! Barra lateral de navegação do gerenciador de tarefas.

use crate::app::{Message, Tab, TasksApp};
use iced::widget::{Space, row};
use iced::{Alignment, Element, Length};
use rde_ui::icons;
use rde_ui::prelude::*;

pub fn view<'a>(theme: &'a RdeTheme, app: &'a TasksApp) -> Element<'a, Message> {
    let groups = vec![
        SidebarGroup::new(
            "Monitor",
            vec![
                nav_item(app, Tab::Processes, icons::activity().clone()),
                nav_item(app, Tab::Performance, icons::cpu().clone()),
            ],
        ),
        SidebarGroup::new(
            "Inicialização",
            vec![
                nav_item(app, Tab::Autostart, icons::grid_apps().clone()),
                nav_item(app, Tab::Services, icons::server().clone()),
            ],
        ),
        SidebarGroup::new(
            "Sistema",
            vec![nav_item(app, Tab::About, icons::rocket().clone())],
        ),
    ];

    let host = if app.stats.hostname.is_empty() {
        "Local".to_string()
    } else {
        app.stats.hostname.clone()
    };
    let footer: Element<'_, Message> = row![
        icons::icon(icons::monitor().clone(), 13.0, theme.text_muted()),
        text(theme, "Host", 11.5, theme.text_muted()),
        Space::new().width(Length::Fill),
        strong(theme, host, 11.5, theme.text_secondary()),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .into();

    sidebar(
        theme,
        SidebarProps {
            groups,
            footer: Some(footer),
        },
    )
}

fn nav_item<'a>(app: &'a TasksApp, tab: Tab, icon: iced::widget::svg::Handle) -> SidebarItem<'a, Message> {
    SidebarItem::new(icon, tab.label(), app.active_tab == tab, Message::Tab(tab))
}
