//! Fontes empacotadas e helpers de tipografia.

use iced::Font;
use iced::font::{Family, Weight};
use rde_core::{FontPreset, ThemeTokens};

pub const INTER_REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
pub const INTER_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");
pub const GEIST_REGULAR: &[u8] = include_bytes!("../assets/fonts/Geist-Regular.ttf");
pub const GEIST_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Geist-SemiBold.ttf");

/// Fontes que o shell deve registrar no boot.
pub const BUNDLED_FONTS: [&[u8]; 4] =
    [INTER_REGULAR, INTER_SEMIBOLD, GEIST_REGULAR, GEIST_SEMIBOLD];

fn font_for(preset: FontPreset, weight: Weight) -> Font {
    Font {
        family: Family::Name(preset.family_name()),
        weight,
        ..Font::DEFAULT
    }
}

pub fn ui_font(tokens: &ThemeTokens) -> Font {
    font_for(tokens.typography.font, Weight::Normal)
}

pub fn bold_font(tokens: &ThemeTokens) -> Font {
    font_for(tokens.typography.font, Weight::Semibold)
}

fn font_data(preset: FontPreset, bold: bool) -> &'static [u8] {
    match (preset, bold) {
        (FontPreset::Geist, false) => GEIST_REGULAR,
        (FontPreset::Geist, true) => GEIST_SEMIBOLD,
        // Adwaita não é empacotada; Inter serve de métrica aproximada.
        (FontPreset::Inter | FontPreset::AdwaitaSans, false) => INTER_REGULAR,
        (FontPreset::Inter | FontPreset::AdwaitaSans, true) => INTER_SEMIBOLD,
    }
}

/// Largura aproximada de um texto em pixels (soma dos avanços dos glifos).
///
/// Usada para posicionar popups ancorados em rótulos cuja largura varia
/// conforme o texto (ex.: nome do app focado na headerbar), sem precisar
/// reservar uma coluna larga fixa.
pub fn text_width(tokens: &ThemeTokens, value: &str, size: f32, bold: bool) -> f32 {
    let data = font_data(tokens.typography.font, bold);
    let Ok(face) = ttf_parser::Face::parse(data, 0) else {
        return value.chars().count() as f32 * size * 0.56;
    };
    let units = face.units_per_em() as f32;
    if units <= 0.0 {
        return value.chars().count() as f32 * size * 0.56;
    }
    let advance: f32 = value
        .chars()
        .map(|ch| {
            face.glyph_index(ch)
                .and_then(|glyph| face.glyph_hor_advance(glyph))
                .unwrap_or(0) as f32
        })
        .sum();
    advance * size / units
}

#[cfg(test)]
mod tests {
    use super::text_width;
    use rde_core::ThemeTokens;

    #[test]
    fn text_width_scales_with_glyphs() {
        let tokens = ThemeTokens::default();
        let wide = text_width(&tokens, "W", 12.0, true);
        let narrow = text_width(&tokens, "i", 12.0, true);
        assert!(wide > narrow);
        assert!(text_width(&tokens, "Firefox", 11.5, true) > 20.0);
    }
}
