//! Componentes compartilhados de menus e popovers.

use crate::icons;
use crate::theme::{RdeTheme, alpha};
use iced::widget::svg;
use iced::widget::{Space, column, container, row};
use iced::{Alignment, Background, Border, Element, Length, Padding};

use super::controls::{button_align, pressable, strong, text};

/// Propriedades de um item de menu.
pub struct MenuItemProps<'a, Message> {
    pub icon: Option<svg::Handle>,
    pub label: &'a str,
    pub danger: bool,
    pub height: f32,
    pub icon_size: f32,
    pub horizontal_padding: f32,
    pub icon_gap: f32,
    pub hint: Option<&'a str>,
    pub on_press: Option<Message>,
}

impl<'a, Message> MenuItemProps<'a, Message> {
    pub fn new(label: &'a str, on_press: Option<Message>) -> Self {
        Self {
            icon: None,
            label,
            danger: false,
            height: 32.0,
            icon_size: 14.0,
            horizontal_padding: 8.0,
            icon_gap: 9.0,
            hint: None,
            on_press,
        }
    }

    /// Atalho/observação curta exibida à direita (ex.: `Ctrl+C`).
    pub fn hint(mut self, hint: &'a str) -> Self {
        self.hint = Some(hint);
        self
    }

    pub fn icon(mut self, icon: svg::Handle) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub fn icon_size(mut self, size: f32) -> Self {
        self.icon_size = size;
        self
    }

    pub fn horizontal_padding(mut self, padding: f32) -> Self {
        self.horizontal_padding = padding;
        self
    }
}

/// Item de menu com ícone opcional, estado desabilitado (`on_press: None`) e
/// tom de perigo.
pub fn menu_item<'a, Message: Clone + 'a>(
    theme: &'a RdeTheme,
    props: MenuItemProps<'a, Message>,
) -> Element<'a, Message> {
    let enabled = props.on_press.is_some();
    let color = if !enabled {
        theme.text_muted()
    } else if props.danger {
        theme.danger()
    } else {
        theme.text_primary()
    };

    let mut content = row![].align_y(Alignment::Center).width(Length::Fill);
    if let Some(icon) = props.icon {
        content = content.push(icons::icon(icon, props.icon_size, color));
        content = content.push(Space::new().width(props.icon_gap));
    }
    content = content.push(text(theme, props.label, 12.0, color));
    if let Some(hint) = props.hint {
        content = content.push(Space::new().width(Length::Fill));
        content = content.push(text(theme, hint, 10.5, theme.text_muted()));
    }

    let content = container(button_align(content, Alignment::Start))
        .width(Length::Fill)
        .height(Length::Fixed(props.height))
        .padding(Padding::from([0.0, props.horizontal_padding]));

    pressable(content, props.on_press, move |hover, press| {
        if enabled {
            let emphasis = hover * 0.08 + press * 0.05;
            container::Style {
                background: Some(Background::Color(alpha(color, emphasis))),
                text_color: Some(color),
                border: Border {
                    radius: theme.radius_button().into(),
                    ..Border::default()
                },
                ..container::Style::default()
            }
        } else {
            container::Style::default()
        }
    })
}

/// Divisor horizontal de 1 px usado entre grupos de itens de menu.
pub fn menu_divider<'a, Message: 'a>(theme: &'a RdeTheme) -> Element<'a, Message> {
    container(Space::new())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(theme.text_primary(), 0.10))),
            ..container::Style::default()
        })
        .into()
}

/// Divisor horizontal com uma faixa de altura fixa (usado no menu da barra).
pub fn menu_divider_spaced<'a, Message: 'a>(
    theme: &'a RdeTheme,
    height: f32,
) -> Element<'a, Message> {
    let line = container(Space::new())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(theme.text_primary(), 0.10))),
            ..container::Style::default()
        });

    container(line)
        .width(Length::Fill)
        .height(Length::Fixed(height))
        .align_y(Alignment::Center)
        .into()
}

/// Cabeçalho padrão de popover: badge de ícone + título/subtítulo + conteúdo
/// opcional à direita (valor, switch ou botão).
pub fn popover_header<'a, Message: 'a>(
    theme: &'a RdeTheme,
    icon: svg::Handle,
    icon_active: bool,
    title: &'a str,
    subtitle: impl iced::widget::text::IntoFragment<'a>,
    trailing: Element<'a, Message>,
) -> Element<'a, Message> {
    row![
        super::controls::icon_badge(theme, icon, icon_active, 34.0),
        Space::new().width(9),
        column![
            strong(theme, title, 13.0, theme.text_primary()),
            text(theme, subtitle, 11.0, theme.text_muted()),
        ]
        .spacing(1),
        Space::new().width(Length::Fill),
        trailing,
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}
