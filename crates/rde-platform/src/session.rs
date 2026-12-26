//! Estado do compositor (janelas, monitores e workspace ativo).
//!
//! O shell precisa dos três de uma vez: janelas para saber o que está
//! aberto/focado, monitores para a geometria/taxa de atualização da dock e
//! workspaces para ignorar janelas de outros workspaces no auto-hide.
//!
//! Em operação normal consumimos `pila msg --json subscribe` (event-driven);
//! `snapshot()` permanece como leitura pontual/fallback quando o stream não
//! está disponível.

use crate::outputs::{self, Output};
use crate::windows::{self, WindowInfo};
use crate::workspaces;
use futures::Stream;
use futures::channel::mpsc;
use serde::Deserialize;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Tempo de silêncio para agrupar os eventos parciais (windows/outputs/
/// workspaces) que o `pila` emite em sequência para uma mesma mudança.
const COALESCE: Duration = Duration::from_millis(14);
/// Teto para não atrasar atualizações quando o compositor emite eventos
/// contínuos (ex.: arrastar/redimensionar uma janela).
const COALESCE_MAX: Duration = Duration::from_millis(60);

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CompositorState {
    pub windows: Vec<WindowInfo>,
    pub outputs: Vec<Output>,
    pub active_workspace: Option<u32>,
}

/// Lê janelas, monitores e workspace ativo. `None` quando o compositor não
/// respondeu (sem `pila`, o shell mantém o estado atual).
pub fn snapshot() -> Option<CompositorState> {
    let windows = windows::list()?;
    let outputs = outputs::list().unwrap_or_default();
    let active_workspace = workspaces::list()
        .and_then(|list| list.into_iter().find(|workspace| workspace.active))
        .map(|workspace| workspace.index);

    Some(CompositorState {
        windows,
        outputs,
        active_workspace,
    })
}

#[derive(Debug, Deserialize)]
struct SubscribeEvent {
    #[serde(default)]
    event: String,
    #[serde(default)]
    windows: Option<Vec<windows::RawWindow>>,
    #[serde(default)]
    outputs: Option<Vec<outputs::RawOutput>>,
    #[serde(default)]
    workspaces: Option<Vec<workspaces::RawWorkspace>>,
}

fn apply_event(state: &mut CompositorState, event: SubscribeEvent) -> bool {
    match event.event.as_str() {
        "windows" => {
            if let Some(list) = event.windows {
                state.windows = list.into_iter().filter_map(windows::from_raw).collect();
                return true;
            }
        }
        "outputs" => {
            if let Some(list) = event.outputs {
                state.outputs = list.into_iter().filter_map(outputs::from_raw).collect();
                return true;
            }
        }
        "workspaces" => {
            if let Some(list) = event.workspaces {
                state.active_workspace = list
                    .into_iter()
                    .map(workspaces::from_raw)
                    .find(|workspace| workspace.active)
                    .map(|workspace| workspace.index);
                return true;
            }
        }
        _ => {}
    }
    false
}

/// Stream de mudanças do compositor via `pila msg --json subscribe`.
///
/// Emite `Some(estado)` a cada mudança coalescida; emite `None` uma única vez
/// e encerra se o `pila` não existir ou o processo terminar, permitindo ao
/// shell voltar ao fallback de polling lento.
pub fn subscribe() -> impl Stream<Item = Option<CompositorState>> + use<> {
    let (sender, receiver) = mpsc::unbounded();
    let spawned = std::thread::Builder::new()
        .name("rde-compositor".to_string())
        .spawn(move || {
            stream_events(sender);
        });
    if let Err(err) = spawned {
        tracing::warn!(%err, "não foi possível iniciar o stream do compositor");
    }
    receiver
}

fn stream_events(sender: mpsc::UnboundedSender<Option<CompositorState>>) {
    let mut child = match Command::new("pila")
        .args([
            "msg",
            "--json",
            "subscribe",
            "windows",
            "outputs",
            "workspaces",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(err) => {
            tracing::debug!(%err, "pila subscribe indisponível");
            let _ = sender.unbounded_send(None);
            return;
        }
    };

    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        let _ = sender.unbounded_send(None);
        return;
    };

    let (event_tx, event_rx) = std::sync::mpsc::channel::<SubscribeEvent>();
    let reader = std::thread::Builder::new()
        .name("rde-compositor-reader".to_string())
        .spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                let Ok(line) = line else { break };
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                match serde_json::from_str::<SubscribeEvent>(line) {
                    Ok(event) => {
                        if event_tx.send(event).is_err() {
                            break;
                        }
                    }
                    Err(err) => tracing::debug!(%err, "evento inválido do pila"),
                }
            }
        });

    let mut state = CompositorState::default();
    loop {
        let first = match event_rx.recv_timeout(Duration::from_secs(1)) {
            Ok(event) => event,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if sender.is_closed() {
                    break;
                }
                continue;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        };

        let mut changed = apply_event(&mut state, first);
        // Coalesce a rajada inicial/parcial de eventos em uma única emissão,
        // com teto para não ficar adiando enquanto o compositor estiver ativo.
        let started = Instant::now();
        while started.elapsed() < COALESCE_MAX {
            match event_rx.recv_timeout(COALESCE) {
                Ok(next) => changed |= apply_event(&mut state, next),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => break,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        if !changed {
            continue;
        }
        if sender.unbounded_send(Some(state.clone())).is_err() {
            break;
        }
    }

    let _ = child.kill();
    let _ = child.wait();
    if let Ok(handle) = reader {
        let _ = handle.join();
    }
    let _ = sender.unbounded_send(None);
}

#[cfg(test)]
mod tests {
    use super::{CompositorState, SubscribeEvent, apply_event};

    #[test]
    fn applies_partial_subscribe_events() {
        let mut state = CompositorState::default();

        let windows: SubscribeEvent = serde_json::from_str(
            r#"{"event":"windows","windows":[{"id":"w1","app_id":"foot","title":"shell","focused":true}]}"#,
        )
        .unwrap();
        assert!(apply_event(&mut state, windows));
        assert_eq!(state.windows.len(), 1);
        assert_eq!(state.windows[0].id, "w1");

        let outputs: SubscribeEvent = serde_json::from_str(
            r#"{"event":"outputs","outputs":[{"focused":true,"height":1080,"name":"HDMI-A-1","width":1920,"x":0,"y":0,"refresh":60000}]}"#,
        )
        .unwrap();
        assert!(apply_event(&mut state, outputs));
        assert_eq!(state.outputs.len(), 1);
        assert_eq!(state.outputs[0].refresh, Some(60_000));

        let workspaces: SubscribeEvent = serde_json::from_str(
            r#"{"event":"workspaces","workspaces":[{"active":false,"index":1,"windows":1},{"active":true,"index":2,"windows":0}]}"#,
        )
        .unwrap();
        assert!(apply_event(&mut state, workspaces));
        assert_eq!(state.active_workspace, Some(2));
    }

    #[test]
    fn ignores_unknown_events() {
        let mut state = CompositorState::default();
        let event: SubscribeEvent = serde_json::from_str(r#"{"event":"desconhecido"}"#).unwrap();
        assert!(!apply_event(&mut state, event));
    }
}
