//! Janelas via IPC do compositor `pila`.
//!
//! Usado somente para saber quando um app recém-lançado realmente abriu uma
//! janela — assim o "pulo" da dock para no momento certo, como no PenguinDE.
//! Se o `pila` não estiver disponível, o shell cai para um timeout curto.

use serde::Deserialize;
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_millis(1500);
const POLL: Duration = Duration::from_millis(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub id: String,
    pub app_id: String,
    pub title: String,
    /// O compositor mantém no máximo uma janela focada; a HeaderBar usa isso
    /// para trocar o nome do app e o menu de contexto sem polling extra.
    pub focused: bool,
    /// Retângulo lógico da janela no output (`x`, `y`, `width`, `height`).
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub minimized: bool,
    pub maximized: bool,
    pub fullscreen: bool,
    /// Workspace da janela (`None` se o compositor não informou).
    pub workspace: Option<u32>,
    pub all_workspaces: bool,
    /// Nome do output onde a janela está, quando informado.
    pub output: Option<String>,
    /// Cópias em minúsculas calculadas uma vez por snapshot. O reconciliação
    /// compara cada app contra todas as janelas, então não pode alocar aqui.
    app_id_lower: String,
    title_lower: String,
}

impl WindowInfo {
    pub fn new(id: impl Into<String>, app_id: impl Into<String>, title: impl Into<String>) -> Self {
        let app_id = app_id.into();
        let title = title.into();
        Self {
            id: id.into(),
            app_id_lower: app_id.to_lowercase(),
            title_lower: title.to_lowercase(),
            app_id,
            title,
            focused: false,
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            minimized: false,
            maximized: false,
            fullscreen: false,
            workspace: None,
            all_workspaces: false,
            output: None,
        }
    }

    pub fn with_focus(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }
}

#[derive(Debug, Deserialize)]
struct Payload {
    #[serde(default)]
    windows: Vec<RawWindow>,
}

#[derive(Debug, Deserialize)]
struct RawWindow {
    #[serde(default)]
    id: String,
    #[serde(default)]
    app_id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    focused: bool,
    #[serde(default)]
    x: i32,
    #[serde(default)]
    y: i32,
    #[serde(default)]
    width: i32,
    #[serde(default)]
    height: i32,
    #[serde(default)]
    minimized: bool,
    #[serde(default)]
    maximized: bool,
    #[serde(default)]
    fullscreen: bool,
    #[serde(default)]
    workspace: Option<u32>,
    #[serde(default)]
    all_workspaces: bool,
    #[serde(default)]
    output: Option<String>,
}

/// Lista as janelas atuais. `None` quando o compositor não respondeu.
///
/// A consulta tem timeout: se o `pila` travar, o processo é morto e o shell
/// volta ao fallback em vez de deixar a dock presa no estado "abrindo".
pub fn list() -> Option<Vec<WindowInfo>> {
    let started = Instant::now();
    let mut child = Command::new("pila")
        .args(["msg", "--json", "windows"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;

    let stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.take(u64::MAX).read_to_end(&mut bytes).ok()?;
        Some(bytes)
    });

    let deadline = Instant::now() + TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let bytes = reader.join().ok()??;
                let windows = status.success().then(|| parse(&bytes)).flatten();
                tracing::debug!(
                    elapsed = ?started.elapsed(),
                    windows = windows.as_ref().map_or(0, Vec::len),
                    "janelas consultadas"
                );
                return windows;
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(POLL),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                tracing::debug!("pila não respondeu a tempo");
                return None;
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                tracing::debug!(%err, "falha ao aguardar o pila");
                return None;
            }
        }
    }
}

fn parse(bytes: &[u8]) -> Option<Vec<WindowInfo>> {
    let payload: Payload = serde_json::from_slice(bytes).ok()?;
    Some(
        payload
            .windows
            .into_iter()
            .filter(|window| !window.id.is_empty())
            .map(|window| {
                let mut info = WindowInfo::new(window.id, window.app_id, window.title)
                    .with_focus(window.focused);
                info.x = window.x;
                info.y = window.y;
                info.width = window.width;
                info.height = window.height;
                info.minimized = window.minimized;
                info.maximized = window.maximized;
                info.fullscreen = window.fullscreen;
                info.workspace = window.workspace;
                info.all_workspaces = window.all_workspaces;
                info.output = window.output;
                info
            })
            .collect(),
    )
}

/// Executa um request do `pila` com um argumento (id/ação), sem bloquear a UI
/// além do handshake do IPC.
fn pila_msg(request: &str, argument: &str) -> bool {
    Command::new("pila")
        .args(["msg", request, argument])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Executa uma ação global do compositor (ex.: `workspace 2`).
pub fn action(name: &str) -> bool {
    Command::new("pila")
        .args(["msg", "action", name])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Foca a janela pelo ID.
pub fn focus(id: &str) -> bool {
    pila_msg("focus", id)
}

/// Minimiza a janela pelo ID (focar de novo a restaura).
pub fn minimize(id: &str) -> bool {
    pila_msg("minimize", id)
}

/// Pede para a janela fechar (mais preciso que agir sobre a janela focada).
pub fn close(id: &str) -> bool {
    pila_msg("close", id)
}

/// Identidade comparável de um aplicativo do catálogo.
///
/// `program` e `name` devem estar em minúsculas; os chamadores pré-calculam
/// esses valores uma vez por app para evitar alocações no loop de janelas.
#[derive(Debug, Clone, Copy)]
pub struct AppIdentity<'a> {
    /// ID canônico do `.desktop` (ex.: `org.telegram.desktop`).
    pub id: &'a str,
    /// Executável de `Exec=` (ex.: `Telegram` → `telegram`).
    pub program: &'a str,
    /// `Name=` do `.desktop`, em minúsculas.
    pub name: &'a str,
    /// `StartupWMClass=` do `.desktop`, quando informado.
    pub wm_class: &'a str,
}

/// Último segmento de um ID namespaced (`org.telegram.desktop` → `desktop`).
/// Segmentos genéricos são ignorados para não casar tudo com tudo.
fn last_segment(value: &str) -> Option<&str> {
    let segment = value.rsplit('.').next()?;
    let generic = [
        "desktop",
        "application",
        "app",
        "client",
        "server",
        "flatpak",
        "bin",
    ];
    (segment.len() >= 3 && !generic.contains(&segment.to_ascii_lowercase().as_str()))
        .then_some(segment)
}

fn segments_match(left: &str, right: &str) -> bool {
    match (last_segment(left), last_segment(right)) {
        (Some(left), Some(right)) => left.eq_ignore_ascii_case(right),
        _ => false,
    }
}

/// Pontuação de quão bem uma janela corresponde a um app do catálogo.
///
/// Comparações de ID/executável/`StartupWMClass` têm prioridade; o título é
/// apenas um último recurso (e vale pouco), para que uma janela de terminal
/// intitulada "firefox" não marque o Firefox como aberto. Zero significa que a
/// janela não pertence ao app.
pub fn match_score(window: &WindowInfo, app: &AppIdentity<'_>) -> u16 {
    let app_id = window.app_id_lower.trim();
    let title = window.title_lower.trim();

    if !app_id.is_empty() {
        let exact = [(app.id, 100u16), (app.program, 95), (app.wm_class, 90)];
        for (candidate, score) in exact {
            let candidate = candidate.trim();
            if !candidate.is_empty() && app_id.eq_ignore_ascii_case(candidate) {
                return score;
            }
        }

        let namespaced = [(app.id, 80u16), (app.program, 75), (app.wm_class, 70)];
        for (candidate, score) in namespaced {
            let candidate = candidate.trim();
            if !candidate.is_empty() && segments_match(app_id, candidate) {
                return score;
            }
        }
    }

    if !title.is_empty() {
        if app.name.len() >= 4 && title.contains(app.name) {
            return 40;
        }
        if app.program.len() >= 4 && title.contains(app.program) {
            return 30;
        }
    }

    0
}

#[cfg(test)]
mod tests {
    use super::{AppIdentity, match_score, parse};

    #[test]
    fn parses_pila_windows_payload() {
        let json = br#"{"ok":true,"protocol":2,"windows":[
            {"id":"abc","app_id":"foot","title":"pingo@archlinux: ~","focused":true},
            {"id":"","app_id":"ignored","title":"sem id"}
        ]}"#;
        let windows = parse(json).unwrap();
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].app_id, "foot");
        assert!(windows[0].focused);
    }

    #[test]
    fn prioritizes_app_id_over_title() {
        let window =
            super::WindowInfo::new("1", "org.mozilla.firefox", "OpenCode — Mozilla Firefox");
        let firefox = AppIdentity {
            id: "firefox",
            program: "firefox",
            name: "firefox",
            wm_class: "",
        };
        assert!(match_score(&window, &firefox) > 0);

        let terminal = AppIdentity {
            id: "foot",
            program: "foot",
            name: "terminal",
            wm_class: "",
        };
        assert_eq!(match_score(&window, &terminal), 0);
    }

    #[test]
    fn foot_server_does_not_claim_foot_windows() {
        let window = super::WindowInfo::new("2", "foot", "pingo@archlinux: ~");
        let foot = AppIdentity {
            id: "foot",
            program: "foot",
            name: "foot",
            wm_class: "",
        };
        let server = AppIdentity {
            id: "foot-server",
            program: "foot",
            name: "foot server",
            wm_class: "",
        };
        assert_eq!(match_score(&window, &foot), 100);
        // O servidor casa apenas pelo executável (95), perdendo para o app
        // principal na disputa pela mesma janela.
        assert_eq!(match_score(&window, &server), 95);
    }

    #[test]
    fn does_not_match_substrings_of_the_program() {
        let window = super::WindowInfo::new("3", "foot", "pingo@archlinux: ~");
        let client = AppIdentity {
            id: "footclient",
            program: "footclient",
            name: "foot client",
            wm_class: "",
        };
        assert_eq!(match_score(&window, &client), 0);
    }

    #[test]
    fn precomputes_lowercase_for_matching() {
        let window =
            super::WindowInfo::new("4", "Org.Mozilla.Firefox", "OpenCode — Mozilla Firefox");
        let identity = AppIdentity {
            id: "org.mozilla.firefox",
            program: "firefox",
            name: "firefox",
            wm_class: "",
        };
        assert_eq!(match_score(&window, &identity), 100);
    }
}
