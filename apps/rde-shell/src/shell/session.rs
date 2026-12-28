//! Sessão: inatividade (escurecer/bloquear) e estado do bloqueador nativo.

use super::*;
use futures::channel::mpsc::UnboundedReceiver;
use futures::StreamExt;
use rde_platform::idle::{IdleEvent, IdleHandle, IdleTimeouts};
use std::sync::{Mutex, OnceLock};

static IDLE_RX: OnceLock<Mutex<Option<UnboundedReceiver<IdleEvent>>>> = OnceLock::new();

pub(super) fn register_idle_receiver(receiver: UnboundedReceiver<IdleEvent>) {
    let _ = IDLE_RX.set(Mutex::new(Some(receiver)));
}

/// Assinatura que entrega os eventos de inatividade do compositor ao shell.
pub(super) fn idle_watch() -> Subscription<Message> {
    Subscription::run(watch_idle)
}

fn watch_idle() -> impl futures::Stream<Item = Message> {
    let receiver = IDLE_RX
        .get()
        .and_then(|lock| lock.lock().ok().and_then(|mut guard| guard.take()));
    futures::stream::unfold(receiver, |state| async move {
        let mut receiver = state?;
        receiver
            .next()
            .await
            .map(|event| (Message::IdleEvent(event), Some(receiver)))
    })
}

pub struct SessionState {
    idle: IdleHandle,
    /// A tela está escurecida pelo overlay de inatividade.
    pub dimmed: bool,
    /// Sessão bloqueada pelo `rde-lock`.
    pub locked: bool,
    /// Bloqueio solicitado, aguardando o `rde-lock` gravar o estado.
    pub lock_pending: bool,
}

impl SessionState {
    pub(super) fn new(idle: IdleHandle) -> Self {
        Self {
            idle,
            dimmed: false,
            locked: rde_platform::lock::is_locked(),
            lock_pending: false,
        }
    }
}

impl Shell {
    pub(super) fn sync_screen_timeouts(&mut self) {
        let timeouts = IdleTimeouts::from_secs(
            self.config.screen.dim_after_secs,
            self.config.screen.lock_after_secs,
        );
        if self.config.screen.dim_after_secs == 0 {
            self.session.dimmed = false;
        }
        self.session.idle.set_timeouts(timeouts);
    }

    /// Bloqueia a sessão imediatamente (ação manual do menu de energia).
    pub(super) fn lock_now(&mut self) {
        if self.session.locked || self.session.lock_pending {
            return;
        }
        self.session.dimmed = false;
        if rde_platform::lock::is_locked() {
            self.session.locked = true;
            return;
        }
        self.session.lock_pending = true;
        match rde_platform::lock::spawn_lock_detached() {
            Ok(()) => tracing::info!("bloqueio de sessão solicitado"),
            Err(err) => {
                self.session.lock_pending = false;
                tracing::warn!(%err, "não foi possível bloquear a sessão");
            }
        }
    }

    fn handle_idle_event(&mut self, event: IdleEvent) {
        match event {
            IdleEvent::DimReached => {
                if !self.session.locked && !self.session.lock_pending && !self.session.dimmed {
                    self.session.dimmed = true;
                    tracing::debug!("inatividade: escurecendo a tela");
                }
            }
            IdleEvent::LockReached => {
                if self.session.locked || self.session.lock_pending {
                    return;
                }
                self.session.dimmed = false;
                if rde_platform::lock::is_locked() {
                    self.session.locked = true;
                    return;
                }
                self.session.lock_pending = true;
                match rde_platform::lock::spawn_lock_detached() {
                    Ok(()) => tracing::info!("inatividade: bloqueando a sessão"),
                    Err(err) => {
                        self.session.lock_pending = false;
                        tracing::warn!(%err, "não foi possível bloquear a sessão por inatividade");
                    }
                }
            }
            IdleEvent::Resumed => {
                if self.session.dimmed {
                    tracing::debug!("atividade detectada: restaurando a tela");
                }
                self.session.dimmed = false;
            }
            IdleEvent::Unavailable => {}
        }
    }

    pub(super) fn handle_session(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::IdleEvent(event) => {
                self.handle_idle_event(event);
                Task::none()
            }
            Message::LockStateChanged => {
                let locked = rde_platform::lock::is_locked();
                let was_locked = self.session.locked;
                self.session.locked = locked;
                self.session.lock_pending = false;
                self.session.dimmed = false;
                if was_locked && !locked {
                    tracing::info!("sessão desbloqueada; reiniciando temporizadores de inatividade");
                    self.session.idle.reset();
                } else if !was_locked && locked {
                    tracing::info!("sessão bloqueada; temporizadores pausados");
                }
                Task::none()
            }
            _ => Task::none(),
        }
    }
}
