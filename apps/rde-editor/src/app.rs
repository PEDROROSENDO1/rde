//! Estado, mensagens e efeitos do editor de texto do RocketDesktop.
//!
//! Cada aba é um documento isolado com `text_editor::Content` próprio. A
//! lógica de arquivos, diálogos, busca/substituição e sessão vive aqui; a view
//! apenas renderiza o estado. Atalhos globais são observados por uma
//! `Subscription` de teclado, e a sessão é gravada com debounce por `time::every`.

use crate::config::{self, EditorConfig};
use crate::search::{self, find_matches};
use crate::session::{self, Session, SessionTab};
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::widget::operation;
use iced::widget::text_editor;
use iced::{Subscription, Task};
use rde_core::{ThemeMode, write_atomic};
use rde_ui::RdeTheme;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub const EDITOR_ID: &str = "rde_editor_text";
pub const OPEN_INPUT_ID: &str = "rde_editor_open_path";
pub const SAVEAS_INPUT_ID: &str = "rde_editor_saveas_path";
pub const RENAME_INPUT_ID: &str = "rde_editor_rename_tab";
pub const FIND_INPUT_ID: &str = "rde_editor_find_query";
pub const REPLACE_INPUT_ID: &str = "rde_editor_find_replace";

const SESSION_DEBOUNCE: Duration = Duration::from_millis(650);

/// Documento aberto em uma aba.
pub struct DocumentTab {
    pub id: u64,
    pub title: String,
    pub path: Option<PathBuf>,
    pub content: text_editor::Content,
    pub saved_text: String,
    pub custom_title: bool,
}

impl DocumentTab {
    pub fn is_dirty(&self) -> bool {
        self.content.text() != self.saved_text
    }

    pub fn file_label(&self) -> String {
        match &self.path {
            Some(path) => path.display().to_string(),
            None => "Sem arquivo salvo".to_string(),
        }
    }
}

struct ClosedTab {
    title: String,
    path: Option<PathBuf>,
    content: String,
    saved_text: String,
    custom_title: bool,
}

/// Diálogo modal ativo (no máximo um por vez).
pub enum Dialog {
    Open {
        value: String,
        error: Option<String>,
    },
    SaveAs {
        tab_id: u64,
        value: String,
        error: Option<String>,
        close_after: bool,
    },
    Rename {
        tab_id: u64,
        value: String,
        error: Option<String>,
    },
    ConfirmClose {
        tab_id: u64,
    },
}

/// Estado da barra de buscar/substituir.
pub struct FindState {
    pub visible: bool,
    pub query: String,
    pub replacement: String,
    pub match_case: bool,
    pub match_count: usize,
    pub message: Option<String>,
}

impl Default for FindState {
    fn default() -> Self {
        Self {
            visible: false,
            query: String::new(),
            replacement: String::new(),
            match_case: false,
            match_count: 0,
            message: None,
        }
    }
}

/// Mensagens da barra de abas.
#[derive(Debug, Clone)]
pub enum TabAction {
    New,
    Select(u64),
    Close(u64),
    RenameStart(u64),
    RenameInput(String),
    RenameSubmit,
    RenameCancel,
}

/// Mensagens dos documentos, diálogos e barra de busca.
#[derive(Debug, Clone)]
pub enum DocumentAction {
    EditorAction(text_editor::Action),
    Save,
    SaveAsStart,
    OpenStart,
    OpenInput(String),
    OpenSubmit,
    OpenCancel,
    SaveAsInput(String),
    SaveAsSubmit,
    SaveAsCancel,
    DialogCancel,
    ConfirmDiscard,
    ConfirmSave,
    FindOpen,
    FindClose,
    FindQueryChanged(String),
    FindReplacementChanged(String),
    FindToggleCase,
    FindNext,
    FindPrevious,
    FindReplace,
    FindReplaceAll,
    ThemeToggled,
}

/// Mensagens de ciclo de vida do app.
#[derive(Debug, Clone)]
pub enum AppAction {
    SessionFlush,
    WindowCloseRequested(iced::window::Id),
    HeaderBar(rde_ui::HeaderBarAction),
    WindowResolved(Option<iced::window::Id>),
    WindowResized(iced::window::Id, iced::Size),
    WindowFocused(iced::window::Id, bool),
}

/// Atalhos globais capturados pela `Subscription` de teclado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    NewTab,
    Save,
    SaveAs,
    CloseTab,
    Find,
    ReopenClosed,
    Rename,
    Escape,
}

/// Mensagens de topo segmentadas por responsabilidade.
#[derive(Debug, Clone)]
pub enum Message {
    Tab(TabAction),
    Document(DocumentAction),
    App(AppAction),
    Shortcut(Shortcut),
}

pub struct EditorApp {
    pub tabs: Vec<DocumentTab>,
    pub active: usize,
    next_id: u64,
    next_untitled: u64,
    closed_stack: Vec<ClosedTab>,
    pub dialog: Option<Dialog>,
    pub find: FindState,
    pub theme_mode: ThemeMode,
    pub theme: RdeTheme,
    pub status_note: Option<String>,
    pub session_dirty: bool,
    window: Option<iced::window::Id>,
    pub window_focused: bool,
}

impl EditorApp {
    pub fn boot() -> (Self, Task<Message>) {
        let saved = session::load();
        let legacy_theme = saved.as_ref().and_then(|session| session.theme_mode);
        let config = EditorConfig::load(legacy_theme);
        let theme_mode = config.theme_mode;
        let theme = RdeTheme::from_tokens(config::load_theme(theme_mode));

        let mut app = Self {
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            next_untitled: 1,
            closed_stack: Vec::new(),
            dialog: None,
            find: FindState::default(),
            theme_mode,
            theme,
            status_note: None,
            session_dirty: false,
            window: None,
            window_focused: true,
        };

        if let Some(session) = saved {
            app.restore(session);
        }
        if app.tabs.is_empty() {
            app.push_untitled();
        }
        app.active = app.active.min(app.tabs.len() - 1);
        let task = Task::batch([
            operation::focus(EDITOR_ID),
            iced::window::oldest().map(|id| Message::App(AppAction::WindowResolved(id))),
        ]);
        (app, task)
    }

    fn restore(&mut self, session: Session) {
        for saved in session.tabs {
            let id = self.next_id;
            self.next_id += 1;
            let title = if saved.title.trim().is_empty() {
                format!("Sem título {}", self.next_untitled)
            } else {
                saved.title
            };
            if let Some(number) = title
                .strip_prefix("Sem título ")
                .and_then(|suffix| suffix.parse::<u64>().ok())
            {
                self.next_untitled = self.next_untitled.max(number + 1);
            }
            self.tabs.push(DocumentTab {
                id,
                title,
                path: saved.path,
                content: text_editor::Content::with_text(&saved.content),
                saved_text: saved.saved_text,
                custom_title: saved.custom_title,
            });
        }
        self.active = session.active;
        self.session_dirty = false;
    }

    pub fn window_title(&self) -> String {
        match self.active_tab() {
            Some(tab) => {
                let dirty = if tab.is_dirty() { "● " } else { "" };
                format!("{dirty}{} — Editor — RocketDesktop", tab.title)
            }
            None => "Editor — RocketDesktop".to_string(),
        }
    }

    pub fn active_tab(&self) -> Option<&DocumentTab> {
        self.tabs.get(self.active)
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut DocumentTab> {
        self.tabs.get_mut(self.active)
    }

    pub fn subscription(app: &EditorApp) -> Subscription<Message> {
        let keys = iced::event::listen_with(|event, _status, window_id| match event {
            iced::Event::Window(iced::window::Event::Focused) => {
                Some(Message::App(AppAction::WindowFocused(window_id, true)))
            }
            iced::Event::Window(iced::window::Event::Unfocused) => {
                Some(Message::App(AppAction::WindowFocused(window_id, false)))
            }
            iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                map_shortcut(key.as_ref(), modifiers).map(Message::Shortcut)
            }
            _ => None,
        });
        let opened = iced::window::open_events()
            .map(|id| Message::App(AppAction::WindowResolved(Some(id))));
        let resize = iced::window::resize_events()
            .map(|(id, size)| Message::App(AppAction::WindowResized(id, size)));
        let session = if app.session_dirty {
            iced::time::every(SESSION_DEBOUNCE).map(|_| Message::App(AppAction::SessionFlush))
        } else {
            Subscription::none()
        };
        let close = iced::window::close_requests()
            .map(|id| Message::App(AppAction::WindowCloseRequested(id)));
        Subscription::batch([keys, opened, resize, session, close])
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Tab(action) => self.update_tab(action),
            Message::Document(action) => self.update_document(action),
            Message::App(action) => self.update_app(action),
            Message::Shortcut(shortcut) => self.handle_shortcut(shortcut),
        }
    }

    fn update_app(&mut self, action: AppAction) -> Task<Message> {
        match action {
            AppAction::SessionFlush => {
                self.flush_session();
                Task::none()
            }
            AppAction::WindowCloseRequested(window_id) => {
                self.session_dirty = true;
                self.flush_session();
                iced::window::close(window_id)
            }
            AppAction::HeaderBar(action) => {
                let Some(window_id) = self.window else {
                    return Task::none();
                };
                action.task(window_id)
            }
            AppAction::WindowResolved(id) => {
                self.window = id;
                if let Some(id) = id {
                    iced::window::size(id)
                        .map(move |size| Message::App(AppAction::WindowResized(id, size)))
                } else {
                    Task::none()
                }
            }
            AppAction::WindowResized(id, size) => {
                self.window = Some(id);
                rde_ui::apply_window_blur(id, size, false)
            }
            AppAction::WindowFocused(id, focused) => {
                self.window = Some(id);
                self.window_focused = focused;
                Task::none()
            }
        }
    }

    fn update_tab(&mut self, action: TabAction) -> Task<Message> {
        match action {
            TabAction::New => self.new_tab(),
            TabAction::Select(id) => {
                if let Some(index) = self.index_of(id) {
                    self.active = index;
                    self.status_note = None;
                    self.find.message = None;
                    self.refresh_find_count();
                    self.session_dirty = true;
                    operation::focus(EDITOR_ID)
                } else {
                    Task::none()
                }
            }
            TabAction::Close(id) => self.close_tab(id),
            TabAction::RenameStart(id) => self.start_rename(id),
            TabAction::RenameInput(value) => {
                if let Some(Dialog::Rename {
                    value: field,
                    error,
                    ..
                }) = &mut self.dialog
                {
                    *field = value;
                    *error = None;
                }
                Task::none()
            }
            TabAction::RenameSubmit => self.submit_rename(),
            TabAction::RenameCancel => {
                self.dialog = None;
                operation::focus(EDITOR_ID)
            }
        }
    }

    fn update_document(&mut self, action: DocumentAction) -> Task<Message> {
        match action {
            DocumentAction::EditorAction(action) => {
                let is_edit = action.is_edit();
                if let Some(tab) = self.active_tab_mut() {
                    tab.content.perform(action);
                }
                if is_edit {
                    self.status_note = None;
                    self.session_dirty = true;
                    if self.find.visible {
                        self.find.message = None;
                    }
                    self.refresh_find_count();
                }
                Task::none()
            }
            DocumentAction::Save => self.save_active(),
            DocumentAction::SaveAsStart => self.open_save_as(),
            DocumentAction::OpenStart => {
                self.dialog = Some(Dialog::Open {
                    value: "~/".to_string(),
                    error: None,
                });
                operation::focus(OPEN_INPUT_ID)
            }
            DocumentAction::OpenInput(value) => {
                if let Some(Dialog::Open {
                    value: field,
                    error,
                }) = &mut self.dialog
                {
                    *field = value;
                    *error = None;
                }
                Task::none()
            }
            DocumentAction::OpenSubmit => self.submit_open(),
            DocumentAction::OpenCancel | DocumentAction::DialogCancel => {
                self.dialog = None;
                operation::focus(EDITOR_ID)
            }
            DocumentAction::SaveAsInput(value) => {
                if let Some(Dialog::SaveAs {
                    value: field,
                    error,
                    ..
                }) = &mut self.dialog
                {
                    *field = value;
                    *error = None;
                }
                Task::none()
            }
            DocumentAction::SaveAsSubmit => self.submit_save_as(),
            DocumentAction::SaveAsCancel => {
                self.dialog = None;
                operation::focus(EDITOR_ID)
            }
            DocumentAction::ConfirmDiscard => self.confirm_discard(),
            DocumentAction::ConfirmSave => self.confirm_save(),
            DocumentAction::FindOpen => self.open_find(),
            DocumentAction::FindClose => self.close_find(),
            DocumentAction::FindQueryChanged(value) => {
                self.find.query = value;
                self.find.message = None;
                self.refresh_find_count();
                Task::none()
            }
            DocumentAction::FindReplacementChanged(value) => {
                self.find.replacement = value;
                self.find.message = None;
                Task::none()
            }
            DocumentAction::FindToggleCase => {
                self.find.match_case = !self.find.match_case;
                self.find.message = None;
                self.refresh_find_count();
                Task::none()
            }
            DocumentAction::FindNext => self.find_next(true),
            DocumentAction::FindPrevious => self.find_next(false),
            DocumentAction::FindReplace => self.replace_current(),
            DocumentAction::FindReplaceAll => self.replace_all(),
            DocumentAction::ThemeToggled => {
                self.toggle_theme();
                Task::none()
            }
        }
    }

    fn handle_shortcut(&mut self, shortcut: Shortcut) -> Task<Message> {
        if self.dialog.is_some() {
            return match shortcut {
                Shortcut::Escape => {
                    self.dialog = None;
                    operation::focus(EDITOR_ID)
                }
                _ => Task::none(),
            };
        }

        match shortcut {
            Shortcut::NewTab => self.new_tab(),
            Shortcut::Save => self.save_active(),
            Shortcut::SaveAs => self.open_save_as(),
            Shortcut::CloseTab => self
                .active_tab()
                .map(|tab| tab.id)
                .map_or(Task::none(), |id| self.close_tab(id)),
            Shortcut::Find => self.open_find(),
            Shortcut::ReopenClosed => self.reopen_closed(),
            Shortcut::Rename => self
                .active_tab()
                .map(|tab| tab.id)
                .map_or(Task::none(), |id| self.start_rename(id)),
            Shortcut::Escape => {
                if self.find.visible {
                    self.close_find()
                } else {
                    Task::none()
                }
            }
        }
    }

    fn new_tab(&mut self) -> Task<Message> {
        if self.dialog.is_some() {
            return Task::none();
        }
        self.push_untitled();
        self.status_note = None;
        self.find.message = None;
        self.refresh_find_count();
        self.session_dirty = true;
        operation::focus(EDITOR_ID)
    }

    fn push_untitled(&mut self) {
        let id = self.next_id;
        self.next_id += 1;
        let number = self.next_untitled;
        self.next_untitled += 1;
        self.tabs.push(DocumentTab {
            id,
            title: format!("Sem título {number}"),
            path: None,
            content: text_editor::Content::new(),
            saved_text: String::new(),
            custom_title: false,
        });
        self.active = self.tabs.len() - 1;
    }

    fn close_tab(&mut self, id: u64) -> Task<Message> {
        let Some(tab) = self.tab(id) else {
            return Task::none();
        };
        if tab.is_dirty() {
            self.dialog = Some(Dialog::ConfirmClose { tab_id: id });
            return Task::none();
        }
        self.finish_close(id)
    }

    fn finish_close(&mut self, id: u64) -> Task<Message> {
        let Some(index) = self.index_of(id) else {
            return Task::none();
        };
        let tab = &self.tabs[index];
        self.closed_stack.push(ClosedTab {
            title: tab.title.clone(),
            path: tab.path.clone(),
            content: tab.content.text(),
            saved_text: tab.saved_text.clone(),
            custom_title: tab.custom_title,
        });
        if self.closed_stack.len() > 20 {
            self.closed_stack.remove(0);
        }

        self.tabs.remove(index);
        if self.tabs.is_empty() {
            self.push_untitled();
        } else if index < self.active {
            self.active -= 1;
        } else if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        }

        self.dialog = None;
        self.status_note = None;
        self.find.message = None;
        self.refresh_find_count();
        self.session_dirty = true;
        operation::focus(EDITOR_ID)
    }

    fn reopen_closed(&mut self) -> Task<Message> {
        if self.dialog.is_some() {
            return Task::none();
        }
        let Some(closed) = self.closed_stack.pop() else {
            self.status_note = Some("Nenhuma aba fechada para reabrir.".to_string());
            return Task::none();
        };
        let id = self.next_id;
        self.next_id += 1;
        self.tabs.push(DocumentTab {
            id,
            title: closed.title,
            path: closed.path,
            content: text_editor::Content::with_text(&closed.content),
            saved_text: closed.saved_text,
            custom_title: closed.custom_title,
        });
        self.active = self.tabs.len() - 1;
        self.status_note = Some("Aba reaberta.".to_string());
        self.find.message = None;
        self.refresh_find_count();
        self.session_dirty = true;
        operation::focus(EDITOR_ID)
    }

    fn start_rename(&mut self, id: u64) -> Task<Message> {
        if self.dialog.is_some() {
            return Task::none();
        }
        let Some(tab) = self.tab(id) else {
            return Task::none();
        };
        self.dialog = Some(Dialog::Rename {
            tab_id: id,
            value: tab.title.clone(),
            error: None,
        });
        operation::focus(RENAME_INPUT_ID)
    }

    fn submit_rename(&mut self) -> Task<Message> {
        let Some(Dialog::Rename {
            tab_id,
            value,
            error,
        }) = &mut self.dialog
        else {
            return Task::none();
        };
        let trimmed = value.trim().to_string();
        if trimmed.is_empty() {
            *error = Some("O nome da aba não pode ficar vazio.".to_string());
            return Task::none();
        }
        let tab_id = *tab_id;
        if let Some(tab) = self.tab_mut(tab_id) {
            tab.title = trimmed;
            tab.custom_title = true;
        }
        self.dialog = None;
        self.session_dirty = true;
        operation::focus(EDITOR_ID)
    }

    fn open_save_as(&mut self) -> Task<Message> {
        let Some(tab) = self.active_tab() else {
            return Task::none();
        };
        let value = match &tab.path {
            Some(path) => path.display().to_string(),
            None => suggested_path(tab),
        };
        let tab_id = tab.id;
        self.dialog = Some(Dialog::SaveAs {
            tab_id,
            value,
            error: None,
            close_after: false,
        });
        operation::focus(SAVEAS_INPUT_ID)
    }

    fn save_active(&mut self) -> Task<Message> {
        let Some(tab) = self.active_tab() else {
            return Task::none();
        };
        match tab.path.clone() {
            Some(path) => {
                let tab_id = tab.id;
                self.save_tab_to_path(tab_id, path, false)
            }
            None => self.open_save_as(),
        }
    }

    fn submit_save_as(&mut self) -> Task<Message> {
        let Some(Dialog::SaveAs {
            tab_id,
            value,
            close_after,
            ..
        }) = &mut self.dialog
        else {
            return Task::none();
        };
        let tab_id = *tab_id;
        let close_after = *close_after;
        let raw = value.clone();
        let path = match expand_path(&raw) {
            Ok(path) => path,
            Err(error) => {
                if let Some(Dialog::SaveAs { error: field, .. }) = &mut self.dialog {
                    *field = Some(error);
                }
                return Task::none();
            }
        };
        self.save_tab_to_path(tab_id, path, close_after)
    }

    fn save_tab_to_path(&mut self, tab_id: u64, path: PathBuf, close_after: bool) -> Task<Message> {
        let Some(tab) = self.tab(tab_id) else {
            self.dialog = None;
            return Task::none();
        };
        let text = tab.content.text();
        let write_result = (|| -> Result<(), String> {
            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
            {
                fs::create_dir_all(parent).map_err(|error| {
                    format!("não foi possível criar {}: {error}", parent.display())
                })?;
            }
            write_atomic(&path, &text)
                .map_err(|error| format!("não foi possível salvar {}: {error}", path.display()))
        })();

        match write_result {
            Ok(()) => {
                if let Some(tab) = self.tab_mut(tab_id) {
                    tab.path = Some(path.clone());
                    tab.saved_text = text;
                    if !tab.custom_title
                        && let Some(name) = path.file_name().and_then(|name| name.to_str())
                    {
                        tab.title = name.to_string();
                    }
                }
                self.dialog = None;
                self.status_note = Some(format!("Salvo em {}", path.display()));
                self.session_dirty = true;
                if close_after {
                    self.finish_close(tab_id)
                } else {
                    operation::focus(EDITOR_ID)
                }
            }
            Err(error) => {
                self.status_note = None;
                self.dialog = Some(Dialog::SaveAs {
                    tab_id,
                    value: path.display().to_string(),
                    error: Some(error),
                    close_after,
                });
                operation::focus(SAVEAS_INPUT_ID)
            }
        }
    }

    fn submit_open(&mut self) -> Task<Message> {
        let Some(Dialog::Open { value, .. }) = &self.dialog else {
            return Task::none();
        };
        let raw = value.clone();
        let path = match expand_path(&raw) {
            Ok(path) => path,
            Err(error) => {
                if let Some(Dialog::Open { error: field, .. }) = &mut self.dialog {
                    *field = Some(error);
                }
                return Task::none();
            }
        };
        let contents = match fs::read_to_string(&path) {
            Ok(contents) => contents,
            Err(error) => {
                if let Some(Dialog::Open { error: field, .. }) = &mut self.dialog {
                    *field = Some(format!(
                        "não foi possível abrir {}: {error}",
                        path.display()
                    ));
                }
                return Task::none();
            }
        };

        if let Some(index) = self.tabs.iter().position(|tab| {
            tab.path
                .as_ref()
                .is_some_and(|open_path| same_file(open_path, &path))
        }) {
            self.active = index;
            self.dialog = None;
            self.status_note = Some(format!("Arquivo já estava aberto: {}", path.display()));
            self.refresh_find_count();
            self.session_dirty = true;
            return operation::focus(EDITOR_ID);
        }

        let id = self.next_id;
        self.next_id += 1;
        let title = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("Arquivo")
            .to_string();
        self.tabs.push(DocumentTab {
            id,
            title,
            path: Some(path.clone()),
            content: text_editor::Content::with_text(&contents),
            saved_text: contents,
            custom_title: false,
        });
        self.active = self.tabs.len() - 1;
        self.dialog = None;
        self.status_note = Some(format!("Aberto: {}", path.display()));
        self.find.message = None;
        self.refresh_find_count();
        self.session_dirty = true;
        operation::focus(EDITOR_ID)
    }

    fn confirm_discard(&mut self) -> Task<Message> {
        let Some(Dialog::ConfirmClose { tab_id }) = self.dialog else {
            return Task::none();
        };
        self.finish_close(tab_id)
    }

    fn confirm_save(&mut self) -> Task<Message> {
        let Some(Dialog::ConfirmClose { tab_id }) = self.dialog else {
            return Task::none();
        };
        let Some(tab) = self.tab(tab_id) else {
            self.dialog = None;
            return Task::none();
        };
        match tab.path.clone() {
            Some(path) => self.save_tab_to_path(tab_id, path, true),
            None => {
                let value = suggested_path(tab);
                self.dialog = Some(Dialog::SaveAs {
                    tab_id,
                    value,
                    error: None,
                    close_after: true,
                });
                operation::focus(SAVEAS_INPUT_ID)
            }
        }
    }

    fn open_find(&mut self) -> Task<Message> {
        if self.dialog.is_some() {
            return Task::none();
        }
        self.find.visible = true;
        self.find.message = None;
        self.refresh_find_count();
        operation::focus(FIND_INPUT_ID)
    }

    fn close_find(&mut self) -> Task<Message> {
        self.find.visible = false;
        self.find.message = None;
        operation::focus(EDITOR_ID)
    }

    fn refresh_find_count(&mut self) {
        let count = if self.find.query.is_empty() {
            0
        } else {
            self.active_tab()
                .map(|tab| {
                    find_matches(&tab.content.text(), &self.find.query, self.find.match_case).len()
                })
                .unwrap_or(0)
        };
        self.find.match_count = count;
    }

    fn find_next(&mut self, forward: bool) -> Task<Message> {
        let query = self.find.query.clone();
        if query.is_empty() {
            self.find.message = Some("Digite o termo a buscar.".to_string());
            return Task::none();
        }
        let match_case = self.find.match_case;
        let message = {
            let Some(tab) = self.active_tab_mut() else {
                return Task::none();
            };
            let text = tab.content.text();
            let matches = find_matches(&text, &query, match_case);
            if matches.is_empty() {
                None
            } else {
                let cursor = tab.content.cursor();
                let target = if forward {
                    matches
                        .iter()
                        .position(|found| {
                            (found.line, found.start)
                                >= (cursor.position.line, cursor.position.column)
                        })
                        .unwrap_or(0)
                } else {
                    let anchor = cursor.selection.unwrap_or(cursor.position);
                    matches
                        .iter()
                        .rposition(|found| (found.line, found.start) < (anchor.line, anchor.column))
                        .unwrap_or(matches.len() - 1)
                };
                let found = matches[target];
                tab.content.move_to(text_editor::Cursor {
                    position: text_editor::Position {
                        line: found.line,
                        column: found.end,
                    },
                    selection: Some(text_editor::Position {
                        line: found.line,
                        column: found.start,
                    }),
                });
                Some(format!("{} de {} ocorrência(s)", target + 1, matches.len()))
            }
        };
        self.find.match_count = self
            .active_tab()
            .map(|tab| find_matches(&tab.content.text(), &query, match_case).len())
            .unwrap_or(0);
        self.find.message = Some(message.unwrap_or_else(|| "Nenhuma ocorrência.".to_string()));
        Task::none()
    }

    fn replace_current(&mut self) -> Task<Message> {
        let query = self.find.query.clone();
        if query.is_empty() {
            self.find.message = Some("Digite o termo a buscar.".to_string());
            return Task::none();
        }
        let match_case = self.find.match_case;
        let replacement = self.find.replacement.clone();
        let replaced = {
            let Some(tab) = self.active_tab_mut() else {
                return Task::none();
            };
            let should_replace = tab
                .content
                .selection()
                .is_some_and(|selected| search::selection_matches(&selected, &query, match_case));
            if should_replace {
                tab.content
                    .perform(text_editor::Action::Edit(text_editor::Edit::Paste(
                        Arc::new(replacement),
                    )));
            }
            should_replace
        };

        if replaced {
            self.status_note = None;
            self.session_dirty = true;
            self.find.message = None;
            self.refresh_find_count();
            let _ = self.find_next(true);
            self.find.message = Some("Ocorrência substituída.".to_string());
            Task::none()
        } else {
            self.find_next(true)
        }
    }

    fn replace_all(&mut self) -> Task<Message> {
        let query = self.find.query.clone();
        if query.is_empty() {
            self.find.message = Some("Digite o termo a buscar.".to_string());
            return Task::none();
        }
        let match_case = self.find.match_case;
        let replacement = self.find.replacement.clone();
        let count = {
            let Some(tab) = self.active_tab_mut() else {
                return Task::none();
            };
            let text = tab.content.text();
            let (new_text, count) = search::replace_all(&text, &query, &replacement, match_case);
            if count > 0 {
                tab.content = text_editor::Content::with_text(&new_text);
            }
            count
        };

        if count == 0 {
            self.find.message = Some("Nenhuma ocorrência.".to_string());
        } else {
            self.status_note = None;
            self.session_dirty = true;
            self.find.message = Some(format!("{count} substituição(ões) realizada(s)."));
            self.refresh_find_count();
        }
        Task::none()
    }

    fn toggle_theme(&mut self) {
        self.theme_mode = match self.theme_mode {
            ThemeMode::Dark => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
        };
        let tokens = config::builtin_theme(self.theme_mode);
        self.theme = RdeTheme::from_tokens(tokens.clone());
        let config = EditorConfig {
            theme_mode: self.theme_mode,
            ..EditorConfig::default()
        };
        if let Err(error) = config.save() {
            tracing::warn!(%error, "não foi possível salvar o config.ron do editor");
        }
        if let Err(error) = config::save_theme(&tokens) {
            tracing::warn!(%error, "não foi possível salvar o theme.ron do editor");
        }
    }

    fn flush_session(&mut self) {
        if !self.session_dirty {
            return;
        }
        let session = self.snapshot_session();
        if let Err(error) = session::save(&session) {
            tracing::warn!(%error, "não foi possível salvar a sessão do editor");
        }
        self.session_dirty = false;
    }

    fn snapshot_session(&self) -> Session {
        Session {
            theme_mode: None,
            active: self.active,
            tabs: self
                .tabs
                .iter()
                .map(|tab| SessionTab {
                    title: tab.title.clone(),
                    path: tab.path.clone(),
                    content: tab.content.text(),
                    saved_text: tab.saved_text.clone(),
                    custom_title: tab.custom_title,
                })
                .collect(),
        }
    }

    fn index_of(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }

    fn tab(&self, id: u64) -> Option<&DocumentTab> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    fn tab_mut(&mut self, id: u64) -> Option<&mut DocumentTab> {
        self.tabs.iter_mut().find(|tab| tab.id == id)
    }
}

fn map_shortcut(key: Key<&str>, modifiers: Modifiers) -> Option<Shortcut> {
    let ctrl = modifiers.control();
    let shift = modifiers.shift();
    let alt = modifiers.alt();

    if ctrl && !alt {
        if let Key::Character(character) = key {
            if character.eq_ignore_ascii_case("n") && !shift {
                return Some(Shortcut::NewTab);
            }
            if character.eq_ignore_ascii_case("s") {
                return Some(if shift {
                    Shortcut::SaveAs
                } else {
                    Shortcut::Save
                });
            }
            if character.eq_ignore_ascii_case("w") && !shift {
                return Some(Shortcut::CloseTab);
            }
            if character.eq_ignore_ascii_case("f") && !shift {
                return Some(Shortcut::Find);
            }
            if character.eq_ignore_ascii_case("t") && shift {
                return Some(Shortcut::ReopenClosed);
            }
        }
    }

    match key {
        Key::Named(Named::F2) if !ctrl && !alt => Some(Shortcut::Rename),
        Key::Named(Named::Escape) => Some(Shortcut::Escape),
        _ => None,
    }
}

/// Expande `~`, resolve caminhos relativos contra o diretório atual e valida
/// que o caminho não está vazio.
pub fn expand_path(raw: &str) -> Result<PathBuf, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("Informe um caminho de arquivo.".to_string());
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let path = if raw == "~" {
        home.ok_or_else(|| "variável HOME não definida".to_string())?
    } else if let Some(rest) = raw.strip_prefix("~/") {
        home.ok_or_else(|| "variável HOME não definida".to_string())?
            .join(rest)
    } else {
        PathBuf::from(raw)
    };
    if path.is_absolute() {
        Ok(path)
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(&path))
            .map_err(|error| format!("não foi possível resolver o caminho: {error}"))
    }
}

fn suggested_path(tab: &DocumentTab) -> String {
    let base = if tab.custom_title || !tab.title.starts_with("Sem título ") {
        tab.title.trim()
    } else {
        "documento"
    };
    let safe: String = base
        .chars()
        .map(|character| {
            if character.is_alphanumeric() || matches!(character, '-' | '_' | '.') {
                character
            } else {
                '_'
            }
        })
        .collect();
    let name = if safe.is_empty() {
        "documento.txt".to_string()
    } else if Path::new(&safe).extension().is_some() {
        safe
    } else {
        format!("{safe}.txt")
    };
    format!("~/{name}")
}

fn same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh_app() -> EditorApp {
        let mut app = EditorApp {
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            next_untitled: 1,
            closed_stack: Vec::new(),
            dialog: None,
            find: FindState::default(),
            theme_mode: ThemeMode::Dark,
            theme: RdeTheme::from_tokens(rde_core::ThemeTokens::rde_dark()),
            status_note: None,
            session_dirty: false,
            window: None,
            window_focused: true,
        };
        app.push_untitled();
        app
    }

    #[test]
    fn dirty_flag_tracks_edits_and_saves() {
        let mut app = fresh_app();
        assert!(!app.active_tab().unwrap().is_dirty());

        let _ = app.update(Message::Document(DocumentAction::EditorAction(
            text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new("conteúdo".to_string()))),
        )));
        assert!(app.active_tab().unwrap().is_dirty());

        let path = std::env::temp_dir().join(format!(
            "rde-editor-test-{}-{}.txt",
            std::process::id(),
            app.tabs[0].id
        ));
        let _ = app.save_tab_to_path(app.tabs[0].id, path.clone(), false);
        assert!(!app.active_tab().unwrap().is_dirty());
        assert_eq!(
            app.active_tab().unwrap().title,
            path.file_name().unwrap().to_str().unwrap()
        );
        let _ = fs::remove_file(path);
    }

    #[test]
    fn closing_last_clean_tab_keeps_one_blank_tab() {
        let mut app = fresh_app();
        let id = app.tabs[0].id;
        let _ = app.close_tab(id);
        assert_eq!(app.tabs.len(), 1);
        assert_ne!(app.tabs[0].id, id);
        assert!(!app.tabs[0].is_dirty());
    }

    #[test]
    fn closing_dirty_tab_requires_confirmation() {
        let mut app = fresh_app();
        app.push_untitled();
        let id = app.active_tab().unwrap().id;
        let _ = app.update(Message::Document(DocumentAction::EditorAction(
            text_editor::Action::Edit(text_editor::Edit::Insert('x')),
        )));
        let _ = app.close_tab(id);
        assert!(matches!(app.dialog, Some(Dialog::ConfirmClose { .. })));
        assert!(app.tabs.iter().any(|tab| tab.id == id));

        let _ = app.confirm_discard();
        assert!(!app.tabs.iter().any(|tab| tab.id == id));
    }

    #[test]
    fn find_and_replace_all_updates_content() {
        let mut app = fresh_app();
        app.tabs[0].content = text_editor::Content::with_text("um dois um");
        app.find.visible = true;
        app.find.query = "um".to_string();
        app.find.replacement = "zero".to_string();
        app.refresh_find_count();
        assert_eq!(app.find.match_count, 2);

        let _ = app.replace_all();
        assert_eq!(app.tabs[0].content.text(), "zero dois zero");
        assert!(app.tabs[0].is_dirty());
        assert_eq!(app.find.match_count, 0);
    }

    #[test]
    fn reopen_closed_restores_content() {
        let mut app = fresh_app();
        app.tabs[0].content = text_editor::Content::with_text("guardado");
        app.tabs[0].saved_text = "guardado".to_string();
        app.tabs[0].path = Some(PathBuf::from("/tmp/guardado.txt"));
        let id = app.tabs[0].id;
        let _ = app.close_tab(id);
        assert_eq!(app.tabs.len(), 1);
        let _ = app.reopen_closed();
        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.active_tab().unwrap().content.text(), "guardado");
    }

    #[test]
    fn restore_opens_all_saved_tabs() {
        let mut app = fresh_app();
        app.tabs.clear();
        app.restore(Session {
            theme_mode: None,
            active: 1,
            tabs: vec![
                SessionTab {
                    title: "primeira.txt".to_string(),
                    path: Some(PathBuf::from("/tmp/primeira.txt")),
                    content: "um".to_string(),
                    saved_text: "um".to_string(),
                    custom_title: false,
                },
                SessionTab {
                    title: "rascunho".to_string(),
                    path: None,
                    content: "dois".to_string(),
                    saved_text: String::new(),
                    custom_title: true,
                },
            ],
        });
        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.active, 1);
        assert_eq!(app.tabs[0].content.text(), "um");
        assert_eq!(app.tabs[1].content.text(), "dois");
        assert!(app.tabs[1].is_dirty());
    }

    #[test]
    fn suggested_path_sanitizes_title() {
        let tab = DocumentTab {
            id: 1,
            title: "meu arquivo".to_string(),
            path: None,
            content: text_editor::Content::new(),
            saved_text: String::new(),
            custom_title: false,
        };
        assert_eq!(suggested_path(&tab), "~/meu_arquivo.txt");
    }
}
