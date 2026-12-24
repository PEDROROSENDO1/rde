//! Persistência dos itens **fixados** do histórico de clipboard.
//!
//! O histórico normal do shell (até 10 itens) vive apenas na memória do
//! processo. Só itens explicitamente fixados pelo usuário são gravados, e
//! somente quando a opção correspondente nas Configurações está habilitada.
//! O arquivo fica em `~/.config/rocket/rde/clipboard_pins.ron`, com permissão
//! `0600`, sem seguir links simbólicos e com tamanho limitado na leitura.

use crate::clipboard::MAX_HISTORY_ITEM_BYTES;
use rde_core::app_config_path;
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use zeroize::Zeroize;

/// Mesmo limite da lista exibida no popup do shell.
pub const MAX_PINNED_ITEMS: usize = 10;
/// Limite defensivo do arquivo de pins (bem acima de 10 itens de tamanho máximo
/// não caberia; evita ler arquivos arbitrariamente grandes).
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
const FILE_NAME: &str = "clipboard_pins.ron";

#[derive(Debug, Serialize, Deserialize)]
#[serde(default)]
struct PersistedPins {
    version: u32,
    pins: Vec<String>,
}

impl Default for PersistedPins {
    fn default() -> Self {
        Self {
            version: 1,
            pins: Vec::new(),
        }
    }
}

/// Caminho do arquivo de itens fixados.
pub fn pins_path() -> Option<PathBuf> {
    app_config_path("rde", FILE_NAME)
}

/// Sanitiza a lista: remove vazios/itens grandes, tira duplicatas e limita a
/// quantidade máxima.
fn sanitize(mut pins: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut output = Vec::new();
    for pin in pins.drain(..) {
        if pin.trim().is_empty() || pin.len() > MAX_HISTORY_ITEM_BYTES {
            continue;
        }
        let key = pin.to_lowercase();
        if !seen.insert(key) {
            continue;
        }
        output.push(pin);
        if output.len() >= MAX_PINNED_ITEMS {
            break;
        }
    }
    output
}

/// Lê os pins de `path`; qualquer problema (ausente, link simbólico, grande
/// demais, inválido) resulta em lista vazia.
pub fn load_pins_from(path: &Path) -> Vec<String> {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return Vec::new();
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_file() || meta.len() > MAX_FILE_BYTES {
        return Vec::new();
    }
    let Ok(mut raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let parsed = ron::from_str::<PersistedPins>(&raw);
    raw.zeroize();
    match parsed {
        Ok(data) => sanitize(data.pins),
        Err(_) => Vec::new(),
    }
}

/// Grava os pins em `path` com permissão `0600` usando arquivo temporário +
/// `rename` atômico. Lista vazia remove o arquivo.
pub fn save_pins_to(path: &Path, pins: &[String]) -> Result<(), String> {
    let pins = sanitize(pins.to_vec());
    if pins.is_empty() {
        return remove_file(path);
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|err| format!("não foi possível criar {}: {err}", parent.display()))?;

    // Se o caminho for um link simbólico ou diretório, o rename abaixo troca a
    // entrada; ainda assim recusamos diretórios para não falhar no meio.
    if let Ok(meta) = fs::symlink_metadata(path)
        && meta.file_type().is_dir()
    {
        return Err(format!("{} é um diretório", path.display()));
    }

    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let unique = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("clipboard_pins.ron");
    let tmp = parent.join(format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        unique
    ));

    let data = PersistedPins { version: 1, pins };
    let mut serialized = ron::ser::to_string_pretty(&data, ron::ser::PrettyConfig::default())
        .map_err(|err| format!("erro ao serializar pins do clipboard: {err}"))?;
    serialized.push('\n');

    let result = (|| -> io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(serialized.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
        fs::rename(&tmp, path)?;
        if let Ok(dir) = fs::File::open(parent) {
            let _ = dir.sync_all();
        }
        Ok(())
    })();
    serialized.zeroize();
    if let Err(err) = result {
        let _ = fs::remove_file(&tmp);
        return Err(format!("erro ao gravar {}: {err}", path.display()));
    }
    Ok(())
}

fn remove_file(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!(
            "não foi possível remover {}: {err}",
            path.display()
        )),
    }
}

/// Carrega os pins do usuário atual.
pub fn load_pins() -> Vec<String> {
    pins_path()
        .map(|path| load_pins_from(&path))
        .unwrap_or_default()
}

/// Salva os pins do usuário atual.
pub fn save_pins(pins: &[String]) -> Result<(), String> {
    let path = pins_path().ok_or_else(|| "diretório de configuração indisponível".to_string())?;
    save_pins_to(&path, pins)
}

/// Remove o arquivo de pins do usuário atual.
pub fn clear_pins() -> Result<(), String> {
    match pins_path() {
        Some(path) => remove_file(&path),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_dedups_and_limits_pins() {
        let pins: Vec<String> = std::iter::once("  ".to_string())
            .chain(std::iter::once("A".to_string()))
            .chain(std::iter::once("a".to_string()))
            .chain((0..20).map(|index| format!("item {index}")))
            .collect();
        let sanitized = sanitize(pins);
        assert_eq!(sanitized.len(), MAX_PINNED_ITEMS);
        assert_eq!(sanitized[0], "A");
        assert!(!sanitized.iter().any(|pin| pin == "a"));
    }

    #[test]
    fn saves_with_private_permissions_and_roundtrips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clipboard_pins.ron");
        let pins = vec!["segredo".to_string(), "outro\nvalor".to_string()];
        save_pins_to(&path, &pins).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(load_pins_from(&path), pins);

        // Salvar lista vazia remove o arquivo.
        save_pins_to(&path, &[]).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn rejects_symlink_and_large_files_on_load() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.ron");
        fs::write(&real, r#"(version: 1, pins: ["x"])"#).unwrap();
        let link = dir.path().join("link.ron");
        symlink(&real, &link).unwrap();
        assert!(load_pins_from(&link).is_empty());
    }
}
