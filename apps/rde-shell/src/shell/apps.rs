//! Estado de aplicativos: catálogo, ícones, processos, foco e janelas.

use crate::shell::identity::{self, AppIdentity, fallback_binary};
use crate::system;
use crate::ui::{APP_ICON_LOOKUP_PX, DockItem, LaunchedApp};
use rde_core::{AppCatalog, RdeConfig};
use rde_ui::icons::{self, AppIcon};
use smallvec::SmallVec;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

pub struct AppRuntime {
    pub catalog: Arc<AppCatalog>,
    pub catalog_revision: u64,
    pub icons: HashMap<String, AppIcon>,
    pub running: HashSet<String>,
    pub focused_app: Option<String>,
    pub focused_window: Option<String>,
    pub focused_name: Option<String>,
    pub launching: HashMap<String, LaunchedApp>,
    pub last_windows: Vec<system::windows::WindowInfo>,
    pub windows_polling: bool,
    pub windows_reconciling: bool,
    pub last_launch_poll: Instant,
}

impl AppRuntime {
    pub fn new(catalog: Arc<AppCatalog>) -> Self {
        Self {
            catalog,
            catalog_revision: 0,
            icons: HashMap::new(),
            running: HashSet::new(),
            focused_app: None,
            focused_window: None,
            focused_name: None,
            launching: HashMap::new(),
            last_windows: Vec::new(),
            windows_polling: false,
            windows_reconciling: false,
            last_launch_poll: Instant::now(),
        }
    }

    pub fn identity(&self, id: &str) -> AppIdentity {
        AppIdentity::resolve(&self.catalog, id)
    }

    /// Programa/nome visíveis usados para lançar e para o pulo da dock.
    pub fn launch_target(&self, id: &str) -> (String, String) {
        let identity = self.identity(id);
        (identity.program, identity.name)
    }

    pub fn name_for(&self, id: &str) -> String {
        self.catalog
            .find(id)
            .map(|app| app.name.clone())
            .unwrap_or_else(|| identity::fallback_name(id))
    }

    /// Itens da dock: fixados na ordem configurada, depois apps em execução
    /// que não estão fixados. Recalculado só quando catálogo/config/execução
    /// mudam, nunca no caminho de `view`.
    pub fn dock_items(&self, config: &RdeConfig) -> SmallVec<[DockItem; 16]> {
        let mut items = SmallVec::new();
        let mut seen = HashSet::new();

        for id in &config.pinned_apps {
            let app = self.catalog.find(id);
            let name = app
                .map(|app| app.name.clone())
                .unwrap_or_else(|| identity::fallback_name(id));
            let icon = self
                .icons
                .get(id)
                .cloned()
                .unwrap_or_else(|| icons::resolve_app_icon("", id, APP_ICON_LOOKUP_PX));
            items.push(DockItem {
                id: id.clone(),
                name,
                icon,
                running: self.running.contains(id),
                focused: self.focused_app.as_deref() == Some(id.as_str()),
            });
            seen.insert(id.to_lowercase());
        }

        for app in self.catalog.apps() {
            if seen.contains(&app.id.to_lowercase()) || !self.running.contains(&app.id) {
                continue;
            }
            let icon =
                self.icons.get(&app.id).cloned().unwrap_or_else(|| {
                    icons::resolve_app_icon(&app.icon, &app.id, APP_ICON_LOOKUP_PX)
                });
            items.push(DockItem {
                id: app.id.clone(),
                name: app.name.clone(),
                icon,
                running: true,
                focused: self.focused_app.as_deref() == Some(app.id.as_str()),
            });
        }

        items
    }
}

use super::*;

impl Shell {
    /// Identidade (programa/nome/WM class) usada para casar o app com as
    /// janelas do compositor.
    pub(super) fn app_identity(&self, id: &str) -> AppIdentity {
        self.apps.identity(id)
    }

    /// Melhor janela do snapshot para um app, usando a mesma pontuação da
    /// reconciliação (evita focar a janela de outro app com executável igual).
    pub(super) fn window_for(&self, id: &str) -> Option<String> {
        let identity = self.app_identity(id);
        self.apps
            .last_windows
            .iter()
            .filter_map(|window| {
                let score = identity.score(window);
                (score > 0).then_some((score, window.id.clone()))
            })
            .max_by_key(|(score, _)| *score)
            .map(|(_, window_id)| window_id)
    }

    /// Fecha todas as janelas abertas do app (ação do menu de contexto da
    /// dock). Fechar é assíncrono: o próximo poll do compositor remove o app
    /// da dock.
    pub(super) fn close_app(&mut self, id: &str) {
        let identity = self.app_identity(id);
        let windows: Vec<String> = self
            .apps
            .last_windows
            .iter()
            .filter(|window| identity.score(window) > 0)
            .map(|window| window.id.clone())
            .collect();

        let mut closed = 0;
        for window_id in &windows {
            if system::windows::close(window_id) {
                closed += 1;
            }
        }
        tracing::info!(app = %id, windows = windows.len(), closed, "fechando janelas do app");
        if self.overlays.dock_menu().is_some() {
            self.overlays.close();
        }
    }

    pub(super) fn launch(&mut self, id: &str) {
        let was_running = self.apps.running.contains(id);
        let app = self.apps.catalog.find(id);

        let (program, name) = self.apps.launch_target(id);

        // O baseline vem do último snapshot já reconciliado. Nunca chamar o
        // `pila` aqui: `windows::list()` bloqueia a UI por até 1,5 s.
        let known_ids: HashSet<String> = if was_running {
            HashSet::new()
        } else {
            self.apps
                .last_windows
                .iter()
                .map(|window| window.id.clone())
                .collect()
        };

        let launched_pid = match identity::sibling_binary(id) {
            Some(path) => match spawn_detached_with_pid(detached_command(&path)) {
                Ok(pid) => {
                    tracing::info!(app = %id, binary = %path.display(), pid, "aplicativo interno iniciado");
                    Some(pid)
                }
                Err(err) => {
                    tracing::warn!(app = %id, binary = %path.display(), %err, "falha ao iniciar aplicativo interno");
                    None
                }
            },
            None => match app {
                Some(app) => match app.launch() {
                    Ok(pid) => {
                        tracing::info!(app = %app.id, pid, "aplicativo iniciado");
                        Some(pid)
                    }
                    Err(err) => {
                        tracing::warn!(app = %app.id, %err, "falha ao iniciar aplicativo");
                        None
                    }
                },
                None => {
                    let binary = fallback_binary(id);
                    match spawn_detached_with_pid(detached_command(binary)) {
                        Ok(pid) => {
                            tracing::info!(binary, pid, "binário iniciado");
                            Some(pid)
                        }
                        Err(err) => {
                            tracing::warn!(binary, %err, "falha ao iniciar binário");
                            None
                        }
                    }
                }
            },
        };

        // Só altera o estado da dock quando o processo realmente abriu. Um
        // `Exec` inválido não pode deixar o app "running" por 3–6 s.
        let Some(launched_pid) = launched_pid else {
            return;
        };

        self.apps.running.insert(id.to_string());
        self.apps.focused_app = Some(id.to_string());
        self.launcher.close();
        self.overlays.close();

        // Só anima quando o app realmente estava parado: clicar num app já
        // aberto deve focá-lo, não fazê-lo pular.
        if !was_running {
            self.apps.launching.insert(
                id.to_string(),
                LaunchedApp {
                    started: Instant::now(),
                    program,
                    name,
                    known_ids,
                    pid: Some(launched_pid),
                },
            );
            self.apps.last_launch_poll = Instant::now();
            self.dock.last_anim_tick = Instant::now();
        }
    }

    /// Executa uma ação do `.desktop` sem fechar o app principal.
    pub(super) fn launch_action(&mut self, id: &str, action_id: &str) {
        let Some(app) = self.apps.catalog.find(id).cloned() else {
            tracing::warn!(app = %id, "ação pedida para app fora do catálogo");
            return;
        };
        let known_ids: HashSet<String> = self
            .apps
            .last_windows
            .iter()
            .map(|window| window.id.clone())
            .collect();
        let identity = AppIdentity::from_app(&app);
        let (program, name) = (identity.program, identity.name);
        let pid = match app.launch_action(action_id) {
            Ok(pid) => pid,
            Err(err) => {
                tracing::warn!(app = %app.id, action = %action_id, %err, "falha ao executar ação");
                return;
            }
        };
        tracing::info!(app = %app.id, action = %action_id, pid, "ação iniciada");
        if !self.apps.running.contains(&app.id) {
            self.apps.launching.insert(
                app.id.clone(),
                LaunchedApp {
                    started: Instant::now(),
                    program,
                    name,
                    known_ids,
                    pid: Some(pid),
                },
            );
            self.apps.last_launch_poll = Instant::now();
            self.dock.last_anim_tick = Instant::now();
        }
        self.apps.running.insert(app.id.clone());
        self.apps.focused_app = Some(app.id);
        self.launcher.open = false;
        if matches!(
            self.overlays.surface,
            Overlay::MenuBar(_) | Overlay::DockMenu(_) | Overlay::AppMenu
        ) {
            self.overlays.close();
        }
    }

    /// Ativa um app a partir da dock/Launchpad: se ele já está aberto, foca a
    /// janela existente; só lança um processo novo quando ele não está rodando.
    pub(super) fn activate_app(&mut self, id: &str) -> Task<Message> {
        if self.apps.running.contains(id) {
            if let Some(window_id) = self.window_for(id) {
                let ok = system::windows::focus(&window_id);
                tracing::info!(app = %id, window = %window_id, ok, "focando app em execução");
                self.apps.focused_app = Some(id.to_string());
                self.apps.focused_window = Some(window_id);
            }
            // Mesmo sem janela no último snapshot (app abrindo), não duplica o
            // processo: o próximo poll reconcilia o foco.
            self.launcher.close();
            if matches!(
                self.overlays.surface,
                Overlay::AppMenu | Overlay::MenuBar(_) | Overlay::DockMenu(_)
            ) {
                self.overlays.close();
            }
            self.rebuild_dock();
            return Task::none();
        }
        self.launch(id);
        self.rebuild_dock();
        Task::none()
    }

    pub(super) fn toggle_pin(&mut self, id: &str) {
        if let Some(position) = self
            .config
            .pinned_apps
            .iter()
            .position(|pinned| pinned.eq_ignore_ascii_case(id))
        {
            self.config.pinned_apps.remove(position);
        } else {
            self.config.pinned_apps.push(id.to_string());
        }
    }

    /// Garante que todo app fixado tenha ícone, resolvendo apenas os que
    /// faltam. A varredura completa do catálogo fica em `resolve_icons`.
    pub(super) fn ensure_pinned_icons(&mut self) {
        for id in self.config.pinned_apps.clone() {
            if self.apps.icons.contains_key(&id) {
                continue;
            }
            let icon = match self.apps.catalog.find(&id) {
                Some(app) => icons::resolve_app_icon(&app.icon, &app.id, APP_ICON_LOOKUP_PX),
                None => icons::resolve_app_icon("", &id, APP_ICON_LOOKUP_PX),
            };
            self.apps.icons.insert(id, icon);
        }
    }

    /// Ações declaradas pelo `.desktop` do app focado.
    pub(super) fn focused_actions(&self) -> &[DesktopAction] {
        self.apps
            .focused_app
            .as_deref()
            .and_then(|id| self.apps.catalog.find(id))
            .map(|app| app.actions.as_slice())
            .unwrap_or(&[])
    }

    pub(super) fn is_pinned(&self, id: &str) -> bool {
        self.config
            .pinned_apps
            .iter()
            .any(|pinned| pinned.eq_ignore_ascii_case(id))
    }

    /// Persiste a configuração fora da thread da UI.
    pub(super) fn save_config_async(&mut self) -> Task<Message> {
        self.config_revision += 1;
        let revision = self.config_revision;
        let config = self.config.clone();
        Task::perform(
            async move {
                if let Err(err) = config.save_revision(revision) {
                    tracing::warn!(%err, "não foi possível salvar os apps fixados");
                }
            },
            |()| Message::Noop,
        )
    }
}

/// Processo em segundo plano, sem terminal e em grupo próprio (sobrevive a
/// um reinício do shell).
fn detached_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command
}

impl Shell {
    /// Handler do grupo `apps`: recebe apenas as mensagens roteadas por
    /// [`Message::group`](crate::ui::Message::group).
    pub(super) fn handle_apps(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::LaunchNewWindow(id) => {
                self.overlays.close();
                self.launch(&id);
                self.rebuild_dock();
            }
            Message::LaunchAppAction { app, action } => {
                self.overlays.close();
                self.launch_action(&app, &action);
                self.rebuild_dock();
            }
            Message::TogglePin(id) => {
                self.overlays.close();
                self.toggle_pin(&id);
                self.rebuild_dock();
                return self.save_config_async();
            }
            Message::LaunchSettings => {
                self.overlays.close();
                self.launcher.close();
                // Foca a janela existente se o Settings já estiver aberto;
                // caso contrário, inicia o binário irmão de `rde`.
                return self.activate_app("rde-settings");
            }
            Message::MinimizeFocused => {
                self.window_action(false);
            }
            Message::CloseFocused => {
                self.window_action(true);
            }
            Message::CloseApp(id) => {
                self.close_app(&id);
                // Antecipa a reconciliação para a dock sumir com o app assim
                // que o compositor confirmar o fechamento.
                if !self.apps.windows_reconciling {
                    self.apps.windows_reconciling = true;
                    return Task::perform(
                        async { system::session::snapshot() },
                        Message::WindowsReconciled,
                    );
                }
            }
            _ => {}
        }
        Task::none()
    }
}
