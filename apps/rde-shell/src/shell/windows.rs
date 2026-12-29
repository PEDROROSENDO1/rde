//! Componente extraído de `shell/mod.rs`.

use super::*;

impl Shell {
    /// Minimiza ou fecha a janela focada, usando o ID informado pelo
    /// compositor (mais preciso que agir sobre "a janela focada" no momento da
    /// chamada, já que o clique na barra pode roubar o foco).
    pub(super) fn window_action(&mut self, close: bool) {
        let Some(window_id) = self.apps.focused_window.clone() else {
            return;
        };
        let ok = if close {
            system::windows::close(&window_id)
        } else {
            system::windows::minimize(&window_id)
        };
        tracing::info!(window = %window_id, close, ok, "ação de janela");
    }

    pub(super) fn apply_windows_snapshot(
        &mut self,
        windows: Option<Vec<system::windows::WindowInfo>>,
    ) {
        self.apps.windows_polling = false;
        let has_windows = windows.is_some();
        if let Some(windows) = windows {
            self.apps.last_windows = windows;
        }
        self.reconcile_launches(has_windows);
    }

    /// Resolve apps em lançamento cuja janela apareceu, cujo processo morreu
    /// ou cujo tempo limite expirou. `has_windows` distingue um snapshot real
    /// de uma simples varredura de timeout.
    pub(super) fn reconcile_launches(&mut self, has_windows: bool) {
        if self.apps.launching.is_empty() {
            return;
        }

        let now = Instant::now();
        // Com IPC do compositor usamos o limite do PenguinDE (6 s); sem ela,
        // um timeout curto evita um pulo eterno.
        let timeout = if has_windows { 6.0 } else { 3.0 };
        let mut finished = Vec::new();
        let mut launching = std::mem::take(&mut self.apps.launching);
        let windows = &self.apps.last_windows;

        launching.retain(|id, launch| {
            if now.duration_since(launch.started).as_secs_f32() >= timeout {
                finished.push(id.clone());
                return false;
            }
            match has_windows {
                true => {
                    let appeared = windows.iter().any(|window| {
                        !launch.known_ids.contains(&window.id)
                            && system::windows::match_score(
                                window,
                                &system::windows::AppIdentity {
                                    id: "",
                                    program: &launch.program,
                                    name: &launch.name,
                                    wm_class: "",
                                },
                            ) > 0
                    });
                    if appeared {
                        return false;
                    }
                    // O app foi fechado antes de a janela aparecer (ou de o
                    // compositor listá-la): o processo já morreu, então some
                    // da dock agora em vez de esperar o timeout.
                    if launch
                        .pid
                        .is_some_and(|pid| !system::process::is_alive(pid))
                    {
                        finished.push(id.clone());
                        return false;
                    }
                    true
                }
                // Sem compositor: sem janela para comparar, o PID é o único
                // sinal de que o app ainda está vivo.
                false => {
                    if launch
                        .pid
                        .is_some_and(|pid| !system::process::is_alive(pid))
                    {
                        finished.push(id.clone());
                        false
                    } else {
                        true
                    }
                }
            }
        });

        self.apps.launching = launching;
        if finished.is_empty() {
            return;
        }

        for id in &finished {
            self.apps.running.remove(id);
        }
        if self
            .apps
            .focused_app
            .as_ref()
            .is_some_and(|id| !self.apps.running.contains(id))
        {
            self.apps.focused_app = None;
            self.apps.focused_window = None;
        }
        self.rebuild_dock();
    }

    /// Ajusta o intervalo do driver de animação à taxa do monitor focado
    /// (`output.refresh` em mHz), com fallback para 60 Hz e limites seguros.
    pub(super) fn update_frame_interval(&mut self) {
        let refresh = self
            .dock
            .last_outputs
            .iter()
            .find(|output| output.focused)
            .or_else(|| self.dock.last_outputs.first())
            .and_then(|output| output.refresh);
        let interval = refresh
            .filter(|mhz| *mhz >= 1000)
            .map(|mhz| Duration::from_secs_f64(1000.0 / f64::from(mhz)))
            .unwrap_or_else(|| Duration::from_secs_f64(1.0 / 60.0))
            .clamp(Duration::from_millis(6), Duration::from_millis(20));
        self.frame_interval = interval;
    }

    /// Aplica um estado completo do compositor vindo do stream de eventos (ou
    /// do snapshot de fallback).
    pub(super) fn apply_compositor_state(&mut self, state: system::session::CompositorState) {
        self.dock.last_outputs = state.outputs;
        self.dock.active_workspace = state.active_workspace;
        self.update_frame_interval();
        self.apply_windows_snapshot(Some(state.windows));
        let windows = std::mem::take(&mut self.apps.last_windows);
        self.reconcile_running(&windows);
        self.apps.last_windows = windows;
        // A geometria das janelas pode mudar sem trocar o foco.
        self.update_dock_autohide();
        self.sync_dock_reveal();
    }

    /// Sincroniza `running`/`focused_app` com as janelas reais do compositor.
    ///
    /// Só roda quando o `pila` respondeu (`Some`); se ele não existe ou falhou,
    /// mantemos o estado atual para não apagar indicadores indevidamente.
    pub(super) fn reconcile_running(&mut self, windows: &[system::windows::WindowInfo]) {
        // Identidades do catálogo já normalizadas em `catalog_identities`;
        // apps fora do catálogo (fallbacks como rde-files) ganham uma
        // identidade própria para a HeaderBar acompanhar a janela certa.
        let fallback: Vec<identity::AppIdentity> = self
            .apps
            .running
            .iter()
            .filter(|id| self.apps.catalog.find(id).is_none())
            .map(|id| identity::AppIdentity::from_id(id))
            .collect();

        let mut running = HashSet::new();
        let mut focused_window = None;
        let mut observed_focus: Option<String> = None;

        // Cada janela é reivindicada por no máximo um app: o de maior
        // pontuação. Antes, foot e foot-server (mesmo executável) apareciam
        // como dois terminais abertos para uma única janela.
        for window in windows {
            let mut best: Option<(u16, &identity::AppIdentity)> = None;
            for identity in self.apps.catalog_identities.iter().chain(fallback.iter()) {
                let score = identity.score(window);
                if score > 0 && best.is_none_or(|(best_score, _)| score > best_score) {
                    best = Some((score, identity));
                }
            }
            if let Some((_, identity)) = best {
                let id = identity.id.clone();
                if window.focused {
                    observed_focus = Some(id.clone());
                }
                running.insert(id);
            }
            if window.focused {
                focused_window = Some(window.id.clone());
            }
        }

        // Um app recém-lançado pode ainda não ter criado a janela, mas só
        // continua "aberto" enquanto o processo estiver vivo.
        self.apps
            .launching
            .retain(|_, launch| launch.pid.is_none_or(system::process::is_alive));
        running.extend(self.apps.launching.keys().cloned());

        // IDs fora do catálogo (fallbacks como rde-files/rde-settings) só
        // continuam "abertos" se houver uma janela com esse ID; assim não
        // ficam presos na dock para sempre.
        for id in &self.apps.running {
            if self.apps.catalog.find(id).is_some() || running.contains(id) {
                continue;
            }
            let has_window = windows.iter().any(|window| {
                system::windows::match_score(
                    window,
                    &system::windows::AppIdentity {
                        id,
                        program: "",
                        name: "",
                        wm_class: "",
                    },
                ) > 0
            });
            if has_window {
                running.insert(id.clone());
            }
        }

        let running_changed = running != self.apps.running;
        if running_changed {
            self.apps.running = running;
        }

        // O compositor informa no máximo uma janela focada. Quando o shell
        // ganha foco (ao abrir um menu), nenhuma janela fica focada; nesse
        // caso mantemos o app atual se ele ainda estiver aberto.
        let mut focus_changed = false;
        if let Some(id) = observed_focus {
            if self.apps.focused_app.as_deref() != Some(id.as_str()) {
                self.apps.focused_app = Some(id);
                focus_changed = true;
            }
            if focused_window.is_some() {
                self.apps.focused_window = focused_window;
            }
        } else if self
            .apps
            .focused_app
            .as_ref()
            .is_some_and(|id| !self.apps.running.contains(id))
        {
            self.apps.focused_app = None;
            self.apps.focused_window = None;
            focus_changed = true;
        }

        if running_changed || focus_changed {
            self.rebuild_dock();
        }
    }
}

impl Shell {
    /// Handler do grupo `windows`: recebe apenas as mensagens roteadas por
    /// [`Message::group`](crate::ui::Message::group).
    pub(super) fn handle_windows(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::WindowClosed(id) => {
                let kind = self.layer.windows.remove(&id);
                if matches!(kind, Some(WindowKind::Dock)) {
                    self.dock.io_ready = false;
                    self.dock.input_full = true;
                    self.layer.applied_dock_blur = None;
                }
                if self.layer.overlay_window == Some(id) {
                    self.layer.overlay_window = None;
                    self.layer.overlay_input = OverlayInput::None;
                    self.layer.overlay_keyboard = None;
                }
                if self.layer.launcher_window == Some(id) {
                    self.layer.launcher_window = None;
                    self.layer.launcher_input = false;
                    self.layer.applied_launcher_blur = None;
                }
                if self.layer.update_window == Some(id) {
                    self.layer.update_window = None;
                    self.layer.update_active = false;
                }
            }
            Message::WindowsTick => {
                if !self.apps.windows_reconciling {
                    self.apps.windows_reconciling = true;
                    return Task::perform(
                        async { system::session::snapshot() },
                        Message::WindowsReconciled,
                    );
                }
            }
            Message::WindowsSnapshot(windows) => self.apply_windows_snapshot(windows),
            Message::CompositorEvent(Some(state)) => {
                self.apps.compositor_live = true;
                self.apply_compositor_state(state);
            }
            Message::CompositorEvent(None) => {
                // O stream terminou (pila ausente/antigo): o tick de fallback
                // volta a reconciliar a cada 5 s.
                self.apps.compositor_live = false;
            }
            Message::WindowsReconciled(state) => {
                self.apps.windows_reconciling = false;
                if let Some(state) = state {
                    self.apply_compositor_state(state);
                }
            }
            _ => {}
        }
        Task::none()
    }
}
