//! Processos de aplicativos: descoberta do executável de um `Exec=` e
//! encerramento best-effort. Fica separado do `main` do shell para manter o
//! estado da UI independente de detalhes de linha de comando.

use std::path::Path;
use std::process::Command;

/// Programa usado para casar a janela aberta com o app lançado.
pub fn launch_program(exec: &str, id: &str) -> String {
    if let Some(program) = exec_program(exec) {
        return program;
    }
    match id {
        "org.gnome.Terminal" | "foot" => "foot".to_string(),
        "org.mozilla.firefox" | "firefox" => "firefox".to_string(),
        other => other.rsplit('.').next().unwrap_or(other).to_lowercase(),
    }
}

/// Divide `Exec=` em argv usando o mesmo `shlex` do lançamento do app.
fn exec_args(exec: &str) -> Option<Vec<String>> {
    let exec = rde_core::sanitize_exec(exec);
    let parts = shlex::split(&exec)?;
    (!parts.is_empty()).then_some(parts)
}

fn is_flatpak_app_id(token: &str) -> bool {
    token.contains('.') && !token.starts_with('-')
}

/// Índice do executável em `Exec=`, pulando `env` e suas atribuições.
fn program_index(parts: &[String]) -> Option<usize> {
    if parts.first()?.as_str() != "env" {
        return Some(0);
    }

    parts
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, part)| !part.contains('='))
        .map(|(index, _)| index)
}

/// Nome do executável de uma linha `Exec=` (resolve `env` e Flatpak).
pub fn exec_program(exec: &str) -> Option<String> {
    let parts = exec_args(exec)?;
    let index = program_index(&parts)?;
    let program = parts.get(index)?;

    if program.as_str() == "flatpak" {
        return parts[index + 1..]
            .iter()
            .find(|token| is_flatpak_app_id(token))
            .cloned();
    }

    let name = Path::new(program.as_str())
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())?;
    (!name.is_empty()).then_some(name)
}

/// O processo iniciado ainda existe?
///
/// `/proc/<pid>` desaparece quando o processo termina e é colhido pelo
/// `wait` feito em [`rde_core::spawn_detached_with_pid`].
pub fn is_alive(pid: u32) -> bool {
    Path::new("/proc").join(pid.to_string()).exists()
}

#[derive(Debug, PartialEq, Eq)]
enum CloseTarget {
    Flatpak(String),
    Process(String),
}

fn close_target(exec: &str) -> Option<CloseTarget> {
    let parts = exec_args(exec)?;
    let index = program_index(&parts)?;
    let program = parts.get(index)?;

    if program.as_str() == "flatpak" {
        return parts[index + 1..]
            .iter()
            .find(|token| is_flatpak_app_id(token))
            .cloned()
            .map(CloseTarget::Flatpak);
    }

    let name = Path::new(program.as_str())
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())?;

    if name.is_empty()
        || matches!(
            name.as_str(),
            "sh" | "bash" | "zsh" | "fish" | "env" | "python" | "python3"
        )
    {
        return None;
    }

    Some(CloseTarget::Process(name))
}

/// Encerra (SIGTERM) o processo por trás de uma linha `Exec=` de `.desktop`.
///
/// É um melhor esforço: no Wayland não há protocolo universal para pedir que
/// outra aplicação feche a janela. Flatpak recebe `flatpak kill`; o resto usa
/// `pkill -x` com o nome do executável, ignorando wrappers de shell.
pub fn close_app_process(exec: &str) {
    match close_target(exec) {
        Some(CloseTarget::Flatpak(app_id)) => {
            let mut command = Command::new("flatpak");
            command.args(["kill", app_id.as_str()]);
            let _ = rde_core::spawn_detached(command);
        }
        Some(CloseTarget::Process(name)) => {
            let mut command = Command::new("pkill");
            command.arg("-TERM").arg("-x").arg(&name);
            let _ = rde_core::spawn_detached(command);
        }
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::{CloseTarget, close_target, exec_program, is_alive, launch_program};

    #[test]
    fn detects_live_processes() {
        assert!(is_alive(std::process::id()));
        assert!(!is_alive(u32::MAX));
    }

    #[test]
    fn extracts_program_from_exec_lines() {
        assert_eq!(exec_program("foot %f").as_deref(), Some("foot"));
        assert_eq!(
            exec_program("env FOO=bar /usr/bin/kitty --single-instance").as_deref(),
            Some("kitty")
        );
        assert_eq!(
            exec_program("flatpak run org.mozilla.firefox").as_deref(),
            Some("org.mozilla.firefox")
        );
    }

    #[test]
    fn extracts_quoted_program_paths() {
        assert_eq!(
            exec_program(r#""/opt/My App/bin/app" --flag %U"#).as_deref(),
            Some("app")
        );
        assert_eq!(
            exec_program(r#"env FOO=bar "/opt/My App/bin/app" %U"#).as_deref(),
            Some("app")
        );
        assert_eq!(
            exec_program("env FOO=bar flatpak run org.example.App").as_deref(),
            Some("org.example.App")
        );
    }

    #[test]
    fn resolves_close_targets() {
        assert_eq!(
            close_target(r#""/opt/My App/bin/app" --flag %U"#),
            Some(CloseTarget::Process("app".to_string()))
        );
        assert_eq!(
            close_target("flatpak run org.example.App"),
            Some(CloseTarget::Flatpak("org.example.App".to_string()))
        );
        assert_eq!(
            close_target("env FOO=bar flatpak run org.example.App"),
            Some(CloseTarget::Flatpak("org.example.App".to_string()))
        );
        assert_eq!(
            close_target("env FOO=bar /usr/bin/kitty"),
            Some(CloseTarget::Process("kitty".to_string()))
        );
        assert_eq!(close_target("sh -c app"), None);
    }

    #[test]
    fn falls_back_to_id_when_exec_is_empty() {
        assert_eq!(launch_program("", "org.gnome.Terminal"), "foot");
        assert_eq!(launch_program("", "rde-files"), "rde-files");
    }
}
