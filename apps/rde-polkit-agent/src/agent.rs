//! Agente de autenticação Polkit do RocketDesktop.
//!
//! Registra-se no `org.freedesktop.PolicyKit1.Authority` como agente da sessão
//! (system bus) no caminho `org.freedesktop.PolicyKit1.AuthenticationAgent` e
//! conversa com o helper privilegiado do Polkit (`polkit-agent-helper-1`) pelo
//! socket oficial `/run/polkit/agent-helper.socket` (com fallback para o helper
//! setuid de versões antigas). O helper cuida do PAM e da resposta ao polkitd;
//! este processo só exibe a interface, coleta a senha e a envia ao helper.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::channel::{mpsc, oneshot};
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zeroize::Zeroize;

pub const AGENT_PATH: &str = "/org/rocket/RDE/PolkitAgent";
const HELPER_SOCKET: &str = "/run/polkit/agent-helper.socket";
const HELPER_BIN: &str = "/usr/lib/polkit-1/polkit-agent-helper-1";
const AUTHORITY_SERVICE: &str = "org.freedesktop.PolicyKit1";
const AUTHORITY_PATH: &str = "/org/freedesktop/PolicyKit1/Authority";
const AUTHORITY_IFACE: &str = "org.freedesktop.PolicyKit1.Authority";

#[derive(Debug, Clone)]
pub struct Identity {
    pub kind: String,
    pub uid: u32,
    pub username: String,
}

/// Eventos do agente para a UI (thread D-Bus -> loop do iced).
#[derive(Clone, Debug)]
pub enum UiEvent {
    Begin {
        cookie: String,
        action_id: String,
        message: String,
        details: Vec<(String, String)>,
        identities: Vec<Identity>,
        responder: std::sync::mpsc::Sender<String>,
        cancel: Arc<AtomicBool>,
    },
    Prompt {
        cookie: String,
        text: String,
        echo: bool,
    },
    Info {
        cookie: String,
        text: String,
    },
    Error {
        cookie: String,
        text: String,
    },
    Finished {
        cookie: String,
        success: bool,
    },
}

#[derive(Clone)]
struct AgentIface {
    events: mpsc::UnboundedSender<UiEvent>,
    sessions: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
}

#[zbus::interface(name = "org.freedesktop.PolicyKit1.AuthenticationAgent")]
impl AgentIface {
    #[allow(clippy::too_many_arguments)]
    async fn begin_authentication(
        &self,
        action_id: &str,
        message: &str,
        _icon_name: &str,
        details: HashMap<String, String>,
        cookie: &str,
        identities: Vec<(String, HashMap<String, OwnedValue>)>,
    ) -> zbus::fdo::Result<()> {
        tracing::debug!(%action_id, %cookie, "BeginAuthentication recebido do polkitd");
        let identities = parse_identities(identities);
        let username = identities
            .iter()
            .find(|identity| {
                identity.kind == "unix-user" && identity.uid == current_uid().unwrap_or(u32::MAX)
            })
            .or_else(|| {
                identities
                    .iter()
                    .find(|identity| identity.kind == "unix-user")
            })
            .map(|identity| identity.username.clone())
            .unwrap_or_default();

        let (responder, response_rx) = std::sync::mpsc::channel::<String>();
        let cancel = Arc::new(AtomicBool::new(false));
        let (result_tx, result_rx) = oneshot::channel::<Result<(), String>>();
        let cookie_owned = cookie.to_string();
        self.sessions
            .lock()
            .map_err(|_| zbus::fdo::Error::Failed("estado interno indisponível".into()))?
            .insert(cookie_owned.clone(), Arc::clone(&cancel));

        let mut detail_list: Vec<(String, String)> = details.into_iter().collect();
        detail_list.sort_by(|a, b| a.0.cmp(&b.0));
        let _ = self.events.unbounded_send(UiEvent::Begin {
            cookie: cookie_owned.clone(),
            action_id: action_id.to_string(),
            message: message.to_string(),
            details: detail_list,
            identities,
            responder,
            cancel: Arc::clone(&cancel),
        });

        let events = self.events.clone();
        let sessions = Arc::clone(&self.sessions);
        let thread_cookie = cookie_owned.clone();
        let _ = std::thread::Builder::new()
            .name("rde-polkit-helper".to_string())
            .spawn(move || {
                let outcome = run_helper(&events, &thread_cookie, &username, &response_rx, &cancel);
                if let Ok(mut map) = sessions.lock() {
                    map.remove(&thread_cookie);
                }
                let success = outcome.is_ok();
                let _ = events.unbounded_send(UiEvent::Finished {
                    cookie: thread_cookie,
                    success,
                });
                let _ = result_tx.send(outcome);
            });

        match result_rx.await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(err)) => Err(zbus::fdo::Error::Failed(err)),
            Err(_) => Err(zbus::fdo::Error::Failed(
                "sessão de autenticação encerrada inesperadamente".into(),
            )),
        }
    }

    async fn cancel_authentication(&self, cookie: &str) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(cancel) = sessions.remove(cookie)
        {
            cancel.store(true, Ordering::SeqCst);
        }
    }
}

fn parse_identities(raw: Vec<(String, HashMap<String, OwnedValue>)>) -> Vec<Identity> {
    let mut identities = Vec::new();
    for (kind, props) in raw {
        if kind != "unix-user" {
            tracing::debug!(%kind, "identidade polkit ignorada");
            continue;
        }
        let Some(uid) = props
            .get("uid")
            .cloned()
            .and_then(|value| u32::try_from(value).ok())
        else {
            continue;
        };
        let username = username_for_uid(uid).unwrap_or_else(|| uid.to_string());
        identities.push(Identity {
            kind,
            uid,
            username,
        });
    }
    identities
}

fn current_uid() -> Option<u32> {
    read_proc_id("Uid:")
}

fn read_proc_id(prefix: &str) -> Option<u32> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find_map(|line| line.strip_prefix(prefix))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|value| value.parse().ok())
}

fn username_for_uid(uid: u32) -> Option<String> {
    if let Ok(passwd) = fs::read_to_string("/etc/passwd") {
        for line in passwd.lines() {
            let mut fields = line.split(':');
            let Some(name) = fields.next() else { continue };
            let _password = fields.next();
            let Some(raw_uid) = fields.next() else {
                continue;
            };
            if raw_uid.parse::<u32>().ok() == Some(uid) {
                return Some(name.to_string());
            }
        }
    }
    if uid == 0 {
        Some("root".to_string())
    } else if current_uid() == Some(uid) {
        env::var("USER").ok().filter(|user| !user.is_empty())
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Registro no polkitd e assunto (subject) da sessão
// ---------------------------------------------------------------------------

enum PolkitSubject {
    Session(String),
    Process { pid: u32, start_time: u64 },
}

impl PolkitSubject {
    fn into_value(self) -> (String, HashMap<String, Value<'static>>) {
        let mut props = HashMap::new();
        match self {
            Self::Session(id) => {
                props.insert("session-id".to_string(), Value::new(id));
                ("unix-session".to_string(), props)
            }
            Self::Process { pid, start_time } => {
                props.insert("pid".to_string(), Value::new(pid));
                props.insert("start-time".to_string(), Value::new(start_time));
                ("unix-process".to_string(), props)
            }
        }
    }
}

fn logind_session_id(connection: &Connection) -> Option<String> {
    let reply = connection
        .call_method(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1",
            Some("org.freedesktop.login1.Manager"),
            "GetSession",
            &("auto",),
        )
        .ok()?;
    let path: OwnedObjectPath = reply.body().deserialize().ok()?;
    let reply = connection
        .call_method(
            Some("org.freedesktop.login1"),
            path.as_str(),
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &("org.freedesktop.login1.Session", "Id"),
        )
        .ok()?;
    let value: OwnedValue = reply.body().deserialize().ok()?;
    String::try_from(value).ok()
}

fn proc_start_time() -> Option<u64> {
    let stat = fs::read_to_string("/proc/self/stat").ok()?;
    let end_comm = stat.rfind(')')?;
    let rest = stat.get(end_comm + 2..)?;
    // Depois de "comm)" o primeiro campo é o estado (campo 3); starttime é o
    // campo 22, portanto índice 19 nos campos restantes.
    rest.split_whitespace().nth(19)?.parse().ok()
}

fn subject_for_process(connection: &Connection) -> Result<PolkitSubject, String> {
    if let Ok(session) = env::var("XDG_SESSION_ID")
        && !session.trim().is_empty()
    {
        return Ok(PolkitSubject::Session(session.trim().to_string()));
    }
    if let Some(session) = logind_session_id(connection)
        && !session.trim().is_empty()
    {
        return Ok(PolkitSubject::Session(session.trim().to_string()));
    }
    let start_time = proc_start_time()
        .ok_or_else(|| "não foi possível ler o start-time do processo".to_string())?;
    Ok(PolkitSubject::Process {
        pid: std::process::id(),
        start_time,
    })
}

fn locale() -> String {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = env::var(key)
            && !value.trim().is_empty()
        {
            return value;
        }
    }
    "C.UTF-8".to_string()
}

fn register_agent(connection: &Connection, subject: PolkitSubject) -> Result<(), String> {
    let body = (subject.into_value(), locale(), AGENT_PATH.to_string());
    connection
        .call_method(
            Some(AUTHORITY_SERVICE),
            AUTHORITY_PATH,
            Some(AUTHORITY_IFACE),
            "RegisterAuthenticationAgent",
            &body,
        )
        .map(|_| ())
        .map_err(|err| dbus_error(&err))
}

fn unregister_agent(connection: &Connection, subject: PolkitSubject) -> Result<(), String> {
    let body = (subject.into_value(), AGENT_PATH.to_string());
    connection
        .call_method(
            Some(AUTHORITY_SERVICE),
            AUTHORITY_PATH,
            Some(AUTHORITY_IFACE),
            "UnregisterAuthenticationAgent",
            &body,
        )
        .map(|_| ())
        .map_err(|err| dbus_error(&err))
}

fn dbus_error(err: &zbus::Error) -> String {
    match err {
        zbus::Error::MethodError(name, detail, _) => detail
            .as_deref()
            .map(str::trim)
            .filter(|detail| !detail.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| name.to_string()),
        other => other.to_string(),
    }
}

/// Inicia o serviço em thread própria. A conexão fica viva enquanto o processo
/// existir; o polkitd chama `BeginAuthentication`/`CancelAuthentication`.
pub fn spawn_service(events: mpsc::UnboundedSender<UiEvent>) -> Result<(), String> {
    std::thread::Builder::new()
        .name("rde-polkit-dbus".to_string())
        .spawn(move || {
            let iface = AgentIface {
                events,
                sessions: Arc::new(Mutex::new(HashMap::new())),
            };
            let connection = match zbus::blocking::connection::Builder::system()
                .and_then(|builder| builder.serve_at(AGENT_PATH, iface))
                .and_then(|builder| builder.build())
            {
                Ok(connection) => connection,
                Err(err) => {
                    tracing::warn!(%err, "não foi possível criar conexão D-Bus do agente Polkit");
                    return;
                }
            };
            let subject = match subject_for_process(&connection) {
                Ok(subject) => subject,
                Err(err) => {
                    tracing::warn!(%err, "não foi possível identificar a sessão Polkit");
                    return;
                }
            };
            if let Err(err) = register_agent(&connection, subject) {
                tracing::warn!(%err, "não foi possível registrar o agente Polkit");
                return;
            }
            tracing::info!("agente de autenticação Polkit registrado em {AGENT_PATH}");
            loop {
                std::thread::park();
            }
        })
        .map(|_| ())
        .map_err(|err| err.to_string())
}

/// Diagnóstico usado por `rde-polkit-agent --check`.
pub fn check_registration() -> Result<String, String> {
    let connection = zbus::blocking::Connection::system().map_err(|err| dbus_error(&err))?;
    let subject = subject_for_process(&connection)?;
    let description = match &subject {
        PolkitSubject::Session(id) => format!("sessão unix-session {id}"),
        PolkitSubject::Process { pid, .. } => format!("processo unix-process pid {pid}"),
    };
    register_agent(&connection, subject)?;
    // Reconstitui o subject para desregistrar (foi consumido no registro).
    let subject = subject_for_process(&connection)?;
    let unregister = unregister_agent(&connection, subject).err();
    if let Some(err) = unregister {
        tracing::debug!(%err, "falha ao desregistrar agente de teste");
    }
    Ok(description)
}

// ---------------------------------------------------------------------------
// Sessão PAM via polkit-agent-helper-1
// ---------------------------------------------------------------------------

struct HelperIo {
    reader: BufReader<Box<dyn std::io::Read + Send>>,
    writer: Box<dyn Write + Send>,
    child: Option<Child>,
}

impl HelperIo {
    fn connect(username: &str, cookie: &str) -> Result<Self, String> {
        if let Ok(stream) = UnixStream::connect(HELPER_SOCKET) {
            let reader_stream = stream
                .try_clone()
                .map_err(|err| format!("não foi possível duplicar socket do helper: {err}"))?;
            let mut writer = Box::new(stream) as Box<dyn Write + Send>;
            // Protocolo do polkit-agent-helper-1 socket-activated: usuário e
            // cookie, uma linha cada, antes dos prompts PAM.
            writeln!(writer, "{username}")
                .and_then(|()| writeln!(writer, "{cookie}"))
                .and_then(|()| writer.flush())
                .map_err(|err| format!("não foi possível enviar credenciais ao helper: {err}"))?;
            return Ok(Self {
                reader: BufReader::new(Box::new(reader_stream) as Box<dyn std::io::Read + Send>),
                writer,
                child: None,
            });
        }

        // Versões antigas do polkit: helper setuid recebendo o usuário em argv.
        let mut child = Command::new(HELPER_BIN)
            .arg(username)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| format!("não foi possível iniciar polkit-agent-helper-1: {err}"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "helper sem stdout".to_string())?;
        let mut writer: Box<dyn Write + Send> = Box::new(
            child
                .stdin
                .take()
                .ok_or_else(|| "helper sem stdin".to_string())?,
        );
        writeln!(writer, "{cookie}")
            .and_then(|()| writer.flush())
            .map_err(|err| format!("não foi possível enviar cookie ao helper: {err}"))?;
        Ok(Self {
            reader: BufReader::new(Box::new(stdout) as Box<dyn std::io::Read + Send>),
            writer,
            child: Some(child),
        })
    }

    fn send_response(&mut self, response: &str) -> Result<(), String> {
        writeln!(self.writer, "{response}")
            .and_then(|()| self.writer.flush())
            .map_err(|err| format!("não foi possível responder ao helper: {err}"))
    }
}

impl Drop for HelperIo {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn run_helper(
    events: &mpsc::UnboundedSender<UiEvent>,
    cookie: &str,
    username: &str,
    responses: &std::sync::mpsc::Receiver<String>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if username.is_empty() {
        return Err("nenhuma identidade de usuário disponível para autenticação".into());
    }
    let mut helper = HelperIo::connect(username, cookie)?;
    let mut line = String::new();
    loop {
        line.clear();
        let read = helper
            .reader
            .read_line(&mut line)
            .map_err(|err| format!("erro lendo resposta do helper: {err}"))?;
        if read == 0 {
            return Err("o helper de autenticação encerrou a conexão".into());
        }
        let clean = line.trim_end_matches(['\r', '\n']);
        let decoded = c_unescape(clean);
        if cancel.load(Ordering::SeqCst) {
            return Err("autenticação cancelada".into());
        }
        if let Some(prompt) = decoded.strip_prefix("PAM_PROMPT_ECHO_OFF ") {
            tracing::debug!(prompt, "prompt PAM recebido do helper");
            emit(
                events,
                UiEvent::Prompt {
                    cookie: cookie.to_string(),
                    text: prompt.to_string(),
                    echo: false,
                },
            );
            let Some(mut response) = wait_response(responses, cancel)? else {
                return Err("autenticação cancelada".into());
            };
            tracing::debug!(response_len = response.len(), "resposta enviada ao helper");
            let written = helper.send_response(&response);
            response.zeroize();
            written?;
        } else if let Some(prompt) = decoded.strip_prefix("PAM_PROMPT_ECHO_ON ") {
            emit(
                events,
                UiEvent::Prompt {
                    cookie: cookie.to_string(),
                    text: prompt.to_string(),
                    echo: true,
                },
            );
            let Some(mut response) = wait_response(responses, cancel)? else {
                return Err("autenticação cancelada".into());
            };
            let written = helper.send_response(&response);
            response.zeroize();
            written?;
        } else if let Some(message) = decoded.strip_prefix("PAM_ERROR_MSG ") {
            emit(
                events,
                UiEvent::Error {
                    cookie: cookie.to_string(),
                    text: message.to_string(),
                },
            );
        } else if let Some(message) = decoded.strip_prefix("PAM_TEXT_INFO ") {
            emit(
                events,
                UiEvent::Info {
                    cookie: cookie.to_string(),
                    text: message.to_string(),
                },
            );
        } else if decoded.starts_with("SUCCESS") {
            tracing::debug!("autenticação PAM concluída com sucesso");
            return Ok(());
        } else if decoded.starts_with("FAILURE") {
            tracing::debug!("autenticação PAM rejeitada");
            return Err("autenticação falhou".into());
        } else {
            tracing::debug!(line = %decoded, "linha desconhecida do helper Polkit");
            return Err("resposta inesperada do helper de autenticação".into());
        }
    }
}

fn emit(events: &mpsc::UnboundedSender<UiEvent>, event: UiEvent) {
    let _ = events.unbounded_send(event);
}

fn wait_response(
    responses: &std::sync::mpsc::Receiver<String>,
    cancel: &AtomicBool,
) -> Result<Option<String>, String> {
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Ok(None);
        }
        match responses.recv_timeout(Duration::from_millis(50)) {
            Ok(response) => return Ok(Some(response)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Ok(None),
        }
    }
}

/// Equivalente a `g_strcompress` do GLib para mensagens PAM escapadas pelo
/// helper (`\\n`, `\\t`, `\\"`, octais etc.).
fn c_unescape(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'\\' || index + 1 >= bytes.len() {
            out.push(bytes[index]);
            index += 1;
            continue;
        }
        let next = bytes[index + 1];
        match next {
            b'n' => {
                out.push(b'\n');
                index += 2;
            }
            b't' => {
                out.push(b'\t');
                index += 2;
            }
            b'r' => {
                out.push(b'\r');
                index += 2;
            }
            b'b' => {
                out.push(8);
                index += 2;
            }
            b'f' => {
                out.push(12);
                index += 2;
            }
            b'v' => {
                out.push(11);
                index += 2;
            }
            b'\\' => {
                out.push(b'\\');
                index += 2;
            }
            b'"' => {
                out.push(b'"');
                index += 2;
            }
            b'0'..=b'7' => {
                let mut value = 0u32;
                let mut consumed = 0;
                while consumed < 3
                    && index + 1 + consumed < bytes.len()
                    && (b'0'..=b'7').contains(&bytes[index + 1 + consumed])
                {
                    value = value * 8 + u32::from(bytes[index + 1 + consumed] - b'0');
                    consumed += 1;
                }
                out.push((value & 0xff) as u8);
                index += 1 + consumed;
            }
            other => {
                out.push(other);
                index += 2;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unescapes_pam_prompts() {
        assert_eq!(
            c_unescape("PAM_PROMPT_ECHO_OFF Senha: "),
            "PAM_PROMPT_ECHO_OFF Senha: "
        );
        assert_eq!(c_unescape(r"linha1\nlinha2"), "linha1\nlinha2");
        assert_eq!(
            c_unescape(r#"aspas \"ok\" e barra \\"#),
            "aspas \"ok\" e barra \\"
        );
        assert_eq!(c_unescape(r"\101"), "A");
    }
}
