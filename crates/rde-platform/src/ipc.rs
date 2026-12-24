//! IPC mínimo entre comandos curtos do binário `rde` e o shell em execução.
//!
//! O compositor Pila chama o comando configurado em `launcher` quando a tecla
//! Windows/Super é pressionada uma vez. Aqui esse comando é
//! `rde toggle-launcher`, que conversa com o shell por um socket Unix em
//! `$XDG_RUNTIME_DIR/rde/shell.sock` (fallback `/tmp/rde-<uid>/shell.sock`).

use std::fs;
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Comando que alterna a visibilidade do Launchpad.
pub const TOGGLE_LAUNCHER_COMMAND: &str = "toggle-launcher";

/// Diretório de runtime do shell, isolado por usuário.
pub fn runtime_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|value| !value.is_empty()) {
        let path = PathBuf::from(dir);
        if path.is_absolute() {
            return path.join("rde");
        }
    }
    // SAFETY: getuid() não tem efeitos colaterais e pode ser chamada de
    // qualquer thread.
    let uid = unsafe { libc::getuid() };
    std::env::temp_dir().join(format!("rde-{uid}"))
}

/// Caminho do socket de comandos do shell.
pub fn socket_path() -> PathBuf {
    runtime_dir().join("shell.sock")
}

/// Envia um comando ao shell em execução.
pub fn send_command(command: &str) -> Result<(), String> {
    send_command_at(&socket_path(), command)
}

fn send_command_at(path: &Path, command: &str) -> Result<(), String> {
    let mut stream = UnixStream::connect(path).map_err(|err| {
        format!(
            "não foi possível conectar ao shell em {}: {err}",
            path.display()
        )
    })?;
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    stream
        .write_all(command.as_bytes())
        .and_then(|()| stream.write_all(b"\n"))
        .map_err(|err| format!("não foi possível enviar comando ao shell: {err}"))?;
    let _ = stream.shutdown(Shutdown::Write);
    Ok(())
}

/// Pede ao shell para alternar (abrir/fechar) o Launchpad.
pub fn toggle_launcher() -> Result<(), String> {
    send_command(TOGGLE_LAUNCHER_COMMAND)
}

/// Servidor de comandos do shell. O socket é removido ao ser fechado.
pub struct CommandListener {
    listener: UnixListener,
    path: PathBuf,
}

impl CommandListener {
    /// Escuta no caminho padrão. Se já houver um shell ativo no mesmo socket,
    /// retorna erro em vez de derrubar o socket existente.
    pub fn bind() -> Result<Self, String> {
        Self::bind_at(&socket_path())
    }

    pub fn bind_at(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("não foi possível criar {}: {err}", parent.display()))?;
            // O diretório de runtime contém apenas o socket do nosso usuário.
            if parent
                .file_name()
                .is_some_and(|name| name == "rde" || name.to_string_lossy().starts_with("rde-"))
            {
                let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
            }
        }
        if path.exists() {
            // Distingue um socket ativo de um arquivo deixado por um crash.
            if UnixStream::connect(path).is_ok() {
                return Err(format!(
                    "já existe um shell em execução usando {}",
                    path.display()
                ));
            }
            let _ = fs::remove_file(path);
        }
        let listener = UnixListener::bind(path)
            .map_err(|err| format!("não foi possível criar o socket {}: {err}", path.display()))?;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        Ok(Self {
            listener,
            path: path.to_path_buf(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Bloqueia até chegar uma conexão e devolve a primeira linha do comando.
    /// Conexões vazias ou com erro são ignoradas.
    pub fn next_command(&self) -> Option<String> {
        loop {
            let (mut stream, _) = self.listener.accept().ok()?;
            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
            let mut buf = [0u8; 256];
            let read = stream.read(&mut buf).unwrap_or(0);
            if read == 0 {
                continue;
            }
            let text = String::from_utf8_lossy(&buf[..read]);
            if let Some(command) = text.lines().next().map(str::trim)
                && !command.is_empty()
            {
                let _ = stream.write_all(b"ok\n");
                return Some(command.to_string());
            }
        }
    }
}

impl Drop for CommandListener {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::thread;

    #[test]
    fn sends_and_receives_commands() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shell.sock");
        let listener = CommandListener::bind_at(&path).unwrap();
        let (tx, rx) = mpsc::channel();
        let server_path = path.clone();
        let server = thread::spawn(move || {
            tx.send(listener.next_command()).unwrap();
            drop(listener);
            let _ = server_path;
        });
        send_command_at(&path, TOGGLE_LAUNCHER_COMMAND).unwrap();
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap().as_deref(),
            Some(TOGGLE_LAUNCHER_COMMAND)
        );
        server.join().unwrap();
        assert!(!path.exists(), "socket deve ser removido ao fechar");
    }

    #[test]
    fn active_listener_is_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shell.sock");
        let _listener = CommandListener::bind_at(&path).unwrap();
        assert!(CommandListener::bind_at(&path).is_err());
    }

    #[test]
    fn removes_stale_socket() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shell.sock");
        // Um arquivo comum no lugar do socket simula resto de crash.
        fs::write(&path, b"stale").unwrap();
        let listener = CommandListener::bind_at(&path).unwrap();
        assert_eq!(listener.path(), path.as_path());
    }
}
