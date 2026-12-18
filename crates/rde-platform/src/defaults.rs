//! Aplicativos padrão (associações XDG).
//!
//! A leitura pergunta ao `xdg-mime` qual é o padrão atual de cada tipo
//! principal; a escrita atualiza `~/.config/mimeapps.list` na seção
//! `[Default Applications]` (atômica, preservando as demais seções e
//! associações do usuário). Nenhum campo de senha ou comando passa por shell.

use crate::cmd;
use rde_core::{AppCatalog, DesktopApp, write_atomic};
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

const QUERY_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DefaultRole {
    Web,
    Email,
    Files,
    Video,
    Audio,
    Image,
    Text,
}

impl DefaultRole {
    pub const ALL: [Self; 7] = [
        Self::Web,
        Self::Email,
        Self::Files,
        Self::Video,
        Self::Audio,
        Self::Image,
        Self::Text,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Web => "Navegador web",
            Self::Email => "Cliente de e-mail",
            Self::Files => "Gerenciador de arquivos",
            Self::Video => "Reprodutor de vídeo",
            Self::Audio => "Reprodutor de áudio",
            Self::Image => "Visualizador de imagens",
            Self::Text => "Editor de texto",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Web => "Links http/https, arquivos HTML e navegação.",
            Self::Email => "Links mailto: e mensagens de e-mail.",
            Self::Files => "Abrir pastas no gerenciador de arquivos.",
            Self::Video => "Arquivos de vídeo (MP4, MKV, WebM, AVI...).",
            Self::Audio => "Músicas e arquivos de áudio (MP3, FLAC, OGG...).",
            Self::Image => "Imagens (PNG, JPEG, GIF, WebP, AVIF, SVG...).",
            Self::Text => "Arquivos de texto simples e Markdown.",
        }
    }

    /// Tipos MIME associados a este papel. O primeiro é o usado para
    /// consultar o padrão atual via `xdg-mime`.
    pub fn mime_types(self) -> &'static [&'static str] {
        match self {
            Self::Web => &[
                "x-scheme-handler/http",
                "x-scheme-handler/https",
                "text/html",
                "application/xhtml+xml",
            ],
            Self::Email => &["x-scheme-handler/mailto", "message/rfc822"],
            Self::Files => &["inode/directory"],
            Self::Video => &[
                "video/mp4",
                "video/x-matroska",
                "video/webm",
                "video/x-msvideo",
                "video/mpeg",
                "video/ogg",
                "video/quicktime",
            ],
            Self::Audio => &[
                "audio/mpeg",
                "audio/flac",
                "audio/ogg",
                "audio/wav",
                "audio/x-wav",
                "audio/mp4",
                "audio/aac",
                "audio/opus",
            ],
            Self::Image => &[
                "image/png",
                "image/jpeg",
                "image/gif",
                "image/webp",
                "image/avif",
                "image/bmp",
                "image/tiff",
                "image/svg+xml",
            ],
            Self::Text => &["text/plain", "text/markdown"],
        }
    }

    /// Categorias do freedesktop que identificam apps adequados ao papel.
    pub fn categories(self) -> &'static [&'static str] {
        match self {
            Self::Web => &["WebBrowser"],
            Self::Email => &["Email"],
            Self::Files => &["FileManager"],
            Self::Video => &["Player", "Video"],
            Self::Audio => &["Player", "Audio"],
            Self::Image => &["Viewer", "Photography", "RasterGraphics"],
            Self::Text => &["TextEditor"],
        }
    }
}

impl fmt::Display for DefaultRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultCandidate {
    pub id: String,
    pub name: String,
}

impl fmt::Display for DefaultCandidate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleState {
    pub role: DefaultRole,
    /// ID `.desktop` atualmente padrão, se houver.
    pub current: Option<String>,
    /// Nome legível do app atual (quando ele está no catálogo).
    pub current_name: Option<String>,
    pub candidates: Vec<DefaultCandidate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DefaultsState {
    pub xdg_available: bool,
    pub roles: Vec<RoleState>,
    pub config_file: String,
}

impl DefaultsState {
    pub fn role(&self, role: DefaultRole) -> Option<&RoleState> {
        self.roles.iter().find(|state| state.role == role)
    }
}

pub fn mimeapps_path() -> PathBuf {
    if let Some(config_home) = std::env::var_os("XDG_CONFIG_HOME")
        && !config_home.is_empty()
    {
        return PathBuf::from(config_home).join("mimeapps.list");
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".config").join("mimeapps.list");
    }
    PathBuf::from("mimeapps.list")
}

fn query_default(mime: &str) -> Option<String> {
    if !cmd::has_tool("xdg-mime") {
        return None;
    }
    let output = cmd::run("xdg-mime", &["query", "default", mime], None, QUERY_TIMEOUT).ok()?;
    if !output.success {
        return None;
    }
    let value = output.stdout.trim();
    (!value.is_empty() && value != "none").then(|| value.to_string())
}

fn app_matches(app: &DesktopApp, role: DefaultRole) -> bool {
    app.categories
        .iter()
        .any(|category| role.categories().contains(&category.as_str()))
}

fn candidates_for(catalog: &[DesktopApp], role: DefaultRole) -> Vec<DefaultCandidate> {
    let mut preferred: Vec<&DesktopApp> = catalog
        .iter()
        .filter(|app| app_matches(app, role))
        .collect();
    let mut others: Vec<&DesktopApp> = catalog
        .iter()
        .filter(|app| !app_matches(app, role))
        .collect();
    preferred.sort_by_cached_key(|app| app.name.to_lowercase());
    others.sort_by_cached_key(|app| app.name.to_lowercase());
    preferred
        .into_iter()
        .chain(others)
        .map(|app| DefaultCandidate {
            id: app.id.clone(),
            name: app.name.clone(),
        })
        .collect()
}

/// Lê as associações atuais e monta a lista de candidatos a partir do
/// catálogo `.desktop`.
pub fn snapshot() -> DefaultsState {
    let catalog = AppCatalog::load_cached();
    snapshot_with_catalog(catalog.apps())
}

fn snapshot_with_catalog(catalog: &[DesktopApp]) -> DefaultsState {
    let roles = DefaultRole::ALL
        .into_iter()
        .map(|role| {
            let current = query_default(role.mime_types()[0]);
            let current_name = current.as_deref().and_then(|id| {
                catalog
                    .iter()
                    .find(|app| app.id.eq_ignore_ascii_case(id))
                    .map(|app| app.name.clone())
            });
            RoleState {
                role,
                current,
                current_name,
                candidates: candidates_for(catalog, role),
            }
        })
        .collect();
    DefaultsState {
        xdg_available: cmd::has_tool("xdg-mime"),
        roles,
        config_file: mimeapps_path().display().to_string(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Section {
    name: Option<String>,
    lines: Vec<String>,
}

fn parse_sections(content: &str) -> Vec<Section> {
    let mut sections = vec![Section {
        name: None,
        lines: Vec::new(),
    }];
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            sections.push(Section {
                name: Some(trimmed[1..trimmed.len() - 1].trim().to_string()),
                lines: Vec::new(),
            });
        } else {
            sections
                .last_mut()
                .expect("sempre há uma seção inicial")
                .lines
                .push(line.to_string());
        }
    }
    sections
}

fn render_sections(sections: &[Section]) -> String {
    let mut blocks = Vec::new();
    for section in sections {
        let mut block = String::new();
        if let Some(name) = &section.name {
            block.push('[');
            block.push_str(name);
            block.push_str("]\n");
        }
        for line in &section.lines {
            block.push_str(line);
            block.push('\n');
        }
        if !block.is_empty() {
            blocks.push(block);
        }
    }
    blocks.join("\n")
}

fn key_of(line: &str) -> Option<&str> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    trimmed.split_once('=').map(|(key, _)| key.trim())
}

fn set_defaults_in_text(content: &str, updates: &[(&str, &str)]) -> String {
    let mut sections = parse_sections(content);
    let index = sections
        .iter()
        .position(|section| section.name.as_deref() == Some("Default Applications"));
    let index = match index {
        Some(index) => index,
        None => {
            sections.push(Section {
                name: Some("Default Applications".to_string()),
                lines: Vec::new(),
            });
            sections.len() - 1
        }
    };

    let section = &mut sections[index];
    section.lines.retain(|line| {
        let Some(key) = key_of(line) else {
            return true;
        };
        !updates.iter().any(|(mime, _)| *mime == key)
    });
    // Remove linhas em branco finais para não acumular espaço a cada edição.
    while section
        .lines
        .last()
        .is_some_and(|line| line.trim().is_empty())
    {
        section.lines.pop();
    }
    for (mime, app_id) in updates {
        section.lines.push(format!("{mime}={app_id}"));
    }
    render_sections(&sections)
}

fn remove_defaults_from_text(content: &str, mimes: &[&str]) -> String {
    let mut sections = parse_sections(content);
    if let Some(section) = sections
        .iter_mut()
        .find(|section| section.name.as_deref() == Some("Default Applications"))
    {
        section.lines.retain(|line| {
            let Some(key) = key_of(line) else {
                return true;
            };
            !mimes.contains(&key)
        });
    }
    render_sections(&sections)
}

fn read_mimeapps() -> String {
    std::fs::read_to_string(mimeapps_path()).unwrap_or_default()
}

/// Define `app_id` como padrão para todos os MIME types do papel.
pub fn set_default(role: DefaultRole, app_id: &str) -> Result<DefaultsState, String> {
    let app_id = app_id.trim();
    if app_id.is_empty() || !app_id.ends_with(".desktop") {
        return Err("aplicativo inválido para associação padrão".to_string());
    }
    let content = read_mimeapps();
    let updates: Vec<(&str, &str)> = role
        .mime_types()
        .iter()
        .map(|mime| (*mime, app_id))
        .collect();
    let updated = set_defaults_in_text(&content, &updates);
    write_atomic(&mimeapps_path(), &updated)
        .map_err(|err| format!("não foi possível gravar mimeapps.list: {err}"))?;
    Ok(snapshot())
}

/// Remove as associações do papel (o sistema volta ao padrão global).
pub fn clear_default(role: DefaultRole) -> Result<DefaultsState, String> {
    let content = read_mimeapps();
    let updated = remove_defaults_from_text(&content, role.mime_types());
    write_atomic(&mimeapps_path(), &updated)
        .map_err(|err| format!("não foi possível gravar mimeapps.list: {err}"))?;
    Ok(snapshot())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rde_core::DesktopApp;

    #[test]
    fn updates_only_the_default_section_and_preserves_other_sections() {
        let original = "[Default Applications]\ntext/html=old.desktop\nx-scheme-handler/http=old.desktop\n\n[Added Associations]\ntext/html=other.desktop;\n";
        let updated = set_defaults_in_text(
            original,
            &[
                ("x-scheme-handler/http", "firefox.desktop"),
                ("x-scheme-handler/https", "firefox.desktop"),
                ("text/html", "firefox.desktop"),
            ],
        );
        assert!(updated.contains("[Default Applications]\nx-scheme-handler/http=firefox.desktop\nx-scheme-handler/https=firefox.desktop\ntext/html=firefox.desktop\n"));
        assert!(updated.contains("[Added Associations]\ntext/html=other.desktop;\n"));
        assert!(!updated.contains("old.desktop"));
        assert_eq!(updated.matches("text/html=").count(), 2);
    }

    #[test]
    fn creates_default_section_when_missing() {
        let updated = set_defaults_in_text(
            "[Added Associations]\ninode/directory=nautilus.desktop;\n",
            &[("inode/directory", "nautilus.desktop")],
        );
        assert!(updated.contains("[Default Applications]\ninode/directory=nautilus.desktop\n"));
        assert!(updated.contains("[Added Associations]\ninode/directory=nautilus.desktop;\n"));
        assert!(updated.ends_with("[Default Applications]\ninode/directory=nautilus.desktop\n"));
    }

    #[test]
    fn removes_role_mimes_without_touching_other_keys() {
        let original = "[Default Applications]\nimage/png=eog.desktop\nvideo/mp4=vlc.desktop\n";
        let updated = remove_defaults_from_text(original, &["image/png", "image/jpeg"]);
        assert!(!updated.contains("image/png"));
        assert!(updated.contains("video/mp4=vlc.desktop"));
    }

    #[test]
    fn candidates_prefer_matching_categories_then_fill_with_others() {
        let apps = vec![
            DesktopApp {
                id: "zed.desktop".into(),
                name: "Zed".into(),
                comment: String::new(),
                exec: "zed".into(),
                icon: String::new(),
                terminal: false,
                startup_wm_class: String::new(),
                categories: vec!["TextEditor".into(), "Development".into()],
                actions: Vec::new(),
            },
            DesktopApp {
                id: "firefox.desktop".into(),
                name: "Firefox".into(),
                comment: String::new(),
                exec: "firefox".into(),
                icon: String::new(),
                terminal: false,
                startup_wm_class: String::new(),
                categories: vec!["Network".into(), "WebBrowser".into()],
                actions: Vec::new(),
            },
        ];
        let web = candidates_for(&apps, DefaultRole::Web);
        assert_eq!(web[0].id, "firefox.desktop");
        assert_eq!(web[1].id, "zed.desktop");
    }
}
