//! Barra lateral padrão dos aplicativos (Files, Settings e futuros apps).
//!
//! O componente cuida apenas da estrutura visual (painel, cabeçalho,
//! rolagem, grupos, itens e rodapé). Os rótulos, ícones, itens ativos e
//! mensagens continuam sendo definidos por cada app.

use crate::icons;
use crate::theme::{RdeTheme, alpha};
use iced::widget::{Space, column, container, row, scrollable, svg};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};
use std::borrow::Cow;

use super::controls::{icon_badge, pressable, section_label, strong, text};

/// Largura fixa do painel da barra lateral (sem o separador de 1 px).
pub const SIDEBAR_WIDTH: f32 = 224.0;

/// Item navegável da barra lateral.
pub struct SidebarItem<'a, Message> {
    pub icon: svg::Handle,
    pub label: Cow<'a, str>,
    pub active: bool,
    /// Item secundário esmaecido (ex.: dispositivo desmontado).
    pub muted: bool,
    pub on_press: Message,
    /// Conteúdo extra após o rótulo (contagem, indicador de status etc.).
    pub trailing: Option<Element<'a, Message>>,
    /// Empurra o `trailing` para a borda direita com um espaço flexível.
    pub trailing_align_end: bool,
}

impl<'a, Message> SidebarItem<'a, Message> {
    pub fn new(
        icon: svg::Handle,
        label: impl Into<Cow<'a, str>>,
        active: bool,
        on_press: Message,
    ) -> Self {
        Self {
            icon,
            label: label.into(),
            active,
            muted: false,
            on_press,
            trailing: None,
            trailing_align_end: false,
        }
    }

    /// Exibe o item em tom esmaecido quando não está ativo.
    pub fn muted(mut self, muted: bool) -> Self {
        self.muted = muted;
        self
    }

    /// Adiciona um conteúdo extra à direita do rótulo.
    ///
    /// Com `align_end = true`, o conteúdo é alinhado à borda direita do item;
    /// com `false`, fica logo após o rótulo.
    pub fn trailing(mut self, trailing: impl Into<Element<'a, Message>>, align_end: bool) -> Self {
        self.trailing = Some(trailing.into());
        self.trailing_align_end = align_end;
        self
    }
}

/// Grupo de itens da barra lateral, com título em maiúsculas.
pub struct SidebarGroup<'a, Message> {
    pub label: &'a str,
    pub items: Vec<SidebarItem<'a, Message>>,
}

impl<'a, Message> SidebarGroup<'a, Message> {
    pub fn new(label: &'a str, items: Vec<SidebarItem<'a, Message>>) -> Self {
        Self { label, items }
    }
}

/// Propriedades do componente [`sidebar`].
pub struct SidebarProps<'a, Message> {
    pub icon: svg::Handle,
    pub title: &'a str,
    pub subtitle: &'a str,
    pub groups: Vec<SidebarGroup<'a, Message>>,
    pub footer: Element<'a, Message>,
}

/// Barra lateral padrão dos apps: painel de 224 px, separador vertical,
/// cabeçalho com badge, navegação rolável agrupada e rodapé.
pub fn sidebar<'a, Message: Clone + 'a>(
    theme: &'a RdeTheme,
    props: SidebarProps<'a, Message>,
) -> Element<'a, Message> {
    let SidebarProps {
        icon,
        title,
        subtitle,
        groups,
        footer,
    } = props;

    let header = row![
        icon_badge(theme, icon, true, 34.0),
        Space::new().width(10),
        column![
            strong(theme, title, 14.0, theme.text_primary()),
            text(theme, subtitle, 10.5, theme.text_muted()),
        ]
        .spacing(1),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let header = container(header).padding(Padding::from([14.0, 12.0]));

    let mut nav = column![].spacing(2).width(Length::Fill);
    for (index, group) in groups.into_iter().enumerate() {
        let top = if index == 0 { 8.0 } else { 14.0 };
        nav = nav.push(
            container(section_label(theme, group.label)).padding(Padding {
                top,
                right: 12.0,
                bottom: 4.0,
                left: 12.0,
            }),
        );
        for item in group.items {
            nav = nav.push(sidebar_item(theme, item));
        }
    }

    let nav = scrollable(container(nav).padding(Padding {
        top: 0.0,
        right: 8.0,
        bottom: 8.0,
        left: 8.0,
    }))
    .width(Length::Fill)
    .height(Length::Fill);

    let footer = container(footer).padding(Padding::from([10.0, 14.0]));

    let panel = container(
        column![header, nav, footer]
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fixed(SIDEBAR_WIDTH))
    .height(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(alpha(theme.text_primary(), 0.035))),
        ..container::Style::default()
    });

    let separator = container(Space::new())
        .width(Length::Fixed(1.0))
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(theme.text_primary(), 0.08))),
            ..container::Style::default()
        });

    row![panel, separator].height(Length::Fill).into()
}

fn sidebar_item<'a, Message: Clone + 'a>(
    theme: &'a RdeTheme,
    item: SidebarItem<'a, Message>,
) -> Element<'a, Message> {
    let fg = if item.active {
        theme.accent()
    } else if item.muted {
        theme.text_muted()
    } else {
        theme.text_secondary()
    };

    let mut line = row![
        icons::icon(item.icon, 15.0, fg),
        Space::new().width(9),
        text(theme, item.label, 12.5, fg),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if let Some(trailing) = item.trailing {
        if item.trailing_align_end {
            line = line.push(Space::new().width(Length::Fill));
        }
        line = line.push(trailing);
    }

    let content = container(line)
        .padding(Padding::from([7.0, 9.0]))
        .width(Length::Fill);

    let active = item.active;
    pressable(content, Some(item.on_press), move |hover, press| {
        container::Style {
            background: Some(Background::Color(if active {
                alpha(theme.accent(), 0.14 + hover * 0.05)
            } else {
                alpha(theme.text_primary(), hover * 0.06 + press * 0.07)
            })),
            text_color: Some(fg),
            border: Border {
                color: if active {
                    alpha(theme.accent(), 0.32)
                } else {
                    Color::TRANSPARENT
                },
                width: 1.0,
                radius: theme.radius_button().into(),
            },
            ..container::Style::default()
        }
    })
}
