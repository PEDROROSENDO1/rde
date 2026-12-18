//! Estado do Launchpad: abertura, busca, paginação e foco pendente.

#[derive(Default)]
pub struct LauncherState {
    pub open: bool,
    pub focus_pending: bool,
    pub query: String,
    pub results: Vec<usize>,
    pub page: usize,
}

impl LauncherState {
    pub fn reset_for_open(&mut self) {
        self.open = true;
        self.query.clear();
        self.page = 0;
        self.focus_pending = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.focus_pending = false;
    }
}

use super::*;
use iced::widget::container;

impl Shell {
    /// Abre o Launchpad, fecha os demais painéis e agenda o foco da busca.
    pub(super) fn open_launcher(&mut self) -> Task<Message> {
        self.overlays.close();
        self.launcher.reset_for_open();
        self.dock.drag = None;
        self.rebuild_launcher_results();
        self.animations.start(Surface::Launcher);
        // O foco em si é aplicado no primeiro `AnimTick`, quando a superfície
        // (em layer-shell) já existe. Aqui só pedimos a animação.
        Task::none()
    }

    /// Recalcula os índices da busca do Launchpad. Chamado em mudança de query,
    /// catálogo, apps em execução ou fixados — nunca no caminho de `view`.
    pub(super) fn rebuild_launcher_results(&mut self) {
        // Apps que já estão na dock (fixados ou em execução) não aparecem na
        // grade: a dock é a outra metade do mesmo lançador.
        let mut dock_ids = HashSet::new();
        dock_ids.extend(self.config.pinned_apps.iter().map(|id| id.to_lowercase()));
        dock_ids.extend(self.apps.running.iter().map(|id| id.to_lowercase()));

        self.launcher.results = self
            .apps
            .catalog
            .search_indices(&self.launcher.query)
            .into_iter()
            .filter(|index| {
                self.apps.catalog.apps().get(*index).is_none_or(|app| {
                    !dock_ids
                        .iter()
                        .any(|dock_id| dock_id.eq_ignore_ascii_case(&app.id))
                })
            })
            .collect();
    }

    /// Grade do Launchpad com a dock embutida no rodapé. A dock fica dentro da
    /// mesma superfície para que arrastar um app da grade até ela funcione
    /// também em layer-shell, onde cada superfície recebe eventos separados.
    pub(super) fn launcher_element(&self) -> Element<'_, Message> {
        // A faixa da dock tem a altura exata da pílula + margem; dentro do
        // Launchpad ela fica sempre visível (reveal = 1) e não reage a
        // entrar/sair (o auto-hide é da dock standalone).
        let dock = container(ui::dock::view(&self.theme, &self.dock_view(1.0, false)))
            .width(Length::Fill)
            .height(Length::Fixed(ui::dock::layer_height(&self.config.dock)))
            .align_y(iced::Alignment::End);

        ui::launcher::view(
            &self.theme,
            self.apps.catalog.as_ref(),
            &self.apps.icons,
            &self.launcher.results,
            &self.launcher.query,
            self.launcher.page,
            &self.apps.running,
            self.dock.drag.as_ref().map(|drag| drag.id.as_str()),
            self.dock.drag_pointer,
            dock.into(),
            self.animations.launcher.value(),
        )
    }
}

impl Shell {
    /// Handler do grupo `launcher`: recebe apenas as mensagens roteadas por
    /// [`Message::group`](crate::ui::Message::group).
    pub(super) fn handle_launcher(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::OpenLauncher => {
                return self.open_launcher();
            }
            Message::ToggleLauncher => {
                if self.launcher.open {
                    self.launcher.open = false;
                } else {
                    return self.open_launcher();
                }
            }
            Message::LauncherQueryChanged(query) => {
                self.launcher.query = query;
                self.launcher.page = 0;
                self.rebuild_launcher_results();
            }
            Message::LauncherClearQuery => {
                self.launcher.query.clear();
                self.launcher.page = 0;
                self.rebuild_launcher_results();
            }
            Message::LauncherSubmit => {
                // Enter com a busca vazia não deve abrir o primeiro app da lista.
                if self.launcher.query.trim().is_empty() {
                    return Task::none();
                }
                let target = self
                    .launcher
                    .results
                    .first()
                    .and_then(|index| self.apps.catalog.apps().get(*index))
                    .map(|app| app.id.clone());
                if let Some(id) = target {
                    return self.activate_app(&id);
                }
            }
            Message::LauncherPage(page) => self.launcher.page = page,
            _ => {}
        }
        Task::none()
    }
}
