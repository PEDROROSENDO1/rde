//! Barra de abas reutilizável para os aplicativos do RDE.
//!
//! O componente é deliberadamente genérico: cada app fornece os itens com
//! rótulo, estado ativo/sujo e as mensagens de selecionar, renomear e fechar.
//! O visual segue os tokens do [`RdeTheme`] e os botões usam o [`Pressable`]
//! próprio do design system, com hover/press interpolados.

use crate::components::controls::{icon_button, strong, text};
use crate::icons;
use crate::theme::{RdeTheme, alpha};
use crate::widgets::Pressable;
use iced::widget::{Space, column, container, row, scrollable};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};
use rde_core::truncate_label;

/// Dados e ações de uma aba individual.
pub struct TabItem<'a, Message> {
    /// Texto exibido na aba (o componente trunca rótulos longos).
    pub label: &'a str,
    /// A aba está selecionada?
    pub active: bool,
    /// Exibe o indicador `●` de alterações não salvas.
    pub dirty: bool,
    /// Mensagem emitida ao clicar no corpo da aba.
    pub on_select: Message,
    /// Ação do botão de renomear; `None` desabilita o botão.
    pub on_rename: Option<Message>,
    /// Ação do botão de fechar; `None` desabilita o botão.
    pub on_close: Option<Message>,
    /// Tooltip do botão de renomear.
    pub rename_tooltip: Option<&'a str>,
    /// Tooltip do botão de fechar.
    pub close_tooltip: Option<&'a str>,
}

/// Propriedades da barra de abas.
pub struct TabBarProps<'a, Message> {
    /// Abas na ordem em que aparecem.
    pub items: Vec<TabItem<'a, Message>>,
    /// Ação do botão `+`; `None` oculta o botão.
    pub on_new: Option<Message>,
    /// Tooltip do botão `+`.
    pub new_tooltip: Option<&'a str>,
}

/// Renderiza a barra de abas com rolagem horizontal e botão opcional de nova aba.
pub fn tab_bar<'a, Message: Clone + 'a>(
    theme: &'a RdeTheme,
    props: TabBarProps<'a, Message>,
) -> Element<'a, Message> {
    let mut tabs = row![].spacing(4).align_y(Alignment::Center);

    for item in props.items {
        let (short, _) = truncate_label(item.label, 26);
        let label = short.into_owned();
        let foreground = if item.active {
            theme.text_primary()
        } else {
            theme.text_secondary()
        };

        let mut label_row = row![].spacing(6).align_y(Alignment::Center);
        if item.dirty {
            label_row = label_row.push(text(theme, "●", 9.0, theme.accent()));
        }
        label_row = label_row.push(if item.active {
            strong(theme, label, 12.5, foreground)
        } else {
            text(theme, label, 12.5, foreground)
        });

        let label_content = container(label_row)
            .height(Length::Fixed(28.0))
            .align_y(Alignment::Center)
            .padding(Padding::from([0.0, 10.0]));

        let label_button: Element<'a, Message> =
            Pressable::new(label_content, Some(item.on_select), move |hover, press| {
                let emphasis = (hover * 0.05 + press * 0.05).clamp(0.0, 0.2);
                container::Style {
                    background: Some(Background::Color(alpha(theme.text_primary(), emphasis))),
                    text_color: Some(foreground),
                    border: Border {
                        radius: 7.0.into(),
                        ..Border::default()
                    },
                    ..container::Style::default()
                }
            })
            .into();

        let mut tab_row = row![label_button].align_y(Alignment::Center);
        if item.on_rename.is_some() {
            tab_row = tab_row.push(icon_button(
                theme,
                icons::pencil().clone(),
                item.rename_tooltip,
                false,
                item.on_rename,
                26.0,
            ));
        }
        if item.on_close.is_some() {
            tab_row = tab_row.push(icon_button(
                theme,
                icons::x().clone(),
                item.close_tooltip,
                false,
                item.on_close,
                26.0,
            ));
        }

        let active = item.active;
        let tab = container(tab_row)
            .height(Length::Fixed(34.0))
            .padding(Padding::from([0.0, 4.0]))
            .style(move |_| container::Style {
                background: Some(Background::Color(if active {
                    alpha(theme.accent(), 0.16)
                } else {
                    alpha(theme.text_primary(), 0.035)
                })),
                text_color: Some(if active {
                    theme.text_primary()
                } else {
                    theme.text_secondary()
                }),
                border: Border {
                    color: if active {
                        alpha(theme.accent(), 0.38)
                    } else {
                        alpha(theme.text_primary(), 0.08)
                    },
                    width: 1.0,
                    radius: 8.0.into(),
                },
                ..container::Style::default()
            });

        tabs = tabs.push(tab);
    }

    let strip = scrollable(tabs)
        .direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::hidden(),
        ))
        .width(Length::Fill)
        .height(Length::Fixed(36.0));

    let mut controls = row![strip].align_y(Alignment::Center).spacing(4);
    if let Some(on_new) = props.on_new {
        controls = controls.push(icon_button(
            theme,
            icons::plus().clone(),
            props.new_tooltip,
            false,
            Some(on_new),
            28.0,
        ));
    }

    let bar = container(controls)
        .width(Length::Fill)
        .height(Length::Fixed(40.0))
        .align_y(Alignment::Center)
        .padding(Padding::from([4.0, 8.0]))
        .style(move |_| container::Style {
            background: Some(Background::Color(theme.panel())),
            ..container::Style::default()
        });

    let line = container(Space::new())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(theme.border())),
            ..container::Style::default()
        });

    column![bar, line].width(Length::Fill).into()
}

/// Estilo auxiliar para indicar a aba ativa em cabeçalhos de apps.
pub fn active_tab_tint(theme: &RdeTheme) -> Color {
    alpha(theme.accent(), 0.16)
}
