//! Log persistente dos componentes do RocketDesktop.
//!
//! Todos os componentes gravam em `~/.config/rocket/log.txt` (respeitando
//! `XDG_CONFIG_HOME`). O arquivo é rotacionado para `log.txt.old` quando passa
//! do tamanho máximo, para sobreviver a reinícios sem crescer sem limite.

use crate::config::APP_NAMESPACE;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const LOG_FILE: &str = "log.txt";
const MAX_LOG_BYTES: u64 = 4 * 1024 * 1024;

/// Caminho do log persistente (`~/.config/rocket/log.txt`).
pub fn log_file_path() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join(APP_NAMESPACE).join(LOG_FILE))
}

fn prepare_log_file() -> Option<File> {
    let path = log_file_path()?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).ok()?;
    }
    rotate_if_needed(&path);
    OpenOptions::new().create(true).append(true).open(&path).ok()
}

fn rotate_if_needed(path: &Path) {
    let too_big = fs::metadata(path)
        .map(|meta| meta.len() >= MAX_LOG_BYTES)
        .unwrap_or(false);
    if too_big {
        let old = path.with_extension("txt.old");
        let _ = fs::rename(path, old);
    }
}

fn timestamp() -> String {
    chrono::Local::now()
        .format("%Y-%m-%d %H:%M:%S%.3f%:z")
        .to_string()
}

/// Acrescenta uma linha formatada ao log persistente.
///
/// Falhas de I/O são ignoradas de propósito: logging nunca pode derrubar a UI
/// ou a atualização.
pub fn append_log(scope: &str, message: &str) {
    let Some(mut file) = prepare_log_file() else {
        return;
    };
    let line = format!("[{}] [{scope}] {message}\n", timestamp());
    let _ = file.write_all(line.as_bytes());
}

/// `Write` que anexa cada evento de `tracing` ao log persistente.
pub struct FileLogWriter {
    file: Option<File>,
}

impl FileLogWriter {
    pub fn new() -> Self {
        Self {
            file: prepare_log_file(),
        }
    }
}

impl Default for FileLogWriter {
    fn default() -> Self {
        Self::new()
    }
}

impl Write for FileLogWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Some(file) = &mut self.file {
            let _ = file.write_all(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Some(file) = &mut self.file {
            let _ = file.flush();
        }
        Ok(())
    }
}

/// `MakeWriter` para `tracing_subscriber::fmt().with_writer(...)`.
pub fn file_log_writer() -> FileLogWriter {
    FileLogWriter::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_path_ends_with_rocket_log_txt() {
        let path = log_file_path().expect("config dir");
        assert!(path.ends_with(Path::new(APP_NAMESPACE).join(LOG_FILE)));
    }
}
