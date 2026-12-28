//! Máquina de estados dos painéis sobrepostos à barra/desktop.
//!
//! Em vez de vários booleans independentes (`control_center_open`,
//! `power_menu_open`, ...), apenas uma superfície pode estar aberta por vez.

use super::*;
use crate::ui::PowerAction;
use crate::ui::{CaptureDialogMode, DockMenuState, InfoPage, MenuBar};
use rde_platform::update::{UpdateInfo, UpdateProgress};
use std::time::Instant;

#[derive(Debug, Clone)]
pub enum Overlay {
    None,
    ControlCenter,
    MenuBar(MenuBar),
    DockMenu(DockMenuState),
    PowerMenu,
    Calendar { month_offset: i32 },
    ConfirmPower(PowerAction),
    Info(InfoPage),
    CaptureOptions,
    AutoClick,
    Battery,
    ClipboardHistory,
    UpdatePrompt(UpdateInfo),
    Updating(UpdateProgress),
}

pub struct OverlayState {
    pub surface: Overlay,
    /// Fechamento do menu da barra agendado (ponteiro saiu da barra/popup).
    pub menu_close_pending: bool,
    pub menu_close_at: Instant,
}

impl Default for OverlayState {
    fn default() -> Self {
        Self {
            surface: Overlay::None,
            menu_close_pending: false,
            menu_close_at: Instant::now(),
        }
    }
}

impl OverlayState {
    pub fn is_none(&self) -> bool {
        matches!(self.surface, Overlay::None)
    }

    pub fn control_center_open(&self) -> bool {
        matches!(self.surface, Overlay::ControlCenter)
    }

    pub fn menu_bar_open(&self) -> Option<MenuBar> {
        match self.surface {
            Overlay::MenuBar(menu) => Some(menu),
            _ => None,
        }
    }

    pub fn dock_menu(&self) -> Option<&DockMenuState> {
        match &self.surface {
            Overlay::DockMenu(menu) => Some(menu),
            _ => None,
        }
    }

    pub fn power_menu_open(&self) -> bool {
        matches!(self.surface, Overlay::PowerMenu)
    }

    pub fn calendar_open(&self) -> bool {
        matches!(self.surface, Overlay::Calendar { .. })
    }

    pub fn autoclick_open(&self) -> bool {
        matches!(self.surface, Overlay::AutoClick)
    }

    pub fn battery_open(&self) -> bool {
        matches!(self.surface, Overlay::Battery)
    }

    pub fn clipboard_history_open(&self) -> bool {
        matches!(self.surface, Overlay::ClipboardHistory)
    }

    pub fn confirm_power(&self) -> Option<PowerAction> {
        match self.surface {
            Overlay::ConfirmPower(action) => Some(action),
            _ => None,
        }
    }

    /// Existe algum painel de overlay aberto (usado pelo runtime layer-shell).
    pub fn is_open(&self) -> bool {
        !self.is_none()
    }

    /// Abre um painel substituindo o anterior. A animação é responsabilidade
    /// do chamador, que conhece a superfície de origem.
    pub fn show(&mut self, surface: Overlay) {
        self.surface = surface;
        self.menu_close_pending = false;
    }

    pub fn close(&mut self) {
        self.surface = Overlay::None;
        self.menu_close_pending = false;
    }

    pub fn close_menu_bar(&mut self) {
        if matches!(self.surface, Overlay::MenuBar(_)) {
            self.surface = Overlay::None;
        }
        self.menu_close_pending = false;
    }
}

impl Shell {
    /// Handler do grupo `overlays`: recebe apenas as mensagens roteadas por
    /// [`Message::group`](crate::ui::Message::group).
    pub(super) fn handle_overlays(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ToggleControlCenter => {
                let open = !self.overlays.control_center_open();
                self.overlays.surface = if open {
                    Overlay::ControlCenter
                } else {
                    Overlay::None
                };
                if open {
                    self.animations.start(Surface::ControlCenter);
                }
                self.launcher.open = false;
            }
            Message::ToggleBattery => {
                let open = !self.overlays.battery_open();
                self.overlays.surface = if open {
                    Overlay::Battery
                } else {
                    Overlay::None
                };
                if open {
                    self.animations.start(Surface::Battery);
                    self.launcher.close();
                    return Task::perform(
                        async { rde_platform::power::snapshot() },
                        Message::PowerStateLoaded,
                    );
                }
                self.launcher.close();
            }
            Message::TogglePowerMenu => {
                let open = !self.overlays.power_menu_open();
                self.overlays.surface = if open {
                    Overlay::PowerMenu
                } else {
                    Overlay::None
                };
                if open {
                    self.animations.start(Surface::PowerMenu);
                }
                self.launcher.open = false;
            }
            Message::ToggleCalendar => {
                let open = !self.overlays.calendar_open();
                self.overlays.surface = if open {
                    Overlay::Calendar { month_offset: 0 }
                } else {
                    Overlay::None
                };
                if open {
                    self.animations.start(Surface::Calendar);
                }
                self.launcher.open = false;
            }
            Message::MenuBarOpen(menu) => {
                let open = self.overlays.menu_bar_open() != Some(menu);
                self.overlays.surface = if open {
                    Overlay::MenuBar(menu)
                } else {
                    Overlay::None
                };
                self.overlays.menu_close_pending = false;
                if open {
                    self.animations.start(Surface::MenuBar);
                }
                self.launcher.close();
            }
            Message::MenuBarEnter(menu) => {
                // Só troca quando já há um menu aberto: hover sozinho não abre.
                self.overlays.menu_close_pending = false;
                if let Overlay::MenuBar(open) = self.overlays.surface
                    && open != menu
                {
                    self.overlays.surface = Overlay::MenuBar(menu);
                }
            }
            Message::MenuBarHover => {
                self.overlays.menu_close_pending = false;
            }
            Message::MenuBarLeave => {
                if self.overlays.menu_bar_open().is_some() {
                    self.overlays.menu_close_pending = true;
                    self.overlays.menu_close_at = Instant::now() + Duration::from_millis(240);
                }
            }
            Message::MenuCloseTick => {
                if !self.overlays.menu_close_pending {
                    return Task::none();
                }
                if self.overlays.menu_bar_open().is_none() {
                    self.overlays.menu_close_pending = false;
                } else if Instant::now() >= self.overlays.menu_close_at {
                    self.overlays.close_menu_bar();
                }
            }
            Message::MenuAction(action) => {
                self.overlays.close_menu_bar();
                match action {
                    MenuAction::NewWindow => {
                        if let Some(id) = self.apps.focused_app.clone() {
                            self.launch(&id);
                            self.rebuild_dock();
                        }
                    }
                    MenuAction::CloseWindow => self.window_action(true),
                    MenuAction::Quit => return iced::exit(),
                }
            }
            Message::DockMenuOpen { id, index } => {
                self.overlays
                    .show(Overlay::DockMenu(DockMenuState { id, index }));
                self.animations.start(Surface::DockMenu);
                self.launcher.close();
            }
            Message::CalendarPrev => {
                if let Overlay::Calendar { month_offset } = &mut self.overlays.surface {
                    *month_offset = month_offset.saturating_sub(1);
                }
            }
            Message::CalendarNext => {
                if let Overlay::Calendar { month_offset } = &mut self.overlays.surface {
                    *month_offset = month_offset.saturating_add(1);
                }
            }
            Message::CalendarToday => {
                if let Overlay::Calendar { month_offset } = &mut self.overlays.surface {
                    *month_offset = 0;
                }
            }
            Message::CloseOverlays => {
                if let Overlay::Updating(progress) = &self.overlays.surface
                    && progress.stage.is_running()
                {
                    return Task::none();
                }
                if let Overlay::UpdatePrompt(info) = &self.overlays.surface {
                    self.update.dismissed = Some(info.dismiss_key());
                    self.update.available = None;
                }
                if matches!(self.overlays.surface, Overlay::Updating(_)) {
                    self.update.progress = None;
                    self.update.close_at = None;
                    self.update.installing = false;
                    self.update.shutdown_checking = false;
                }
                self.autoclick.cancel_capture();
                self.launcher.close();
                self.overlays.close();
                self.network.clear_selection();
                self.dock.drag = None;
                self.dock.drag_pointer = None;
                if self.autoclick.script_dirty {
                    self.autoclick.clear_script_dirty();
                    return self.save_config_async();
                }
            }
            Message::ShowInfo(page) => {
                self.overlays.show(Overlay::Info(page));
                self.animations.start(Surface::Dialog);
                self.launcher.open = false;
            }
            Message::OpenCaptureOptions => {
                self.overlays.show(Overlay::CaptureOptions);
                self.animations.start(Surface::Dialog);
                self.launcher.close();
                self.capture.dialog_mode = CaptureDialogMode::Screenshot;
                self.capture.begin_windows_load();
                return super::capture::windows_task();
            }
            Message::Power(action) => {
                if action == PowerAction::Lock {
                    self.overlays.close();
                    self.launcher.open = false;
                    self.lock_now();
                    return Task::none();
                }
                self.overlays.show(Overlay::ConfirmPower(action));
                self.animations.start(Surface::Dialog);
                self.launcher.open = false;
            }
            Message::ConfirmPower => {
                let Some(action) = self.overlays.confirm_power() else {
                    return Task::none();
                };
                self.overlays.close();
                if action == PowerAction::UpdateAndPowerOff {
                    let progress = UpdateProgress::preparing(
                        "Verificando atualizações antes de desligar…",
                        true,
                    );
                    self.update.installing = true;
                    self.update.shutdown_checking = true;
                    self.update.progress = Some(progress.clone());
                    self.overlays.show(Overlay::Updating(progress));
                    self.launcher.open = false;
                    tracing::info!("atualizar e desligar confirmado");
                    return Task::perform(
                        async { rde_platform::update::check_for_update() },
                        Message::UpdateShutdownChecked,
                    );
                }
                tracing::info!(?action, "ação de energia confirmada");
                let mut command = Command::new("systemctl");
                command
                    .arg(action.systemctl_arg())
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null());
                if let Err(err) = spawn_detached(command) {
                    tracing::warn!(%err, "falha ao executar systemctl");
                }
                // Suspender/hibernar retornam depois de acordar; o shell deve
                // continuar vivo. Só desligar/reiniciar encerram a sessão.
                if !matches!(action, PowerAction::Suspend | PowerAction::Hibernate) {
                    return iced::exit();
                }
            }
            Message::CancelPower if self.overlays.confirm_power().is_some() => {
                self.overlays.close();
            }
            _ => {}
        }
        Task::none()
    }
}
