//! Menus tradicionais da headerbar (Arquivo, Editar, Exibir, Ajuda).
//!
//! O popup é desenhado na superfície de overlay (ou no stack do preview), com
//! a posição calculada a partir da mesma geometria fixa usada pelos rótulos da
//! barra. Assim ele abre exatamente sob o rótulo clicado e os itens ficam
//! alinhados entre si. Passar o ponteiro por outro rótulo troca de menu; sair
//! da barra/popup agenda o fechamento.
//!
//! O shell anima o próprio popup, por isso não usamos o `dropdown_menu` do
//! iced-shadcn (que não suporta troca por hover nem fechar ao sair).

use crate::ui::{InfoPage, MenuAction, MenuBar, Message};
use iced::widget::{column, container, mouse_area};
use iced::{Alignment, Element, Length, Padding};
use rde_core::truncate_label;
use rde_ui::prelude::*;
use std::borrow::Cow;

/// Padding lateral da barra (o grupo da esquerda começa aqui).
pub const SIDE_PADDING: f32 = 12.0;
/// Largura do botão da marca (foguete).
pub const MARK_WIDTH: f32 = 24.0;
pub const MARK_GAP: f32 = 6.0;
/// Tamanho da fonte do nome do app na headerbar.
pub const NAME_FONT_SIZE: f32 = 11.5;
/// Espaço entre o nome do app e o primeiro menu.
pub const NAME_GAP: f32 = 8.0;
/// Padding horizontal de cada rótulo de menu (somado à largura fixa).
pub const LABEL_PADDING: f32 = 8.0;
/// Largura fixa de cada rótulo, incluindo o padding do botão.
pub const LABEL_WIDTHS: [f32; 4] = [64.0, 58.0, 58.0, 52.0];
pub const POPUP_WIDTH: f32 = 224.0;
pub const POPUP_GAP: f32 = 6.0;
pub const ITEM_HEIGHT: f32 = 30.0;
const SEPARATOR_HEIGHT: f32 = 9.0;
const CARD_PADDING: f32 = 6.0;
const CARD_SPACING: f32 = 2.0;

/// Item lógico de um menu da barra.
pub enum Entry {
    Item {
        label: &'static str,
        action: Option<Message>,
    },
    Separator,
}

/// Conteúdo de cada menu. `focused` habilita as ações que dependem de uma
/// janela do app em foco.
pub fn entries(menu: MenuBar, focused: bool) -> Vec<Entry> {
    match menu {
        MenuBar::File => vec![
            Entry::Item {
                label: "Nova janela",
                action: focused.then_some(Message::MenuAction(MenuAction::NewWindow)),
            },
            Entry::Item {
                label: "Fechar janela",
                action: focused.then_some(Message::MenuAction(MenuAction::CloseWindow)),
            },
            Entry::Separator,
            Entry::Item {
                label: "Preferências",
                action: Some(Message::LaunchSettings),
            },
            Entry::Separator,
            Entry::Item {
                label: "Sair do RocketDesktop",
                action: Some(Message::MenuAction(MenuAction::Quit)),
            },
        ],
        MenuBar::Edit => vec![
            // Sem integração com o app focado, estas ações ficam visíveis e
            // desabilitadas (em vez de fingir que funcionam).
            Entry::Item {
                label: "Desfazer",
                action: None,
            },
            Entry::Item {
                label: "Refazer",
                action: None,
            },
            Entry::Separator,
            Entry::Item {
                label: "Recortar",
                action: None,
            },
            Entry::Item {
                label: "Copiar",
                action: None,
            },
            Entry::Item {
                label: "Colar",
                action: None,
            },
            Entry::Item {
                label: "Selecionar tudo",
                action: None,
            },
        ],
        MenuBar::View => vec![
            Entry::Item {
                label: "Aplicativos",
                action: Some(Message::OpenLauncher),
            },
            Entry::Item {
                label: "Central de controle",
                action: Some(Message::ToggleControlCenter),
            },
            Entry::Separator,
            Entry::Item {
                label: "Recarregar configuração",
                action: Some(Message::ConfigChanged),
            },
        ],
        MenuBar::Help => vec![
            Entry::Item {
                label: "Atalhos de teclado",
                action: Some(Message::ShowInfo(InfoPage::Shortcuts)),
            },
            Entry::Item {
                label: "Sobre o RocketDesktop",
                action: Some(Message::ShowInfo(InfoPage::About)),
            },
        ],
    }
}

/// Largura total do rótulo (conteúdo + padding do botão).
pub fn label_width(menu: MenuBar) -> f32 {
    LABEL_WIDTHS[menu.index()]
}

/// Rótulo visível do app focado na headerbar (mesma truncagem em todo o shell).
pub fn app_label(active_app: Option<&str>) -> Cow<'_, str> {
    let label = active_app.unwrap_or("Desktop");
    truncate_label(label, 16).0
}

fn app_name_width(theme: &RdeTheme, active_app: Option<&str>) -> f32 {
    let label = app_label(active_app);
    rde_ui::fonts::text_width(&theme.tokens, &label, NAME_FONT_SIZE, true)
}

/// X onde o primeiro rótulo começa (padding da barra + marca + nome + gap).
pub fn menu_start_x(theme: &RdeTheme, active_app: Option<&str>) -> f32 {
    SIDE_PADDING + MARK_WIDTH + MARK_GAP + app_name_width(theme, active_app) + NAME_GAP
}

/// X do rótulo `menu` (e da borda esquerda do popup correspondente).
pub fn menu_x(theme: &RdeTheme, menu: MenuBar, active_app: Option<&str>) -> f32 {
    menu_start_x(theme, active_app) + LABEL_WIDTHS[..menu.index()].iter().sum::<f32>()
}

/// Altura do cartão (itens + separadores + espaçamento + padding).
pub fn popup_height(menu: MenuBar) -> f32 {
    let entries = entries(menu, true);
    let count = entries.len() as f32;
    let content: f32 = entries
        .iter()
        .map(|entry| match entry {
            Entry::Item { .. } => ITEM_HEIGHT,
            Entry::Separator => SEPARATOR_HEIGHT,
        })
        .sum();
    CARD_PADDING * 2.0 + content + CARD_SPACING * (count - 1.0).max(0.0)
}

/// Retângulo do popup (x, y, largura, altura) para a região de input da
/// superfície de overlay.
pub fn popup_rect(
    theme: &RdeTheme,
    menu: MenuBar,
    active_app: Option<&str>,
    top_bar_height: f32,
) -> (f32, f32, f32, f32) {
    (
        menu_x(theme, menu, active_app),
        top_bar_height + POPUP_GAP,
        POPUP_WIDTH,
        popup_height(menu),
    )
}

/// Popup do menu na superfície de overlay.
pub fn overlay<'a>(
    theme: &'a RdeTheme,
    menu: MenuBar,
    active_app: Option<&str>,
    focused: bool,
    top_bar_height: f32,
    appear: f32,
) -> Element<'a, Message> {
    let appear = appear.clamp(0.0, 1.0);

    let mut items = column![].spacing(CARD_SPACING).width(Length::Fill);
    for entry in entries(menu, focused) {
        match entry {
            Entry::Item { label, action } => {
                items = items.push(menu_item(theme, MenuItemProps::new(label, action)));
            }
            Entry::Separator => items = items.push(menu_divider_spaced(theme, SEPARATOR_HEIGHT)),
        }
    }

    let card = container(items)
        .width(Length::Fixed(POPUP_WIDTH))
        .padding(Padding::from([CARD_PADDING, CARD_PADDING]))
        .style(move |_| style::popover(theme));

    // O cartão absorve o clique e informa quando o ponteiro entra/sai; o shell
    // agenda o fechamento ao sair da barra ou do popup.
    let card = mouse_area(card)
        .on_press(Message::Noop)
        .on_enter(Message::MenuBarHover)
        .on_exit(Message::MenuBarLeave);

    // Sem scrim de tela cheia: os rótulos da barra continuam hoveráveis (troca
    // de menu ao passar por cima) e cliques fora não ficam presos.
    container(card)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Start)
        .align_y(Alignment::Start)
        .padding(Padding {
            top: top_bar_height + POPUP_GAP + (1.0 - appear) * 6.0,
            right: 0.0,
            bottom: 0.0,
            left: menu_x(theme, menu, active_app),
        })
        .into()
}
