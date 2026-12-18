//! Núcleo compartilhado do RocketDesktop.
//!
//! Responsabilidades:
//! - tokens visuais ([`theme`]);
//! - configuração persistente com escrita atômica ([`config`]);
//! - catálogo de aplicativos `.desktop` ([`app`]).
//!
//! Nenhum módulo aqui depende de `iced`, do compositor ou de estado de janela.

pub mod app;
pub mod config;
pub mod theme;

pub use app::{
    AppCatalog, DesktopAction, DesktopApp, sanitize_exec, spawn_detached, spawn_detached_with_pid,
    truncate_label,
};
pub use config::{
    APP_NAMESPACE, CONFIG_SCHEMA_VERSION, ConfigError, DockConfig, GreeterConfig, RdeConfig,
    SYSTEM_GREETER_CONFIG_PATH, ThemeMode, TopBarConfig, WallpaperConfig, WallpaperFit,
    app_config_path, cache_dir, config_dir, config_dir_for, config_path, data_dir,
    greeter_config_path, theme_path, wallpaper_cache_dir, wallpapers_dir, write_atomic,
    write_atomic_bytes,
};
pub use theme::{
    FontPreset, RadiusTokens, Rgb, Rgba, SpacingTokens, SurfaceTokens, THEME_SCHEMA_VERSION,
    ThemeTokens, TypographyTokens,
};
