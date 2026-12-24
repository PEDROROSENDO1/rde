//! XDG autostart entries plus the installed-application catalog.
//!
//! On systemd sessions the `systemd-xdg-autostart-generator` turns every
//! effective entry in `~/.config/autostart` and `/etc/xdg/autostart` into an
//! `app-*.service` user unit. Disabling an entry therefore means writing the
//! standard user override (`Hidden=true` + `X-GNOME-Autostart-enabled=false`)
//! and asking the user manager to reload its generators.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone)]
pub struct AutostartEntry {
    pub id: String,
    pub name: String,
    pub comment: String,
    pub exec: String,
    pub enabled: bool,
    pub user_path: Option<PathBuf>,
    pub system_path: Option<PathBuf>,
}

impl AutostartEntry {
    /// `true` when this row only exists in the user's autostart directory and
    /// removing it deletes the file; system entries are disabled with an
    /// override instead of touching `/etc`.
    pub fn is_user_only(&self) -> bool {
        self.user_path.is_some() && self.system_path.is_none()
    }

    pub fn origin_label(&self) -> &'static str {
        match (&self.user_path, &self.system_path) {
            (Some(_), Some(_)) => "Usuário (sobrescreve sistema)",
            (Some(_), None) => "Usuário",
            (None, Some(_)) => "Sistema",
            (None, None) => "Desconhecido",
        }
    }
}

#[derive(Debug, Clone)]
pub struct CatalogApp {
    pub id: String,
    pub name: String,
    pub comment: String,
    pub source_path: PathBuf,
}

#[derive(Debug, Clone, Default)]
struct DesktopFields {
    kind: String,
    name: String,
    comment: String,
    exec: String,
    hidden: bool,
    no_display: bool,
    autostart_enabled: Option<bool>,
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn user_config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".config"))
}

pub fn user_autostart_dir() -> PathBuf {
    user_config_dir().join("autostart")
}

fn system_autostart_dirs() -> Vec<PathBuf> {
    let raw = std::env::var("XDG_CONFIG_DIRS").unwrap_or_else(|_| "/etc/xdg".to_string());
    let mut dirs = Vec::new();
    for base in raw.split(':').filter(|part| !part.is_empty()) {
        let dir = PathBuf::from(base).join("autostart");
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    if dirs.is_empty() {
        dirs.push(PathBuf::from("/etc/xdg/autostart"));
    }
    dirs
}

fn application_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".local/share"));
    dirs.push(data_home.join("applications"));

    let raw = std::env::var("XDG_DATA_DIRS")
        .unwrap_or_else(|_| "/usr/local/share:/usr/share".to_string());
    for base in raw.split(':').filter(|part| !part.is_empty()) {
        let dir = PathBuf::from(base).join("applications");
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    for flatpak in [
        home_dir().join(".local/share/flatpak/exports/share/applications"),
        PathBuf::from("/var/lib/flatpak/exports/share/applications"),
    ] {
        if !dirs.contains(&flatpak) {
            dirs.push(flatpak);
        }
    }
    dirs
}

fn read_text(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok()
}

fn parse_desktop_fields(content: &str) -> DesktopFields {
    let mut fields = DesktopFields::default();
    let mut in_desktop = false;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_desktop = trimmed == "[Desktop Entry]";
            continue;
        }
        if !in_desktop {
            continue;
        }
        let Some((key, value)) = trimmed.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "Type" => fields.kind = value.to_string(),
            "Name" => fields.name = value.to_string(),
            "Comment" => fields.comment = value.to_string(),
            "Exec" => fields.exec = value.to_string(),
            "Hidden" => fields.hidden = parse_bool(value).unwrap_or(false),
            "NoDisplay" => fields.no_display = parse_bool(value).unwrap_or(false),
            "X-GNOME-Autostart-enabled" => fields.autostart_enabled = parse_bool(value),
            _ => {}
        }
    }
    fields
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Some(true),
        "false" | "0" | "no" => Some(false),
        _ => None,
    }
}

fn entry_enabled(fields: &DesktopFields) -> bool {
    // A user override completely replaces the system entry; only keys present
    // in the override should influence the result.
    if fields.hidden {
        return false;
    }
    fields.autostart_enabled != Some(false)
}

fn desktop_ids(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
            continue;
        }
        let Some(id) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        out.push((id.to_string(), path));
    }
    out
}

/// Scans effective XDG autostart entries (user entries shadow same-named
/// system entries) and returns them sorted: enabled first, then by name.
pub fn scan_autostart() -> Result<Vec<AutostartEntry>, String> {
    let mut system: HashMap<String, (PathBuf, DesktopFields)> = HashMap::new();
    for dir in system_autostart_dirs() {
        for (id, path) in desktop_ids(&dir) {
            system.entry(id).or_insert_with(|| {
                let fields = read_text(&path)
                    .map(|content| parse_desktop_fields(&content))
                    .unwrap_or_default();
                (path, fields)
            });
        }
    }

    let mut user: HashMap<String, (PathBuf, DesktopFields)> = HashMap::new();
    for (id, path) in desktop_ids(&user_autostart_dir()) {
        let fields = read_text(&path)
            .map(|content| parse_desktop_fields(&content))
            .unwrap_or_default();
        user.insert(id, (path, fields));
    }

    let mut ids: Vec<String> = system.keys().chain(user.keys()).cloned().collect();
    ids.sort();
    ids.dedup();

    let mut entries = Vec::new();
    for id in ids {
        let sys = system.get(&id);
        let usr = user.get(&id);
        // A Hidden=true system entry without a user override is explicitly
        // suppressed by the distribution; don't resurface it as disabled.
        if let Some((_, sys_fields)) = sys
            && sys_fields.hidden
            && usr.is_none()
        {
            continue;
        }
        if let Some((_, usr_fields)) = usr
            && usr_fields.no_display
        {
            continue;
        }

        let sys_fields = sys.map(|(_, f)| f.clone()).unwrap_or_default();
        let usr_fields = usr.map(|(_, f)| f.clone());
        let display = usr_fields.clone().unwrap_or_else(|| sys_fields.clone());
        let enabled = match &usr_fields {
            Some(fields) => entry_enabled(fields),
            None => entry_enabled(&sys_fields),
        };
        let name = if !display.name.is_empty() {
            display.name
        } else if !sys_fields.name.is_empty() {
            sys_fields.name
        } else {
            id.trim_end_matches(".desktop").to_string()
        };
        let comment = if !display.comment.is_empty() {
            display.comment
        } else {
            sys_fields.comment
        };
        let exec = if !display.exec.is_empty() {
            display.exec
        } else {
            sys_fields.exec
        };
        entries.push(AutostartEntry {
            id,
            name,
            comment,
            exec,
            enabled,
            user_path: usr.map(|(path, _)| path.clone()),
            system_path: sys.map(|(path, _)| path.clone()),
        });
    }

    entries.sort_by(|a, b| {
        b.enabled
            .cmp(&a.enabled)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(entries)
}

/// Produces a modified desktop file keeping all unrelated keys intact while
/// replacing the requested keys inside `[Desktop Entry]`.
fn with_desktop_keys(content: &str, keys: &[(&str, &str)]) -> String {
    let normalized = content.replace("\r\n", "\n");
    let mut lines: Vec<String> = normalized.lines().map(ToString::to_string).collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len() + keys.len());
    let mut in_desktop = false;
    let mut saw_desktop = false;
    let mut inserted = false;

    for line in lines.drain(..) {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_desktop && !inserted {
                for (key, value) in keys {
                    out.push(format!("{key}={value}"));
                }
                inserted = true;
            }
            in_desktop = trimmed == "[Desktop Entry]";
            if in_desktop {
                saw_desktop = true;
            }
            out.push(line);
            continue;
        }
        if in_desktop
            && let Some((key, _)) = trimmed.split_once('=')
            && keys.iter().any(|(wanted, _)| key.trim() == *wanted)
        {
            continue;
        }
        out.push(line);
    }
    if in_desktop && !inserted {
        for (key, value) in keys {
            out.push(format!("{key}={value}"));
        }
    }
    if !saw_desktop {
        let mut prefixed = vec!["[Desktop Entry]".to_string()];
        for (key, value) in keys {
            prefixed.push(format!("{key}={value}"));
        }
        prefixed.extend(out);
        out = prefixed;
    }

    let mut result = out.join("\n");
    if !result.ends_with('\n') {
        result.push('\n');
    }
    result
}

fn write_user_autostart(
    id: &str,
    source_content: &str,
    enabled: bool,
) -> Result<PathBuf, String> {
    if !id.ends_with(".desktop") || id.contains('/') {
        return Err(format!("Nome de arquivo de autostart inválido: {id}"));
    }
    let dir = user_autostart_dir();
    fs::create_dir_all(&dir)
        .map_err(|err| format!("Não foi possível criar {}: {err}", dir.display()))?;
    let hidden = if enabled { "false" } else { "true" };
    let autostart = if enabled { "true" } else { "false" };
    let content = with_desktop_keys(
        source_content,
        &[
            ("Hidden", hidden),
            ("X-GNOME-Autostart-enabled", autostart),
        ],
    );
    let target = dir.join(id);
    fs::write(&target, content)
        .map_err(|err| format!("Não foi possível gravar {}: {err}", target.display()))?;
    reload_user_manager();
    Ok(target)
}

/// Writes (or updates) the user override that enables/disables this entry.
pub fn set_autostart_enabled(entry: &AutostartEntry, enabled: bool) -> Result<(), String> {
    let source = if let Some(user_path) = &entry.user_path {
        fs::read_to_string(user_path)
            .map_err(|err| format!("Não foi possível ler {}: {err}", user_path.display()))?
    } else if let Some(system_path) = &entry.system_path {
        fs::read_to_string(system_path)
            .map_err(|err| format!("Não foi possível ler {}: {err}", system_path.display()))?
    } else {
        return Err("Entrada de autostart sem arquivo de origem.".to_string());
    };
    write_user_autostart(&entry.id, &source, enabled)?;
    Ok(())
}

/// Removes a user-created entry, or disables a system entry through a user
/// override (never touching `/etc/xdg/autostart`).
pub fn remove_autostart(entry: &AutostartEntry) -> Result<(), String> {
    if entry.system_path.is_some() {
        return set_autostart_enabled(entry, false);
    }
    let Some(user_path) = &entry.user_path else {
        return Err("Entrada de autostart não encontrada.".to_string());
    };
    match fs::remove_file(user_path) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(format!(
                "Não foi possível remover {}: {err}",
                user_path.display()
            ));
        }
    }
    reload_user_manager();
    Ok(())
}

pub fn add_autostart(app: &CatalogApp) -> Result<(), String> {
    let source = fs::read_to_string(&app.source_path).map_err(|err| {
        format!(
            "Não foi possível ler {}: {err}",
            app.source_path.display()
        )
    })?;
    write_user_autostart(&app.id, &source, true)?;
    Ok(())
}

fn reload_user_manager() {
    // Best effort: the desktop files are already valid, and reloading simply
    // makes systemd-xdg-autostart-generator pick up the change immediately.
    let _ = Command::new("systemctl")
        .args(["--user", "--no-pager", "--no-ask-password", "daemon-reload"])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Lists installed `.desktop` applications available to add as autostart.
pub fn scan_catalog() -> Result<Vec<CatalogApp>, String> {
    let mut seen: BTreeMap<String, CatalogApp> = BTreeMap::new();
    for dir in application_dirs() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let Some(id) = path.file_name().and_then(|n| n.to_str()).map(str::to_string) else {
                continue;
            };
            if seen.contains_key(&id) {
                continue;
            }
            let Some(content) = read_text(&path) else {
                continue;
            };
            let fields = parse_desktop_fields(&content);
            if fields.kind != "Application"
                || fields.hidden
                || fields.no_display
                || fields.exec.trim().is_empty()
            {
                continue;
            }
            let name = if fields.name.trim().is_empty() {
                id.trim_end_matches(".desktop").to_string()
            } else {
                fields.name.trim().to_string()
            };
            seen.insert(
                id.clone(),
                CatalogApp {
                    id,
                    name,
                    comment: fields.comment.trim().to_string(),
                    source_path: path,
                },
            );
        }
    }
    let mut apps: Vec<CatalogApp> = seen.into_values().collect();
    apps.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(apps)
}

/// Wrapper used by the UI to show whether a catalog entry is already in the
/// autostart list.
pub fn already_autostart(id: &str, entries: &[AutostartEntry]) -> bool {
    entries.iter().any(|entry| entry.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_desktop_entry_fields_and_ignores_other_groups() {
        let raw = "\
[Desktop Entry]
Type=Application
Name=My App
Comment=Does things
Exec=/usr/bin/my-app --flag %U
Hidden=true
X-GNOME-Autostart-enabled=false

[Desktop Action extra]
Name=Should Not Win
Exec=ignored
";
        let fields = parse_desktop_fields(raw);
        assert_eq!(fields.kind, "Application");
        assert_eq!(fields.name, "My App");
        assert_eq!(fields.comment, "Does things");
        assert_eq!(fields.exec, "/usr/bin/my-app --flag %U");
        assert!(fields.hidden);
        assert!(!fields.no_display);
        assert_eq!(fields.autostart_enabled, Some(false));
        assert!(!entry_enabled(&fields));
    }

    #[test]
    fn enabled_defaults_to_true_when_keys_are_absent() {
        let fields = parse_desktop_fields("[Desktop Entry]\nType=Application\nName=App\nExec=app\n");
        assert!(entry_enabled(&fields));
        let disabled = parse_desktop_fields(
            "[Desktop Entry]\nType=Application\nName=App\nExec=app\nHidden=true\n",
        );
        assert!(!entry_enabled(&disabled));
        let gnome_disabled = parse_desktop_fields(
            "[Desktop Entry]\nType=Application\nName=App\nExec=app\nX-GNOME-Autostart-enabled=false\n",
        );
        assert!(!entry_enabled(&gnome_disabled));
        // Hidden=false explicitly re-enables even if the system entry hid it.
        let reenabled = parse_desktop_fields(
            "[Desktop Entry]\nType=Application\nName=App\nExec=app\nHidden=false\nX-GNOME-Autostart-enabled=true\n",
        );
        assert!(entry_enabled(&reenabled));
    }

    #[test]
    fn with_desktop_keys_replaces_existing_and_inserts_missing() {
        let source = "\
[Desktop Entry]
Type=Application
Name=App
Exec=app --start
Hidden=false
X-GNOME-Autostart-enabled=true

[Desktop Action Extra]
Hidden=keep-me
";
        let updated = with_desktop_keys(
            source,
            &[("Hidden", "true"), ("X-GNOME-Autostart-enabled", "false")],
        );
        assert_eq!(updated.matches("Hidden=true").count(), 1);
        assert_eq!(updated.matches("X-GNOME-Autostart-enabled=false").count(), 1);
        assert!(!updated.contains("Hidden=false"));
        assert!(!updated.contains("X-GNOME-Autostart-enabled=true"));
        // Unrelated keys and other groups stay intact.
        assert!(updated.contains("Exec=app --start"));
        assert!(updated.contains("[Desktop Action Extra]"));
        assert!(updated.contains("Hidden=keep-me"));
        assert!(updated.ends_with('\n'));

        // Keys not previously present are inserted inside [Desktop Entry].
        let inserted = with_desktop_keys("[Desktop Entry]\nName=App\n", &[("Hidden", "true")]);
        assert_eq!(inserted, "[Desktop Entry]\nName=App\nHidden=true\n");
        // A file without a [Desktop Entry] group gets one prepended.
        let prefixed = with_desktop_keys("Name=App\n", &[("Hidden", "false")]);
        assert!(prefixed.starts_with("[Desktop Entry]\nHidden=false\n"));
    }

    #[test]
    fn catalog_detection_checks_entry_ids() {
        let entry = AutostartEntry {
            id: "org.example.App.desktop".to_string(),
            name: "Example".to_string(),
            comment: String::new(),
            exec: "example".to_string(),
            enabled: true,
            user_path: None,
            system_path: None,
        };
        let entries = vec![entry];
        assert!(already_autostart("org.example.App.desktop", &entries));
        assert!(!already_autostart("org.example.Other.desktop", &entries));
    }

    #[test]
    fn origin_labels_reflect_sources() {
        let base = AutostartEntry {
            id: "a.desktop".to_string(),
            name: "A".to_string(),
            comment: String::new(),
            exec: "a".to_string(),
            enabled: true,
            user_path: None,
            system_path: None,
        };
        let mut entry = base.clone();
        assert_eq!(entry.origin_label(), "Desconhecido");
        assert!(!entry.is_user_only());
        entry.user_path = Some(PathBuf::from("/home/u/.config/autostart/a.desktop"));
        assert!(entry.is_user_only());
        assert_eq!(entry.origin_label(), "Usuário");
        entry.system_path = Some(PathBuf::from("/etc/xdg/autostart/a.desktop"));
        assert!(!entry.is_user_only());
        assert_eq!(entry.origin_label(), "Usuário (sobrescreve sistema)");
    }
}
