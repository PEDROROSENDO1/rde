//! Identidade de aplicativos: nome/binary de fallback e os campos usados para
//! casar um app do catálogo com as janelas do compositor.
//!
//! Este é o único lugar que conhece os fallbacks de apps internos e a regra de
//! `program`/`name`/`wm_class`; lançamento, foco, fechamento e reconciliação
//! consomem os mesmos dados.

use crate::system;
use crate::system::process::launch_program;
use rde_core::{AppCatalog, DesktopApp};
use std::path::PathBuf;

/// Nome visível para um ID que não está no catálogo `.desktop`.
pub fn fallback_name(id: &str) -> String {
    match id.to_lowercase().as_str() {
        "rde-files" => "Arquivos".to_string(),
        "rde-settings" => "Configurações".to_string(),
        "rde-tasks" => "Tarefas".to_string(),
        "rde-greeter" => "Greeter".to_string(),
        "org.gnome.terminal" | "foot" | "kitty" | "alacritty" => "Terminal".to_string(),
        "firefox" | "org.mozilla.firefox" => "Firefox".to_string(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => "Aplicativo".to_string(),
            }
        }
    }
}

/// Binário usado quando o ID não está no catálogo `.desktop` (apps internos ou
/// fallbacks como o terminal).
pub fn fallback_binary(id: &str) -> &str {
    match id {
        "rde-files" => "rde-files",
        "rde-settings" => "rde-settings",
        "rde-tasks" => "rde-tasks",
        "rde-greeter" => "rde-greeter",
        "org.gnome.Terminal" | "foot" => "foot",
        "org.mozilla.firefox" | "firefox" => "firefox",
        other => other,
    }
}

/// Binário irmão do executável atual para apps internos (`rde-settings`,
/// `rde-files`, `rde-greeter`).
///
/// Assim a engrenagem do Control Center abre o Settings tanto no build de
/// desenvolvimento (`target/debug/rde-settings` ao lado de `target/debug/rde`)
/// quanto instalado, sem depender de o diretório estar no `PATH` ou de um
/// `.desktop` instalado.
pub fn sibling_binary(id: &str) -> Option<PathBuf> {
    let name = fallback_binary(id);
    if !name.starts_with("rde-") {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let candidate = exe.parent()?.join(name);
    candidate.is_file().then_some(candidate)
}

/// Identidade já normalizada (minúsculas) para comparação com o compositor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppIdentity {
    pub id: String,
    pub program: String,
    pub name: String,
    pub wm_class: String,
}

impl AppIdentity {
    pub fn from_app(app: &DesktopApp) -> Self {
        Self {
            id: app.id.clone(),
            program: launch_program(&app.exec, &app.id).to_lowercase(),
            name: app.name.to_lowercase(),
            wm_class: app.startup_wm_class.clone(),
        }
    }

    pub fn from_id(id: &str) -> Self {
        Self {
            id: id.to_string(),
            program: id.to_lowercase(),
            name: fallback_name(id).to_lowercase(),
            wm_class: String::new(),
        }
    }

    /// Identidade de um app do catálogo, ou o fallback quando o ID não existe.
    pub fn resolve(catalog: &AppCatalog, id: &str) -> Self {
        match catalog.find(id) {
            Some(app) => Self::from_app(app),
            None => Self::from_id(id),
        }
    }

    pub fn as_window_identity(&self) -> system::windows::AppIdentity<'_> {
        system::windows::AppIdentity {
            id: &self.id,
            program: &self.program,
            name: &self.name,
            wm_class: &self.wm_class,
        }
    }

    pub fn score(&self, window: &system::windows::WindowInfo) -> u16 {
        system::windows::match_score(window, &self.as_window_identity())
    }
}
