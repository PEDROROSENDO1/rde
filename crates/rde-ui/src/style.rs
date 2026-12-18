//! Estilos de superfície reutilizáveis.
//!
//! Centralizar aqui evita que cada superfície (headerbar, dock, popover,
//! launchpad, apps) reinvente bordas, sombras e raios.

use crate::theme::{RdeTheme, alpha};
use iced::widget::{container, text_input as iced_text_input};
use iced::{Background, Border, Shadow, Vector};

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
        ..container::Style::default()
    }
}

/// Pílula flutuante da dock.
pub fn dock(theme: &RdeTheme) -> container::Style {
    container::Style {
        background: Some(Background::Color(theme.panel())),
        text_color: Some(theme.text_primary()),
        border: Border {
            color: theme.border(),
            width: 1.0,
            radius: (theme.radius_panel() + 6.0).min(28.0).into(),
        },
        shadow: Shadow {
            color: alpha(iced::Color::BLACK, 0.42),
            offset: Vector::new(0.0, 10.0),
            blur_radius: 28.0,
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
            color: alpha(iced::Color::BLACK, 0.38),
            offset: Vector::new(0.0, 8.0),
            blur_radius: 22.0,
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
