//! Aba de serviços systemd: busca, filtros, escopo e ações de unidade.

use crate::app::{Message, ServiceFilter, TasksApp, SERVICE_SEARCH_INPUT};
use crate::sys::procfs::StateKind;
use crate::sys::systemd::{Scope, ServiceAction, ServiceInfo};
use crate::view::common::{
    action_button, badge, empty_state, hairline, icon_tile, option_chip, search_box,
    selectable_row, warning,
};
use iced::widget::{Space, column, container, row, scrollable, text as iced_text};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};
use rde_ui::icons;
use rde_ui::prelude::*;

const ROW_HEIGHT: f32 = 46.0;

pub fn view<'a>(theme: &'a RdeTheme, app: &'a TasksApp) -> Element<'a, Message> {
    let rows = app.visible_services();

    let toolbar = container(
        row![
            container(search_box(
                theme,
                SERVICE_SEARCH_INPUT,
                "Buscar unidade .service ou descrição…",
                &app.service_search,
                Message::ServiceSearchChanged,
                if app.service_search.is_empty() {
                    None
                } else {
                    Some(Message::ClearServiceSearch)
                },
            ))
            .width(Length::FillPortion(4)),
            Space::new().width(Length::Fixed(6.0)),
            row![
                filter_chip(theme, app, ServiceFilter::All),
                filter_chip(theme, app, ServiceFilter::Running),
                filter_chip(theme, app, ServiceFilter::Enabled),
                filter_chip(theme, app, ServiceFilter::Failed),
            ]
            .spacing(4)
            .align_y(Alignment::Center)
            .width(Length::FillPortion(4)),
            Space::new().width(Length::Fixed(6.0)),
            row![
                icons::icon(icons::shield().clone(), 13.0, theme.text_muted()),
                scope_chip(theme, app, Scope::User),
                scope_chip(theme, app, Scope::System),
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
    .height(Length::Fixed(48.0))
    .align_y(Alignment::Center);

    let action_bar = action_bar(theme, app);

    let body: Element<'a, Message> = if app.services.is_empty() {
        if app.services_loading {
            empty_state(
                theme,
                icons::server().clone(),
                "Carregando serviços systemd…",
                "Consultando systemctl list-unit-files e list-units em segundo plano.",
            )
        } else if let Some(err) = &app.service_error {
            empty_state(
                theme,
                icons::warning().clone(),
                "Não foi possível listar os serviços",
                err,
            )
        } else {
            empty_state(
                theme,
                icons::server().clone(),
                "Nenhum serviço encontrado",
                "Nenhuma unidade .service está disponível neste escopo.",
            )
        }
    } else if rows.is_empty() {
        empty_state(
            theme,
            icons::search().clone(),
            "Nenhum serviço corresponde ao filtro",
            "Ajuste a busca ou selecione outro filtro de estado.",
        )
    } else {
        let mut list = column![].spacing(2).width(Length::Fill);
        for service in rows {
            list = list.push(service_row(theme, app, service));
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

    column![toolbar, hairline(theme), action_bar, hairline(theme), body]
        .spacing(0)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn filter_chip<'a>(
    theme: &'a RdeTheme,
    app: &'a TasksApp,
    filter: ServiceFilter,
) -> Element<'a, Message> {
    option_chip(
        theme,
        filter.label(),
        app.service_filter == filter,
        Message::SetServiceFilter(filter),
    )
}

fn scope_chip<'a>(theme: &'a RdeTheme, app: &'a TasksApp, scope: Scope) -> Element<'a, Message> {
    option_chip(
        theme,
        scope.label(),
        app.service_scope == scope,
        Message::SetServiceScope(scope),
    )
}

fn service_color(theme: &RdeTheme, kind: StateKind) -> Color {
    match kind {
        StateKind::Active => theme.success(),
        StateKind::Warning => warning(theme),
        StateKind::Danger => theme.danger(),
        StateKind::Normal => theme.text_muted(),
    }
}

fn action_bar<'a>(theme: &'a RdeTheme, app: &'a TasksApp) -> Element<'a, Message> {
    let content: Element<'a, Message> = match app.selected_service() {
        Some(service) => {
            let unit = service.unit.clone();
            let busy = app.service_busy;
            let action_msg = |action: ServiceAction| {
                if busy {
                    None
                } else {
                    Some(Message::RequestServiceAction {
                        unit: unit.clone(),
                        action,
                    })
                }
            };

            let mut buttons = row![].spacing(6).align_y(Alignment::Center);
            if service.is_active() {
                buttons = buttons.push(action_button(
                    theme,
                    "Parar",
                    Some(icons::stop().clone()),
                    ButtonTone::Ghost,
                    action_msg(ServiceAction::Stop),
                ));
                buttons = buttons.push(action_button(
                    theme,
                    "Reiniciar",
                    Some(icons::restart().clone()),
                    ButtonTone::Ghost,
                    action_msg(ServiceAction::Restart),
                ));
            } else {
                buttons = buttons.push(action_button(
                    theme,
                    "Iniciar",
                    Some(icons::play().clone()),
                    ButtonTone::Primary,
                    action_msg(ServiceAction::Start),
                ));
            }
            match service.enable_action() {
                Some(ServiceAction::Disable) => {
                    buttons = buttons.push(action_button(
                        theme,
                        "Desabilitar",
                        Some(icons::x().clone()),
                        ButtonTone::Ghost,
                        action_msg(ServiceAction::Disable),
                    ));
                }
                Some(ServiceAction::Enable) => {
                    buttons = buttons.push(action_button(
                        theme,
                        "Habilitar",
                        Some(icons::check().clone()),
                        ButtonTone::Ghost,
                        action_msg(ServiceAction::Enable),
                    ));
                }
                _ => {}
            }
            if busy {
                buttons = buttons.push(text(
                    theme,
                    "Executando ação…",
                    11.0,
                    warning(theme),
                ));
            }

            let color = service_color(theme, service.state_kind());
            row![
                icon_tile(theme, icons::server().clone(), color, 32.0),
                column![
                    row![
                        strong(
                            theme,
                            crate::sys::elide(&service.unit, 54),
                            12.5,
                            theme.text_primary(),
                        ),
                        badge(theme, color, service.status_label()),
                        badge(theme, theme.text_muted(), service.unit_file_label()),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    text(
                        theme,
                        crate::sys::elide(&service.description, 96),
                        11.0,
                        theme.text_secondary(),
                    ),
                ]
                .spacing(2)
                .width(Length::Fill),
                buttons,
            ]
            .spacing(10)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .into()
        }
        None => row![
            icons::icon(icons::server().clone(), 15.0, theme.text_muted()),
            text(
                theme,
                if app.service_scope == Scope::System {
                    "Selecione um serviço do sistema para gerenciar. Ações administrativas usam pkexec e podem pedir senha."
                } else {
                    "Selecione um serviço para iniciar, parar, reiniciar ou alterar a inicialização."
                },
                11.5,
                theme.text_secondary(),
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into(),
    };

    let mut right = row![].spacing(8).align_y(Alignment::Center);
    if app.service_scope == Scope::System {
        right = right.push(badge(theme, warning(theme), "Requer autenticação"));
    }

    container(
        row![
            container(content).width(Length::Fill),
            right,
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fixed(64.0))
    .align_y(Alignment::Center)
    .padding(Padding::from([8.0, 14.0]))
    .style(move |_| container::Style {
        background: Some(Background::Color(alpha(theme.text_primary(), 0.025))),
        ..container::Style::default()
    })
    .into()
}

fn service_row<'a>(
    theme: &'a RdeTheme,
    app: &'a TasksApp,
    service: &'a ServiceInfo,
) -> Element<'a, Message> {
    let selected = app.selected_service.as_deref() == Some(service.unit.as_str());
    let color = service_color(theme, service.state_kind());

    let name = row![
        container(Space::new())
            .width(Length::Fixed(7.0))
            .height(Length::Fixed(7.0))
            .style(move |_| container::Style {
                background: Some(Background::Color(color)),
                border: Border {
                    radius: 999.0.into(),
                    ..Border::default()
                },
                ..container::Style::default()
            }),
        iced_text(crate::sys::elide(&service.unit, 56))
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
            }),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let description = iced_text(crate::sys::elide(&service.description, 78))
        .size(11.5)
        .font(ui_font(&theme.tokens))
        .color(theme.text_secondary());

    let content = container(
        row![
            icon_tile(theme, icons::server().clone(), color, 28.0),
            column![name, description]
                .spacing(1)
                .width(Length::Fill),
            row![
                badge(theme, color, service.status_label()),
                badge(
                    theme,
                    if service.is_enabled() {
                        theme.accent()
                    } else {
                        theme.text_muted()
                    },
                    service.unit_file_label(),
                ),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        ]
        .spacing(9)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .height(Length::Fixed(ROW_HEIGHT))
    .align_y(Alignment::Center);

    selectable_row(
        theme,
        content,
        selected,
        Message::SelectService(service.unit.clone()),
    )
}
