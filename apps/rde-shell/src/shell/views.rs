//! Componente extraído de `shell/mod.rs`.

use super::*;
use crate::ui::APP_ICON_LOOKUP_PX;
use iced::widget::{Space, column, container, stack};

impl Shell {
    pub(super) fn top_bar_view(&self) -> TopBarView<'_> {
        TopBarView {
            clock: &self.clock,
            active_app: self.apps.focused_name.as_deref(),
            hardware: &self.hardware.status,
            control_center_open: self.overlays.control_center_open(),
            app_menu_open: self.overlays.app_menu_open(),
            menu_bar_open: self.overlays.menu_bar_open(),
            power_menu_open: self.overlays.power_menu_open(),
            calendar_open: self.overlays.calendar_open(),
            wifi: &self.network.wifi,
            wifi_selected: self.network.selected.as_deref(),
            wifi_password: &self.network.password,
            battery_history: &self.hardware.battery_history,
            battery_graph: &self.hardware.battery_graph,
            layer_shell: self.layer_shell,
        }
    }

    pub(super) fn overlay_content(&self) -> Option<Element<'_, Message>> {
        match &self.overlays.surface {
            Overlay::None => None,
            Overlay::ControlCenter => Some(ui::control_center::view(
                &self.theme,
                &self.hardware.status,
                &self.network.wifi,
                &self.config.top_bar,
                self.config.theme_mode,
                self.config.top_bar.height,
                self.animations.control_center.value(),
            )),
            Overlay::MenuBar(menu) => Some(ui::menu_bar::overlay(
                &self.theme,
                *menu,
                self.apps.focused_app.is_some(),
                self.config.top_bar.height,
                self.animations.menu_bar.value(),
            )),
            Overlay::DockMenu(menu) => {
                let name = self
                    .dock
                    .items
                    .iter()
                    .find(|item| item.id == menu.id)
                    .map(|item| item.name.as_str())
                    .unwrap_or("Aplicativo");
                Some(ui::dock_menu::view(
                    &self.theme,
                    &menu.id,
                    name,
                    self.is_pinned(&menu.id),
                    self.window_for(&menu.id).is_some(),
                    menu.index,
                    self.dock.items.len(),
                    self.config.dock.icon_size,
                    self.config.dock.margin.max(4.0),
                    self.animations.dock_menu.value(),
                ))
            }
            Overlay::AppMenu => {
                let app_id = self.apps.focused_app.as_deref()?;
                let name = self.apps.focused_name.as_deref().unwrap_or("Aplicativo");
                Some(ui::app_menu::view(
                    &self.theme,
                    name,
                    app_id,
                    self.focused_actions(),
                    self.is_pinned(app_id),
                    self.apps.focused_window.is_some(),
                    self.config.top_bar.height,
                    self.animations.app_menu.value(),
                ))
            }
            Overlay::PowerMenu => Some(ui::dialogs::power_menu(
                &self.theme,
                &self.hardware.status,
                self.config.top_bar.height,
                self.animations.power_menu.value(),
            )),
            Overlay::Calendar { month_offset } => Some(ui::calendar::view(
                &self.theme,
                *month_offset,
                self.config.top_bar.height,
                self.animations.calendar.value(),
            )),
            Overlay::ConfirmPower(action) => Some(ui::dialogs::confirm_power(
                &self.theme,
                *action,
                self.animations.dialog.value(),
            )),
            Overlay::Info(page) => Some(ui::dialogs::view(
                &self.theme,
                *page,
                self.animations.dialog.value(),
            )),
        }
    }

    pub(super) fn view_preview(&self) -> Element<'_, Message> {
        let top_bar = ui::top_bar::view(&self.theme, &self.top_bar_view(), &self.config.top_bar);

        // O Launchpad ocupa só a área entre a HeaderBar e a base, e já inclui a
        // dock no rodapé. Assim barra e dock continuam visíveis e clicáveis.
        if self.launcher.open {
            let base = column![top_bar, self.launcher_element()]
                .width(Length::Fill)
                .height(Length::Fill);

            return container(base)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(iced::Background::Color(color_rgba(
                        self.theme.tokens.surfaces.window_bg_rgba,
                    ))),
                    ..container::Style::default()
                })
                .into();
        }

        let dock = ui::dock::view(
            &self.theme,
            &self.dock_view(self.animations.dock_reveal.value(), true),
        );

        let desktop = stack![
            self.desktop(),
            container(dock)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_y(iced::Alignment::End),
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        let base = column![top_bar, desktop]
            .width(Length::Fill)
            .height(Length::Fill);

        let base = container(base)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(iced::Background::Color(color_rgba(
                    self.theme.tokens.surfaces.window_bg_rgba,
                ))),
                ..container::Style::default()
            });

        match self.overlay_content() {
            Some(overlay) => stack![base, overlay].into(),
            None => base.into(),
        }
    }

    pub(super) fn desktop(&self) -> Element<'_, Message> {
        let now = chrono::Local::now();
        let big_clock = format!("{:02}:{:02}", now.hour(), now.minute());

        let center = column![
            container(icons::icon(
                icons::rocket().clone(),
                54.0,
                self.theme.accent()
            ))
            .padding(16.0)
            .style(move |_| style::card(&self.theme)),
            Space::new().height(18),
            text(
                &self.theme,
                ui::greeting(),
                18.0,
                self.theme.text_secondary()
            ),
            Space::new().height(2),
            strong(&self.theme, big_clock, 56.0, self.theme.text_primary()),
            text(&self.theme, &self.date, 12.5, self.theme.text_muted()),
            Space::new().height(22),
            text(
                &self.theme,
                "Clique no ícone de grade na dock para abrir os aplicativos.",
                12.0,
                self.theme.text_muted()
            ),
        ]
        .align_x(iced::Alignment::Center)
        .spacing(2);

        container(center)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .padding(iced::Padding {
                top: 0.0,
                right: 0.0,
                bottom: 110.0,
                left: 0.0,
            })
            .into()
    }
}

pub(super) fn resolve_icons(catalog: Arc<AppCatalog>) -> HashMap<String, AppIcon> {
    let started = Instant::now();
    let mut icons = HashMap::with_capacity(catalog.apps().len());
    for app in catalog.apps() {
        icons.insert(
            app.id.clone(),
            icons::resolve_app_icon(&app.icon, &app.id, APP_ICON_LOOKUP_PX),
        );
    }
    tracing::debug!(
        icons = icons.len(),
        elapsed = ?started.elapsed(),
        "ícones resolvidos"
    );
    icons
}
