//! Atalhos globais no compositor Pila (100% Wayland).
//!
//! O Pila é quem recebe as teclas globais e executa `spawn <comando>` sem
//! exigir `evdev`/`/dev/input` (que normalmente pertence ao grupo `input`).
//! Este módulo lê `~/.config/pila/config.toml`, identifica todas as teclas já
//! mapeadas (inclusive os padrões do Pila, quando `default-bindings = true`) e
//! instala/verifica apenas os atalhos de captura e gravação, **sem nunca
//! sobrescrever** um binding existente.
//!
//! Personalização:
//! - as teclas desejadas ficam em `~/.config/rocket/rde/capture.ron`
//!   (`hotkeys.screenshot` e `hotkeys.recording`);
//! - também é possível passar `--screenshot-key`/`--recording-key` na linha de
//!   comando do instalador;
//! - o Pila recarrega `config.toml` automaticamente ao salvar e
//!   `pila --check-config` valida o resultado.

use crate::capture_config::HotkeysConfig;
use rde_core::write_atomic;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// Caminho padrão do `config.toml` do Pila.
pub fn pila_config_path() -> PathBuf {
    dirs::config_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join(".config")))
        .unwrap_or_else(|| PathBuf::from(".config"))
        .join("pila")
        .join("config.toml")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PilaBinding {
    pub key: String,
    pub action: String,
    pub repeat: bool,
    pub allow_when_locked: bool,
}

#[derive(Debug, Clone)]
pub struct PilaBindings {
    pub path: PathBuf,
    pub exists: bool,
    pub mod_key: String,
    pub default_bindings: bool,
    /// Bindings declarados pelo usuário, na ordem do arquivo.
    pub bindings: Vec<PilaBinding>,
    /// Teclas efetivamente ocupadas (config do usuário + padrões do Pila).
    pub occupied: BTreeMap<String, String>,
}

impl PilaBindings {
    /// Lê a configuração do Pila; um arquivo ausente equivale a `{}` (só os
    /// padrões do compositor).
    pub fn load_from(path: &Path) -> Result<Self, String> {
        let exists = path.exists();
        let text = if exists {
            fs::read_to_string(path)
                .map_err(|err| format!("não foi possível ler {}: {err}", path.display()))?
        } else {
            String::new()
        };
        Self::parse(&text, path)
    }

    pub fn load() -> Result<Self, String> {
        Self::load_from(&pila_config_path())
    }

    /// Interpreta o TOML já carregado (útil nos testes).
    pub fn parse(text: &str, path: &Path) -> Result<Self, String> {
        let root: toml::Table = if text.trim().is_empty() {
            toml::Table::new()
        } else {
            text.parse::<toml::Table>()
                .map_err(|err| format!("TOML inválido em {}: {err}", path.display()))?
        };
        let mod_key = root
            .get("mod")
            .and_then(toml::Value::as_str)
            .unwrap_or("super")
            .to_ascii_lowercase();
        let default_bindings = root
            .get("default-bindings")
            .and_then(toml::Value::as_bool)
            .unwrap_or(true);

        let mut bindings = Vec::new();
        if let Some(table) = root.get("bindings").and_then(toml::Value::as_table) {
            for (key, value) in table {
                let (action, repeat, allow_when_locked) = match value {
                    toml::Value::String(action) => (action.clone(), false, false),
                    toml::Value::Table(obj) => (
                        obj.get("action")
                            .and_then(toml::Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        obj.get("repeat")
                            .and_then(toml::Value::as_bool)
                            .unwrap_or(false),
                        obj.get("allow-when-locked")
                            .and_then(toml::Value::as_bool)
                            .unwrap_or(false),
                    ),
                    other => (format!("<valor {other}>"), false, false),
                };
                bindings.push(PilaBinding {
                    key: key.clone(),
                    action,
                    repeat,
                    allow_when_locked,
                });
            }
        }

        let mut occupied = BTreeMap::new();
        if default_bindings {
            for key in pila_default_keys() {
                occupied.insert(
                    normalize_key_with_mod(&key, &mod_key),
                    format!("padrão do Pila ({key})"),
                );
            }
        }
        for binding in &bindings {
            // até "none" ocupa a tecla: sobrescrever seria alterar uma escolha
            // explícita do usuário.
            occupied.insert(
                normalize_key_with_mod(&binding.key, &mod_key),
                binding.action.clone(),
            );
        }
        // Também considera gestos? Eles não usam nomes de tecla do teclado.

        Ok(Self {
            path: path.to_path_buf(),
            exists: path.exists(),
            mod_key,
            default_bindings,
            bindings,
            occupied,
        })
    }

    pub fn find(&self, key: &str) -> Option<&PilaBinding> {
        let wanted = self.normalize(key);
        self.bindings
            .iter()
            .find(|binding| self.normalize(&binding.key) == wanted)
    }

    /// Retorna quem ocupa a tecla, se houver.
    pub fn conflict_for(&self, key: &str) -> Option<String> {
        self.occupied.get(&self.normalize(key)).cloned()
    }

    /// Normaliza uma tecla levando em conta o `mod` configurado no Pila
    /// (`mod = "super"` ou `mod = "alt"`), para que `Mod+Tab` e `Alt+Tab`
    /// sejam reconhecidos como a mesma combinação quando for o caso.
    pub fn normalize(&self, key: &str) -> String {
        normalize_key_with_mod(key, &self.mod_key)
    }
}

/// Lista conservadora dos padrões documentados do Pila (versão 0.12.x).
fn pila_default_keys() -> Vec<String> {
    let mut keys = vec![
        "Mod",
        "Mod+Return",
        "Mod+D",
        "Mod+Tab",
        "Mod+J",
        "Mod+Shift+Tab",
        "Alt+Tab",
        "Alt+Shift+Tab",
        "Mod+W",
        "Mod+M",
        "Mod+N",
        "Mod+F",
        "Mod+Left",
        "Mod+Right",
        "Mod+Up",
        "Mod+Down",
        "Mod+Shift+Left",
        "Mod+Shift+Right",
        "Mod+Shift+Up",
        "Mod+Shift+Down",
        "Mod+Ctrl+Left",
        "Mod+Ctrl+Right",
        "Mod+Ctrl+Up",
        "Mod+Ctrl+Down",
        "Mod+C",
        "Mod+T",
        "Mod+P",
        "Mod+H",
        "Mod+L",
        "Mod+O",
        "Mod+Shift+O",
        "Mod+Page_Down",
        "Mod+Page_Up",
        "Mod+Shift+Page_Down",
        "Mod+Shift+Page_Up",
        "Mod+WheelScrollDown",
        "Mod+WheelScrollUp",
        "Mod+Shift+WheelScrollDown",
        "Mod+Shift+WheelScrollUp",
        "Mod+Shift+Q",
        "Alt+F4",
        "Alt+space",
        "Mod+Shift+E",
        "Mod+Shift+slash",
        "Mod+Escape",
        "Mod+Shift+S",
        "Mod+Ctrl+S",
        "XF86AudioRaiseVolume",
        "XF86AudioLowerVolume",
        "XF86AudioMute",
        "XF86AudioMicMute",
        "XF86MonBrightnessUp",
        "XF86MonBrightnessDown",
        "XF86AudioPlay",
        "XF86AudioPause",
        "XF86AudioNext",
        "XF86AudioPrev",
        "XF86AudioStop",
    ]
    .into_iter()
    .map(str::to_string)
    .collect::<Vec<_>>();
    // Mod+1..9 e Mod+Shift+1..9 (até 9; o Pila também usa até `workspaces`).
    for digit in '1'..='9' {
        keys.push(format!("Mod+{digit}"));
        keys.push(format!("Mod+Shift+{digit}"));
    }
    for function in 1..=12 {
        keys.push(format!("Ctrl+Alt+F{function}"));
    }
    keys
}

/// Normaliza modificadores e tecla para comparação (sem alterar o TOML).
/// `Mod` é equivalente a `Super` (o padrão do Pila) nesta forma simples;
/// [`PilaBindings::normalize`] considera o valor real de `mod`.
pub fn normalize_key(key: &str) -> String {
    normalize_key_with_mod(key, "super")
}

fn normalize_key_with_mod(key: &str, mod_key: &str) -> String {
    let mod_aliases = mod_aliases(mod_key);
    key.split('+')
        .map(|part| {
            let lower = part.trim().to_ascii_lowercase();
            if lower == "mod" || mod_aliases.contains(&lower.as_str()) {
                "mod".to_string()
            } else {
                normalize_modifier(&lower)
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

fn mod_aliases(mod_key: &str) -> Vec<&'static str> {
    match mod_key.trim().to_ascii_lowercase().as_str() {
        "alt" => vec!["alt"],
        "super" | "meta" | "win" | "logo" => vec!["super", "logo", "win", "meta"],
        _ => vec!["super", "logo", "win", "meta"],
    }
}

fn normalize_modifier(part: &str) -> String {
    match part {
        "logo" | "win" | "meta" => "super".to_string(),
        "control" => "ctrl".to_string(),
        other => other.to_string(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureHotkeyKind {
    Screenshot,
    Recording,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedHotkey {
    pub kind: CaptureHotkeyKind,
    pub key: String,
    pub action: String,
    /// Já existe um binding idêntico deste tipo nessa tecla.
    pub already_installed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeyConflict {
    pub kind: CaptureHotkeyKind,
    pub key: String,
    pub occupied_by: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeyPlan {
    pub config_path: PathBuf,
    pub additions: Vec<PlannedHotkey>,
    pub conflicts: Vec<HotkeyConflict>,
}

impl HotkeyPlan {
    pub fn has_changes(&self) -> bool {
        self.additions.iter().any(|item| !item.already_installed)
    }

    pub fn is_ok(&self) -> bool {
        self.conflicts.is_empty()
    }
}

/// Descobre se um comando de binding já é o nosso comando de captura/gravação.
pub fn capture_hotkey_kind(action: &str) -> Option<CaptureHotkeyKind> {
    let lower = action.to_ascii_lowercase();
    if lower.contains("capture record toggle") {
        Some(CaptureHotkeyKind::Recording)
    } else if lower.contains("capture screenshot") {
        Some(CaptureHotkeyKind::Screenshot)
    } else {
        None
    }
}

/// Monta o comando `spawn` que o Pila executará. Usa quoting POSIX para o
/// caminho do binário `rde`.
pub fn binding_action(kind: CaptureHotkeyKind, rde_program: &Path) -> String {
    let quoted = posix_quote(&rde_program.to_string_lossy());
    match kind {
        CaptureHotkeyKind::Screenshot => format!("spawn {quoted} capture screenshot"),
        CaptureHotkeyKind::Recording => format!("spawn {quoted} capture record toggle"),
    }
}

fn posix_quote(value: &str) -> String {
    if value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"/._-+".contains(&b))
    {
        value.to_string()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

/// Planeja a instalação sem tocar no arquivo. Conflita com qualquer tecla
/// ocupada por outro binding (inclusive `none` e padrões do Pila); se a tecla
/// já tiver exatamente o nosso comando, é idempotente.
pub fn plan_install(
    bindings: &PilaBindings,
    hotkeys: &HotkeysConfig,
    rde_program: &Path,
) -> HotkeyPlan {
    let mut additions = Vec::new();
    let mut conflicts = Vec::new();
    let mut seen = BTreeSet::new();
    for (kind, key) in [
        (CaptureHotkeyKind::Screenshot, hotkeys.screenshot.as_str()),
        (CaptureHotkeyKind::Recording, hotkeys.recording.as_str()),
    ] {
        let key = key.trim();
        if key.is_empty() {
            conflicts.push(HotkeyConflict {
                kind,
                key: String::new(),
                occupied_by: "tecla vazia na configuração de captura".to_string(),
            });
            continue;
        }
        let normalized = bindings.normalize(key);
        if !seen.insert(normalized.clone()) {
            conflicts.push(HotkeyConflict {
                kind,
                key: key.to_string(),
                occupied_by: "a mesma tecla já foi escolhida para o outro atalho".to_string(),
            });
            continue;
        }
        let action = binding_action(kind, rde_program);
        if let Some(existing) = bindings.find(key) {
            if existing.action == action {
                additions.push(PlannedHotkey {
                    kind,
                    key: key.to_string(),
                    action: existing.action.clone(),
                    already_installed: true,
                });
                continue;
            }
            if capture_hotkey_kind(&existing.action) == Some(kind) {
                // Já é um atalho de captura/gravação, mas aponta para outro
                // executável (ex.: build antiga). Não sobrescrevemos: o
                // usuário escolhe explicitamente remover/editar o binding.
                conflicts.push(HotkeyConflict {
                    kind,
                    key: key.to_string(),
                    occupied_by: format!(
                        "binding existente apontando para outro executável ({})",
                        existing.action
                    ),
                });
                continue;
            }
        }
        if let Some(occupied_by) = bindings.conflict_for(key) {
            conflicts.push(HotkeyConflict {
                kind,
                key: key.to_string(),
                occupied_by,
            });
            continue;
        }
        additions.push(PlannedHotkey {
            kind,
            key: key.to_string(),
            action,
            already_installed: false,
        });
    }
    HotkeyPlan {
        config_path: bindings.path.clone(),
        additions,
        conflicts,
    }
}

/// Insere as linhas planejadas no texto TOML, preservando comentários e
/// formatação do resto do arquivo. Retorna `None` se nada mudou.
pub fn apply_plan_to_text(text: &str, plan: &HotkeyPlan) -> Result<Option<String>, String> {
    let new_entries: Vec<&PlannedHotkey> = plan
        .additions
        .iter()
        .filter(|item| !item.already_installed)
        .collect();
    if new_entries.is_empty() {
        return Ok(None);
    }
    if !plan.conflicts.is_empty() {
        return Err("há conflitos de tecla; nada foi alterado".to_string());
    }

    let mut lines = Vec::new();
    for item in new_entries {
        let action_toml = toml_string(&item.action);
        let key_toml = toml_string(&item.key);
        lines.push(format!("{key_toml} = {action_toml}"));
    }
    let additions = lines.join("\n");

    let mut output = String::with_capacity(text.len() + additions.len() + 32);
    let mut inserted = false;
    let mut in_bindings = false;
    let mut found_bindings = false;
    let source_lines: Vec<&str> = text.split_inclusive('\n').collect();

    for line in &source_lines {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && !trimmed.starts_with("[[") {
            if in_bindings {
                // Fim da tabela [bindings]: insere antes da próxima seção.
                if !output.ends_with('\n') {
                    output.push('\n');
                }
                output.push_str(&additions);
                output.push('\n');
                inserted = true;
                in_bindings = false;
            }
            if trimmed.starts_with("[bindings]") {
                in_bindings = true;
                found_bindings = true;
            }
            output.push_str(line);
            continue;
        }
        output.push_str(line);
    }

    if in_bindings {
        if !output.is_empty() && !output.ends_with('\n') {
            output.push('\n');
        }
        output.push_str(&additions);
        output.push('\n');
        inserted = true;
    } else if !found_bindings {
        if !output.is_empty() && !output.ends_with('\n') {
            output.push('\n');
        }
        if !output.is_empty() && !output.ends_with("\n\n") {
            output.push('\n');
        }
        output.push_str("[bindings]\n");
        output.push_str(&additions);
        output.push('\n');
        inserted = true;
    }

    if !inserted {
        return Ok(None);
    }
    // Garante que o resultado continue sendo TOML válido antes de gravar.
    output
        .parse::<toml::Table>()
        .map_err(|err| format!("o TOML resultante ficou inválido: {err}"))?;
    Ok(Some(output))
}

fn toml_string(value: &str) -> String {
    toml::Value::String(value.to_string()).to_string()
}

/// Aplica o plano em modo seco ou gravando de forma atômica.
pub fn install_plan(
    bindings: &PilaBindings,
    hotkeys: &HotkeysConfig,
    rde_program: &Path,
    dry_run: bool,
) -> Result<HotkeyPlan, String> {
    let plan = plan_install(bindings, hotkeys, rde_program);
    if !plan.conflicts.is_empty() {
        let mut message = String::from("atalhos não instalados; conflitos encontrados:");
        for conflict in &plan.conflicts {
            let kind = match conflict.kind {
                CaptureHotkeyKind::Screenshot => "captura",
                CaptureHotkeyKind::Recording => "gravação",
            };
            message.push_str(&format!(
                "\n  - {kind} `{}` já está ocupada por: {}",
                conflict.key, conflict.occupied_by
            ));
        }
        message.push_str(
            "\nEscolha outra tecla em ~/.config/rocket/rde/capture.ron ([hotkeys]) \
             ou use --screenshot-key/--recording-key. Nenhum binding foi alterado.",
        );
        return Err(message);
    }
    let text = if bindings.exists {
        fs::read_to_string(&bindings.path)
            .map_err(|err| format!("não foi possível ler {}: {err}", bindings.path.display()))?
    } else {
        String::new()
    };
    if let Some(updated) = apply_plan_to_text(&text, &plan)?
        && !dry_run
        && let Some(parent) = bindings.path.parent()
    {
        fs::create_dir_all(parent)
            .map_err(|err| format!("não foi possível criar {}: {err}", parent.display()))?;
        write_atomic(&bindings.path, &updated)
            .map_err(|err| format!("não foi possível gravar {}: {err}", bindings.path.display()))?;
    }
    Ok(plan)
}

/// Instala usando `capture.ron` e o executável atual.
pub fn install_from_config(dry_run: bool) -> Result<HotkeyPlan, String> {
    let bindings = PilaBindings::load()?;
    let config = crate::capture_config::CaptureConfig::load();
    let exe = std::env::current_exe()
        .map_err(|err| format!("não foi possível obter o caminho do executável rde: {err}"))?;
    install_plan(&bindings, &config.hotkeys, &exe, dry_run)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_config() -> String {
        r#"# comentário
mod = "super"
default-bindings = true

[bindings]
"Mod+Shift+S" = "spawn grim -g \"$(slurp)\" - | wl-copy"
"Mod+Ctrl+S" = { action = "spawn mkdir -p ~/Pictures", allow-when-locked = true }
"Custom" = "none"

[permissions]
indicator = true
"#
        .to_string()
    }

    #[test]
    fn parses_existing_bindings_and_defaults() {
        let path = Path::new("/tmp/pila/config.toml");
        let bindings = PilaBindings::parse(&sample_config(), path).unwrap();
        assert_eq!(bindings.bindings.len(), 3);
        assert!(
            bindings
                .conflict_for("Mod+Shift+S")
                .unwrap()
                .contains("grim")
        );
        assert!(
            bindings
                .conflict_for("Mod+Ctrl+S")
                .unwrap()
                .contains("mkdir")
        );
        assert!(bindings.conflict_for("Custom").unwrap().contains("none"));
        // Padrão do Pila ainda ativo.
        assert!(bindings.conflict_for("Mod+Return").is_some());
        // Print e Mod+Shift+R estão livres.
        assert!(bindings.conflict_for("Print").is_none());
        assert!(bindings.conflict_for("Mod+Shift+R").is_none());
    }

    #[test]
    fn never_overwrites_occupied_key() {
        let path = Path::new("/tmp/pila/config.toml");
        let bindings = PilaBindings::parse(&sample_config(), path).unwrap();
        let hotkeys = HotkeysConfig {
            screenshot: "Mod+Shift+S".to_string(),
            recording: "Mod+Shift+R".to_string(),
        };
        let plan = plan_install(&bindings, &hotkeys, Path::new("/usr/bin/rde"));
        assert!(!plan.is_ok());
        assert_eq!(plan.conflicts.len(), 1);
        assert_eq!(plan.conflicts[0].kind, CaptureHotkeyKind::Screenshot);
        let err = install_plan(&bindings, &hotkeys, Path::new("/usr/bin/rde"), true).unwrap_err();
        assert!(err.contains("Mod+Shift+S"));
    }

    #[test]
    fn conflicts_with_pila_defaults_and_duplicate_keys() {
        let path = Path::new("/tmp/pila/config.toml");
        let bindings = PilaBindings::parse(&sample_config(), path).unwrap();
        let defaults = HotkeysConfig {
            screenshot: "Mod+Return".to_string(),
            recording: "Mod+Shift+R".to_string(),
        };
        let plan = plan_install(&bindings, &defaults, Path::new("/usr/bin/rde"));
        assert_eq!(plan.conflicts.len(), 1);
        assert!(plan.conflicts[0].occupied_by.contains("padrão do Pila"));

        let duplicate = HotkeysConfig {
            screenshot: "Print".to_string(),
            recording: "Print".to_string(),
        };
        let plan = plan_install(&bindings, &duplicate, Path::new("/usr/bin/rde"));
        assert_eq!(plan.conflicts.len(), 1);
    }

    #[test]
    fn installs_into_bindings_preserving_format_and_is_idempotent() {
        let path = Path::new("/tmp/pila/config.toml");
        let bindings = PilaBindings::parse(&sample_config(), path).unwrap();
        let hotkeys = HotkeysConfig::default();
        let exe = Path::new("/home/user/my apps/rde");
        let plan = install_plan(&bindings, &hotkeys, exe, true).unwrap();
        assert!(plan.is_ok());
        assert!(plan.has_changes());
        let updated = apply_plan_to_text(&sample_config(), &plan)
            .unwrap()
            .unwrap();
        assert!(
            updated.contains("\"Print\" = \"spawn '/home/user/my apps/rde' capture screenshot\"")
        );
        assert!(updated.contains("capture record toggle"));
        assert!(updated.contains("\"Mod+Shift+S\" = \"spawn grim"));
        assert!(updated.contains("[permissions]"));
        // A seção [permissions] não recebeu os novos bindings.
        let permissions_at = updated.find("[permissions]").unwrap();
        let print_at = updated.find("\"Print\"").unwrap();
        assert!(print_at < permissions_at);

        // Idempotente: recarrega o resultado e nada é duplicado.
        let reparsed = PilaBindings::parse(&updated, path).unwrap();
        let second = plan_install(&reparsed, &hotkeys, exe);
        assert!(second.is_ok());
        assert!(!second.has_changes());
        assert!(apply_plan_to_text(&updated, &second).unwrap().is_none());
    }

    #[test]
    fn appends_bindings_section_when_missing() {
        let path = Path::new("/tmp/pila/config.toml");
        let bindings = PilaBindings::parse("mod = \"super\"\n", path).unwrap();
        let plan = plan_install(&bindings, &HotkeysConfig::default(), Path::new("/bin/rde"));
        let updated = apply_plan_to_text("mod = \"super\"\n", &plan)
            .unwrap()
            .unwrap();
        assert!(updated.contains("[bindings]"));
        assert!(updated.contains("capture screenshot"));
    }

    #[test]
    fn normalizes_modifiers() {
        assert_eq!(normalize_key("Super+Shift+S"), normalize_key("mod+shift+s"));
        assert_eq!(normalize_key("Control+F4"), normalize_key("ctrl+f4"));
    }

    #[test]
    fn mod_alt_conflicts_like_alt_binding() {
        let path = Path::new("/tmp/pila/config.toml");
        let bindings = PilaBindings::parse(
            "mod = \"alt\"\ndefault-bindings = false\n[bindings]\n\"Alt+Q\" = \"spawn x\"\n",
            path,
        )
        .unwrap();
        assert!(bindings.conflict_for("Mod+Q").is_some());
    }

    #[test]
    fn stale_capture_binding_is_reported_not_overwritten() {
        let path = Path::new("/tmp/pila/config.toml");
        let text = "[bindings]\n\"Print\" = \"spawn '/old/rde' capture screenshot\"\n";
        let bindings = PilaBindings::parse(text, path).unwrap();
        let hotkeys = HotkeysConfig {
            screenshot: "Print".to_string(),
            recording: "Mod+Shift+R".to_string(),
        };
        let plan = plan_install(&bindings, &hotkeys, Path::new("/new/rde"));
        assert!(!plan.is_ok());
        assert!(plan.conflicts[0].occupied_by.contains("outro executável"));
    }

    #[test]
    fn action_detection() {
        assert_eq!(
            capture_hotkey_kind("spawn '/x/rde' capture screenshot"),
            Some(CaptureHotkeyKind::Screenshot)
        );
        assert_eq!(
            capture_hotkey_kind("spawn \"/x/rde\" capture record toggle"),
            Some(CaptureHotkeyKind::Recording)
        );
        assert_eq!(capture_hotkey_kind("spawn grim"), None);
    }
}
