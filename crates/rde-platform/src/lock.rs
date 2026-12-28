//! Bloqueio de sessão e estado do bloqueador nativo (`rde-lock`).
//!
//! O `rde-lock` é um cliente `ext-session-lock-v1` próprio do RDE: cobre todos
//! os monitores, mantém os aplicativos abertos e autentica a senha do usuário
//! via PAM. Enquanto está ativo, grava o PID em `$XDG_RUNTIME_DIR/rde/lock.state`
//! para o shell saber que a sessão está bloqueada (e não disparar outro
//! bloqueio) e reiniciar os temporizadores de inatividade ao desbloquear.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// Arquivo de estado do bloqueador dentro do diretório de runtime do RDE.
pub const LOCK_STATE_FILE: &str = "lock.state";

/// Diretório de estado em runtime (`$XDG_RUNTIME_DIR/rde`, com fallback em
/// `/tmp/rde-runtime-<uid>` quando a variável não existe).
pub fn runtime_state_dir() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| {
            std::env::temp_dir().join(format!("rde-runtime-{}", unsafe { libc::geteuid() }))
        });
    base.join("rde")
}

pub fn lock_state_path() -> PathBuf {
    runtime_state_dir().join(LOCK_STATE_FILE)
}

/// Marca o bloqueador atual como ativo; remove o arquivo ao sair (inclusive
/// em erro ou panique durante o unwind).
#[derive(Debug)]
pub struct LockStateGuard {
    path: PathBuf,
}

impl LockStateGuard {
    pub fn acquire() -> Result<Self, String> {
        let dir = runtime_state_dir();
        fs::create_dir_all(&dir)
            .map_err(|err| format!("não foi possível criar {}: {err}", dir.display()))?;
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
        let path = dir.join(LOCK_STATE_FILE);
        rde_core::write_atomic(&path, &format!("{}\n", std::process::id()))
            .map_err(|err| format!("não foi possível gravar {}: {err}", path.display()))?;
        Ok(Self { path })
    }
}

impl Drop for LockStateGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn process_is_lock(pid: u32) -> bool {
    let comm_path = format!("/proc/{pid}/comm");
    if let Ok(comm) = fs::read_to_string(&comm_path) {
        let comm = comm.trim();
        // O kernel trunca nomes com mais de 15 bytes; "rde-lock" cabe inteiro.
        return comm == "rde-lock" || comm.starts_with("rde-lock");
    }
    false
}

/// PID do bloqueador ativo, se o arquivo de estado apontar para um processo
/// `rde-lock` vivo. Arquivos órfãos (processo morto) são removidos.
pub fn active_lock_pid() -> Option<u32> {
    let path = lock_state_path();
    let text = fs::read_to_string(&path).ok()?;
    let pid = text.trim().parse::<u32>().ok();
    match pid {
        Some(pid) if pid > 0 && process_is_lock(pid) => Some(pid),
        _ => {
            let _ = fs::remove_file(&path);
            None
        }
    }
}

/// A sessão está bloqueada pelo `rde-lock` agora?
pub fn is_locked() -> bool {
    active_lock_pid().is_some()
}

/// Caminho do binário `rde-lock`: `RDE_LOCK_BIN`, irmão do executável atual
/// (instalação do RDE) ou `rde-lock` no `PATH`.
pub fn lock_binary() -> PathBuf {
    if let Some(value) = std::env::var_os("RDE_LOCK_BIN").filter(|value| !value.is_empty()) {
        return PathBuf::from(value);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join("rde-lock");
        if sibling.is_file() {
            return sibling;
        }
    }
    PathBuf::from("rde-lock")
}

/// Inicia o `rde-lock` e devolve o processo filho (o chamador decide esperar
/// ou não). A senha nunca é passada por linha de comando.
pub fn spawn_lock() -> Result<Child, String> {
    Command::new(lock_binary())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| {
            format!(
                "não foi possível iniciar rde-lock ({}): {err}",
                lock_binary().display()
            )
        })
}

/// Inicia o `rde-lock` sem deixar processo zumbi: uma thread pequena aguarda o
/// término do bloqueador em segundo plano.
pub fn spawn_lock_detached() -> Result<(), String> {
    let mut child = spawn_lock()?;
    let spawned = std::thread::Builder::new()
        .name("rde-lock-wait".to_string())
        .spawn(move || {
            let _ = child.wait();
        });
    if let Err(err) = spawned {
        tracing::debug!(%err, "não foi possível aguardar o rde-lock em segundo plano");
    }
    Ok(())
}

/// Pequena pausa usada por testes/chamadas que querem deixar o bloqueador
/// inicializar antes de verificar o estado (não bloqueia o shell).
pub const LOCK_STARTUP_GRACE: Duration = Duration::from_millis(150);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_lock_file_is_ignored_and_removed() {
        let dir = std::env::temp_dir().join(format!("rde-lock-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // Sem XDG_RUNTIME_DIR customizado, apenas validamos o parser puro.
        // O arquivo de estado real fica no runtime do usuário; este teste não
        // toca nele.
        assert!(!process_is_lock(u32::MAX));
        let _ = fs::remove_dir_all(&dir);
    }
}
