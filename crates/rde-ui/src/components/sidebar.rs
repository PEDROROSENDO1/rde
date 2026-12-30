//! Barra lateral padrão dos aplicativos (Files, Settings e futuros apps).
//!
//! O componente cuida apenas da estrutura visual (painel, cabeçalho,
//! rolagem, grupos, itens e rodapé). Os rótulos, ícones, itens ativos e
//! mensagens continuam sendo definidos por cada app.

use crate::icons;
use crate::style;
use crate::theme::{RdeTheme, alpha};
use iced::widget::{Space, column, container, mouse_area, row, scrollable, svg};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};
use std::borrow::Cow;

use super::controls::{pressable, section_label, text};

/// Largura total da barra lateral, incluindo o separador vertical.
pub const SIDEBAR_WIDTH: f32 = 224.0;

/// Largura do separador vertical desenhado na borda direita da barra lateral.
///
/// O separador fica dentro da largura da sidebar, sobre o fundo desfocado,
/// em vez de ocupar uma coluna extra fora da região de blur.
pub const SIDEBAR_SEPARATOR_WIDTH: f32 = 1.0;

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
    /// Mensagem opcional ao entrar com o ponteiro (usada por arrasto/drop).
    pub on_enter: Option<Message>,
    /// Mensagem opcional ao sair com o ponteiro.
    pub on_exit: Option<Message>,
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
            on_enter: None,
            on_exit: None,
        }
    }

    /// Dispara uma mensagem quando o ponteiro entra no item.
    pub fn on_enter(mut self, message: Message) -> Self {
        self.on_enter = Some(message);
        self
    }

    /// Dispara uma mensagem quando o ponteiro sai do item.
    pub fn on_exit(mut self, message: Message) -> Self {
        self.on_exit = Some(message);
        self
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
    pub groups: Vec<SidebarGroup<'a, Message>>,
    /// Rodapé opcional (atalhos, status etc.). Não use para branding do app.
    pub footer: Option<Element<'a, Message>>,
}

/// Barra lateral padrão dos apps: painel de 224 px, separador vertical,
/// navegação rolável agrupada e rodapé opcional.
pub fn sidebar<'a, Message: Clone + 'a>(
    theme: &'a RdeTheme,
    props: SidebarProps<'a, Message>,
) -> Element<'a, Message> {
    let SidebarProps { groups, footer } = props;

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
    .direction(style::thin_scrollbar())
    .style(style::scrollbar(theme))
    .width(Length::Fill)
    .height(Length::Fill);

    let mut body = column![nav].width(Length::Fill).height(Length::Fill);
    if let Some(footer) = footer {
        body = body.push(container(footer).padding(Padding::from([10.0, 14.0])));
    }

    let panel = container(body)
        .width(Length::Fixed(SIDEBAR_WIDTH - SIDEBAR_SEPARATOR_WIDTH))
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(style::window_chrome_background(theme))),
            ..container::Style::default()
        });

    let separator_line = container(Space::new())
        .width(Length::Fixed(SIDEBAR_SEPARATOR_WIDTH))
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(theme.text_primary(), 0.08))),
            ..container::Style::default()
        });
    let separator = container(separator_line)
        .width(Length::Fixed(SIDEBAR_SEPARATOR_WIDTH))
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(style::window_chrome_background(theme))),
            ..container::Style::default()
        });

    row![panel, separator].height(Length::Fill).into()
}

fn sidebar_item<'a, Message: Clone + 'a>(
    theme: &'a RdeTheme,
    item: SidebarItem<'a, Message>,
) -> Element<'a, Message> {
    let on_enter = item.on_enter;
    let on_exit = item.on_exit;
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
    let base = pressable(content, Some(item.on_press), move |hover, press| {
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
    });
    if on_enter.is_none() && on_exit.is_none() {
        return base;
    }
    let mut area = mouse_area(base);
    if let Some(message) = on_enter {
        area = area.on_enter(message);
    }
    if let Some(message) = on_exit {
        area = area.on_exit(message);
    }
    area.into()
}
