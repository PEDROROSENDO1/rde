//! Preferências persistentes do gerenciador de arquivos.
//!
//! Ficam em `~/.config/rocket/rde-files/config.ron` com o mesmo formato/escrita
//! atômica do restante do RDE.

use crate::fs::SortKey;
use rde_core::{app_config_path, write_atomic};
use rde_platform::vdisk::VirtualDisk;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

pub const CONFIG_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ViewMode {
    #[default]
    List,
    Grid,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FilesConfig {
    pub schema_version: Option<u32>,
    pub view_mode: ViewMode,
    pub show_hidden: bool,
    pub sort_key: SortKey,
    pub sort_ascending: bool,
    /// Definições de discos virtuais SSH/SFTP (sem senhas; elas nunca são
    /// armazenadas em disco).
    pub virtual_disks: Vec<VirtualDisk>,
}

impl Default for FilesConfig {
    fn default() -> Self {
        Self {
            schema_version: None,
            view_mode: ViewMode::List,
            show_hidden: false,
            sort_key: SortKey::Name,
            sort_ascending: true,
            virtual_disks: Vec::new(),
        }
    }
}

impl FilesConfig {
    pub fn normalize(&mut self) {
        self.schema_version = Some(CONFIG_SCHEMA_VERSION);
    }

    pub fn load() -> Self {
        let Some(path) = app_config_path("rde-files", "config.ron") else {
            return Self::default();
        };
        if !path.is_file() {
            return Self::default();
        }
        match Self::load_from(&path) {
            Ok(config) => config,
            Err(err) => {
                tracing::warn!(path = %path.display(), %err, "configuração inválida; usando padrões");
                Self::default()
            }
        }
    }

    pub fn load_from(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path).map_err(|err| err.to_string())?;
        let mut config: Self = ron::from_str(&text).map_err(|err| err.to_string())?;
        config.normalize();
        Ok(config)
    }

    pub fn save(&self) -> Result<(), String> {
        let path = app_config_path("rde-files", "config.ron")
            .ok_or_else(|| "não foi possível localizar o diretório de configuração".to_string())?;
        self.save_to(&path)
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        let mut config = self.clone();
        config.normalize();
        let text = ron::ser::to_string_pretty(&config, pretty()).map_err(|err| err.to_string())?;
        write_atomic(path, &text).map_err(|err| err.to_string())
    }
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
    fn round_trips_and_normalizes() {
        let mut config = FilesConfig {
            view_mode: ViewMode::Grid,
            show_hidden: true,
            sort_key: SortKey::Modified,
            sort_ascending: false,
            virtual_disks: vec![VirtualDisk {
                id: 1,
                name: "Servidor".to_string(),
                host: "exemplo.org".to_string(),
                port: 2222,
                user: "ana".to_string(),
                remote_path: "/srv".to_string(),
            }],
            ..FilesConfig::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.ron");
        config.save_to(&path).unwrap();

        let loaded = FilesConfig::load_from(&path).unwrap();
        config.normalize();
        assert_eq!(loaded, config);
        assert_eq!(loaded.schema_version, Some(CONFIG_SCHEMA_VERSION));
    }

    #[test]
    fn defaults_missing_fields() {
        let parsed: FilesConfig = ron::from_str("(show_hidden: true)").unwrap();
        assert!(parsed.show_hidden);
        assert_eq!(parsed.view_mode, ViewMode::List);
        assert_eq!(parsed.sort_key, SortKey::Name);
        assert!(parsed.sort_ascending);
        assert!(parsed.virtual_disks.is_empty());
    }
}
