//! Intensidade do desfoque de fundo da dock no Pila.
//!
//! O Pila aplica desfoque a pedido dos clientes (`ext-background-effect`). A
//! força fica na regra de camada `[[layer-rule]]` do namespace `rde-dock`
//! (`blur-strength`, de 0 a 1; 0 desliga). O padrão do Pila é 0.5 e esta
//! interface também expõe o valor em porcentagem (0–100%).

use rde_core::write_atomic;
use std::{fs, path::Path, sync::Mutex};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, value};

/// Namespace da superfície da dock no shell (`dock_layer_settings`).
pub const DOCK_NAMESPACE: &str = "rde-dock";
/// Mesmo padrão de `blur::DEFAULT_BLUR_STRENGTH` no Pila.
pub const DEFAULT_BLUR_STRENGTH: f64 = 0.5;
pub const DEFAULT_DOCK_BLUR_PERCENT: u8 = 50;

fn wildcard_match(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        return rest.is_empty();
    };
    for part in middle {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.len() >= last.len() && rest.ends_with(last)
}

fn number(item: &Item) -> Option<f64> {
    item.as_float()
        .or_else(|| item.as_integer().map(|value| value as f64))
}

/// Lê a intensidade efetiva da dock em `~/.config/pila/config.toml`.
pub fn load_dock_blur_percent() -> Result<u8, String> {
    load_dock_blur_percent_from(&crate::hotkeys::pila_config_path())
}

pub fn load_dock_blur_percent_from(path: &Path) -> Result<u8, String> {
    if !path.exists() {
        return Ok(DEFAULT_DOCK_BLUR_PERCENT);
    }
    let text = fs::read_to_string(path)
        .map_err(|err| format!("não foi possível ler {}: {err}", path.display()))?;
    parse_dock_blur_percent(&text, path)
}

fn parse_dock_blur_percent(text: &str, path: &Path) -> Result<u8, String> {
    if text.trim().is_empty() {
        return Ok(DEFAULT_DOCK_BLUR_PERCENT);
    }
    let doc = text
        .parse::<DocumentMut>()
        .map_err(|err| format!("TOML inválido em {}: {err}", path.display()))?;
    let mut strength = DEFAULT_BLUR_STRENGTH;
    if let Some(rules) = doc.get("layer-rule").and_then(Item::as_array_of_tables) {
        for table in rules.iter() {
            let matches = table
                .get("namespace")
                .and_then(Item::as_str)
                .is_none_or(|pattern| wildcard_match(pattern, DOCK_NAMESPACE));
            if !matches {
                continue;
            }
            if let Some(item) = table.get("blur-strength") {
                let Some(value) = number(item) else {
                    return Err(format!("blur-strength inválido em {}", path.display()));
                };
                if !(0.0..=1.0).contains(&value) {
                    return Err(format!(
                        "blur-strength fora da faixa (0 a 1) em {}: {value}",
                        path.display()
                    ));
                }
                strength = value;
            }
        }
    }
    Ok((strength * 100.0).round().clamp(0.0, 100.0) as u8)
}

/// Grava a intensidade da dock em `~/.config/pila/config.toml` e deixa o
/// Pila recarregar a configuração (o watcher dele aplica a regra na hora).
pub fn save_dock_blur_percent(percent: u8) -> Result<(), String> {
    save_dock_blur_percent_to(&crate::hotkeys::pila_config_path(), percent)
}

/// Como [`save_dock_blur_percent`], ignorando gravações antigas fora de ordem
/// (`revision` monotônica, compartilhada com o salvamento das configurações).
pub fn save_dock_blur_percent_revision(percent: u8, revision: u64) -> Result<(), String> {
    static APPLIED: Mutex<u64> = Mutex::new(0);
    let mut applied = APPLIED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if revision <= *applied {
        return Ok(());
    }
    save_dock_blur_percent(percent)?;
    *applied = revision;
    Ok(())
}

pub fn save_dock_blur_percent_to(path: &Path, percent: u8) -> Result<(), String> {
    let percent = percent.min(100);
    let strength = f64::from(percent) / 100.0;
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

    let update_index = doc
        .get("layer-rule")
        .and_then(Item::as_array_of_tables)
        .and_then(|rules| {
            let mut last_exact = None;
            let mut last_matching_strength = None;
            for (index, table) in rules.iter().enumerate() {
                let Some(namespace) = table.get("namespace").and_then(Item::as_str) else {
                    // Sem namespace, a regra vale para toda superfície.
                    if table.get("blur-strength").is_some() {
                        last_matching_strength = Some(index);
                    }
                    continue;
                };
                if namespace == DOCK_NAMESPACE {
                    last_exact = Some(index);
                }
                if wildcard_match(namespace, DOCK_NAMESPACE) && table.get("blur-strength").is_some()
                {
                    last_matching_strength = Some(index);
                }
            }
            match last_exact {
                Some(exact) if last_matching_strength.is_none_or(|last| last <= exact) => {
                    Some(exact)
                }
                _ => None,
            }
        });

    let mut changed = false;
    if let Some(index) = update_index {
        if let Some(table) = doc
            .get_mut("layer-rule")
            .and_then(Item::as_array_of_tables_mut)
            .and_then(|rules| rules.get_mut(index))
        {
            let same = table
                .get("blur-strength")
                .and_then(number)
                .is_some_and(|value| (value - strength).abs() < 1e-9);
            if !same {
                table["blur-strength"] = value(strength);
                changed = true;
            }
        }
    } else {
        let mut table = Table::new();
        table["namespace"] = value(DOCK_NAMESPACE);
        table["blur-strength"] = value(strength);
        match doc.get_mut("layer-rule") {
            Some(item) => {
                let rules = item.as_array_of_tables_mut().ok_or_else(|| {
                    format!(
                        "layer-rule não é uma lista de tabelas em {}",
                        path.display()
                    )
                })?;
                rules.push(table);
            }
            None => {
                let mut rules = ArrayOfTables::new();
                rules.push(table);
                doc.insert("layer-rule", Item::ArrayOfTables(rules));
            }
        }
        changed = true;
    }
    if !changed {
        return Ok(());
    }
    write_atomic(path, &doc.to_string())
        .map_err(|err| format!("não foi possível gravar {}: {err}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_config_uses_half() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        assert_eq!(load_dock_blur_percent_from(&path).unwrap(), 50);
    }

    #[test]
    fn updates_only_the_dock_rule_and_preserves_comments() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            "# comentário do usuário\nmod = \"super\"\n\n[[layer-rule]]\nnamespace = \"outro\"\nopacity = 0.4\n",
        )
        .unwrap();

        save_dock_blur_percent_to(&path, 35).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("# comentário do usuário"));
        assert!(text.contains("namespace = \"rde-dock\""));
        assert!(text.contains("blur-strength = 0.35"));
        assert_eq!(load_dock_blur_percent_from(&path).unwrap(), 35);

        save_dock_blur_percent_to(&path, 80).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("namespace = \"rde-dock\"").count(), 1);
        assert!(text.contains("blur-strength = 0.8"));
        assert_eq!(load_dock_blur_percent_from(&path).unwrap(), 80);
    }

    #[test]
    fn later_matching_rules_win_and_invalid_toml_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            "[[layer-rule]]\nnamespace = \"rde-*\"\nblur-strength = 0.25\n\
             [[layer-rule]]\nnamespace = \"other\"\nblur-strength = 0.9\n",
        )
        .unwrap();
        assert_eq!(load_dock_blur_percent_from(&path).unwrap(), 25);

        // Uma regra exata anterior não vence uma curinga posterior: gravar
        // acrescenta uma regra exata no fim para valer de fato.
        fs::write(
            &path,
            "[[layer-rule]]\nnamespace = \"rde-dock\"\nblur-strength = 0.3\n\
             [[layer-rule]]\nnamespace = \"rde-*\"\nblur-strength = 0.7\n",
        )
        .unwrap();
        assert_eq!(load_dock_blur_percent_from(&path).unwrap(), 70);
        save_dock_blur_percent_to(&path, 50).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("namespace = \"rde-dock\"").count(), 2);
        assert_eq!(load_dock_blur_percent_from(&path).unwrap(), 50);

        fs::write(&path, "isto não é toml = [").unwrap();
        assert!(save_dock_blur_percent_to(&path, 50).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "isto não é toml = [");
    }
}
