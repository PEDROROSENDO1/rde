//! Núcleo compartilhado do RocketDesktop.
//!
//! Responsabilidades:
//! - tokens visuais ([`theme`]);
//! - configuração persistente com escrita atômica ([`config`]);
//! - catálogo de aplicativos `.desktop` ([`app`]).
//!
//! Nenhum módulo aqui depende de `iced`, do compositor ou de estado de janela.

pub mod app;
pub mod autoclick_script;
pub mod config;
pub mod logging;
pub mod night_light;
pub mod theme;

pub use app::{
    AppCatalog, DesktopAction, DesktopApp, sanitize_exec, spawn_detached, spawn_detached_with_pid,
    truncate_label,
};
pub use autoclick_script::{
    AutoClickKey, AutoClickScript, ParsedScript, SCRIPT_EXAMPLE, SCRIPT_MAX_CHARS,
    SCRIPT_MAX_CLICKS_PER_COMMAND, SCRIPT_MAX_COORD, SCRIPT_MAX_DEPTH, SCRIPT_MAX_REPEAT,
    SCRIPT_MAX_STEPS, SCRIPT_MAX_WAIT_MS, ScriptError, ScriptStep, ScriptSummary,
    format_script_duration, parse_script, parse_script_detailed,
};
pub use config::{
    APP_NAMESPACE, AutoClickButton, AutoClickConfig, AutoClickMode, CONFIG_SCHEMA_VERSION,
    ClipboardConfig, ConfigError, DOCK_OPACITY_DEFAULT, DOCK_OPACITY_MAX, DOCK_OPACITY_MIN,
    DockConfig, GreeterConfig, LAUNCHPAD_FOLDER_PREFIX, LaunchpadFolder, MAX_SCREEN_TIMEOUT_SECS,
    RdeConfig, SYSTEM_GREETER_CONFIG_PATH, ScreenConfig, ThemeMode, TopBarConfig, UpdateConfig,
    WallpaperConfig, WallpaperFit, app_config_path, cache_dir, config_dir, config_dir_for,
    config_path, data_dir, format_inactivity_timeout, greeter_config_path, launchpad_folder_token,
    theme_path, wallpaper_cache_dir, wallpapers_dir, write_atomic, write_atomic_bytes,
};
pub use logging::{FileLogWriter, append_log, file_log_writer, log_file_path};
pub use night_light::{
    DEFAULT_END_TIME, DEFAULT_START_TIME, DEFAULT_TEMPERATURE_K, MAX_TEMPERATURE_K,
    MIN_TEMPERATURE_K, NightLightConfig, format_hhmm, intensity_from_temperature, parse_hhmm,
    temperature_from_intensity,
};
pub use theme::{
    FontPreset, RadiusTokens, Rgb, Rgba, SpacingTokens, SurfaceTokens, THEME_SCHEMA_VERSION,
    ThemeTokens, TypographyTokens,
};
