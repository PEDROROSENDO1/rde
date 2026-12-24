//! Aba de aplicativos de inicialização (XDG Autostart + catálogo .desktop).

use crate::app::{Message, TasksApp};
use crate::sys::autostart::AutostartEntry;
use crate::view::common::{action_button, badge, empty_state, hairline, icon_tile, warning};
use iced::widget::{column, container, row, scrollable};
use iced::{Alignment, Background, Border, Element, Length, Padding};
use rde_ui::icons;
use rde_ui::prelude::*;

pub fn view<'a>(theme: &'a RdeTheme, app: &'a TasksApp) -> Element<'a, Message> {
    let mut toolbar_right = row![].spacing(8).align_y(Alignment::Center);
    if app.autostart_busy || app.autostart_loading {
        toolbar_right = toolbar_right.push(text(
            theme,
            if app.autostart_busy {
                "Aplicando alteração…"
            } else {
                "Lendo entradas…"
            },
            11.0,
            theme.text_muted(),
        ));
    }
    toolbar_right = toolbar_right.push(action_button(
        theme,
        "Adicionar app",
        Some(icons::plus().clone()),
        ButtonTone::Primary,
        Some(Message::OpenCatalog),
    ));

    let toolbar = container(
        row![
            icon_tile(theme, icons::grid_apps().clone(), theme.accent(), 30.0),
            column![
                strong(theme, "Apps de inicialização", 13.0, theme.text_primary()),
                text(
                    theme,
                    "Iniciados com a sessão via XDG Autostart e convertidos em unidades systemd --user.",
                    11.0,
                    theme.text_secondary(),
                ),
            ]
            .spacing(2)
            .width(Length::Fill),
            toolbar_right,
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding(Padding::from([12.0, 14.0]))
    .width(Length::Fill);

    let body: Element<'a, Message> = if app.autostart_entries.is_empty() {
        if app.autostart_loading {
            empty_state(
                theme,
                icons::grid_apps().clone(),
                "Carregando apps de inicialização…",
                "Lendo ~/.config/autostart e /etc/xdg/autostart em segundo plano.",
            )
        } else if let Some(err) = &app.autostart_error {
            empty_state(
                theme,
                icons::warning().clone(),
                "Não foi possível ler os apps de inicialização",
                err,
            )
        } else {
            empty_state(
                theme,
                icons::grid_apps().clone(),
                "Nenhum app de inicialização configurado",
                "Use “Adicionar app” para escolher um aplicativo instalado e iniciá-lo junto com a sessão.",
            )
        }
    } else {
        let mut list = column![].spacing(6).width(Length::Fill);
        for entry in &app.autostart_entries {
            list = list.push(entry_row(theme, app, entry));
        }
        container(
            scrollable(
                container(list).padding(Padding {
                    top: 2.0,
                    right: 14.0,
                    bottom: 12.0,
                    left: 14.0,
                }),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .direction(style::thin_scrollbar())
            .style(style::scrollbar(theme)),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    };

    let note = container(
        row![
            icons::icon(icons::info().clone(), 13.0, theme.text_muted()),
            text(
                theme,
                "Desativar cria um override em ~/.config/autostart com Hidden=true e recarrega o systemd --user. Arquivos do sistema em /etc/xdg/autostart nunca são alterados.",
                10.5,
                theme.text_muted(),
            ),
        ]
        .spacing(7)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([8.0, 14.0]))
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(alpha(theme.text_primary(), 0.025))),
        ..container::Style::default()
    });

    column![toolbar, hairline(theme), body, hairline(theme), note]
        .spacing(0)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn entry_row<'a>(
    theme: &'a RdeTheme,
    app: &'a TasksApp,
    entry: &'a AutostartEntry,
) -> Element<'a, Message> {
    let accent = if entry.enabled {
        theme.accent()
    } else {
        theme.text_muted()
    };
    let name_color = if entry.enabled {
        theme.text_primary()
    } else {
        theme.text_secondary()
    };
    let subtitle = if !entry.comment.is_empty() {
        entry.comment.clone()
    } else if !entry.exec.is_empty() {
        entry.exec.clone()
    } else {
        "Sem descrição".to_string()
    };

    let badges = row![
        badge(theme, accent, entry.origin_label()),
        if entry.enabled {
            badge(theme, theme.success(), "Ativo")
        } else {
            badge(theme, theme.text_muted(), "Desativado")
        },
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let mut info = column![
        row![
            strong(
                theme,
                crate::sys::elide(&entry.name, 44),
                12.5,
                name_color,
            ),
            badges,
        ]
        .spacing(6)
        .align_y(Alignment::Center),
        text(
            theme,
            crate::sys::elide(&subtitle, 96),
            11.5,
            theme.text_secondary(),
        ),
        text(
            theme,
            crate::sys::elide(&entry.exec, 110),
            10.5,
            theme.text_muted(),
        ),
    ]
    .spacing(2)
    .width(Length::Fill);

    if app.autostart_busy {
        info = info.push(text(
            theme,
            "Aguarde a operação atual terminar…",
            10.0,
            warning(theme),
        ));
    }

    let mut controls = row![].spacing(8).align_y(Alignment::Center);
    if entry.is_user_only() {
        controls = controls.push(icon_button(
            theme,
            icons::trash().clone(),
            Some("Remover entrada do usuário"),
            false,
            if app.autostart_busy {
                None
            } else {
                Some(Message::RemoveAutostart(entry.id.clone()))
            },
            28.0,
        ));
    }
    controls = controls.push(toggle_switch(theme, entry.enabled));

    let content = row![
        icon_tile(theme, icons::grid_apps().clone(), accent, 34.0),
        info,
        controls,
    ]
    .spacing(11)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let row_card = container(content)
        .padding(Padding::from([9.0, 12.0]))
        .width(Length::Fill);

    let toggle = if app.autostart_busy {
        None
    } else {
        Some(Message::ToggleAutostart {
            id: entry.id.clone(),
            enabled: !entry.enabled,
        })
    };

    pressable(row_card, toggle, move |hover, press| container::Style {
        background: Some(Background::Color(alpha(
            theme.text_primary(),
            0.03 + hover * 0.025 + press * 0.025,
        ))),
        text_color: Some(theme.text_primary()),
        border: Border {
            color: alpha(theme.text_primary(), 0.08 + hover * 0.05),
            width: 1.0,
            radius: theme.radius_card().into(),
        },
        ..container::Style::default()
    })
}
