//! Design system compartilhado do RocketDesktop.
//!
//! - [`theme`]: tokens do `rde-core` convertidos para o `iced-shadcn`;
//! - [`fonts`]: fontes empacotadas e helpers;
//! - [`icons`]: ícones SVG reutilizáveis;
//! - [`style`]: estilos de superfície (barra, dock, popover, cartão);
//! - [`components`]: widgets prontos (pílulas, tiles, divisores, métricas).

pub mod blur;
pub mod components;
pub mod fonts;
pub mod icons;
pub mod style;
pub mod theme;
pub mod widgets;

pub use blur::{apply_window_blur, apply_window_blur_with_bottom_inset};
pub use components::{
    AppTileProps, BAR_CONTROL_HEIGHT, ButtonTone, HEADER_BAR_HEIGHT, HeaderBarAction,
    HeaderBarProps, MenuItemProps, SIDEBAR_SEPARATOR_WIDTH, SIDEBAR_TOTAL_WIDTH, SIDEBAR_WIDTH,
    SidebarGroup, SidebarItem, SidebarProps, TabBarProps, TabItem, app_icon, app_icon_resolved,
    app_icon_source_px, app_tile, bar_content_button, bar_pill, button_align, divider,
    divider_sized, header_bar, icon_badge, icon_button, icon_pill, level_slider,
    level_slider_range, menu_divider, menu_divider_spaced, menu_item, metric, panel,
    popover_header, pressable, progress_bar, scrim, scrim_alpha, section_label, sidebar,
    status_pill, strong, subtle_card, tab_bar, text, text_button, toggle_switch,
    wide_action_button,
};
pub use fonts::{BUNDLED_FONTS, bold_font, ui_font};
pub use iced_shadcn;
pub use theme::RdeTheme;
pub use widgets::{Pressable, RightClickArea, TrafficButton};

/// Itens usados por praticamente toda superfície.
pub mod prelude {
    pub use crate::blur::{apply_window_blur, apply_window_blur_with_bottom_inset};
    pub use crate::components::{
        AppTileProps, BAR_CONTROL_HEIGHT, ButtonTone, HEADER_BAR_HEIGHT, HeaderBarAction,
        HeaderBarProps, MenuItemProps, SIDEBAR_SEPARATOR_WIDTH, SIDEBAR_TOTAL_WIDTH, SIDEBAR_WIDTH,
        SidebarGroup, SidebarItem, SidebarProps, TabBarProps, TabItem, app_icon, app_icon_resolved,
        app_icon_source_px, app_tile, bar_content_button, bar_pill, button_align, divider,
        divider_sized, header_bar, icon_badge, icon_button, icon_pill, level_slider,
        level_slider_range, menu_divider, menu_divider_spaced, menu_item, metric, panel,
        popover_header, pressable, progress_bar, scrim, scrim_alpha, section_label, sidebar,
        status_pill, strong, subtle_card, tab_bar, text, text_button, toggle_switch,
        wide_action_button,
    };
    pub use crate::fonts::{bold_font, ui_font};
    pub use crate::icons;
    pub use crate::style;
    pub use crate::theme::{RdeTheme, alpha, color, color_rgba, mix, readable_on};
    pub use crate::widgets::{Pressable, RightClickArea};
}
