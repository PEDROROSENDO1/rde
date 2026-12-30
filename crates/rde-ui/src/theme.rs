//! Tema do RDE: converte os tokens do `rde-core` para o `iced-shadcn`.
//!
//! O `iced-shadcn` é a fonte dos estilos de componentes (botões, tooltips,
//! separadores, cards), mas a paleta continua vindo de [`rde_core::ThemeTokens`].
//! Assim shell, Settings, Files e Greeter compartilham exatamente a mesma
//! aparência e o mesmo arquivo `theme.ron`.

use iced::Color;
use iced_shadcn::{Palette, Radius, Spacing, Theme as ShadcnTheme, ThemeStyles};
use rde_core::{Rgb, Rgba, ThemeTokens};

#[derive(Debug, Clone)]
pub struct RdeTheme {
    pub tokens: ThemeTokens,
    shadcn: ShadcnTheme,
    blur_opacity: f32,
}

impl RdeTheme {
    pub fn from_tokens(tokens: ThemeTokens) -> Self {
        let palette = palette_from_tokens(&tokens);
        let radius = Radius {
            sm: tokens.radii.button,
            md: tokens.radii.card,
            lg: tokens.radii.panel,
        };
        let spacing = Spacing {
            xs: tokens.spacing.xs,
            sm: tokens.spacing.sm,
            md: tokens.spacing.md,
            lg: tokens.spacing.lg,
        };
        let shadcn = ShadcnTheme::from_parts(palette, radius, spacing, ThemeStyles::default());
        let blur_opacity = rde_platform::pila_blur::load_global_blur()
            .map(|s| f32::from(s.opacity_percent) / 100.0)
            .unwrap_or(f32::from(rde_platform::pila_blur::DEFAULT_OPACITY_PERCENT) / 100.0)
            .clamp(0.1, 1.0);
        Self {
            tokens,
            shadcn,
            blur_opacity,
        }
    }

    pub fn blur_opacity(&self) -> f32 {
        self.blur_opacity
    }

    pub fn set_blur_opacity(&mut self, opacity: f32) {
        self.blur_opacity = opacity.clamp(0.1, 1.0);
    }

    /// Tema pronto para as funções `button`, `tooltip`, `separator`, etc.
    pub fn shadcn(&self) -> &ShadcnTheme {
        &self.shadcn
    }

    // -- Cores semânticas do RDE ------------------------------------------------

    pub fn accent(&self) -> Color {
        color(self.tokens.accent_rgb)
    }

    pub fn text_primary(&self) -> Color {
        color(self.tokens.text_rgb)
    }

    pub fn text_secondary(&self) -> Color {
        color(self.tokens.text_secondary_rgb)
    }

    pub fn text_muted(&self) -> Color {
        color(self.tokens.text_muted_rgb)
    }

    pub fn panel(&self) -> Color {
        color_rgba(self.tokens.surfaces.panel_bg_rgba)
    }

    pub fn card(&self) -> Color {
        color_rgba(self.tokens.surfaces.card_bg_rgba)
    }

    pub fn elevated(&self) -> Color {
        color_rgba(self.tokens.surfaces.elevated_bg_rgba)
    }

    pub fn active(&self) -> Color {
        color_rgba(self.tokens.surfaces.active_bg_rgba)
    }

    pub fn hover(&self) -> Color {
        color_rgba(self.tokens.surfaces.hover_rgba)
    }

    pub fn border(&self) -> Color {
        color_rgba(self.tokens.surfaces.border_rgba)
    }

    pub fn border_hover(&self) -> Color {
        color_rgba(self.tokens.surfaces.border_hover_rgba)
    }

    pub fn danger(&self) -> Color {
        color(self.tokens.surfaces.danger_rgb)
    }

    pub fn success(&self) -> Color {
        color(self.tokens.surfaces.success_rgb)
    }

    pub fn radius_button(&self) -> f32 {
        self.tokens.radii.button
    }

    pub fn radius_card(&self) -> f32 {
        self.tokens.radii.card
    }

    pub fn radius_panel(&self) -> f32 {
        self.tokens.radii.panel
    }

    pub fn radius_window(&self) -> f32 {
        self.tokens.radii.window
    }

    pub fn radius_pill(&self) -> f32 {
        self.tokens.radii.pill
    }

    /// Indica se o fundo da janela é escuro (para escolher o tema base do iced).
    pub fn is_dark(&self) -> bool {
        let bg = color_rgba(self.tokens.surfaces.window_bg_rgba);
        (0.2126 * bg.r + 0.7152 * bg.g + 0.0722 * bg.b) < 0.5
    }
}

fn palette_from_tokens(tokens: &ThemeTokens) -> Palette {
    let s = &tokens.surfaces;
    let accent = color(tokens.accent_rgb);
    let accent_fg = readable_on(accent);
    let text = color(tokens.text_rgb);
    let text_muted = color(tokens.text_muted_rgb);
    let background = color_rgba(s.window_bg_rgba);
    let panel = color_rgba(s.panel_bg_rgba);
    let card = color_rgba(s.card_bg_rgba);
    let elevated = color_rgba(s.elevated_bg_rgba);
    let border = color_rgba(s.border_rgba);
    let input = color_rgba(s.border_hover_rgba);
    let danger = color(s.danger_rgb);

    Palette {
        background,
        foreground: text,
        card,
        card_foreground: text,
        popover: card,
        popover_foreground: text,
        border,
        input,
        ring: accent,
        primary: accent,
        primary_foreground: accent_fg,
        secondary: elevated,
        secondary_foreground: text,
        accent: elevated,
        accent_foreground: text,
        muted: elevated,
        muted_foreground: text_muted,
        destructive: danger,
        destructive_foreground: readable_on(danger),
        chart_1: accent,
        chart_2: color(s.success_rgb),
        chart_3: color(s.warning_rgb),
        chart_4: color([180, 140, 255]),
        chart_5: color([255, 140, 200]),
        sidebar: panel,
        sidebar_foreground: text,
        sidebar_primary: accent,
        sidebar_primary_foreground: accent_fg,
        sidebar_accent: elevated,
        sidebar_accent_foreground: text,
        sidebar_border: border,
        sidebar_ring: accent,
    }
}

pub fn color(rgb: Rgb) -> Color {
    Color::from_rgb8(rgb[0], rgb[1], rgb[2])
}

pub fn color_rgba(rgba: Rgba) -> Color {
    Color {
        r: rgba[0] as f32 / 255.0,
        g: rgba[1] as f32 / 255.0,
        b: rgba[2] as f32 / 255.0,
        a: rgba[3] as f32 / 255.0,
    }
}

/// Preto ou branco, o que tiver mais contraste sobre `background`.
pub fn readable_on(background: Color) -> Color {
    let luminance = 0.2126 * background.r + 0.7152 * background.g + 0.0722 * background.b;
    if luminance > 0.6 {
        Color::from_rgb8(18, 20, 24)
    } else {
        Color::from_rgb8(255, 255, 255)
    }
}

/// Mistura linear de duas cores (0.0 = `a`, 1.0 = `b`).
pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

/// Cor com opacidade aplicada.
pub fn alpha(color: Color, alpha: f32) -> Color {
    Color {
        a: alpha.clamp(0.0, 1.0),
        ..color
    }
}
