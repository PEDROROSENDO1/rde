//! Estado do Launchpad: abertura, busca, paginação, pastas e foco pendente.

use crate::ui::{FolderNameEdit, LauncherDropTarget, LauncherEntry};
use rde_core::RdeConfig;

#[derive(Default)]
pub struct LauncherState {
    pub open: bool,
    pub focus_pending: bool,
    pub query: String,
    pub results: Vec<LauncherEntry>,
    pub page: usize,
    /// Pasta aberta (ID) ou `None` na grade principal.
    pub folder_open: Option<String>,
    /// Edição inline do nome de uma pasta.
    pub folder_name_edit: Option<FolderNameEdit>,
}

impl LauncherState {
    pub fn reset_for_open(&mut self) {
        self.open = true;
        self.query.clear();
        self.page = 0;
        self.folder_open = None;
        self.folder_name_edit = None;
        self.focus_pending = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.focus_pending = false;
        self.folder_name_edit = None;
    }
}

use super::*;
use iced::widget::{container, mouse_area};
use std::time::{SystemTime, UNIX_EPOCH};

impl Shell {
    /// Abre o Launchpad, fecha os demais painéis e agenda o foco da busca.
    pub(super) fn open_launcher(&mut self) -> Task<Message> {
        self.overlays.close();
        self.launcher.reset_for_open();
        self.dock.drag = None;
        self.dock.drag_pointer = None;
        self.dock.drag_origin_pointer = None;
        self.rebuild_launcher_results();
        self.animations.start(Surface::Launcher);
        // O foco em si é aplicado no primeiro `AnimTick`, quando a superfície
        // (em layer-shell) já existe. Aqui só pedimos a animação.
        Task::none()
    }

    /// Recalcula os itens da grade do Launchpad. Chamado em mudança de query,
    /// pasta aberta, catálogo, config ou apps em execução — nunca no `view`.
    pub(super) fn rebuild_launcher_results(&mut self) {
        let query = self.launcher.query.trim().to_lowercase();
        let mut entries: Vec<LauncherEntry> = Vec::new();

        if !query.is_empty() {
            // Durante a busca o resultado é global (inclusive apps dentro de
            // pastas); apps ocultos e os que já estão na dock ficam de fora.
            let mut dock_ids = HashSet::new();
            dock_ids.extend(self.config.pinned_apps.iter().map(|id| id.to_lowercase()));
            dock_ids.extend(self.apps.running.iter().map(|id| id.to_lowercase()));

            entries = self
                .apps
                .catalog
                .search_indices(&self.launcher.query)
                .into_iter()
                .filter(|index| {
                    self.apps.catalog.apps().get(*index).is_some_and(|app| {
                        !self.config.is_app_hidden(&app.id)
                            && !dock_ids.contains(&app.id.to_lowercase())
                    })
                })
                .map(LauncherEntry::App)
                .collect();
        } else {
            let mut showing_folder = false;
            if let Some(folder_id) = self.launcher.folder_open.clone() {
                match self
                    .config
                    .launchpad_folders
                    .iter()
                    .find(|folder| folder.id == folder_id)
                    .cloned()
                {
                    Some(folder) => {
                        for app_id in &folder.apps {
                            if self.config.is_app_hidden(app_id) {
                                continue;
                            }
                            if let Some(index) = self.apps.catalog.index_of(app_id) {
                                entries.push(LauncherEntry::App(index));
                            }
                        }
                        if entries.is_empty() {
                            // Pasta sem apps visíveis (por exemplo, só com apps
                            // ocultos ou removidos): volta para a grade.
                            self.launcher.folder_open = None;
                            self.launcher.folder_name_edit = None;
                        } else {
                            showing_folder = true;
                        }
                    }
                    None => {
                        self.launcher.folder_open = None;
                        self.launcher.folder_name_edit = None;
                    }
                }
            }

            if !showing_folder {
                let mut foldered = HashSet::new();
                let mut folder_entries: HashMap<String, LauncherEntry> = HashMap::new();
                for (folder_index, folder) in self.config.launchpad_folders.iter().enumerate() {
                    foldered.extend(folder.apps.iter().map(|id| id.to_lowercase()));
                    let has_visible_app = folder.apps.iter().any(|app_id| {
                        !self.config.is_app_hidden(app_id)
                            && self.apps.catalog.index_of(app_id).is_some()
                    });
                    if has_visible_app {
                        let key = launchpad_folder_token(&folder.id).to_lowercase();
                        folder_entries.insert(key, LauncherEntry::Folder(folder_index));
                    }
                }

                // Apps que já estão na dock (fixados ou em execução) não
                // aparecem na grade: a dock é a outra metade do lançador.
                let mut dock_ids = HashSet::new();
                dock_ids.extend(self.config.pinned_apps.iter().map(|id| id.to_lowercase()));
                dock_ids.extend(self.apps.running.iter().map(|id| id.to_lowercase()));
                let mut app_entries: HashMap<String, LauncherEntry> = HashMap::new();
                for (index, app) in self.apps.catalog.apps().iter().enumerate() {
                    let id = app.id.to_lowercase();
                    if self.config.is_app_hidden(&app.id)
                        || dock_ids.contains(&id)
                        || foldered.contains(&id)
                    {
                        continue;
                    }
                    app_entries.insert(id, LauncherEntry::App(index));
                }

                // Respeita a ordem escolhida pelo usuário (apps e pastas podem
                // se intercalar). Itens ainda sem token entram no fim, como no
                // padrão: pastas primeiro, depois os apps na ordem do catálogo.
                for token in &self.config.launchpad_order {
                    let key = token.to_lowercase();
                    if let Some(entry) = folder_entries
                        .remove(&key)
                        .or_else(|| app_entries.remove(&key))
                    {
                        entries.push(entry);
                    }
                }
                for folder in &self.config.launchpad_folders {
                    let key = launchpad_folder_token(&folder.id).to_lowercase();
                    if let Some(entry) = folder_entries.remove(&key) {
                        entries.push(entry);
                    }
                }
                for app in self.apps.catalog.apps() {
                    let key = app.id.to_lowercase();
                    if let Some(entry) = app_entries.remove(&key) {
                        entries.push(entry);
                    }
                }
            }
        }

        self.launcher.results = entries;

        // Uma edição de nome só faz sentido enquanto a pasta existir.
        if let Some(edit) = &self.launcher.folder_name_edit
            && !self
                .config
                .launchpad_folders
                .iter()
                .any(|folder| folder.id == edit.folder_id)
        {
            self.launcher.folder_name_edit = None;
        }
        if let Some(folder_id) = &self.launcher.folder_open
            && !self
                .config
                .launchpad_folders
                .iter()
                .any(|folder| folder.id == *folder_id)
        {
            self.launcher.folder_open = None;
        }
    }

    /// Grade do Launchpad com a dock embutida no rodapé. A dock fica dentro da
    /// mesma superfície para que arrastar um app da grade até ela funcione
    /// também em layer-shell, onde cada superfície recebe eventos separados.
    pub(super) fn launcher_element(&self) -> Element<'_, Message> {
        // A faixa da dock tem a altura exata da pílula + margem; dentro do
        // Launchpad ela fica sempre visível (reveal = 1) e não reage a
        // entrar/sair (o auto-hide é da dock standalone). O wrapper absorve o
        // press na área da dock para que clicar nela não feche o Launchpad.
        let dock: Element<'_, Message> = mouse_area(
            container(ui::dock::view(&self.theme, &self.dock_view(1.0, false)))
                .width(Length::Fill)
                .height(Length::Fixed(ui::dock::layer_height(&self.config.dock)))
                .align_y(iced::Alignment::End),
        )
        .on_press(Message::Noop)
        .into();

        let open_folder = self.launcher.folder_open.as_deref().and_then(|folder_id| {
            self.config
                .launchpad_folders
                .iter()
                .find(|folder| folder.id == folder_id)
        });
        let editing = self
            .launcher
            .folder_name_edit
            .as_ref()
            .filter(|edit| open_folder.is_some_and(|folder| folder.id == edit.folder_id));

        ui::launcher::view(
            &self.theme,
            self.apps.catalog.as_ref(),
            &self.apps.icons,
            &self.launcher.results,
            &self.launcher.query,
            self.launcher.page,
            &self.apps.running,
            self.dock.drag.as_ref(),
            self.dock.drag_pointer,
            open_folder,
            editing,
            &self.config,
            dock.into(),
            self.animations.launcher.value(),
        )
    }

    fn next_folder_id(config: &RdeConfig) -> String {
        let base = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis())
            .unwrap_or(0);
        let mut id = format!("pasta-{base}");
        let mut suffix = 1;
        while config
            .launchpad_folders
            .iter()
            .any(|folder| folder.id == id)
        {
            id = format!("pasta-{base}-{suffix}");
            suffix += 1;
        }
        id
    }

    /// Solta um app do Launchpad sobre outro app ou sobre uma pasta.
    pub(super) fn commit_launcher_drop(
        &mut self,
        dragged: &str,
        target: LauncherDropTarget,
    ) -> Task<Message> {
        let mut changed = false;
        let mut created_folder: Option<String> = None;

        match target {
            LauncherDropTarget::App(target_id) => {
                if !target_id.eq_ignore_ascii_case(dragged) {
                    let dragged_folder = self.config.folder_containing(dragged);
                    let target_folder = self.config.folder_containing(&target_id);
                    // Dois apps que já estão na mesma pasta não criam pastas
                    // aninhadas: o gesto simplesmente não muda nada.
                    if dragged_folder.is_none() || dragged_folder != target_folder {
                        let folder_id = Self::next_folder_id(&self.config);
                        if self.config.create_folder(
                            &folder_id,
                            "Nova pasta",
                            &[dragged.to_string(), target_id],
                        ) {
                            changed = true;
                            created_folder = Some(folder_id);
                        }
                    }
                }
            }
            LauncherDropTarget::Folder(folder_id) => {
                let already_inside = self
                    .config
                    .launchpad_folders
                    .iter()
                    .find(|folder| folder.id == folder_id)
                    .is_some_and(|folder| {
                        folder
                            .apps
                            .iter()
                            .any(|app| app.eq_ignore_ascii_case(dragged))
                    });
                if !already_inside && self.config.add_app_to_folder(&folder_id, dragged) {
                    changed = true;
                }
            }
            LauncherDropTarget::Before(_) | LauncherDropTarget::After(_) => {}
        }

        if !changed {
            return Task::none();
        }

        if let Some(folder_id) = &created_folder {
            // A pasta nova ocupa o lugar do app arrastado na ordem da grade.
            let folder_token = launchpad_folder_token(folder_id);
            if let Some(position) = self
                .config
                .launchpad_order
                .iter()
                .position(|token| token.eq_ignore_ascii_case(dragged))
            {
                self.config.launchpad_order[position] = folder_token;
            } else {
                self.config.launchpad_order.push(folder_token);
            }
        }
        if let Some(folder_id) = created_folder {
            self.launcher.folder_open = Some(folder_id.clone());
            self.launcher.page = 0;
            self.launcher.folder_name_edit = Some(FolderNameEdit {
                folder_id,
                draft: String::new(),
            });
        }
        self.rebuild_dock();
        let save = self.save_config_async();
        if self.launcher.folder_name_edit.is_some() {
            return Task::batch([save, focus_folder_name()]);
        }
        save
    }

    /// Tokens visíveis atualmente na grade/pasta, na ordem exibida:
    /// `(chave em minúsculas, token canônico)`.
    fn launcher_visible_tokens(&self) -> Vec<(String, String)> {
        self.launcher
            .results
            .iter()
            .filter_map(|entry| match entry {
                LauncherEntry::App(index) => self
                    .apps
                    .catalog
                    .apps()
                    .get(*index)
                    .map(|app| (app.id.to_lowercase(), app.id.clone())),
                LauncherEntry::Folder(index) => {
                    self.config.launchpad_folders.get(*index).map(|folder| {
                        let token = launchpad_folder_token(&folder.id);
                        (token.to_lowercase(), token)
                    })
                }
            })
            .collect()
    }

    /// Reordena um app na grade principal ou dentro da pasta aberta a partir
    /// de um alvo de inserção calculado pela view.
    pub(super) fn commit_launcher_reorder(
        &mut self,
        dragged: &str,
        insertion: usize,
    ) -> Task<Message> {
        if !self.launcher.query.trim().is_empty() {
            return Task::none();
        }

        let visible = self.launcher_visible_tokens();
        let dragged_key = dragged.to_lowercase();
        let Some(from) = visible.iter().position(|(key, _)| *key == dragged_key) else {
            return Task::none();
        };

        let mut order: Vec<(String, String)> = visible.clone();
        let moved_token = order.remove(from);
        let mut target = insertion;
        if from < target {
            target -= 1;
        }
        target = target.min(order.len());
        order.insert(target, moved_token);

        let old_order: Vec<&str> = visible.iter().map(|(_, token)| token.as_str()).collect();
        let new_order: Vec<&str> = order.iter().map(|(_, token)| token.as_str()).collect();
        if old_order == new_order {
            return Task::none();
        }

        if let Some(folder_id) = self.launcher.folder_open.clone() {
            let Some(folder) = self
                .config
                .launchpad_folders
                .iter_mut()
                .find(|folder| folder.id == folder_id)
            else {
                return Task::none();
            };
            let visible_keys: HashSet<String> =
                visible.iter().map(|(key, _)| key.clone()).collect();
            let new_tokens: Vec<String> = order.into_iter().map(|(_, token)| token).collect();
            if !replace_visible_slots(&mut folder.apps, &visible_keys, &new_tokens) {
                return Task::none();
            }
        } else {
            // Mantém tokens de itens não visíveis (ocultos, na dock ou em
            // pastas) nos slots antigos e substitui apenas os visíveis.
            let visible_keys: HashSet<String> =
                visible.iter().map(|(key, _)| key.clone()).collect();
            let mut base = self.config.launchpad_order.clone();
            for (_, token) in &visible {
                let key = token.to_lowercase();
                if !base.iter().any(|existing| existing.to_lowercase() == key) {
                    base.push(token.clone());
                }
            }
            let new_tokens: Vec<String> = order.into_iter().map(|(_, token)| token).collect();
            if !replace_visible_slots(&mut base, &visible_keys, &new_tokens) {
                return Task::none();
            }
            self.config.launchpad_order = base;
        }

        self.rebuild_dock();
        self.save_config_async()
    }

    /// Tira o app arrastado de uma pasta quando ele é solto fora de alvos.
    pub(super) fn unfile_launcher_app(&mut self, dragged: &str) -> Task<Message> {
        let Some(folder_index) = self.config.folder_containing(dragged) else {
            return Task::none();
        };
        let Some(folder_id) = self
            .config
            .launchpad_folders
            .get(folder_index)
            .map(|folder| folder.id.clone())
        else {
            return Task::none();
        };
        self.config.remove_app_from_folders(dragged);
        let folder_still_exists = self
            .config
            .launchpad_folders
            .iter()
            .any(|folder| folder.id == folder_id);
        if !folder_still_exists && self.launcher.folder_open.as_deref() == Some(folder_id.as_str())
        {
            self.launcher.folder_open = None;
            self.launcher.page = 0;
        }
        self.rebuild_dock();
        self.save_config_async()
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
                    self.launcher.close();
                    self.dock.drag = None;
                    self.dock.drag_pointer = None;
                } else {
                    return self.open_launcher();
                }
            }
            Message::LauncherQueryChanged(query) => {
                if !query.trim().is_empty() && self.launcher.folder_open.is_some() {
                    self.launcher.folder_open = None;
                    self.launcher.folder_name_edit = None;
                }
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
                let target = self.launcher.results.iter().find_map(|entry| match entry {
                    LauncherEntry::App(index) => self
                        .apps
                        .catalog
                        .apps()
                        .get(*index)
                        .map(|app| app.id.clone()),
                    LauncherEntry::Folder(_) => None,
                });
                if let Some(id) = target {
                    return self.activate_app(&id);
                }
            }
            Message::LauncherPage(page) => self.launcher.page = page,
            Message::LauncherOpenFolder(folder_id) => {
                if self
                    .config
                    .launchpad_folders
                    .iter()
                    .any(|folder| folder.id == folder_id)
                {
                    self.launcher.query.clear();
                    self.launcher.folder_open = Some(folder_id);
                    self.launcher.folder_name_edit = None;
                    self.launcher.page = 0;
                    self.rebuild_launcher_results();
                }
            }
            Message::LauncherCloseFolder => {
                self.launcher.folder_open = None;
                self.launcher.folder_name_edit = None;
                self.launcher.page = 0;
                self.rebuild_launcher_results();
            }
            Message::LauncherStartRenameFolder(folder_id) => {
                if let Some(folder) = self
                    .config
                    .launchpad_folders
                    .iter()
                    .find(|folder| folder.id == folder_id)
                {
                    self.launcher.folder_name_edit = Some(FolderNameEdit {
                        folder_id,
                        draft: folder.name.clone(),
                    });
                    return focus_folder_name();
                }
            }
            Message::LauncherFolderNameChanged(draft) => {
                if let Some(edit) = &mut self.launcher.folder_name_edit {
                    edit.draft = draft;
                }
            }
            Message::LauncherFolderNameSubmit => {
                let Some(edit) = self.launcher.folder_name_edit.take() else {
                    return Task::none();
                };
                let name = edit.draft.trim();
                if !name.is_empty()
                    && let Some(folder) = self
                        .config
                        .launchpad_folders
                        .iter_mut()
                        .find(|folder| folder.id == edit.folder_id)
                {
                    folder.name = name.chars().take(48).collect();
                }
                return self.save_config_async();
            }
            Message::LauncherFolderNameCancel => {
                self.launcher.folder_name_edit = None;
            }
            Message::LauncherDeleteFolder(folder_id) => {
                if self.config.dissolve_folder(&folder_id) {
                    if self.launcher.folder_open.as_deref() == Some(folder_id.as_str()) {
                        self.launcher.folder_open = None;
                    }
                    if self
                        .launcher
                        .folder_name_edit
                        .as_ref()
                        .is_some_and(|edit| edit.folder_id == folder_id)
                    {
                        self.launcher.folder_name_edit = None;
                    }
                    self.launcher.page = 0;
                    self.rebuild_dock();
                    return self.save_config_async();
                }
            }
            Message::LauncherDropHover(target) => {
                let Some(drag_id) = self
                    .dock
                    .drag
                    .as_ref()
                    .filter(|drag| drag.source == DragSource::Launcher)
                    .map(|drag| drag.id.clone())
                else {
                    return Task::none();
                };
                let dragged_position = self.launcher.results.iter().position(|entry| match entry {
                    LauncherEntry::App(index) => self
                        .apps
                        .catalog
                        .apps()
                        .get(*index)
                        .is_some_and(|app| app.id.eq_ignore_ascii_case(&drag_id)),
                    LauncherEntry::Folder(_) => false,
                });
                if let Some(drag) = &mut self.dock.drag {
                    let effective = match &target {
                        LauncherDropTarget::App(id) => !id.eq_ignore_ascii_case(&drag.id),
                        LauncherDropTarget::Folder(_) => true,
                        LauncherDropTarget::Before(index) => dragged_position
                            .is_some_and(|from| *index != from && *index != from + 1),
                        LauncherDropTarget::After(index) => {
                            let insertion = index.saturating_add(1);
                            dragged_position
                                .is_some_and(|from| insertion != from && insertion != from + 1)
                        }
                    };
                    if effective {
                        drag.moved = true;
                    }
                    // Guarda até o próprio tile: soltar em cima de si mesmo
                    // não deve transformar o gesto em "tirar da pasta".
                    drag.launcher_over = Some(target);
                }
            }
            Message::LauncherDropLeave => {
                if let Some(drag) = &mut self.dock.drag
                    && drag.source == DragSource::Launcher
                {
                    drag.launcher_over = None;
                }
            }
            _ => {}
        }
        Task::none()
    }
}

/// Substitui, nos índices ocupados pelos itens visíveis, a ordem antiga pela
/// nova. Itens invisíveis (ocultos, por exemplo) permanecem nos seus slots.
fn replace_visible_slots(
    list: &mut [String],
    visible_keys: &HashSet<String>,
    new_order: &[String],
) -> bool {
    let mut next = 0usize;
    let mut changed = false;
    for item in list.iter_mut() {
        if visible_keys.contains(&item.to_lowercase()) {
            let Some(replacement) = new_order.get(next) else {
                return false;
            };
            if item != replacement {
                *item = replacement.clone();
                changed = true;
            }
            next += 1;
        }
    }
    next == new_order.len() && changed
}

#[cfg(test)]
mod tests {
    use super::replace_visible_slots;
    use std::collections::HashSet;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_string()).collect()
    }

    #[test]
    fn reorders_visible_slots_and_preserves_hidden_ones() {
        let mut list = strings(&["hidden", "A", "also-hidden", "B", "C"]);
        let visible: HashSet<String> = ["a", "b", "c"].into_iter().map(str::to_string).collect();
        let new_order = strings(&["C", "A", "B"]);
        assert!(replace_visible_slots(&mut list, &visible, &new_order));
        assert_eq!(list, strings(&["hidden", "C", "also-hidden", "A", "B"]));

        // Repetir a mesma ordem não muda nada.
        assert!(!replace_visible_slots(&mut list, &visible, &new_order));
    }
}
