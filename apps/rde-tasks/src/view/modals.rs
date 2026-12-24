//! Diálogos modais do gerenciador de tarefas (confirmação de término e
//! catálogo de aplicativos para adicionar à inicialização).

use crate::app::{Message, Modal, TasksApp, CATALOG_SEARCH_INPUT};
use crate::sys::{autostart, elide};
use crate::view::common::{action_button, icon_tile, search_box};
use iced::widget::{Space, column, container, mouse_area, opaque, row, scrollable};
use iced::{Alignment, Background, Border, Element, Length, Padding};
use rde_ui::icons;
use rde_ui::prelude::*;

pub fn view<'a>(theme: &'a RdeTheme, app: &'a TasksApp) -> Option<Element<'a, Message>> {
    if let Some(modal) = &app.modal {
        return Some(match modal {
            Modal::ConfirmKill { pid, name, force } => {
                confirm_kill(theme, app, *pid, name, *force)
            }
        });
    }
    if app.catalog_open {
        return Some(catalog(theme, app));
    }
    None
}

fn overlay<'a>(
    card: Element<'a, Message>,
    backdrop_message: Message,
) -> Element<'a, Message> {
    // O cartão consome cliques para não fechar o diálogo pelo scrim.
    let card = mouse_area(card).on_press(Message::Noop);
    let centered = container(card)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .padding(Padding::from(24.0));

    opaque(scrim(mouse_area(centered).on_press(backdrop_message))).into()
}

fn confirm_kill<'a>(
    theme: &'a RdeTheme,
    _app: &'a TasksApp,
    pid: u32,
    name: &str,
    force: bool,
) -> Element<'a, Message> {
    let accent = if force {
        theme.danger()
    } else {
        color(theme.tokens.surfaces.warning_rgb)
    };
    let title = if force {
        format!("Forçar término de {name}?")
    } else {
        format!("Encerrar {name}?")
    };
    let description = if force {
        format!(
            "O processo {name} (PID {pid}) receberá SIGKILL imediatamente. Dados não salvos podem ser perdidos."
        )
    } else {
        format!(
            "O processo {name} (PID {pid}) receberá SIGTERM e terá a chance de encerrar com segurança."
        )
    };

    let header = row![
        icon_tile(theme, icons::warning().clone(), accent, 38.0),
        column![
            strong(theme, title, 14.0, theme.text_primary()),
            text(theme, "Confirmação necessária", 11.0, theme.text_muted()),
        ]
        .spacing(2),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    let actions = row![
        Space::new().width(Length::Fill),
        text_button(theme, "Cancelar", ButtonTone::Ghost, Some(Message::CancelModal)),
        if force {
            text_button(theme, "Forçar término", ButtonTone::Danger, Some(Message::ConfirmKill))
        } else {
            text_button(theme, "Encerrar processo", ButtonTone::Primary, Some(Message::ConfirmKill))
        },
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let body = column![
        header,
        text(theme, description, 12.0, theme.text_secondary()),
        actions,
    ]
    .spacing(14)
    .width(Length::Fill);

    let card = panel(theme, body, Padding::from(20.0))
        .width(Length::Fixed(440.0))
        .into();

    overlay(card, Message::CancelModal)
}

fn catalog<'a>(theme: &'a RdeTheme, app: &'a TasksApp) -> Element<'a, Message> {
    let apps = app.visible_catalog();

    let header = row![
        icon_tile(theme, icons::grid_apps().clone(), theme.accent(), 36.0),
        column![
            strong(theme, "Adicionar app à inicialização", 14.0, theme.text_primary()),
            text(
                theme,
                "Escolha um aplicativo instalado para iniciar junto com a sessão.",
                11.5,
                theme.text_secondary(),
            ),
        ]
        .spacing(2)
        .width(Length::Fill),
        icon_button(
            theme,
            icons::x().clone(),
            Some("Fechar"),
            false,
            Some(Message::CloseCatalog),
            28.0,
        ),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let search = search_box(
        theme,
        CATALOG_SEARCH_INPUT,
        "Buscar aplicativo por nome ou identificador…",
        &app.catalog_search,
        Message::CatalogSearchChanged,
        None,
    );

    let list: Element<'_, Message> = if app.catalog_loading {
        centered_message(theme, "Carregando aplicativos instalados…")
    } else if apps.is_empty() {
        centered_message(
            theme,
            if app.catalog_search.is_empty() {
                "Nenhum aplicativo .desktop instalado foi encontrado."
            } else {
                "Nenhum aplicativo corresponde à busca."
            },
        )
    } else {
        let mut rows = column![].spacing(4).width(Length::Fill);
        for catalog_app in apps {
            let already = autostart::already_autostart(&catalog_app.id, &app.autostart_entries);
            let info = column![
                strong(
                    theme,
                    elide(&catalog_app.name, 42),
                    12.5,
                    theme.text_primary(),
                ),
                text(
                    theme,
                    elide(
                        if catalog_app.comment.is_empty() {
                            &catalog_app.id
                        } else {
                            &catalog_app.comment
                        },
                        64,
                    ),
                    11.0,
                    theme.text_secondary(),
                ),
            ]
            .spacing(2)
            .width(Length::Fill);

            let action: Element<'_, Message> = if already {
                row![
                    icons::icon(icons::check().clone(), 12.0, theme.success()),
                    text(theme, "Já adicionado", 11.0, theme.success()),
                ]
                .spacing(5)
                .align_y(Alignment::Center)
                .into()
            } else {
                action_button(
                    theme,
                    "Adicionar",
                    Some(icons::plus().clone()),
                    ButtonTone::Ghost,
                    if app.catalog_busy {
                        None
                    } else {
                        Some(Message::AddCatalogApp(catalog_app.id.clone()))
                    },
                )
            };

            rows = rows.push(
                container(
                    row![
                        icon_tile(theme, icons::grid_apps().clone(), theme.accent(), 30.0),
                        info,
                        action,
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                )
                .padding(Padding::from([7.0, 8.0]))
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Color(alpha(theme.text_primary(), 0.03))),
                    text_color: Some(theme.text_primary()),
                    border: Border {
                        color: alpha(theme.text_primary(), 0.08),
                        width: 1.0,
                        radius: theme.radius_card().into(),
                    },
                    ..container::Style::default()
                }),
            );
        }
        container(
            scrollable(rows)
                .width(Length::Fill)
                .height(Length::Fill)
                .direction(style::thin_scrollbar())
                .style(style::scrollbar(theme)),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    };

    let footer = row![
        icons::icon(icons::info().clone(), 12.0, theme.text_muted()),
        text(
            theme,
            "O arquivo .desktop é copiado para ~/.config/autostart e o systemd --user é recarregado.",
            10.5,
            theme.text_muted(),
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let card = panel(
        theme,
        column![header, search, list, footer]
            .spacing(12)
            .width(Length::Fill)
            .height(Length::Fill),
        Padding::from(16.0),
    )
    .width(Length::Fixed(560.0))
    .height(Length::Fixed(500.0))
    .into();

    overlay(card, Message::CloseCatalog)
}

fn centered_message<'a>(theme: &'a RdeTheme, message: &'a str) -> Element<'a, Message> {
    container(text(theme, message, 12.0, theme.text_secondary()))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
}
