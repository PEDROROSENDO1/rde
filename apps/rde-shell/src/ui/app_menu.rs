//! Menu de contexto do aplicativo focado, ancorado no nome da HeaderBar.
//!
//! O menu combina as ações declaradas pelo próprio `.desktop`
//! (`[Desktop Action …]`) com ações de janela do compositor. Assim ele mostra
//! opções reais do app — abrir uma janela privativa, nova janela etc. — e não
//! um "Arquivo/Editar" genérico que não teria efeito.

use crate::ui::Message;
use iced::widget::{Space, column, container, mouse_area, row};
use iced::{Alignment, Element, Length, Padding};
use rde_core::DesktopAction;
use rde_ui::icons;
use rde_ui::prelude::*;

const MENU_WIDTH: f32 = 236.0;

#[allow(clippy::too_many_arguments)]
pub fn view<'a>(
    theme: &'a RdeTheme,
    app_name: &'a str,
    app_id: &'a str,
    actions: &'a [DesktopAction],
    pinned: bool,
    has_window: bool,
    top_bar_height: f32,
    appear: f32,
) -> Element<'a, Message> {
    let appear = appear.clamp(0.0, 1.0);
    let mut items = column![].spacing(2).width(Length::Fill);

    let title = row![
        container(text(theme, app_name, 12.5, theme.text_primary()))
            .width(Length::Fill)
            .align_y(Alignment::Center),
        text(theme, "Aplicativo", 9.5, theme.text_muted()),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let mut header = column![title].width(Length::Fill);
    if !actions.is_empty() {
        header = header.push(Space::new().height(4));
        header = header.push(menu_divider(theme));
        header = header.push(Space::new().height(4));
    }
    items = items.push(container(header).padding(Padding::from([2.0, 8.0])));

    for action in actions {
        items = items.push(menu_item(
            theme,
            MenuItemProps::new(
                &action.name,
                Some(Message::LaunchAppAction {
                    app: app_id.to_string(),
                    action: action.id.clone(),
                }),
            )
            .icon(icons::chevron_right().clone()),
        ));
    }

    if !actions.is_empty() {
        items = items.push(Space::new().height(4));
        items = items.push(menu_divider(theme));
        items = items.push(Space::new().height(4));
    }

    items = items.push(menu_item(
        theme,
        MenuItemProps::new(
            "Nova janela",
            Some(Message::LaunchNewWindow(app_id.to_string())),
        )
        .icon(icons::monitor().clone()),
    ));
    items = items.push(menu_item(
        theme,
        MenuItemProps::new(
            if pinned {
                "Remover da dock"
            } else {
                "Fixar na dock"
            },
            Some(Message::TogglePin(app_id.to_string())),
        )
        .icon(icons::pin().clone()),
    ));

    if has_window {
        items = items.push(Space::new().height(4));
        items = items.push(menu_divider(theme));
        items = items.push(Space::new().height(4));
        items = items.push(menu_item(
            theme,
            MenuItemProps::new("Minimizar janela", Some(Message::MinimizeFocused))
                .icon(icons::chevron_down().clone()),
        ));
        items = items.push(menu_item(
            theme,
            MenuItemProps::new("Fechar janela", Some(Message::CloseFocused))
                .icon(icons::x().clone())
                .danger(true),
        ));
    }

    let card = container(items)
        .width(Length::Fixed(MENU_WIDTH))
        .padding(Padding::from([8.0, 8.0]))
        .style(move |_| style::popover(theme));

    // O cartão absorve o clique; clicar fora fecha o menu.
    let card = mouse_area(card).on_press(Message::Noop);

    let layer = container(card)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Start)
        .align_y(Alignment::Start)
        .padding(Padding {
            // Anima só o cartão (o fundo que fecha o menu fica parado): ele
            // sobe alguns pixels e assenta abaixo da barra, sem sobrepor a
            // headerbar nem mover a área de clique.
            top: top_bar_height + 6.0 + (1.0 - appear) * 10.0,
            right: 0.0,
            bottom: 0.0,
            left: 12.0,
        });

    mouse_area(layer).on_press(Message::CloseOverlays).into()
}
