//! Barra de título com decoração do cliente (**CSD** — Client-Side Decorations).
//!
//! A barra é desenhada pelo próprio app (`decorations: false` nas
//! `window::Settings`). À esquerda ficam o ícone e o título do app; no meio há
//! um espaço livre para conteúdo específico do app (busca, toolbar etc.); à
//! direita ficam os controles de janela **no mesmo estilo dos botões do Pila**
//! (bolinhas coloridas: minimizar amarela, maximizar verde, fechar vermelha,
//! acinzentadas quando a janela perde o foco, com glifo escuro no hover).
//!
//! # Estado
//!
//! O componente é puramente visual: o app pai guarda o `window::Id` e o estado
//! de foco, e traduz os cliques em mensagens próprias. O despacho para as
//! ações do `iced` fica centralizado em [`HeaderBarAction::task`].
//!
//! # Wayland e compositores tiling (Pila, Hyprland, niri, Sway)
//!
//! O arrasto usa `mouse_area` + `iced::window::drag(window_id)`, que no Wayland
//! inicia `xdg_toplevel::move`. Em compositores **tiling** (ou em regras que
//! forçam tiling no Pila) o compositor pode ignorar o pedido de movimento ou
//! interpretá-lo como alternar floating: o fallback natural é o próprio
//! compositor gerenciar a janela. O drag é conveniência, nunca requisito para
//! nenhuma funcionalidade do app.
//!
//! No Pila especificamente, `decorations: false` faz o winit pedir
//! `zxdg_decoration_manager_v1` no modo client-side, e o compositor respeita
//! isso salvo uma regra de janela com `title-bar = true`.

use super::controls::icon_badge;
use crate::fonts::bold_font;
use crate::icons;
use crate::style;
use crate::theme::{RdeTheme, alpha};
use crate::widgets::TrafficButton;
use iced::widget::svg;
use iced::widget::text::Wrapping;
use iced::widget::{Space, column, container, mouse_area, row};
use iced::{Alignment, Background, Color, Element, Length, Padding, Task, window};
use std::borrow::Cow;

/// Altura total da barra de título, incluindo o separador inferior de 1 px.
pub const HEADER_BAR_HEIGHT: f32 = 40.0;

/// Cores dos botões do Pila (`rpila/src/decoration.rs`).
const PILA_CLOSE: Color = Color::from_rgb(1.0, 0.373, 0.341);
const PILA_MINIMIZE: Color = Color::from_rgb(0.996, 0.737, 0.180);
const PILA_MAXIMIZE: Color = Color::from_rgb(0.157, 0.784, 0.251);
const PILA_UNFOCUSED: Color = Color::from_rgb(0.33, 0.35, 0.39);

/// Ação de controle de janela emitida pela [`header_bar`].
///
/// Os apps podem usá-la diretamente no próprio enum de `Message`
/// (`Message::HeaderBar(HeaderBarAction)`) e despachar com
/// [`HeaderBarAction::task`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderBarAction {
    /// Arrastar a janela pela barra (`xdg_toplevel::move` no Wayland).
    Drag,
    /// Minimizar a janela.
    Minimize,
    /// Alternar entre maximizada e restaurada.
    ToggleMaximize,
    /// Fechar a janela (encerra o app quando é a única janela).
    Close,
}

impl HeaderBarAction {
    /// Converte a ação na `Task` correspondente do `iced`.
    ///
    /// Em Wayland:
    /// - `Drag` vira `xdg_toplevel::move` (pode ser ignorado em compositores
    ///   tiling — ver a documentação do módulo);
    /// - `Minimize` vira `xdg_toplevel::set_minimized`;
    /// - `ToggleMaximize` usa `set_maximized`/`unset_maximized`;
    /// - `Close` pede o fechamento ao compositor.
    pub fn task<T>(self, window_id: window::Id) -> Task<T> {
        match self {
            Self::Drag => window::drag(window_id),
            Self::Minimize => window::minimize(window_id, true),
            Self::ToggleMaximize => window::toggle_maximize(window_id),
            Self::Close => window::close(window_id),
        }
    }
}

/// Propriedades da [`header_bar`].
pub struct HeaderBarProps<'a, Message> {
    /// Título exibido à esquerda (use `Cow::Owned` para títulos dinâmicos).
    pub title: Cow<'a, str>,
    /// Ícone/badge opcional à esquerda do título.
    pub icon: Option<svg::Handle>,
    /// Conteúdo específico do app entre o título e os controles de janela
    /// (ex.: campo de busca nas Configurações, toolbar no Arquivos). Ocupa o
    /// espaço livre da barra e pode ter largura própria ou `Fill`.
    pub content: Option<Element<'a, Message>>,
    /// Se a janela está focada: os botões do Pila ficam coloridos quando
    /// focada e cinza quando sem foco.
    pub focused: bool,
    /// Emitida ao pressionar a área de arrasto da barra.
    pub on_drag: Message,
    pub on_minimize: Message,
    pub on_toggle_maximize: Message,
    pub on_close: Message,
}

/// Barra de título CSD: 40 px de altura, fundo e separador alinhados à barra
/// lateral, título à esquerda, conteúdo opcional no meio e controles de janela
/// estilo Pila à direita.
pub fn header_bar<'a, Message: Clone + 'a>(
    theme: &'a RdeTheme,
    props: HeaderBarProps<'a, Message>,
) -> Element<'a, Message> {
    let HeaderBarProps {
        title,
        icon,
        content,
        focused,
        on_drag,
        on_minimize,
        on_toggle_maximize,
        on_close,
    } = props;

    let mut left = row![].align_y(Alignment::Center).spacing(8);
    if let Some(icon) = icon {
        left = left.push(icon_badge(theme, icon, true, 24.0));
    }
    let title = iced::widget::text(title)
        .size(12.5)
        .font(bold_font(&theme.tokens))
        .color(theme.text_primary())
        .wrapping(Wrapping::None);
    left = left.push(title);

    let left = container(left)
        .height(Length::Fill)
        .align_y(Alignment::Center)
        .padding(Padding {
            top: 0.0,
            right: 10.0,
            bottom: 0.0,
            left: 12.0,
        });

    let middle: Element<'a, Message> = match content {
        Some(content) => container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .align_x(Alignment::Center)
            .padding(Padding {
                top: 0.0,
                right: 8.0,
                bottom: 0.0,
                left: 0.0,
            })
            .into(),
        None => Space::new().width(Length::Fill).into(),
    };

    // Células de 26 px lado a lado, como no Pila (`button-layout` atual:
    // `:minimize,maximize,close`). A ordem e as cores reproduzem a barra do
    // compositor para os apps parecerem nativos entre si.
    let controls = container(
        row![
            TrafficButton::new(
                icons::window_minimize().clone(),
                PILA_MINIMIZE,
                PILA_UNFOCUSED,
                focused,
                HEADER_BAR_HEIGHT - 1.0,
                on_minimize,
            ),
            TrafficButton::new(
                icons::window_maximize().clone(),
                PILA_MAXIMIZE,
                PILA_UNFOCUSED,
                focused,
                HEADER_BAR_HEIGHT - 1.0,
                on_toggle_maximize,
            ),
            TrafficButton::new(
                icons::window_close().clone(),
                PILA_CLOSE,
                PILA_UNFOCUSED,
                focused,
                HEADER_BAR_HEIGHT - 1.0,
                on_close,
            ),
        ]
        .align_y(Alignment::Center),
    )
    .height(Length::Fill)
    .align_y(Alignment::Center);

    let content = row![left, middle, controls]
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(Alignment::Center);

    // O `mouse_area` fica por fora, mas widgets interativos filhos (busca,
    // botões da toolbar, controles do Pila) capturam o clique antes; só a área
    // livre inicia `window::drag`.
    let content = mouse_area(content)
        .on_press(on_drag)
        .interaction(iced::mouse::Interaction::Grab);

    let hairline = container(Space::new())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(theme.text_primary(), 0.08))),
            ..container::Style::default()
        });

    container(column![content, hairline])
        .width(Length::Fill)
        .height(Length::Fixed(HEADER_BAR_HEIGHT))
        .style(move |_| container::Style {
            background: Some(Background::Color(style::window_chrome_background(theme))),
            text_color: Some(theme.text_primary()),
            ..container::Style::default()
        })
        .into()
}
