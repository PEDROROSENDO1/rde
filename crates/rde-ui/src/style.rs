//! Estilos de superfície reutilizáveis.
//!
//! Centralizar aqui evita que cada superfície (headerbar, dock, popover,
//! launchpad, apps) reinvente bordas, sombras e raios.

use crate::theme::{RdeTheme, alpha};
use iced::widget::{container, scrollable, text_input as iced_text_input};
use iced::{Background, Border, Padding, Pixels, Shadow, Vector};

/// Altura fixa de todos os campos de texto e botões de ação (`text_button`).
///
/// Inputs e botões precisam compartilhar exatamente a mesma altura para ficarem
/// alinhados em linhas de formulário, diálogos e barras de ferramentas.
pub const CONTROL_HEIGHT: f32 = 28.0;

/// Tamanho padrão do texto (valor e placeholder) dos campos de entrada.
///
/// Centraliza a tipografia para que busca, formulários, diálogos e popovers
/// tenham o mesmo tamanho em todos os apps.
pub const INPUT_TEXT_SIZE: f32 = 13.5;

/// Altura da linha de texto de um `TextInput` com altura fixa.
///
/// O `TextInput` do iced não expõe `.height()`; a altura total é
/// `line_height + padding vertical`. Com o padding vertical zerado e esta
/// altura absoluta, o campo mede exatamente [`CONTROL_HEIGHT`].
pub const INPUT_LINE_HEIGHT: Pixels = Pixels(CONTROL_HEIGHT);

/// Padding interno horizontal padrão de campos de formulário.
///
/// O padding vertical é zero porque a altura vem de [`INPUT_LINE_HEIGHT`].
pub const INPUT_PADDING: Padding = Padding {
    top: 0.0,
    right: 12.0,
    bottom: 0.0,
    left: 12.0,
};

/// Padding interno horizontal compacto para campos em barras de ferramentas
/// e diálogos (mesma altura de [`CONTROL_HEIGHT`]).
pub const INPUT_PADDING_COMPACT: Padding = Padding {
    top: 0.0,
    right: 10.0,
    bottom: 0.0,
    left: 10.0,
};

/// Altura das barras de busca com ícone (headerbar, Arquivos etc.).
pub const SEARCH_BAR_HEIGHT: f32 = CONTROL_HEIGHT;

/// Largura da scrollbar padrão (fina e discreta) usada em todo o RDE.
pub const SCROLLBAR_WIDTH: f32 = 4.0;

/// Direção vertical com a scrollbar fina padrão do RDE.
pub fn thin_scrollbar() -> scrollable::Direction {
    scrollable::Direction::Vertical(
        scrollable::Scrollbar::new()
            .width(SCROLLBAR_WIDTH)
            .scroller_width(SCROLLBAR_WIDTH),
    )
}

/// Scrollbar padrão do RDE: trilho transparente e polegar fino, arredondado e
/// com baixa opacidade (realça apenas no hover/arrasto).
pub fn scrollbar<'a>(
    theme: &'a RdeTheme,
) -> impl Fn(&iced::Theme, scrollable::Status) -> scrollable::Style + 'a {
    move |iced_theme, status| {
        let mut style = scrollable::default(iced_theme, status);
        let (hovered, dragged) = match status {
            scrollable::Status::Hovered {
                is_horizontal_scrollbar_hovered,
                is_vertical_scrollbar_hovered,
                ..
            } => (
                is_horizontal_scrollbar_hovered || is_vertical_scrollbar_hovered,
                false,
            ),
            scrollable::Status::Dragged { .. } => (false, true),
            scrollable::Status::Active { .. } => (false, false),
        };
        let opacity = if dragged {
            0.34
        } else if hovered {
            0.24
        } else {
            0.15
        };
        let rail = scrollable::Rail {
            background: None,
            border: Border::default(),
            scroller: scrollable::Scroller {
                background: Background::Color(alpha(theme.text_primary(), opacity)),
                border: Border {
                    color: iced::Color::TRANSPARENT,
                    width: 0.0,
                    radius: theme.radius_pill().into(),
                },
            },
        };
        style.container = container::Style::default();
        style.vertical_rail = rail;
        style.horizontal_rail = rail;
        style.gap = None;
        style
    }
}

/// Painel translúcido da headerbar.
pub fn top_bar(theme: &RdeTheme) -> container::Style {
    container::Style {
        background: Some(Background::Color(theme.panel())),
        text_color: Some(theme.text_primary()),
        border: Border {
            color: theme.border(),
            width: 0.0,
            radius: 0.0.into(),
        },
        shadow: Shadow {
            color: alpha(iced::Color::BLACK, 0.24),
            offset: Vector::new(0.0, 2.0),
            blur_radius: 14.0,
        },
        ..container::Style::default()
    }
}

/// Raio dos cantos da pílula da dock, compartilhado com a região de blur.
pub fn dock_radius(theme: &RdeTheme) -> f32 {
    (theme.radius_panel() + 6.0).min(28.0)
}

/// Aplica a opacidade global `[blur] opacity` do Pila diretamente a uma cor de
/// fundo. As superfícies com blur do RDE mantêm a camada/janela opaca no
/// compositor (`opacity = 1.0` via regra `rde-*`) para que ícones e texto não
/// percam brilho; só o fundo translúcido deixa o blur aparecer.
pub fn with_blur_opacity(theme: &RdeTheme, color: iced::Color) -> iced::Color {
    iced::Color {
        a: (color.a * theme.blur_opacity()).clamp(0.05, 1.0),
        ..color
    }
}

/// Fundo da pílula da dock com a transparência global dos elementos com blur
/// aplicada só ao fundo (os ícones continuam opacos).
pub fn dock_background(theme: &RdeTheme) -> iced::Color {
    with_blur_opacity(theme, theme.panel())
}

/// Fundo translúcido de HeaderBar e Sidebar em janelas de aplicativos: aplica
/// a opacidade global `[blur] opacity` do Pila apenas nessas regiões, mantendo
/// o restante da janela opaco (`opacity = 1.0` no compositor).
pub fn window_chrome_background(theme: &RdeTheme) -> iced::Color {
    with_blur_opacity(theme, theme.panel())
}

/// Pílula flutuante da dock.
pub fn dock(theme: &RdeTheme) -> container::Style {
    container::Style {
        background: Some(Background::Color(dock_background(theme))),
        text_color: Some(theme.text_primary()),
        border: Border {
            color: theme.border(),
            width: 1.0,
            radius: dock_radius(theme).into(),
        },
        shadow: Shadow {
            color: alpha(iced::Color::BLACK, 0.28),
            offset: Vector::new(0.0, 4.0),
            blur_radius: 22.0,
        },
        ..container::Style::default()
    }
}

/// Superfície de popover/menu.
pub fn popover(theme: &RdeTheme) -> container::Style {
    container::Style {
        background: Some(Background::Color(theme.card())),
        text_color: Some(theme.text_primary()),
        border: Border {
            color: theme.border_hover(),
            width: 1.0,
            radius: theme.radius_window().into(),
        },
        shadow: Shadow {
            color: alpha(iced::Color::BLACK, 0.28),
            offset: Vector::new(0.0, 6.0),
            blur_radius: 24.0,
        },
        ..container::Style::default()
    }
}

/// Cartão opaco.
pub fn card(theme: &RdeTheme) -> container::Style {
    container::Style {
        background: Some(Background::Color(theme.card())),
        text_color: Some(theme.text_primary()),
        border: Border {
            color: theme.border(),
            width: 1.0,
            radius: theme.radius_card().into(),
        },
        ..container::Style::default()
    }
}

/// Fundo de ícone de aplicativo na dock (quadrado arredondado).
pub fn app_icon_tile(
    theme: &RdeTheme,
    hovered: bool,
    running: bool,
    focused: bool,
) -> container::Style {
    let background = if hovered {
        theme.hover()
    } else if focused {
        theme.active()
    } else if running {
        alpha(theme.text_primary(), 0.05)
    } else {
        iced::Color::TRANSPARENT
    };
    container::Style {
        background: Some(Background::Color(background)),
        border: Border {
            color: if hovered {
                theme.border_hover()
            } else if focused {
                alpha(theme.text_primary(), 0.14)
            } else {
                iced::Color::TRANSPARENT
            },
            width: 1.0,
            radius: theme.radius_button().into(),
        },
        ..container::Style::default()
    }
}

/// Indicador de "aplicativo em execução" abaixo do ícone.
pub fn running_dot_style(theme: &RdeTheme, focused: bool) -> container::Style {
    container::Style {
        background: Some(Background::Color(if focused {
            theme.text_primary()
        } else {
            theme.text_secondary()
        })),
        border: Border {
            color: iced::Color::TRANSPARENT,
            width: 0.0,
            radius: theme.radius_pill().into(),
        },
        ..container::Style::default()
    }
}

/// Campo de texto padrão do RDE. `radius` permite o formato de pílula da busca
/// ou o retângulo compacto dos popovers.
pub fn text_input(theme: &RdeTheme, radius: f32) -> iced_text_input::Style {
    iced_text_input::Style {
        background: Background::Color(alpha(theme.text_primary(), 0.07)),
        border: Border {
            width: 1.0,
            radius: radius.into(),
            color: alpha(theme.text_primary(), 0.12),
        },
        icon: theme.text_muted(),
        placeholder: theme.text_muted(),
        value: theme.text_primary(),
        selection: alpha(theme.accent(), 0.35),
    }
}

/// Estilo de campo de texto com realce de foco (borda accent), usado por
/// formulários e diálogos de todos os apps.
pub fn text_input_status<'a>(
    theme: &'a RdeTheme,
    radius: f32,
) -> impl Fn(&iced::Theme, iced_text_input::Status) -> iced_text_input::Style + 'a {
    move |_, status| {
        let mut st = text_input(theme, radius);
        if matches!(status, iced_text_input::Status::Focused { .. }) {
            st.border.color = theme.accent();
        }
        st
    }
}

/// Campo transparente para usar dentro de uma barra de busca desenhada pelo
/// container pai (ícone + campo + botão limpar no mesmo retângulo).
pub fn search_input(theme: &RdeTheme) -> iced_text_input::Style {
    iced_text_input::Style {
        background: Background::Color(iced::Color::TRANSPARENT),
        border: Border::default(),
        icon: theme.text_muted(),
        placeholder: theme.text_muted(),
        value: theme.text_primary(),
        selection: alpha(theme.accent(), 0.35),
    }
}

/// Fundo e borda da barra de busca que envolve [`search_input`].
pub fn search_box(theme: &RdeTheme) -> container::Style {
    container::Style {
        background: Some(Background::Color(alpha(theme.text_primary(), 0.07))),
        border: Border {
            color: alpha(theme.text_primary(), 0.12),
            width: 1.0,
            radius: theme.radius_button().into(),
        },
        ..container::Style::default()
    }
}
