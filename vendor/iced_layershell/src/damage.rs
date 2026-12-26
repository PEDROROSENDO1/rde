//! Registro leve de superfícies que precisam ser redesenhadas.
//!
//! O `iced_layershell` original força um redraw de todas as superfícies a cada
//! mensagem da aplicação. No shell do RDE as superfícies de Launchpad e overlay
//! são persistentes (e frequentemente transparentes/fechadas), então redesenhar
//! todas a cada tick/animação custa GPU e CPU sem necessidade.
//!
//! Quando o modo de dano é habilitado (`enable()`), a aplicação marca as
//! superfícies afetadas durante `update`; o despacho do runtime só reconstrói e
//! pede refresh para essas superfícies. Sem `enable()`, o comportamento antigo
//! (redesenhar tudo) é preservado para os demais usuários do crate.

use iced_core::window::Id;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

static ENABLED: AtomicBool = AtomicBool::new(false);
static ALL: AtomicBool = AtomicBool::new(false);

fn dirty_set() -> &'static Mutex<HashSet<Id>> {
    static SET: OnceLock<Mutex<HashSet<Id>>> = OnceLock::new();
    SET.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Ativa o despacho por dano. Chamar uma vez no boot da aplicação.
pub fn enable() {
    ENABLED.store(true, Ordering::Relaxed);
}

pub fn is_enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Marca uma superfície para reconstrução/redraw no próximo despacho.
pub fn mark_dirty(id: Id) {
    if !is_enabled() {
        return;
    }
    if let Ok(mut set) = dirty_set().lock() {
        set.insert(id);
    }
}

/// Marca todas as superfícies conhecidas para redraw (ex.: troca de tema).
pub fn mark_all() {
    if !is_enabled() {
        return;
    }
    ALL.store(true, Ordering::Relaxed);
}

/// Dano coletado a ser consumido pelo despacho do runtime.
pub enum Damage {
    /// Redesenhar todas as superfícies (modo desabilitado ou `mark_all`).
    All,
    /// Apenas as superfícies listadas.
    Only(HashSet<Id>),
}

pub fn take() -> Damage {
    if !is_enabled() || ALL.swap(false, Ordering::Relaxed) {
        if let Ok(mut set) = dirty_set().lock() {
            set.clear();
        }
        return Damage::All;
    }
    let set = dirty_set()
        .lock()
        .map(|mut set| std::mem::take(&mut *set))
        .unwrap_or_default();
    Damage::Only(set)
}
