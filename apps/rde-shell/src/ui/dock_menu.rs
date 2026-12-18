//! Menu de contexto dos apps da dock.
//!
//! A superfície da dock é baixa (só a altura da pílula), então o menu é
//! desenhado na superfície de overlay, ancorado logo acima do ícone clicado
//! (calculado a partir do slot e do tamanho da superfície). O botão direito em
//! um app abre este menu; clicar fora ou Esc fecha.

use crate::ui::{Message, dock};
use iced::widget::{column, container, mouse_area, responsive};
use iced::{Alignment, Element, Length, Padding, Size};
use rde_ui::icons;
use rde_ui::prelude::*;

const MENU_WIDTH: f32 = 216.0;

#[allow(clippy::too_many_arguments)]
pub fn view<'a>(
    theme: &'a RdeTheme,
    id: &'a str,
    name: &'a str,
    pinned: bool,
    has_window: bool,
    index: usize,
    item_count: usize,
    icon_size: f32,
    margin: f32,
    appear: f32,
) -> Element<'a, Message> {
    let appear = appear.clamp(0.0, 1.0);

    let body = responsive(move |size: Size| {
        let center = dock::item_center_x(index, item_count, icon_size, size.width);
        let max_left = (size.width - MENU_WIDTH - 8.0).max(8.0);
        let left = (center - MENU_WIDTH / 2.0).clamp(8.0, max_left);
        // Sobe 8 px enquanto abre e assenta logo acima da dock.
        let bottom = dock::menu_bottom_offset(icon_size, margin) + (1.0 - appear) * 8.0;

        container(menu_card(theme, id, name, pinned, has_window))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Start)
            .align_y(Alignment::End)
            .padding(Padding {
                top: 0.0,
                right: 0.0,
                bottom,
                left,
            })
            .into()
    });

    mouse_area(body).on_press(Message::CloseOverlays).into()
}

fn menu_card<'a>(
    theme: &'a RdeTheme,
    id: &'a str,
    name: &'a str,
    pinned: bool,
    has_window: bool,
) -> Element<'a, Message> {
    let header = container(text(theme, name, 11.5, theme.text_muted()))
        .width(Length::Fill)
        .padding(Padding::from([4.0, 10.0]));

    let card = column![
        header,
        menu_divider(theme),
        menu_item(
            theme,
            MenuItemProps::new(
                "Abrir nova instância",
                Some(Message::LaunchNewWindow(id.to_string())),
            )
            .icon(icons::monitor().clone()),
        ),
        menu_item(
            theme,
            MenuItemProps::new(
                if pinned {
                    "Remover da dock"
                } else {
                    "Fixar na dock"
                },
                Some(Message::TogglePin(id.to_string())),
            )
            .icon(icons::pin().clone()),
        ),
        menu_divider(theme),
        menu_item(
            theme,
            MenuItemProps::new(
                "Fechar",
                has_window.then(|| Message::CloseApp(id.to_string())),
            )
            .icon(icons::x().clone())
            .danger(true),
        ),
    ]
    .spacing(2)
    .width(Length::Fill);

    // O cartão absorve o clique para não fechar o menu ao clicar entre itens.
    mouse_area(
        container(card)
            .width(Length::Fixed(MENU_WIDTH))
            .padding(Padding::from([6.0, 6.0]))
            .style(move |_| style::popover(theme)),
    )
    .on_press(Message::Noop)
    .into()
}
