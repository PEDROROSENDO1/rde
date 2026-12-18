//! Cliente mínimo de IPC para o `greetd` e enumeração de usuários do sistema.
//!
//! O `greetd` autentica via PAM e só inicia a sessão depois que o processo do
//! greeter termina. O protocolo usa um socket Unix em `$GREETD_SOCK`, com
//! quadros compostos por um tamanho `u32` (endianness nativa) seguido de JSON
//! UTF-8 (ver `greetd-ipc(7)`).

use serde_json::{Value, json};
use std::collections::HashSet;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;
use zeroize::Zeroizing;

/// Limite de tamanho para mensagens vindas do `greetd`.
const MAX_FRAME: usize = 64 * 1024;
/// Limite de rodadas PAM para evitar loop infinito em módulos anômalos.
const MAX_AUTH_ROUNDS: usize = 16;
const IO_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemUser {
    pub username: String,
    pub display_name: String,
    pub initial: String,
}

#[derive(Debug, Clone)]
pub struct LoginError {
    pub message: String,
    /// Senha/usuário inválidos: o greeter permanece aberto para nova tentativa.
    pub auth_failed: bool,
}

impl LoginError {
    fn auth(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            auth_failed: true,
        }
    }

    fn fatal(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            auth_failed: false,
        }
    }
}

/// Autentica `username` com `password` e solicita ao `greetd` o início da
/// sessão do RocketDesktop. Quando retorna `Ok(())`, o chamador deve encerrar
/// o processo imediatamente para o `greetd` assumir o VT.
pub fn login(username: String, password: Zeroizing<String>) -> Result<(), LoginError> {
    let socket = env::var_os("GREETD_SOCK")
        .filter(|path| !path.is_empty())
        .ok_or_else(|| {
            LoginError::fatal(
                "GREETD_SOCK não está definido. Inicie o greeter pelo greetd, não diretamente.",
            )
        })?;
    login_at(Path::new(&socket), username, &password)
}

fn login_at(socket: &Path, username: String, password: &str) -> Result<(), LoginError> {
    let mut stream = UnixStream::connect(socket).map_err(|err| {
        LoginError::fatal(format!(
            "Não foi possível conectar ao greetd em {}: {err}",
            socket.display()
        ))
    })?;
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));

    send(
        &mut stream,
        &json!({ "type": "create_session", "username": username }),
    )?;
    finish_authentication(&mut stream, password)?;

    let command = session_command();
    let environment = session_environment();
    send(
        &mut stream,
        &json!({
            "type": "start_session",
            "cmd": command,
            "env": environment,
        }),
    )?;

    match read(&mut stream)? {
        reply if reply["type"] == "success" => Ok(()),
        reply if reply["type"] == "error" => Err(error_from_reply(&reply)),
        _ => Err(LoginError::fatal(
            "Resposta inesperada do greetd ao iniciar a sessão.",
        )),
    }
}

fn finish_authentication(stream: &mut UnixStream, password: &str) -> Result<(), LoginError> {
    for _ in 0..MAX_AUTH_ROUNDS {
        let reply = read(stream)?;
        match reply["type"].as_str().unwrap_or_default() {
            "success" => return Ok(()),
            "error" => return Err(error_from_reply(&reply)),
            "auth_message" => {
                let kind = reply["auth_message_type"].as_str().unwrap_or_default();
                let response = match kind {
                    "secret" | "visible" => Some(password),
                    "info" | "error" => None,
                    other => {
                        return Err(LoginError::fatal(format!(
                            "O greetd pediu um tipo de autenticação desconhecido: {other:?}."
                        )));
                    }
                };

                let mut request = json!({ "type": "post_auth_message_response" });
                if let Some(response) = response {
                    request["response"] = Value::String(response.to_string());
                }
                send(stream, &request)?;
            }
            other => {
                return Err(LoginError::fatal(format!(
                    "Resposta inesperada do greetd durante a autenticação: {other:?}."
                )));
            }
        }
    }

    Err(LoginError::fatal(
        "O greetd pediu autenticação demais; a sessão foi cancelada.",
    ))
}

fn error_from_reply(reply: &Value) -> LoginError {
    let description = reply["description"].as_str().unwrap_or_default();
    let auth_failed = reply["error_type"].as_str() == Some("auth_error");
    if auth_failed {
        let detail = if description.is_empty() {
            "Senha incorreta.".to_string()
        } else {
            format!("Falha na autenticação: {description}")
        };
        LoginError::auth(detail)
    } else {
        let detail = if description.is_empty() {
            "O greetd recusou a sessão sem detalhes.".to_string()
        } else {
            format!("Erro do greetd: {description}")
        };
        LoginError::fatal(detail)
    }
}

fn send(stream: &mut UnixStream, value: &Value) -> Result<(), LoginError> {
    let payload = serde_json::to_vec(value)
        .map_err(|err| LoginError::fatal(format!("Falha ao preparar a mensagem: {err}")))?;
    let length = u32::try_from(payload.len())
        .map_err(|_| LoginError::fatal("Mensagem grande demais para o greetd."))?;
    stream
        .write_all(&length.to_ne_bytes())
        .and_then(|()| stream.write_all(&payload))
        .and_then(|()| stream.flush())
        .map_err(|err| LoginError::fatal(format!("Falha ao falar com o greetd: {err}")))
}

fn read(stream: &mut UnixStream) -> Result<Value, LoginError> {
    let mut length = [0u8; 4];
    stream
        .read_exact(&mut length)
        .map_err(|err| LoginError::fatal(format!("O greetd não respondeu: {err}")))?;
    let length = u32::from_ne_bytes(length) as usize;
    if length == 0 || length > MAX_FRAME {
        return Err(LoginError::fatal(
            "O greetd enviou uma mensagem de tamanho inválido.",
        ));
    }

    let mut payload = vec![0u8; length];
    stream
        .read_exact(&mut payload)
        .map_err(|err| LoginError::fatal(format!("Resposta incompleta do greetd: {err}")))?;
    serde_json::from_slice(&payload)
        .map_err(|err| LoginError::fatal(format!("Resposta inválida do greetd: {err}")))
}

/// Comando executado como usuário logado após o encerramento do greeter.
///
/// O `greetd` une `cmd` com espaços e envolve em `exec …`, então precisa ser
/// um único caminho de executável. `RDE_SESSION_CMD` permite sobrescrever.
fn session_command() -> Vec<String> {
    if let Some(command) = env::var_os("RDE_SESSION_CMD").filter(|command| !command.is_empty()) {
        return vec![command.to_string_lossy().into_owned()];
    }
    let launcher = find_executable("rde-session")
        .or_else(|| find_executable("pila"))
        .or_else(|| find_executable("rpila"))
        .unwrap_or_else(|| PathBuf::from("rde-session"));
    vec![launcher.to_string_lossy().into_owned()]
}

fn find_executable(name: &str) -> Option<PathBuf> {
    let mut directories: Vec<PathBuf> = vec![
        PathBuf::from("/usr/local/bin"),
        PathBuf::from("/usr/bin"),
        PathBuf::from("/bin"),
    ];
    if let Some(path) = env::var_os("PATH") {
        directories.extend(env::split_paths(&path));
    }
    directories
        .into_iter()
        .map(|directory| directory.join(name))
        .find(|candidate| candidate.is_file())
}

fn session_environment() -> Vec<String> {
    let mut environment = vec![
        "XDG_SESSION_TYPE=wayland".to_string(),
        "XDG_CURRENT_DESKTOP=RocketDesktop".to_string(),
        "XDG_SESSION_DESKTOP=RocketDesktop".to_string(),
        "DESKTOP_SESSION=RocketDesktop".to_string(),
    ];
    for name in ["XDG_RUNTIME_DIR", "XDG_DATA_DIRS", "XDG_CONFIG_DIRS"] {
        if let Some(value) = env::var_os(name)
            && !value.is_empty()
        {
            let mut entry = OsString::from(name);
            entry.push("=");
            entry.push(value);
            if let Ok(entry) = entry.into_string() {
                environment.push(entry);
            }
        }
    }
    environment
}

/// Lista os usuários humanos do sistema a partir de `/etc/passwd`,
/// excluindo `root`, contas de sistema e contas sem shell interativo.
pub fn list_human_users() -> Vec<SystemUser> {
    let Ok(passwd) = fs::read_to_string("/etc/passwd") else {
        return Vec::new();
    };
    parse_passwd_users(&passwd)
}

pub fn parse_passwd_users(passwd: &str) -> Vec<SystemUser> {
    let mut users = Vec::new();
    let mut seen = HashSet::new();

    for line in passwd.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split(':');
        let (
            Some(name),
            Some(_password),
            Some(uid),
            Some(_gid),
            Some(gecos),
            Some(_home),
            Some(shell),
        ) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        )
        else {
            continue;
        };

        let Ok(uid) = uid.parse::<u32>() else {
            continue;
        };

        if uid == 0
            || !(1000..60000).contains(&uid)
            || name.is_empty()
            || name == "root"
            || name == "greeter"
            || name == "nobody"
            || shell.ends_with("nologin")
            || shell.ends_with("false")
            || shell.ends_with("sync")
        {
            continue;
        }

        if !seen.insert(name.to_string()) {
            continue;
        }

        let display_name = gecos
            .split(',')
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(name)
            .to_string();

        let initial = display_name
            .chars()
            .next()
            .or_else(|| name.chars().next())
            .map(|c| c.to_uppercase().collect::<String>())
            .unwrap_or_else(|| "?".to_string());

        users.push(SystemUser {
            username: name.to_string(),
            display_name,
            initial,
        });
    }

    users.sort_by(|a, b| {
        a.display_name
            .to_lowercase()
            .cmp(&b.display_name.to_lowercase())
            .then_with(|| a.username.cmp(&b.username))
    });
    users
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;
    use std::thread;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn socket_path(label: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|time| time.as_nanos())
            .unwrap_or(0);
        env::temp_dir().join(format!(
            "rde-greetd-{label}-{}-{nonce}.sock",
            std::process::id()
        ))
    }

    #[test]
    fn parses_only_human_non_root_users() {
        let sample = "\
root:x:0:0:root:/root:/bin/bash
daemon:x:1:1:daemon:/usr/sbin:/usr/sbin/nologin
greeter:x:970:970:Greeter User:/var/lib/greeter:/usr/sbin/nologin
nobody:x:65534:65534:Nobody:/:/usr/sbin/nologin
alice:x:1000:1000:Alice Silva,,,:/home/alice:/bin/zsh
bob:x:1001:1001::/home/bob:/bin/bash
svc:x:1002:1002:Service:/var/lib/svc:/bin/false
";
        let users = parse_passwd_users(sample);
        assert_eq!(users.len(), 2);
        assert_eq!(users[0].username, "alice");
        assert_eq!(users[0].display_name, "Alice Silva");
        assert_eq!(users[0].initial, "A");
        assert_eq!(users[1].username, "bob");
        assert_eq!(users[1].display_name, "bob");
        assert_eq!(users[1].initial, "B");
    }

    #[test]
    fn completes_password_auth_and_starts_a_session() {
        let path = socket_path("login");
        let listener = UnixListener::bind(&path).unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let create = read(&mut stream).unwrap();
            assert_eq!(create["type"], "create_session");
            assert_eq!(create["username"], "alice");

            send(
                &mut stream,
                &json!({
                    "type": "auth_message",
                    "auth_message_type": "secret",
                    "auth_message": "Password:",
                }),
            )
            .unwrap();
            let response = read(&mut stream).unwrap();
            assert_eq!(response["type"], "post_auth_message_response");
            assert_eq!(response["response"], "s3cret");

            send(&mut stream, &json!({ "type": "success" })).unwrap();
            let start = read(&mut stream).unwrap();
            assert_eq!(start["type"], "start_session");
            assert!(start["cmd"].as_array().is_some_and(|cmd| !cmd.is_empty()));
            send(&mut stream, &json!({ "type": "success" })).unwrap();
        });

        let result = login_at(&path, "alice".to_string(), "s3cret");
        server.join().unwrap();
        let _ = fs::remove_file(&path);
        assert!(result.is_ok(), "{result:?}");
    }

    #[test]
    fn auth_error_is_not_fatal() {
        let path = socket_path("auth-error");
        let listener = UnixListener::bind(&path).unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = read(&mut stream).unwrap();
            send(
                &mut stream,
                &json!({
                    "type": "error",
                    "error_type": "auth_error",
                    "description": "Login incorrect",
                }),
            )
            .unwrap();
        });

        let result = login_at(&path, "alice".to_string(), "wrong");
        server.join().unwrap();
        let _ = fs::remove_file(&path);
        let error = result.expect_err("wrong password must fail");
        assert!(error.auth_failed);
        assert!(error.message.contains("Login incorrect"));
    }

    #[test]
    fn session_command_is_a_single_executable_argv() {
        let command = session_command();
        assert_eq!(command.len(), 1, "{command:?}");
        assert!(!command[0].is_empty());
    }
}
