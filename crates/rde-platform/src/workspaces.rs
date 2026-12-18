//! Workspaces do compositor `pila` via IPC (`pila msg`).

use serde::Deserialize;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    pub index: u32,
    pub active: bool,
    pub windows: u32,
}

#[derive(Debug, Deserialize)]
struct Payload {
    #[serde(default)]
    workspaces: Vec<RawWorkspace>,
}

#[derive(Debug, Deserialize)]
struct RawWorkspace {
    index: u32,
    #[serde(default)]
    active: bool,
    #[serde(default)]
    windows: u32,
}

/// Lista os workspaces conhecidos pelo compositor.
pub fn list() -> Option<Vec<Workspace>> {
    let output = Command::new("pila")
        .args(["msg", "--json", "workspaces"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }

    let payload: Payload = serde_json::from_slice(&output.stdout).ok()?;
    Some(
        payload
            .workspaces
            .into_iter()
            .map(|workspace| Workspace {
                index: workspace.index,
                active: workspace.active,
                windows: workspace.windows,
            })
            .collect(),
    )
}

/// Troca para o workspace com o índice informado e devolve o estado novo.
pub fn switch(index: u32) -> Option<Vec<Workspace>> {
    let status = Command::new("pila")
        .args(["msg", "action", "workspace", &index.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()?;
    if !status.success() {
        return None;
    }
    list()
}

#[cfg(test)]
mod tests {
    use super::{Payload, Workspace};

    #[test]
    fn parses_workspace_payload() {
        let json = br#"{"ok":true,"protocol":2,"workspaces":[
            {"active":false,"index":1,"windows":3},
            {"active":true,"index":2,"windows":1}
        ]}"#;
        let payload: Payload = serde_json::from_slice(json).unwrap();
        assert_eq!(payload.workspaces.len(), 2);
        assert_eq!(payload.workspaces[1].index, 2);
        assert!(payload.workspaces[1].active);
    }

    #[test]
    fn workspace_fields_are_plain_data() {
        let workspace = Workspace {
            index: 3,
            active: true,
            windows: 0,
        };
        assert_eq!(workspace.index, 3);
        assert!(workspace.active);
    }
}
