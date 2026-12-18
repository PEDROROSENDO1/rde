//! Uma leitura combinada do estado do compositor (janelas, monitores e
//! workspace ativo).
//!
//! A reconciliação periódica do shell precisa dos três de uma vez: janelas para
//! saber o que está aberto/focado, monitores para a geometria da dock e
//! workspaces para ignorar janelas de outros workspaces no auto-hide.

use crate::outputs::{self, Output};
use crate::windows::{self, WindowInfo};
use crate::workspaces;

#[derive(Debug, Clone, Default)]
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
