//! Cliente mínimo de IPC para o `greetd` e enumeração de usuários do sistema.
//!
//! O `greetd` autentica via PAM e só inicia a sessão depois que o processo do
//! greeter termina. O protocolo usa um socket Unix em `$GREETD_SOCK`, com
//! quadros compostos por um tamanho `u32` (endianness nativa) seguido de JSON
//! UTF-8 (ver `greetd-ipc(7)`).

use serde_json::{Value, json};
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;
use zeroize::Zeroizing;

pub use rde_platform::users::SystemUser;
#[cfg(test)]
use rde_platform::users::parse_passwd_users;

/// Limite de tamanho para mensagens vindas do `greetd`.
const MAX_FRAME: usize = 64 * 1024;
/// Limite de rodadas PAM para evitar loop infinito em módulos anômalos.
const MAX_AUTH_ROUNDS: usize = 16;
const IO_TIMEOUT: Duration = Duration::from_secs(20);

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

/// O Settings (ou um teste manual) sinaliza o preview por esta variável.
/// Nesse modo o greeter nunca tenta falar com o `greetd` e pode ser fechado
/// normalmente (Esc/botão), mesmo que exista um `GREETD_SOCK` herdado.
pub fn preview_requested() -> bool {
    env::var("RDE_GREETER_PREVIEW")
        .ok()
        .is_some_and(|value| env_flag_enabled(Some(&value)))
}

fn env_flag_enabled(value: Option<&str>) -> bool {
    matches!(
        value
            .map(|value| value.trim().to_ascii_lowercase())
            .as_deref(),
        Some("1" | "true" | "yes" | "on")
    )
}

/// Resolve e valida o socket informado pelo `greetd`.
///
/// Só verifica existência/tipo/permissão do caminho; não abre conexão de
/// sondagem para não consumir uma sessão do `greetd`.
pub fn greetd_socket_path() -> Result<PathBuf, String> {
    let value = env::var_os("GREETD_SOCK").filter(|path| !path.is_empty());
    socket_from_env(value)
}

fn socket_from_env(value: Option<OsString>) -> Result<PathBuf, String> {
    let value = value.filter(|path| !path.is_empty()).ok_or_else(|| {
        "GREETD_SOCK não está definido. Inicie o greeter pelo greetd, não diretamente.".to_string()
    })?;
    let path = PathBuf::from(value);
    let metadata = fs::metadata(&path).map_err(|err| {
        format!(
            "GREETD_SOCK aponta para um socket inacessível ({}): {err}. Inicie o greeter pelo greetd, não diretamente.",
            path.display()
        )
    })?;
    if !metadata.file_type().is_socket() {
        return Err(format!(
            "GREETD_SOCK não aponta para um socket Unix ({}). Inicie o greeter pelo greetd, não diretamente.",
            path.display()
        ));
    }
    Ok(path)
}

/// Autentica `username` com `password` e solicita ao `greetd` o início da
/// sessão do RocketDesktop. Quando retorna `Ok(())`, o chamador deve encerrar
/// o processo imediatamente para o `greetd` assumir o VT.
pub fn login(username: String, password: Zeroizing<String>) -> Result<(), LoginError> {
    let socket = greetd_socket_path().map_err(LoginError::fatal)?;
    login_at(&socket, username, &password)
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
    rde_platform::users::list_human_users()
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
        assert_eq!(users[0].initial(), "A");
        assert_eq!(users[1].username, "bob");
        assert_eq!(users[1].display_name, "bob");
        assert_eq!(users[1].initial(), "B");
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
    fn missing_or_invalid_greetd_socket_is_reported_without_connecting() {
        let missing = socket_from_env(None).expect_err("missing env must fail");
        assert!(
            missing.contains("GREETD_SOCK não está definido"),
            "{missing}"
        );
        let empty = socket_from_env(Some(OsString::new())).expect_err("empty env must fail");
        assert!(empty.contains("GREETD_SOCK não está definido"), "{empty}");

        let dir = socket_path("dir").with_extension("d");
        fs::create_dir_all(&dir).unwrap();
        let absent = dir.join("nao-existe.sock");
        let absent_err =
            socket_from_env(Some(absent.into_os_string())).expect_err("missing path must fail");
        assert!(absent_err.contains("socket inacessível"), "{absent_err}");

        let regular = dir.join("arquivo.txt");
        fs::write(&regular, "x").unwrap();
        let regular_err =
            socket_from_env(Some(regular.into_os_string())).expect_err("regular file must fail");
        assert!(
            regular_err.contains("não aponta para um socket"),
            "{regular_err}"
        );

        let socket = socket_path("validate");
        let listener = UnixListener::bind(&socket).unwrap();
        let resolved = socket_from_env(Some(socket.clone().into_os_string())).unwrap();
        assert_eq!(resolved, socket);
        drop(listener);
        let _ = fs::remove_file(&socket);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn preview_flag_parsing_is_explicit() {
        assert!(env_flag_enabled(Some("1")));
        assert!(env_flag_enabled(Some(" TRUE ")));
        assert!(env_flag_enabled(Some("yes")));
        assert!(!env_flag_enabled(Some("0")));
        assert!(!env_flag_enabled(Some("")));
        assert!(!env_flag_enabled(None));
    }

    #[test]
    fn session_command_is_a_single_executable_argv() {
        let command = session_command();
        assert_eq!(command.len(), 1, "{command:?}");
        assert!(!command[0].is_empty());
    }
}
