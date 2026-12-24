//! Persistência da sessão do editor de texto.
//!
//! O snapshot fica em `~/.config/rocket/text-editor/cache/session.json` e
//! guarda as abas abertas (inclusive as não salvas), caminho, texto salvo e
//! aba ativa. A gravação usa [`rde_core::write_atomic`] para nunca deixar um
//! JSON truncado em caso de crash. O layout antigo
//! (`~/.config/rocket/editor/session.json`) é migrado automaticamente.

use crate::config::APP_ID;
use rde_core::{ThemeMode, app_config_path, write_atomic};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const CACHE_DIR: &str = "cache";
pub const SESSION_FILE: &str = "session.json";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    /// Campo presente apenas no formato antigo (o tema agora fica em
    /// `~/.config/rocket/text-editor/config.ron` e `theme.ron`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme_mode: Option<ThemeMode>,
    pub active: usize,
    pub tabs: Vec<SessionTab>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionTab {
    pub title: String,
    pub path: Option<PathBuf>,
    pub content: String,
    pub saved_text: String,
    pub custom_title: bool,
}

pub fn cache_dir() -> Option<PathBuf> {
    app_config_path(APP_ID, CACHE_DIR)
}

pub fn session_path() -> Option<PathBuf> {
    cache_dir().map(|dir| dir.join(SESSION_FILE))
}

fn legacy_session_path() -> Option<PathBuf> {
    app_config_path("editor", SESSION_FILE)
}

/// Lê a sessão salva; qualquer erro é apenas registrado no log.
pub fn load() -> Option<Session> {
    let path = session_path()?;
    if path.is_file() {
        return read_session(&path);
    }

    let legacy = legacy_session_path().filter(|legacy| legacy.is_file())?;
    let session = read_session(&legacy)?;
    if let Err(error) = save(&session) {
        tracing::warn!(%error, "não foi possível migrar a sessão do editor");
    } else {
        tracing::info!(
            from = %legacy.display(),
            to = %path.display(),
            "sessão do editor migrada para ~/.config/rocket/text-editor/cache"
        );
    }
    Some(session)
}

fn read_session(path: &Path) -> Option<Session> {
    let raw = fs::read_to_string(path).ok()?;
    match serde_json::from_str::<Session>(&raw) {
        Ok(session) => Some(session),
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "sessão do editor inválida");
            None
        }
    }
}

/// Grava a sessão de forma atômica.
pub fn save(session: &Session) -> Result<(), String> {
    let path =
        session_path().ok_or_else(|| "diretório de configuração indisponível".to_string())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("não foi possível criar {}: {error}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(session)
        .map_err(|error| format!("não foi possível serializar a sessão: {error}"))?;
    write_atomic(&path, &json)
        .map_err(|error| format!("não foi possível gravar {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_round_trips_all_tabs() {
        let session = Session {
            theme_mode: None,
            active: 1,
            tabs: vec![
                SessionTab {
                    title: "nota-a".to_string(),
                    path: Some(PathBuf::from("/tmp/nota-a.txt")),
                    content: "primeira".to_string(),
                    saved_text: "primeira".to_string(),
                    custom_title: false,
                },
                SessionTab {
                    title: "Sem título 1".to_string(),
                    path: None,
                    content: "rascunho".to_string(),
                    saved_text: String::new(),
                    custom_title: true,
                },
            ],
        };
        let json = serde_json::to_string_pretty(&session).unwrap();
        let loaded: Session = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded.active, 1);
        assert_eq!(loaded.tabs.len(), 2);
        assert_eq!(loaded.tabs[1].content, "rascunho");
        assert!(loaded.theme_mode.is_none());
        assert!(!json.contains("theme_mode"));
    }
}
