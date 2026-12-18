//! Conta e usuário: dados da conta atual, nome completo e senha.
//!
//! - Identidade e grupos vêm de `getent passwd`/`id` (sem senhas).
//! - Alterar nome completo usa `chfn`; trocar senha usa `chpasswd` com a
//!   senha enviada por stdin. Operações privilegiadas rodam via `pkexec`
//!   (o agente Polkit do RDE mostra o diálogo de autenticação).
//! - A senha nunca é gravada em disco, log ou linha de comando.

use crate::cmd;
use std::time::Duration;

const QUERY_TIMEOUT: Duration = Duration::from_secs(3);
const ACTION_TIMEOUT: Duration = Duration::from_secs(45);

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AccountState {
    pub username: String,
    pub full_name: String,
    pub uid: u32,
    pub gid: u32,
    pub home: String,
    pub shell: String,
    pub groups: Vec<String>,
    pub hostname: String,
    pub session_type: Option<String>,
    pub desktop: Option<String>,
    pub session_id: Option<String>,
    /// O usuário pertence a `wheel` ou `sudo`.
    pub administrator: bool,
}

impl AccountState {
    pub fn display_name(&self) -> &str {
        if self.full_name.trim().is_empty() {
            &self.username
        } else {
            &self.full_name
        }
    }

    pub fn is_administrator_label(&self) -> &'static str {
        if self.administrator {
            "Administrador"
        } else {
            "Usuário padrão"
        }
    }
}

fn current_uid() -> u32 {
    // SAFETY: `getuid` não recebe ponteiros e é sempre seguro.
    unsafe { libc::getuid() }
}

/// Faz o parse de uma linha de `getent passwd`/`/etc/passwd`.
fn parse_passwd(line: &str) -> Option<AccountState> {
    let fields: Vec<&str> = line.trim().split(':').collect();
    if fields.len() < 7 {
        return None;
    }
    let uid = fields[2].parse::<u32>().ok()?;
    let gid = fields[3].parse::<u32>().ok()?;
    let gecos = fields[4];
    let full_name = gecos.split(',').next().unwrap_or("").trim().to_string();
    Some(AccountState {
        username: fields[0].to_string(),
        full_name,
        uid,
        gid,
        home: fields[5].to_string(),
        shell: fields[6].to_string(),
        ..AccountState::default()
    })
}

fn session_from_env() -> Option<String> {
    std::env::var("XDG_SESSION_ID")
        .ok()
        .filter(|value| !value.trim().is_empty())
}

/// Lê os dados da conta atual. Nunca falha: campos ausentes ficam vazios.
pub fn snapshot() -> AccountState {
    let uid = current_uid();
    let mut state = AccountState {
        uid,
        ..AccountState::default()
    };

    if cmd::has_tool("getent") {
        if let Ok(output) = cmd::run("getent", &["passwd", &uid.to_string()], None, QUERY_TIMEOUT)
            && output.success
            && let Some(parsed) = parse_passwd(&output.stdout)
        {
            state = parsed;
        }
    } else if let Ok(passwd) = std::fs::read_to_string("/etc/passwd")
        && let Some(parsed) = passwd
            .lines()
            .find(|line| line.split(':').nth(2).and_then(|v| v.parse::<u32>().ok()) == Some(uid))
            .and_then(parse_passwd)
    {
        state = parsed;
    }

    if state.username.is_empty() {
        state.username = std::env::var("USER").unwrap_or_default();
    }
    if state.home.is_empty() {
        state.home = std::env::var("HOME").unwrap_or_default();
    }

    if cmd::has_tool("id")
        && let Ok(output) = cmd::run("id", &["-Gn"], None, QUERY_TIMEOUT)
        && output.success
    {
        state.groups = output
            .stdout
            .split_whitespace()
            .map(str::to_string)
            .collect();
    }
    state.administrator = state
        .groups
        .iter()
        .any(|group| group == "wheel" || group == "sudo");

    state.hostname = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|value| value.trim().to_string())
        .unwrap_or_else(|_| {
            cmd::run("hostname", &[], None, QUERY_TIMEOUT)
                .map(|o| o.stdout)
                .unwrap_or_default()
        });

    state.session_type = std::env::var("XDG_SESSION_TYPE")
        .ok()
        .filter(|value| !value.trim().is_empty());
    state.desktop = std::env::var("XDG_CURRENT_DESKTOP")
        .ok()
        .filter(|value| !value.trim().is_empty());
    state.session_id = session_from_env();

    state
}

fn validate_full_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.chars().count() > 120 {
        return Err("o nome completo deve ter no máximo 120 caracteres".to_string());
    }
    if name.chars().any(|ch| ch == ':' || ch.is_control()) {
        return Err("o nome completo não pode conter ':' nem caracteres de controle".to_string());
    }
    Ok(name.to_string())
}

fn validate_password(password: &str, username: &str) -> Result<(), String> {
    if password.is_empty() {
        return Err("informe a nova senha".to_string());
    }
    if password.chars().count() < 8 {
        return Err("a nova senha deve ter pelo menos 8 caracteres".to_string());
    }
    if password
        .chars()
        .any(|ch| ch == '\n' || ch == '\r' || ch == '\0')
    {
        return Err("a senha não pode conter quebras de linha".to_string());
    }
    if password == username {
        return Err("a senha não pode ser igual ao nome de usuário".to_string());
    }
    Ok(())
}

/// Executa uma ferramenta administrativa via `pkexec` quando não somos root,
/// ou diretamente quando já estamos rodando como root.
fn run_privileged(program: &str, args: &[&str], stdin: Option<&str>) -> Result<String, String> {
    if unsafe { libc::geteuid() } == 0 {
        return cmd::run_ok(program, args, stdin, ACTION_TIMEOUT);
    }
    if !cmd::has_tool("pkexec") {
        return Err("pkexec não está instalado (instale polkit)".to_string());
    }
    if !cmd::has_tool(program) {
        return Err(format!("'{program}' não está instalado"));
    }
    let mut all_args = vec![program];
    all_args.extend_from_slice(args);
    cmd::run_ok("pkexec", &all_args, stdin, ACTION_TIMEOUT)
}

/// Altera o nome completo (campo GECOS) do usuário atual.
pub fn set_full_name(name: &str) -> Result<AccountState, String> {
    let state = snapshot();
    if state.username.is_empty() {
        return Err("não foi possível identificar o usuário atual".to_string());
    }
    let name = validate_full_name(name)?;
    let username = state.username.as_str();
    let output = run_privileged("chfn", &["-f", &name, username], None)?;
    let _ = output;
    Ok(snapshot())
}

/// Troca a senha do usuário atual. A senha vai por stdin do `chpasswd`,
/// nunca na linha de comando.
pub fn change_password(password: &str) -> Result<(), String> {
    let state = snapshot();
    if state.username.is_empty() {
        return Err("não foi possível identificar o usuário atual".to_string());
    }
    validate_password(password, &state.username)?;
    let stdin = format!("{}:{password}\n", state.username);
    run_privileged("chpasswd", &[], Some(&stdin))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_passwd_and_extracts_first_gecos_field() {
        let state =
            parse_passwd("pingo:x:1000:1000:Pingo da Silva,Departamento,,:/home/pingo:/bin/bash")
                .expect("linha válida");
        assert_eq!(state.username, "pingo");
        assert_eq!(state.full_name, "Pingo da Silva");
        assert_eq!(state.uid, 1000);
        assert_eq!(state.gid, 1000);
        assert_eq!(state.home, "/home/pingo");
        assert_eq!(state.shell, "/bin/bash");
        assert_eq!(state.display_name(), "Pingo da Silva");
        assert_eq!(parse_passwd("invalido"), None);
    }

    #[test]
    fn validates_full_name() {
        assert_eq!(
            validate_full_name("  Maria Souza  "),
            Ok("Maria Souza".into())
        );
        assert!(validate_full_name("a:b").is_err());
        assert!(validate_full_name("a\nb").is_err());
        assert!(validate_full_name(&"x".repeat(121)).is_err());
    }

    #[test]
    fn validates_password_rules() {
        assert!(validate_password("", "pingo").is_err());
        assert!(validate_password("curta", "pingo").is_err());
        assert!(validate_password("pingo", "pingo").is_err());
        assert!(validate_password("senha\nquebrada", "pingo").is_err());
        assert!(validate_password("uma senha boa", "pingo").is_ok());
    }

    #[test]
    fn display_name_falls_back_to_username() {
        let state = AccountState {
            username: "pingo".into(),
            ..AccountState::default()
        };
        assert_eq!(state.display_name(), "pingo");
    }
}
