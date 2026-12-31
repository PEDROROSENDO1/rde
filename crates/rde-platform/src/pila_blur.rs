//! Configuração global de desfoque e opacidade no Pila.
//!
//! O Pila aplica desfoque a pedido dos clientes (`ext-background-effect`) e
//! pelas regras de janela/camada. A força e a opacidade globais ficam em
//! `~/.config/pila/config.toml`, na seção `[blur]`:
//!
//! ```toml
//! [blur]
//! strength = 0.5   # 0.0 a 1.0; 0 desliga o desfoque
//! opacity = 0.72   # 0.1 a 1.0; opacidade das superfícies com desfoque
//! noise = 0.0      # 0.0 a 1.0; granulado do vidro fosco
//! ```
//!
//! A página de Configurações ajusta esses valores em porcentagem (0–100%,
//! 10–100% e 0–100%). Regras individuais `[[window-rule]]`/`[[layer-rule]]`
//! ainda podem sobrescrever `opacity` e `blur-strength` no próprio
//! `config.toml`.

use rde_core::write_atomic;
use std::{fs, path::Path, sync::Mutex};
use toml_edit::{DocumentMut, Item, Table, value};

/// Namespace usado pela versão anterior para uma regra só da dock; ao salvar,
/// o `blur-strength` dessa regra é removido para a configuração global valer.
const LEGACY_DOCK_NAMESPACE: &str = "rde-dock";
const RDE_APPS_PATTERN: &str = "rde-*";
const RDE_LAYERS_PATTERN: &str = "rde-*";

pub const MIN_STRENGTH_PERCENT: u8 = 0;
pub const MAX_STRENGTH_PERCENT: u8 = 100;
pub const DEFAULT_STRENGTH_PERCENT: u8 = 50;
pub const MIN_OPACITY_PERCENT: u8 = 10;
pub const MAX_OPACITY_PERCENT: u8 = 100;
pub const DEFAULT_OPACITY_PERCENT: u8 = 72;
pub const MIN_NOISE_PERCENT: u8 = 0;
pub const MAX_NOISE_PERCENT: u8 = 100;
pub const DEFAULT_NOISE_PERCENT: u8 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlobalBlurSettings {
    /// Intensidade do desfoque em porcentagem (0–100%).
    pub strength_percent: u8,
    /// Opacidade das superfícies com desfoque em porcentagem (10–100%).
    pub opacity_percent: u8,
    /// Granulado do vidro fosco em porcentagem (0–100%).
    pub noise_percent: u8,
}

impl Default for GlobalBlurSettings {
    fn default() -> Self {
        Self {
            strength_percent: DEFAULT_STRENGTH_PERCENT,
            opacity_percent: DEFAULT_OPACITY_PERCENT,
            noise_percent: DEFAULT_NOISE_PERCENT,
        }
    }
}

fn number(item: &Item) -> Option<f64> {
    item.as_float()
        .or_else(|| item.as_integer().map(|value| value as f64))
}

fn percent(value: f64, min: f64, max: f64, name: &str, path: &Path) -> Result<u8, String> {
    if !value.is_finite() || !(min..=max).contains(&value) {
        return Err(format!(
            "{name} fora da faixa ({min} a {max}) em {}: {value}",
            path.display()
        ));
    }
    Ok((value * 100.0).round().clamp(0.0, 100.0) as u8)
}

fn parse_global_blur(text: &str, path: &Path) -> Result<GlobalBlurSettings, String> {
    if text.trim().is_empty() {
        return Ok(GlobalBlurSettings::default());
    }
    let doc = text
        .parse::<DocumentMut>()
        .map_err(|err| format!("TOML inválido em {}: {err}", path.display()))?;
    let mut settings = GlobalBlurSettings::default();
    if let Some(blur) = doc.get("blur") {
        let table = blur
            .as_table()
            .ok_or_else(|| format!("seção [blur] inválida em {}", path.display()))?;
        if let Some(item) = table.get("strength") {
            let value = number(item)
                .ok_or_else(|| format!("blur.strength inválido em {}", path.display()))?;
            settings.strength_percent = percent(value, 0.0, 1.0, "blur.strength", path)?;
        }
        if let Some(item) = table.get("opacity") {
            let value = number(item)
                .ok_or_else(|| format!("blur.opacity inválido em {}", path.display()))?;
            settings.opacity_percent = percent(value, 0.1, 1.0, "blur.opacity", path)?;
        }
        if let Some(item) = table.get("noise") {
            let value =
                number(item).ok_or_else(|| format!("blur.noise inválido em {}", path.display()))?;
            settings.noise_percent = percent(value, 0.0, 1.0, "blur.noise", path)?;
        }
    }
    // Compatibilidade com a regra específica da dock gravada pela versão
    // anterior, até o próximo salvamento.
    if doc.get("blur").and_then(Item::as_table).is_none() {
        if let Some(rules) = doc.get("layer-rule").and_then(Item::as_array_of_tables) {
            for table in rules.iter() {
                if table.get("namespace").and_then(Item::as_str) != Some(LEGACY_DOCK_NAMESPACE) {
                    continue;
                }
                if let Some(item) = table.get("blur-strength") {
                    let value = number(item)
                        .ok_or_else(|| format!("blur-strength inválido em {}", path.display()))?;
                    settings.strength_percent = percent(value, 0.0, 1.0, "blur-strength", path)?;
                }
            }
        }
    }
    Ok(settings)
}

/// Lê a configuração global de desfoque e opacidade de
/// `~/.config/pila/config.toml`.
pub fn load_global_blur() -> Result<GlobalBlurSettings, String> {
    load_global_blur_from(&crate::hotkeys::pila_config_path())
}

pub fn load_global_blur_from(path: &Path) -> Result<GlobalBlurSettings, String> {
    if !path.exists() {
        return Ok(GlobalBlurSettings::default());
    }
    let text = fs::read_to_string(path)
        .map_err(|err| format!("não foi possível ler {}: {err}", path.display()))?;
    parse_global_blur(&text, path)
}

/// Grava a configuração global em `~/.config/pila/config.toml` e deixa o
/// Pila recarregar a configuração (o watcher dele aplica na hora).
pub fn save_global_blur(settings: GlobalBlurSettings) -> Result<(), String> {
    save_global_blur_to(&crate::hotkeys::pila_config_path(), settings)
}

/// Como [`save_global_blur`], ignorando gravações antigas fora de ordem
/// (`revision` monotônica, compartilhada com o salvamento das configurações).
pub fn save_global_blur_revision(
    settings: GlobalBlurSettings,
    revision: u64,
) -> Result<(), String> {
    static APPLIED: Mutex<u64> = Mutex::new(0);
    let mut applied = APPLIED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if revision <= *applied {
        return Ok(());
    }
    save_global_blur(settings)?;
    *applied = revision;
    Ok(())
}

pub fn save_global_blur_to(path: &Path, settings: GlobalBlurSettings) -> Result<(), String> {
    let strength_percent = settings
        .strength_percent
        .clamp(MIN_STRENGTH_PERCENT, MAX_STRENGTH_PERCENT);
    let opacity_percent = settings
        .opacity_percent
        .clamp(MIN_OPACITY_PERCENT, MAX_OPACITY_PERCENT);
    let noise_percent = settings
        .noise_percent
        .clamp(MIN_NOISE_PERCENT, MAX_NOISE_PERCENT);
    let strength = f64::from(strength_percent) / 100.0;
    let opacity = f64::from(opacity_percent) / 100.0;
    let noise = f64::from(noise_percent) / 100.0;

    let text = if path.exists() {
        fs::read_to_string(path)
            .map_err(|err| format!("não foi possível ler {}: {err}", path.display()))?
    } else {
        String::new()
    };
    let mut doc = if text.trim().is_empty() {
        DocumentMut::new()
    } else {
        text.parse::<DocumentMut>()
            .map_err(|err| format!("TOML inválido em {}: {err}", path.display()))?
    };

    let mut changed = false;
    if let Some(item) = doc.get_mut("blur") {
        if item.as_table().is_none() {
            return Err(format!("seção [blur] inválida em {}", path.display()));
        }
    } else {
        doc.insert("blur", Item::Table(Table::new()));
        changed = true;
    }
    if let Some(table) = doc.get_mut("blur").and_then(Item::as_table_mut) {
        let same = table
            .get("strength")
            .and_then(number)
            .is_some_and(|value| (value - strength).abs() < 1e-9);
        if !same {
            table["strength"] = value(strength);
            changed = true;
        }
        let same = table
            .get("opacity")
            .and_then(number)
            .is_some_and(|value| (value - opacity).abs() < 1e-9);
        if !same {
            table["opacity"] = value(opacity);
            changed = true;
        }
        let same = table
            .get("noise")
            .and_then(number)
            .is_some_and(|value| (value - noise).abs() < 1e-9);
        if !same {
            table["noise"] = value(noise);
            changed = true;
        }
    }

    if let Some(rules) = doc
        .get_mut("layer-rule")
        .and_then(Item::as_array_of_tables_mut)
    {
        let mut empty_dock_tables = Vec::new();
        for (index, table) in rules.iter_mut().enumerate() {
            if table.get("namespace").and_then(Item::as_str) != Some(LEGACY_DOCK_NAMESPACE) {
                continue;
            }
            if table.remove("blur-strength").is_some() {
                changed = true;
            }
            let only_namespace = table.len() == 1 && table.contains_key("namespace");
            if only_namespace {
                empty_dock_tables.push(index);
            }
        }
        for index in empty_dock_tables.into_iter().rev() {
            rules.remove(index);
            changed = true;
        }
    }

    if ensure_rde_apps_window_rule(&mut doc) {
        changed = true;
    }
    if ensure_rde_layers_layer_rule(&mut doc) {
        changed = true;
    }

    if !changed {
        return Ok(());
    }
    write_atomic(path, &doc.to_string())
        .map_err(|err| format!("não foi possível gravar {}: {err}", path.display()))
}

/// Garante no `config.toml` do Pila as regras que mantêm opacas as janelas e
/// camadas do RDE (`rde-*`). O conteúdo (ícones, texto, controles) fica com
/// brilho total; a transparência dos elementos com blur é aplicada pelo próprio
/// RDE apenas no fundo das superfícies. Retorna `true` se o arquivo mudou.
pub fn ensure_rde_opacity_rules() -> Result<bool, String> {
    ensure_rde_opacity_rules_at(&crate::hotkeys::pila_config_path())
}

pub fn ensure_rde_opacity_rules_at(path: &Path) -> Result<bool, String> {
    let text = if path.exists() {
        fs::read_to_string(path)
            .map_err(|err| format!("não foi possível ler {}: {err}", path.display()))?
    } else {
        String::new()
    };
    let mut doc = if text.trim().is_empty() {
        DocumentMut::new()
    } else {
        text.parse::<DocumentMut>()
            .map_err(|err| format!("TOML inválido em {}: {err}", path.display()))?
    };
    let mut changed = ensure_rde_apps_window_rule(&mut doc);
    changed |= ensure_rde_layers_layer_rule(&mut doc);
    if changed {
        write_atomic(path, &doc.to_string())
            .map_err(|err| format!("não foi possível gravar {}: {err}", path.display()))?;
    }
    Ok(changed)
}

/// Garante que janelas `rde-*` tenham `opacity = 1.0` no Pila para que o
/// compositor mantenha o conteúdo opaco e aplique blur apenas nas regiões
/// pedidas por `ext-background-effect-v1` (HeaderBar e Sidebar).
fn ensure_rde_apps_window_rule(doc: &mut DocumentMut) -> bool {
    if let Some(rules) = doc
        .get_mut("window-rule")
        .and_then(Item::as_array_of_tables_mut)
    {
        for table in rules.iter_mut() {
            if table.get("app-id").and_then(Item::as_str) != Some(RDE_APPS_PATTERN) {
                continue;
            }
            let same = table
                .get("opacity")
                .and_then(number)
                .is_some_and(|v| (v - 1.0).abs() < 1e-9);
            if !same {
                table["opacity"] = value(1.0);
                return true;
            }
            return false;
        }
        let mut table = Table::new();
        table["app-id"] = value(RDE_APPS_PATTERN);
        table["opacity"] = value(1.0);
        rules.push(table);
        return true;
    }

    let mut array = toml_edit::ArrayOfTables::new();
    let mut table = Table::new();
    table["app-id"] = value(RDE_APPS_PATTERN);
    table["opacity"] = value(1.0);
    array.push(table);
    doc.insert("window-rule", Item::ArrayOfTables(array));
    true
}

/// Garante que camadas `rde-*` (dock, Launchpad, overlay etc.) tenham
/// `opacity = 1.0` no Pila. Sem isso o Pila aplicaria `[blur] opacity` à
/// superfície inteira, apagando também ícones e textos dentro do blur.
fn ensure_rde_layers_layer_rule(doc: &mut DocumentMut) -> bool {
    if let Some(rules) = doc
        .get_mut("layer-rule")
        .and_then(Item::as_array_of_tables_mut)
    {
        for table in rules.iter_mut() {
            if table.get("namespace").and_then(Item::as_str) != Some(RDE_LAYERS_PATTERN) {
                continue;
            }
            let same = table
                .get("opacity")
                .and_then(number)
                .is_some_and(|v| (v - 1.0).abs() < 1e-9);
            if !same {
                table["opacity"] = value(1.0);
                return true;
            }
            return false;
        }
        let mut table = Table::new();
        table["namespace"] = value(RDE_LAYERS_PATTERN);
        table["opacity"] = value(1.0);
        rules.push(table);
        return true;
    }

    let mut array = toml_edit::ArrayOfTables::new();
    let mut table = Table::new();
    table["namespace"] = value(RDE_LAYERS_PATTERN);
    table["opacity"] = value(1.0);
    array.push(table);
    doc.insert("layer-rule", Item::ArrayOfTables(array));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_config_uses_global_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        assert_eq!(
            load_global_blur_from(&path).unwrap(),
            GlobalBlurSettings::default()
        );
        assert_eq!(GlobalBlurSettings::default().strength_percent, 50);
        assert_eq!(GlobalBlurSettings::default().opacity_percent, 72);
        assert_eq!(GlobalBlurSettings::default().noise_percent, 0);
    }

    #[test]
    fn updates_global_blur_and_preserves_other_config() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            "# comentário do usuário\nmod = \"super\"\n\n[[layer-rule]]\nnamespace = \"outro\"\nopacity = 0.4\n",
        )
        .unwrap();

        let saved = GlobalBlurSettings {
            strength_percent: 35,
            opacity_percent: 60,
            noise_percent: 25,
        };
        save_global_blur_to(&path, saved).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("# comentário do usuário"));
        assert!(text.contains("namespace = \"outro\""));
        assert!(text.contains("opacity = 0.4"));
        assert!(text.contains("strength = 0.35"));
        assert!(text.contains("opacity = 0.6"));
        assert!(text.contains("noise = 0.25"));
        assert_eq!(load_global_blur_from(&path).unwrap(), saved);

        let saved = GlobalBlurSettings {
            strength_percent: 80,
            opacity_percent: 90,
            noise_percent: 55,
        };
        save_global_blur_to(&path, saved).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("[blur]").count(), 1);
        assert!(text.contains("strength = 0.8"));
        assert!(text.contains("opacity = 0.9"));
        assert!(text.contains("noise = 0.55"));
        assert_eq!(load_global_blur_from(&path).unwrap(), saved);
    }

    #[test]
    fn reads_global_values_and_removes_legacy_dock_override() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            "[blur]\nstrength = 0.25\nopacity = 0.5\nnoise = 0.4\n\n\
             [[layer-rule]]\nnamespace = \"rde-dock\"\nblur-strength = 0.9\n",
        )
        .unwrap();
        assert_eq!(
            load_global_blur_from(&path).unwrap(),
            GlobalBlurSettings {
                strength_percent: 25,
                opacity_percent: 50,
                noise_percent: 40,
            }
        );

        save_global_blur_to(
            &path,
            GlobalBlurSettings {
                strength_percent: 40,
                opacity_percent: 65,
                noise_percent: 0,
            },
        )
        .unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("namespace = \"rde-dock\""));
        assert!(!text.contains("blur-strength"));
        assert_eq!(
            load_global_blur_from(&path).unwrap(),
            GlobalBlurSettings {
                strength_percent: 40,
                opacity_percent: 65,
                noise_percent: 0,
            }
        );
    }

    #[test]
    fn legacy_dock_rule_is_read_before_first_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            "[[layer-rule]]\nnamespace = \"rde-dock\"\nblur-strength = 0.3\n",
        )
        .unwrap();
        assert_eq!(load_global_blur_from(&path).unwrap().strength_percent, 30);
    }

    #[test]
    fn ensures_opaque_rules_for_rde_windows_and_layers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            "[blur]\nstrength = 0.5\nopacity = 0.72\n\n\
             [[layer-rule]]\nnamespace = \"rde-*\"\nanimations = false\nopacity = 0.4\n",
        )
        .unwrap();

        assert!(ensure_rde_opacity_rules_at(&path).unwrap());
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("app-id = \"rde-*\""));
        assert!(text.contains("animations = false"));
        assert!(text.contains("namespace = \"rde-*\""));
        assert_eq!(text.matches("opacity = 1.0").count(), 2);
        // Idempotente: uma segunda chamada não altera o arquivo.
        assert!(!ensure_rde_opacity_rules_at(&path).unwrap());

        // Sem regras prévias, cria as duas tabelas.
        let fresh = dir.path().join("fresh.toml");
        assert!(ensure_rde_opacity_rules_at(&fresh).unwrap());
        let text = fs::read_to_string(&fresh).unwrap();
        assert!(text.contains("[[window-rule]]"));
        assert!(text.contains("[[layer-rule]]"));
        assert_eq!(text.matches("opacity = 1.0").count(), 2);
    }

    #[test]
    fn invalid_toml_and_out_of_range_values_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "[[layer-rule]]\nnamespace = \"outro\"\n").unwrap();
        assert!(
            save_global_blur_to(
                &path,
                GlobalBlurSettings {
                    strength_percent: 50,
                    opacity_percent: 70,
                    noise_percent: 0,
                }
            )
            .is_ok()
        );

        fs::write(&path, "isto não é toml = [").unwrap();
        assert!(save_global_blur_to(&path, GlobalBlurSettings::default()).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "isto não é toml = [");

        fs::write(&path, "[blur]\nstrength = 1.5\n").unwrap();
        assert!(load_global_blur_from(&path).is_err());
        fs::write(&path, "[blur]\nopacity = 0.0\n").unwrap();
        assert!(load_global_blur_from(&path).is_err());
        fs::write(&path, "[blur]\nnoise = 1.5\n").unwrap();
        assert!(load_global_blur_from(&path).is_err());
    }
}
