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
