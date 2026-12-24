//! Configuração e tema persistentes do terminal.
//!
//! Os arquivos ficam em `~/.config/rocket/rde-terminal/config.ron` e
//! `~/.config/rocket/rde-terminal/theme.ron`, no mesmo layout dos demais
//! aplicativos do RDE.

use rde_core::{RdeConfig, ThemeMode, ThemeTokens, app_config_path, write_atomic};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const APP_ID: &str = "rde-terminal";
pub const CONFIG_FILE: &str = "config.ron";
pub const THEME_FILE: &str = "theme.ron";
pub const CONFIG_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TerminalConfig {
    pub schema_version: Option<u32>,
    pub theme_mode: ThemeMode,
}

impl Default for TerminalConfig {
    fn default() -> Self {
        Self {
            schema_version: Some(CONFIG_SCHEMA_VERSION),
            theme_mode: ThemeMode::Dark,
        }
    }
}

impl TerminalConfig {
    pub fn normalize(&mut self) {
        self.schema_version = Some(CONFIG_SCHEMA_VERSION);
    }

    pub fn load() -> Self {
        let inherited = RdeConfig::load().theme_mode;
        let Some(path) = config_path() else {
            return Self {
                theme_mode: inherited,
                ..Self::default()
            };
        };
        if !path.is_file() {
            let config = Self {
                theme_mode: inherited,
                ..Self::default()
            };
            if let Err(error) = config.save() {
                tracing::warn!(%error, "não foi possível criar o config.ron do terminal");
            }
            return config;
        }
        match Self::load_from(&path) {
            Ok(config) => config,
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "configuração do terminal inválida; usando padrões");
                Self {
                    theme_mode: inherited,
                    ..Self::default()
                }
            }
        }
    }

    pub fn load_from(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
        let mut config: Self = ron::from_str(&text).map_err(|error| error.to_string())?;
        config.normalize();
        Ok(config)
    }

    pub fn save(&self) -> Result<(), String> {
        let path =
            config_path().ok_or_else(|| "diretório de configuração indisponível".to_string())?;
        self.save_to(&path)
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        let mut config = self.clone();
        config.normalize();
        let text =
            ron::ser::to_string_pretty(&config, pretty()).map_err(|error| error.to_string())?;
        write_atomic(path, &text).map_err(|error| error.to_string())
    }
}

pub fn config_path() -> Option<PathBuf> {
    app_config_path(APP_ID, CONFIG_FILE)
}

pub fn theme_path() -> Option<PathBuf> {
    app_config_path(APP_ID, THEME_FILE)
}

pub fn builtin_theme(mode: ThemeMode) -> ThemeTokens {
    match mode {
        ThemeMode::Dark => ThemeTokens::rde_dark(),
        ThemeMode::Light => ThemeTokens::rde_light(),
    }
}

pub fn load_theme(mode: ThemeMode) -> ThemeTokens {
    let mut builtin = builtin_theme(mode);
    builtin.normalize();

    let Some(path) = theme_path() else {
        return builtin;
    };
    if path.is_file() {
        match read_theme(&path) {
            Ok(mut tokens) => {
                let mut other = builtin_theme(match mode {
                    ThemeMode::Dark => ThemeMode::Light,
                    ThemeMode::Light => ThemeMode::Dark,
                });
                other.normalize();
                if tokens == other {
                    if let Err(error) = save_theme(&builtin) {
                        tracing::warn!(%error, "não foi possível atualizar o theme.ron do terminal");
                    }
                    return builtin;
                }
                tokens.normalize();
                return tokens;
            }
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "tema do terminal inválido; usando padrão");
                return builtin;
            }
        }
    }

    if let Err(error) = save_theme(&builtin) {
        tracing::warn!(%error, "não foi possível criar o theme.ron do terminal");
    }
    builtin
}

pub fn save_theme(tokens: &ThemeTokens) -> Result<(), String> {
    let path = theme_path().ok_or_else(|| "diretório de configuração indisponível".to_string())?;
    save_theme_to(tokens, &path)
}

pub fn save_theme_to(tokens: &ThemeTokens, path: &Path) -> Result<(), String> {
    let mut tokens = tokens.clone();
    tokens.normalize();
    let text = ron::ser::to_string_pretty(&tokens, pretty()).map_err(|error| error.to_string())?;
    write_atomic(path, &text).map_err(|error| error.to_string())
}

pub fn read_theme(path: &Path) -> Result<ThemeTokens, String> {
    let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
    let mut tokens: ThemeTokens = ron::from_str(&text).map_err(|error| error.to_string())?;
    tokens.normalize();
    Ok(tokens)
}

fn pretty() -> ron::ser::PrettyConfig {
    ron::ser::PrettyConfig::new()
        .depth_limit(4)
        .separate_tuple_members(true)
        .enumerate_arrays(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_and_theme_round_trip() {
        let config = TerminalConfig {
            theme_mode: ThemeMode::Light,
            ..TerminalConfig::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config.ron");
        config.save_to(&config_path).unwrap();
        assert_eq!(TerminalConfig::load_from(&config_path).unwrap(), config);

        let tokens = ThemeTokens::rde_light();
        let theme_path = dir.path().join("theme.ron");
        save_theme_to(&tokens, &theme_path).unwrap();
        let mut expected = tokens;
        expected.normalize();
        assert_eq!(read_theme(&theme_path).unwrap(), expected);
    }
}
