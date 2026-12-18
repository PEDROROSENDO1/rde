//! Tokens visuais compartilhados por shell e aplicativos.
//!
//! Este crate **não depende de `iced`**. Os tokens são apenas dados (cores em
//! RGB/RGBA, raios, espaçamentos e tipografia). O `rde-ui` converte estes
//! valores para o tema do `iced-shadcn`, e os apps podem usar os mesmos tokens
//! sem carregar a stack gráfica só para ler uma cor.

use serde::{Deserialize, Serialize};

/// Cor RGBA de 0 a 255, como persistida em `theme.ron`.
pub type Rgba = [u8; 4];
/// Cor RGB de 0 a 255, como persistida em `theme.ron`.
pub type Rgb = [u8; 3];

/// Versão do schema de `theme.ron`. Arquivos antigos (sem o campo) são lidos
/// com `None` e migrados por [`ThemeTokens::normalize`].
pub const THEME_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ThemeTokens {
    /// Versão do schema; `None` em arquivos anteriores ao versionamento.
    pub schema_version: Option<u32>,
    pub name: String,
    pub accent_rgb: Rgb,
    pub text_rgb: Rgb,
    pub text_secondary_rgb: Rgb,
    pub text_muted_rgb: Rgb,
    pub surfaces: SurfaceTokens,
    pub radii: RadiusTokens,
    pub spacing: SpacingTokens,
    pub typography: TypographyTokens,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SurfaceTokens {
    /// Fundo do desktop / janela principal.
    pub window_bg_rgba: Rgba,
    /// Fundo translúcido de painéis (headerbar e dock).
    pub panel_bg_rgba: Rgba,
    /// Cartões e popovers opacos.
    pub card_bg_rgba: Rgba,
    /// Superfície elevada (hover neutro, botão secundário).
    pub elevated_bg_rgba: Rgba,
    /// Superfície pressionada / item ativo.
    pub active_bg_rgba: Rgba,
    pub border_rgba: Rgba,
    pub border_hover_rgba: Rgba,
    pub hover_rgba: Rgba,
    pub danger_rgb: Rgb,
    pub success_rgb: Rgb,
    pub warning_rgb: Rgb,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RadiusTokens {
    pub window: f32,
    pub panel: f32,
    pub card: f32,
    pub button: f32,
    pub pill: f32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SpacingTokens {
    pub xs: f32,
    pub sm: f32,
    pub md: f32,
    pub lg: f32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum FontPreset {
    #[default]
    Inter,
    Geist,
    AdwaitaSans,
}

impl FontPreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::Inter => "Inter",
            Self::Geist => "Geist",
            Self::AdwaitaSans => "Adwaita Sans",
        }
    }

    pub fn family_name(self) -> &'static str {
        self.label()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TypographyTokens {
    pub font: FontPreset,
}

impl Default for ThemeTokens {
    fn default() -> Self {
        Self::rde_dark()
    }
}

impl Default for SurfaceTokens {
    fn default() -> Self {
        Self {
            window_bg_rgba: [11, 12, 15, 255],
            panel_bg_rgba: [20, 22, 27, 238],
            card_bg_rgba: [28, 31, 38, 255],
            elevated_bg_rgba: [44, 48, 58, 255],
            active_bg_rgba: [58, 63, 76, 255],
            border_rgba: [255, 255, 255, 26],
            border_hover_rgba: [255, 255, 255, 48],
            hover_rgba: [44, 48, 58, 255],
            danger_rgb: [255, 99, 99],
            success_rgb: [86, 211, 146],
            warning_rgb: [245, 191, 80],
        }
    }
}

impl Default for RadiusTokens {
    fn default() -> Self {
        Self {
            window: 12.0,
            panel: 18.0,
            card: 12.0,
            button: 8.0,
            pill: 999.0,
        }
    }
}

impl Default for SpacingTokens {
    fn default() -> Self {
        Self {
            xs: 4.0,
            sm: 8.0,
            md: 14.0,
            lg: 18.0,
        }
    }
}

impl ThemeTokens {
    /// Tema escuro padrão do RocketDesktop (grafite + azul de destaque).
    pub fn rde_dark() -> Self {
        Self {
            schema_version: None,
            name: "RocketDesktop Dark".to_string(),
            accent_rgb: [82, 156, 255],
            text_rgb: [238, 242, 250],
            text_secondary_rgb: [186, 195, 212],
            text_muted_rgb: [124, 134, 152],
            surfaces: SurfaceTokens::default(),
            radii: RadiusTokens::default(),
            spacing: SpacingTokens::default(),
            typography: TypographyTokens::default(),
        }
    }

    /// Tema claro mínimo, útil para preview e para o Settings.
    pub fn rde_light() -> Self {
        Self {
            schema_version: None,
            name: "RocketDesktop Light".to_string(),
            accent_rgb: [24, 108, 236],
            text_rgb: [22, 26, 34],
            text_secondary_rgb: [64, 72, 88],
            text_muted_rgb: [118, 126, 142],
            surfaces: SurfaceTokens {
                window_bg_rgba: [244, 246, 250, 255],
                panel_bg_rgba: [255, 255, 255, 236],
                card_bg_rgba: [255, 255, 255, 255],
                elevated_bg_rgba: [236, 239, 245, 255],
                active_bg_rgba: [224, 228, 236, 255],
                border_rgba: [15, 23, 42, 28],
                border_hover_rgba: [15, 23, 42, 52],
                hover_rgba: [236, 239, 245, 255],
                danger_rgb: [200, 48, 48],
                success_rgb: [22, 148, 92],
                warning_rgb: [186, 128, 0],
            },
            radii: RadiusTokens::default(),
            spacing: SpacingTokens::default(),
            typography: TypographyTokens::default(),
        }
    }

    /// Valida e limita os tokens carregados de disco.
    ///
    /// Valores não finitos (`NaN`/infinito) são substituídos pelo padrão e os
    /// demais são limitados a faixas seguras, para que um `theme.ron` editado à
    /// mão nunca quebre o layout.
    pub fn normalize(&mut self) {
        match self.schema_version.unwrap_or(0) {
            0 => {}
            version if version > THEME_SCHEMA_VERSION => tracing::warn!(
                version,
                current = THEME_SCHEMA_VERSION,
                "tema criado por uma versão mais nova; valores desconhecidos serão ignorados"
            ),
            _ => {}
        }

        self.name = self.name.trim().to_string();

        self.radii.window = clamp_finite(self.radii.window, 0.0, 64.0, 12.0);
        self.radii.panel = clamp_finite(self.radii.panel, 0.0, 64.0, 18.0);
        self.radii.card = clamp_finite(self.radii.card, 0.0, 64.0, 12.0);
        self.radii.button = clamp_finite(self.radii.button, 0.0, 64.0, 8.0);
        self.radii.pill = clamp_finite(self.radii.pill, 0.0, 999.0, 999.0);

        self.spacing.xs = clamp_finite(self.spacing.xs, 0.0, 64.0, 4.0);
        self.spacing.sm = clamp_finite(self.spacing.sm, 0.0, 64.0, 8.0);
        self.spacing.md = clamp_finite(self.spacing.md, 0.0, 64.0, 14.0);
        self.spacing.lg = clamp_finite(self.spacing.lg, 0.0, 64.0, 18.0);

        self.schema_version = Some(THEME_SCHEMA_VERSION);
    }
}

/// Limita um `f32`, trocando `NaN`/infinito por `fallback`.
pub(crate) fn clamp_finite(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_out_of_range_theme() {
        let mut tokens = ThemeTokens::rde_dark();
        tokens.radii.window = f32::NAN;
        tokens.spacing.md = -3.0;

        tokens.normalize();

        assert_eq!(tokens.radii.window, 12.0);
        assert_eq!(tokens.spacing.md, 0.0);
        assert_eq!(tokens.schema_version, Some(THEME_SCHEMA_VERSION));
    }

    #[test]
    fn reads_theme_without_schema_version() {
        // Campos ausentes usam os padrões; `schema_version` fica `None` até a
        // normalização, o que identifica arquivos anteriores ao versionamento.
        let text = r#"(name: "Custom")"#;
        let mut tokens: ThemeTokens = ron::from_str(text).unwrap();

        assert_eq!(tokens.schema_version, None);
        assert_eq!(tokens.radii.window, 12.0);

        tokens.normalize();
        assert_eq!(tokens.schema_version, Some(THEME_SCHEMA_VERSION));
        assert_eq!(tokens.name, "Custom");
    }
}
