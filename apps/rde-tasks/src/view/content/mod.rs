//! Views de conteúdo das cinco abas do gerenciador de tarefas.

pub mod about;
pub mod autostart;
pub mod performance;
pub mod processes;
pub mod services;

use crate::app::{Message, Tab, TasksApp};
use iced::widget::container;
use iced::{Element, Length};
use rde_ui::prelude::*;

pub fn view<'a>(theme: &'a RdeTheme, app: &'a TasksApp) -> Element<'a, Message> {
    let body: Element<'a, Message> = match app.active_tab {
        Tab::Processes => processes::view(theme, app),
        Tab::Performance => performance::view(theme, app),
        Tab::Autostart => autostart::view(theme, app),
        Tab::Services => services::view(theme, app),
        Tab::About => about::view(theme, app),
    };
    container(body)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
