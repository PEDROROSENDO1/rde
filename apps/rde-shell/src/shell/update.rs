//! Verificação automática/manual de atualizações e tela preta de progresso.

use super::*;
use rde_platform::update::{self as update_platform, UpdateInfo, UpdateProgress, UpdateStage};

/// Intervalo entre verificações automáticas em segundo plano.
const AUTO_CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const UPDATE_CLOSE_DELAY: Duration = Duration::from_secs(4);

pub struct UpdateState {
    pub checking: bool,
    pub available: Option<UpdateInfo>,
    pub dismissed: Option<String>,
    pub installing: bool,
    pub shutdown_checking: bool,
    pub progress: Option<UpdateProgress>,
    pub last_check: Option<Instant>,
    pub close_at: Option<Instant>,
}

impl Default for UpdateState {
    fn default() -> Self {
        Self {
            checking: false,
            available: None,
            dismissed: None,
            installing: false,
            shutdown_checking: false,
            progress: None,
            last_check: None,
            close_at: None,
        }
    }
}

impl Shell {
    /// Adota uma atualização que já esteja rodando (ex.: iniciada pelo
    /// Settings antes de o shell abrir) para mostrar a tela preta.
    ///
    /// Um progresso que ficou "rodando" após um reboot/crash sem worker ativo
    /// é marcado como falho em vez de prender o shell na tela preta.
    pub(super) fn adopt_running_update(&mut self) {
        if let Some(failed) = update_platform::recover_stale_update() {
            self.update.progress = Some(failed);
            return;
        }
        let Some(progress) = update_platform::read_progress() else {
            return;
        };
        if !progress.stage.is_running() || !update_platform::update_is_running() {
            return;
        }
        rde_core::append_log(
            "shell",
            &format!(
                "adotando atualização em andamento no boot: {:?} ({}%)",
                progress.stage,
                progress.percent.unwrap_or(0)
            ),
        );
        self.update.installing = true;
        self.update.progress = Some(progress.clone());
        self.overlays.show(Overlay::Updating(progress));
        self.launcher.open = false;
    }

    /// Dispara uma verificação automática no boot (quando habilitada).
    pub(super) fn boot_update_check(&mut self) -> Option<Task<Message>> {
        if !self.config.update.auto_check || self.update.checking || self.update.installing {
            return None;
        }
        self.start_update_check()
    }

    fn start_update_check(&mut self) -> Option<Task<Message>> {
        if self.update.checking || self.update.installing {
            return None;
        }
        self.update.checking = true;
        self.update.last_check = Some(Instant::now());
        Some(Task::perform(
            async { update_platform::check_for_update() },
            Message::UpdateChecked,
        ))
    }

    fn show_update_failed(&mut self, error: impl Into<String>, shutdown_after: bool) {
        self.update.installing = false;
        self.update.shutdown_checking = false;
        self.update.close_at = None;
        let progress = UpdateProgress::failed(error, shutdown_after);
        self.update.progress = Some(progress.clone());
        self.overlays.show(Overlay::Updating(progress));
    }

    fn begin_install(&mut self, info: UpdateInfo, shutdown_after: bool) -> Task<Message> {
        if self.update.installing && !self.update.shutdown_checking {
            return Task::none();
        }
        self.update.dismissed = Some(info.dismiss_key());
        match update_platform::start_update_install(info, shutdown_after) {
            Ok(()) => {
                self.update.installing = true;
                self.update.shutdown_checking = false;
                self.update.available = None;
                self.update.close_at = None;
                let progress = update_platform::read_progress().unwrap_or_else(|| {
                    UpdateProgress::preparing("Iniciando atualização…", shutdown_after)
                });
                self.update.progress = Some(progress.clone());
                self.launcher.open = false;
                self.overlays.show(Overlay::Updating(progress));
            }
            Err(err) => {
                rde_core::append_log(
                    "shell",
                    &format!("não foi possível iniciar a instalação: {err}"),
                );
                self.show_update_failed(err, shutdown_after);
            }
        }
        Task::none()
    }

    fn apply_update_progress(&mut self, progress: UpdateProgress) {
        if progress.stage.is_running() {
            if self.update.progress.as_ref() == Some(&progress)
                && matches!(self.overlays.surface, Overlay::Updating(_))
            {
                return;
            }
            self.update.installing = true;
            self.update.shutdown_checking = false;
            self.update.available = None;
            self.update.close_at = None;
            self.update.progress = Some(progress.clone());
            self.launcher.open = false;
            if matches!(self.overlays.surface, Overlay::Updating(_)) {
                self.overlays.surface = Overlay::Updating(progress);
            } else {
                self.overlays.show(Overlay::Updating(progress));
            }
            return;
        }

        let involved = self.update.installing
            || matches!(self.overlays.surface, Overlay::Updating(_));
        if !involved {
            return;
        }
        let same = self.update.progress.as_ref().is_some_and(|current| {
            current.stage == progress.stage && current.updated_at == progress.updated_at
        });
        self.update.installing = false;
        self.update.progress = Some(progress.clone());
        if same && matches!(self.overlays.surface, Overlay::Updating(_)) {
            self.overlays.surface = Overlay::Updating(progress.clone());
        } else {
            self.overlays.show(Overlay::Updating(progress.clone()));
        }
        match progress.stage {
            UpdateStage::Done => {
                if progress.shutdown_after {
                    self.update.close_at = None;
                } else if self.update.close_at.is_none() {
                    self.update.close_at = Some(Instant::now() + UPDATE_CLOSE_DELAY);
                }
            }
            UpdateStage::Failed => {
                self.update.close_at = None;
            }
            _ => {}
        }
    }

    /// Handler do grupo `update`.
    pub(super) fn handle_update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::UpdateCheckNow => {
                rde_core::append_log("shell", "verificação manual de atualização solicitada");
                return self.start_update_check().unwrap_or_else(Task::none);
            }
            Message::UpdateCheckTick => {
                if !self.config.update.auto_check {
                    return Task::none();
                }
                let due = self
                    .update
                    .last_check
                    .map(|time| time.elapsed() >= AUTO_CHECK_INTERVAL)
                    .unwrap_or(true);
                if due {
                    return self.start_update_check().unwrap_or_else(Task::none);
                }
            }
            Message::UpdateChecked(result) => {
                self.update.checking = false;
                self.update.last_check = Some(Instant::now());
                match result {
                    Ok(info) if info.available => {
                        let dismiss_key = info.dismiss_key();
                        rde_core::append_log(
                            "shell",
                            &format!(
                                "atualização disponível: {}",
                                info.summary_lines().join(" | ")
                            ),
                        );
                        if self.update.installing
                            || self.update.dismissed.as_deref() == Some(dismiss_key.as_str())
                        {
                            return Task::none();
                        }
                        self.update.available = Some(info.clone());
                        self.overlays.show(Overlay::UpdatePrompt(info));
                        self.animations.start(Surface::Dialog);
                        self.launcher.open = false;
                    }
                    Ok(_) => {
                        self.update.available = None;
                        tracing::debug!("nenhuma atualização disponível");
                    }
                    Err(err) => {
                        tracing::warn!(%err, "falha ao verificar atualizações");
                        rde_core::append_log(
                            "shell",
                            &format!("falha ao verificar atualizações: {err}"),
                        );
                    }
                }
            }
            Message::UpdatePromptResponse(accept) => {
                let info = match &self.overlays.surface {
                    Overlay::UpdatePrompt(info) => Some(info.clone()),
                    _ => self.update.available.clone(),
                };
                if accept {
                    let Some(info) = info else {
                        return Task::none();
                    };
                    rde_core::append_log("shell", "usuário aceitou a atualização");
                    return self.begin_install(info, false);
                }
                if let Some(info) = &info {
                    self.update.dismissed = Some(info.dismiss_key());
                }
                self.update.available = None;
                if matches!(self.overlays.surface, Overlay::UpdatePrompt(_)) {
                    self.overlays.close();
                }
            }
            Message::UpdateStateFileChanged | Message::UpdateStateTick => {
                if self.update.shutdown_checking {
                    return Task::none();
                }
                if let Some(close_at) = self.update.close_at
                    && Instant::now() >= close_at
                {
                    self.update.close_at = None;
                    self.update.progress = None;
                    self.update.installing = false;
                    if matches!(self.overlays.surface, Overlay::Updating(_)) {
                        self.overlays.close();
                    }
                    return Task::none();
                }
                if let Some(failed) = update_platform::recover_stale_update() {
                    self.apply_update_progress(failed);
                    return Task::none();
                }
                if let Some(progress) = update_platform::read_progress() {
                    self.apply_update_progress(progress);
                }
            }
            Message::UpdateShutdownChecked(result) => {
                match result {
                    Ok(info) if info.available => {
                        return self.begin_install(info, true);
                    }
                    Ok(_) => {
                        self.update.shutdown_checking = false;
                        let progress =
                            UpdateProgress::done("Sistema já está atualizado.", true);
                        self.update.installing = false;
                        self.update.progress = Some(progress.clone());
                        self.update.close_at = None;
                        self.overlays.show(Overlay::Updating(progress));
                        let mut command = std::process::Command::new("systemctl");
                        command
                            .args(["--no-block", "poweroff"])
                            .stdin(std::process::Stdio::null())
                            .stdout(std::process::Stdio::null())
                            .stderr(std::process::Stdio::null());
                        if let Err(err) = rde_core::spawn_detached(command) {
                            self.show_update_failed(
                                format!("não foi possível desligar: {err}"),
                                true,
                            );
                        }
                    }
                    Err(err) => {
                        rde_core::append_log(
                            "shell",
                            &format!("falha ao verificar atualização antes de desligar: {err}"),
                        );
                        self.show_update_failed(
                            format!("não foi possível verificar atualizações: {err}"),
                            true,
                        );
                    }
                }
            }
            _ => {}
        }
        Task::none()
    }
}
