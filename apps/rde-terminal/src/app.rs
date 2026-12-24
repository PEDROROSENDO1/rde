//! Estado, mensagens e efeitos do terminal do RocketDesktop.
//!
//! Cada aba possui histórico, buffer de saída, `cwd`, scroll e rascunho de
//! entrada próprios. O filesystem virtual é compartilhado entre as abas via
//! `Arc<Mutex<VirtualFs>>`. Toda a lógica de comandos fica aqui; a view apenas
//! desenha o estado.

use crate::config::{self, TerminalConfig};
use crate::vfs::{HOME, VirtualFs};
use chrono::Local;
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::widget::operation::{self, RelativeOffset};
use iced::{Subscription, Task, window};
use rde_core::ThemeMode;
use rde_ui::RdeTheme;
use std::sync::{Arc, Mutex};

pub const TERMINAL_INPUT_ID: &str = "rde_terminal_input";
pub const RENAME_INPUT_ID: &str = "rde_terminal_rename";

/// Identificador dinâmico do `scrollable` de cada aba. Usar o id da aba evita
/// que duas abas compartilhem a mesma posição de rolagem no widget tree.
pub fn scroll_id(tab_id: u64) -> iced::widget::Id {
    format!("rde_terminal_scroll_{tab_id}").into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Command,
    Output,
    Error,
    Info,
}

#[derive(Debug, Clone)]
pub struct OutputLine {
    pub text: String,
    pub kind: LineKind,
}

impl OutputLine {
    fn new(kind: LineKind, text: impl Into<String>) -> Self {
        Self {
            kind,
            text: text.into(),
        }
    }
}

/// Estado isolado de uma sessão de terminal.
pub struct TerminalTab {
    pub id: u64,
    pub title: String,
    pub cwd: String,
    pub lines: Vec<OutputLine>,
    pub history: Vec<String>,
    pub history_index: Option<usize>,
    pub history_draft: String,
    pub input: String,
    /// Offset relativo (0.0 = topo, 1.0 = fim) preservado ao trocar de aba.
    pub scroll_y: f32,
}

impl TerminalTab {
    fn new(id: u64, title: impl Into<String>) -> Self {
        let mut tab = Self {
            id,
            title: title.into(),
            cwd: HOME.to_string(),
            lines: Vec::new(),
            history: Vec::new(),
            history_index: None,
            history_draft: String::new(),
            input: String::new(),
            scroll_y: 1.0,
        };
        tab.lines.push(OutputLine::new(
            LineKind::Info,
            "RocketDesktop Terminal — digite `help` para ver os comandos.",
        ));
        tab
    }

    /// Prompt exibido antes do campo de entrada.
    pub fn prompt(&self) -> String {
        format!("user@virtual:{}$ ", self.cwd)
    }

    fn history_previous(&mut self) -> bool {
        if self.history.is_empty() {
            return false;
        }
        let next = match self.history_index {
            None => {
                self.history_draft = self.input.clone();
                self.history.len() - 1
            }
            Some(0) => return false,
            Some(index) => index - 1,
        };
        self.history_index = Some(next);
        self.input = self.history[next].clone();
        true
    }

    fn history_next(&mut self) -> bool {
        let Some(index) = self.history_index else {
            return false;
        };
        if index + 1 < self.history.len() {
            self.history_index = Some(index + 1);
            self.input = self.history[index + 1].clone();
        } else {
            self.history_index = None;
            self.input = std::mem::take(&mut self.history_draft);
        }
        true
    }
}

#[derive(Debug, Clone)]
pub struct RenameDialog {
    pub tab_id: u64,
    pub value: String,
    pub error: Option<String>,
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

/// Mensagens do terminal e do campo de comando.
#[derive(Debug, Clone)]
pub enum TerminalAction {
    InputChanged(String),
    Submit,
    Clear,
    Scrolled { tab_id: u64, y: f32 },
}

/// Atalhos globais capturados pela `Subscription` de teclado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    NewTab,
    CloseTab,
    Clear,
    HistoryPrevious,
    HistoryNext,
    Rename,
    Escape,
}

/// Mensagens de topo do aplicativo, segmentadas por responsabilidade.
#[derive(Debug, Clone)]
pub enum Message {
    Tab(TabAction),
    Terminal(TerminalAction),
    Shortcut(Shortcut),
    ThemeToggled,
    HeaderBar(rde_ui::HeaderBarAction),
    WindowResolved(Option<window::Id>),
    WindowFocused(window::Id, bool),
}

pub struct TerminalApp {
    pub tabs: Vec<TerminalTab>,
    pub active: usize,
    next_id: u64,
    pub rename: Option<RenameDialog>,
    pub theme_mode: ThemeMode,
    pub theme: RdeTheme,
    fs: Arc<Mutex<VirtualFs>>,
    window: Option<window::Id>,
    pub window_focused: bool,
}

enum SubmitStep {
    Close(u64),
    Clear(u64),
    Output(u64),
}

struct CommandOutcome {
    lines: Vec<OutputLine>,
    clear: bool,
    exit: bool,
}

impl CommandOutcome {
    fn output(lines: Vec<OutputLine>) -> Self {
        Self {
            lines,
            clear: false,
            exit: false,
        }
    }

    fn error(message: impl Into<String>) -> Self {
        Self::output(vec![OutputLine::new(LineKind::Error, message)])
    }

    fn text(kind: LineKind, message: impl Into<String>) -> Self {
        Self::output(vec![OutputLine::new(kind, message)])
    }

    fn clear() -> Self {
        Self {
            lines: Vec::new(),
            clear: true,
            exit: false,
        }
    }

    fn exit() -> Self {
        Self {
            lines: Vec::new(),
            clear: false,
            exit: true,
        }
    }
}

impl TerminalApp {
    pub fn boot() -> (Self, Task<Message>) {
        let config = TerminalConfig::load();
        let theme_mode = config.theme_mode;
        let theme = RdeTheme::from_tokens(config::load_theme(theme_mode));
        let mut app = Self {
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            rename: None,
            theme_mode,
            theme,
            fs: Arc::new(Mutex::new(VirtualFs::new())),
            window: None,
            window_focused: true,
        };
        app.open_tab_state();
        let task = Task::batch([
            app.focus_active_task(),
            window::oldest().map(Message::WindowResolved),
        ]);
        (app, task)
    }

    pub fn window_title(&self) -> String {
        match self.tabs.get(self.active) {
            Some(tab) => format!("{} — Terminal — RocketDesktop", tab.title),
            None => "Terminal — RocketDesktop".to_string(),
        }
    }

    pub fn active_tab(&self) -> Option<&TerminalTab> {
        self.tabs.get(self.active)
    }

    pub fn subscription(_app: &TerminalApp) -> Subscription<Message> {
        let events = iced::event::listen_with(|event, _status, window_id| match event {
            iced::Event::Window(window::Event::Focused) => {
                Some(Message::WindowFocused(window_id, true))
            }
            iced::Event::Window(window::Event::Unfocused) => {
                Some(Message::WindowFocused(window_id, false))
            }
            iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                map_shortcut(key.as_ref(), modifiers).map(Message::Shortcut)
            }
            _ => None,
        });
        let resize = window::resize_events().map(|(id, _)| Message::WindowResolved(Some(id)));
        Subscription::batch([events, resize])
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Tab(action) => self.update_tab(action),
            Message::Terminal(action) => self.update_terminal(action),
            Message::Shortcut(shortcut) => self.handle_shortcut(shortcut),
            Message::ThemeToggled => {
                self.toggle_theme();
                Task::none()
            }
            Message::HeaderBar(action) => {
                let Some(window_id) = self.window else {
                    return Task::none();
                };
                action.task(window_id)
            }
            Message::WindowResolved(id) => {
                self.window = id;
                Task::none()
            }
            Message::WindowFocused(id, focused) => {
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
                    self.focus_active_task()
                } else {
                    Task::none()
                }
            }
            TabAction::Close(id) => self.close_tab(id),
            TabAction::RenameStart(id) => self.start_rename(id),
            TabAction::RenameInput(value) => {
                if let Some(dialog) = &mut self.rename {
                    dialog.value = value;
                    dialog.error = None;
                }
                Task::none()
            }
            TabAction::RenameSubmit => self.submit_rename(),
            TabAction::RenameCancel => {
                self.rename = None;
                self.focus_active_task()
            }
        }
    }

    fn update_terminal(&mut self, action: TerminalAction) -> Task<Message> {
        match action {
            TerminalAction::InputChanged(value) => {
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    tab.input = value;
                    tab.history_index = None;
                    tab.history_draft.clear();
                }
                Task::none()
            }
            TerminalAction::Submit => self.submit_active(),
            TerminalAction::Clear => self.clear_active(),
            TerminalAction::Scrolled { tab_id, y } => {
                if let Some(tab) = self.tab_mut(tab_id)
                    && y.is_finite()
                {
                    tab.scroll_y = y.clamp(0.0, 1.0);
                }
                Task::none()
            }
        }
    }

    fn handle_shortcut(&mut self, shortcut: Shortcut) -> Task<Message> {
        // Com o diálogo de renomear aberto, só Escape e o próprio campo têm efeito.
        if self.rename.is_some() {
            return match shortcut {
                Shortcut::Escape => {
                    self.rename = None;
                    self.focus_active_task()
                }
                _ => Task::none(),
            };
        }

        match shortcut {
            Shortcut::NewTab => self.new_tab(),
            Shortcut::CloseTab => self
                .active_tab()
                .map(|tab| tab.id)
                .map_or(Task::none(), |id| self.close_tab(id)),
            Shortcut::Clear => self.clear_active(),
            Shortcut::HistoryPrevious => self.history_move(true),
            Shortcut::HistoryNext => self.history_move(false),
            Shortcut::Rename => self
                .active_tab()
                .map(|tab| tab.id)
                .map_or(Task::none(), |id| self.start_rename(id)),
            Shortcut::Escape => Task::none(),
        }
    }

    fn new_tab(&mut self) -> Task<Message> {
        if self.rename.is_some() {
            return Task::none();
        }
        let id = self.open_tab_state();
        Task::batch([
            operation::focus(TERMINAL_INPUT_ID),
            operation::snap_to_end(scroll_id(id)),
        ])
    }

    fn open_tab_state(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let tab = TerminalTab::new(id, format!("Terminal {id}"));
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        id
    }

    fn close_tab(&mut self, id: u64) -> Task<Message> {
        // A última aba nunca é fechada; `exit` nela apenas limpa a saída.
        if self.tabs.len() <= 1 {
            return Task::none();
        }
        let Some(index) = self.index_of(id) else {
            return Task::none();
        };
        if self
            .rename
            .as_ref()
            .is_some_and(|dialog| dialog.tab_id == id)
        {
            self.rename = None;
        }
        self.tabs.remove(index);
        if index < self.active {
            self.active -= 1;
        } else if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        }
        self.focus_active_task()
    }

    fn start_rename(&mut self, id: u64) -> Task<Message> {
        let Some(tab) = self.tab(id) else {
            return Task::none();
        };
        self.rename = Some(RenameDialog {
            tab_id: id,
            value: tab.title.clone(),
            error: None,
        });
        operation::focus(RENAME_INPUT_ID)
    }

    fn submit_rename(&mut self) -> Task<Message> {
        let Some(dialog) = self.rename.clone() else {
            return Task::none();
        };
        let value = dialog.value.trim().to_string();
        if value.is_empty() {
            if let Some(dialog) = &mut self.rename {
                dialog.error = Some("O nome da aba não pode ficar vazio.".to_string());
            }
            return Task::none();
        }
        if let Some(tab) = self.tab_mut(dialog.tab_id) {
            tab.title = value;
        }
        self.rename = None;
        self.focus_active_task()
    }

    fn clear_active(&mut self) -> Task<Message> {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return Task::none();
        };
        tab.lines.clear();
        tab.scroll_y = 0.0;
        let id = tab.id;
        Task::batch([
            operation::focus(TERMINAL_INPUT_ID),
            operation::snap_to(
                scroll_id(id),
                RelativeOffset {
                    x: None,
                    y: Some(0.0),
                },
            ),
        ])
    }

    fn history_move(&mut self, previous: bool) -> Task<Message> {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return Task::none();
        };
        let changed = if previous {
            tab.history_previous()
        } else {
            tab.history_next()
        };
        if changed {
            Task::batch([
                operation::focus(TERMINAL_INPUT_ID),
                operation::move_cursor_to_end(TERMINAL_INPUT_ID),
            ])
        } else {
            Task::none()
        }
    }

    fn submit_active(&mut self) -> Task<Message> {
        let tab_count = self.tabs.len();
        let fs = Arc::clone(&self.fs);

        let step = {
            let Some(tab) = self.tabs.get_mut(self.active) else {
                return Task::none();
            };
            let raw = tab.input.trim().to_string();
            tab.input.clear();
            tab.history_index = None;
            tab.history_draft.clear();

            if raw.is_empty() {
                return operation::focus(TERMINAL_INPUT_ID);
            }

            let prompt = tab.prompt();
            tab.lines
                .push(OutputLine::new(LineKind::Command, format!("{prompt}{raw}")));

            if tab.history.last().map(|last| last != &raw).unwrap_or(true) {
                tab.history.push(raw.clone());
            }

            let outcome = execute_command(&fs, tab, &raw);
            if outcome.exit {
                if tab_count > 1 {
                    SubmitStep::Close(tab.id)
                } else {
                    tab.lines.clear();
                    tab.scroll_y = 0.0;
                    SubmitStep::Clear(tab.id)
                }
            } else if outcome.clear {
                tab.lines.clear();
                tab.scroll_y = 0.0;
                SubmitStep::Clear(tab.id)
            } else {
                tab.lines.extend(outcome.lines);
                tab.scroll_y = 1.0;
                SubmitStep::Output(tab.id)
            }
        };

        match step {
            SubmitStep::Close(id) => self.close_tab(id),
            SubmitStep::Clear(id) => Task::batch([
                operation::focus(TERMINAL_INPUT_ID),
                operation::snap_to(
                    scroll_id(id),
                    RelativeOffset {
                        x: None,
                        y: Some(0.0),
                    },
                ),
            ]),
            SubmitStep::Output(id) => Task::batch([
                operation::focus(TERMINAL_INPUT_ID),
                operation::snap_to_end(scroll_id(id)),
            ]),
        }
    }

    fn focus_active_task(&self) -> Task<Message> {
        let Some(tab) = self.tabs.get(self.active) else {
            return Task::none();
        };
        Task::batch([
            operation::focus(TERMINAL_INPUT_ID),
            operation::snap_to(
                scroll_id(tab.id),
                RelativeOffset {
                    x: None,
                    y: Some(tab.scroll_y.clamp(0.0, 1.0)),
                },
            ),
        ])
    }

    fn toggle_theme(&mut self) {
        self.theme_mode = match self.theme_mode {
            ThemeMode::Dark => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
        };
        let tokens = config::builtin_theme(self.theme_mode);
        self.theme = RdeTheme::from_tokens(tokens.clone());
        let config = TerminalConfig {
            theme_mode: self.theme_mode,
            ..TerminalConfig::default()
        };
        if let Err(error) = config.save() {
            tracing::warn!(%error, "não foi possível salvar o config.ron do terminal");
        }
        if let Err(error) = config::save_theme(&tokens) {
            tracing::warn!(%error, "não foi possível salvar o theme.ron do terminal");
        }
    }

    fn index_of(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }

    fn tab(&self, id: u64) -> Option<&TerminalTab> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    fn tab_mut(&mut self, id: u64) -> Option<&mut TerminalTab> {
        self.tabs.iter_mut().find(|tab| tab.id == id)
    }
}

fn map_shortcut(key: Key<&str>, modifiers: Modifiers) -> Option<Shortcut> {
    let ctrl = modifiers.control();
    let shift = modifiers.shift();
    let alt = modifiers.alt();

    if ctrl && !alt && !shift {
        if let Key::Character(character) = key {
            if character.eq_ignore_ascii_case("t") {
                return Some(Shortcut::NewTab);
            }
            if character.eq_ignore_ascii_case("w") {
                return Some(Shortcut::CloseTab);
            }
            if character.eq_ignore_ascii_case("l") {
                return Some(Shortcut::Clear);
            }
        }
    }

    match key {
        Key::Named(Named::F2) if !ctrl && !alt => Some(Shortcut::Rename),
        Key::Named(Named::Escape) => Some(Shortcut::Escape),
        Key::Named(Named::ArrowUp) if !ctrl && !alt && !shift => Some(Shortcut::HistoryPrevious),
        Key::Named(Named::ArrowDown) if !ctrl && !alt && !shift => Some(Shortcut::HistoryNext),
        _ => None,
    }
}

fn execute_command(
    fs: &Arc<Mutex<VirtualFs>>,
    tab: &mut TerminalTab,
    line: &str,
) -> CommandOutcome {
    let trimmed = line.trim();
    let (command, rest) = match trimmed.find(char::is_whitespace) {
        Some(index) => (&trimmed[..index], trimmed[index..].trim_start()),
        None => (trimmed, ""),
    };

    match command {
        "help" => CommandOutcome::output(
            [
                "Comandos disponíveis:",
                "  help              lista os comandos",
                "  clear             limpa a saída da aba",
                "  echo <texto>      imprime o texto",
                "  pwd               mostra o diretório atual",
                "  ls [caminho]      lista arquivos e diretórios",
                "  cd [dir]          muda de diretório",
                "  cat <arquivo>     mostra o conteúdo do arquivo",
                "  mkdir <dir>       cria um diretório",
                "  touch <arquivo>   cria um arquivo vazio",
                "  date              mostra a data e hora atuais",
                "  whoami            mostra o usuário atual",
                "  exit              fecha a aba (ou limpa, se for a última)",
            ]
            .into_iter()
            .map(|text| OutputLine::new(LineKind::Output, text))
            .collect(),
        ),
        "clear" => CommandOutcome::clear(),
        "echo" => CommandOutcome::text(LineKind::Output, rest),
        "pwd" => CommandOutcome::text(LineKind::Output, tab.cwd.clone()),
        "ls" => match lock_fs(fs).and_then(|guard| guard.list(&tab.cwd, rest)) {
            Ok(entries) => CommandOutcome::output(
                entries
                    .into_iter()
                    .map(|entry| OutputLine::new(LineKind::Output, entry))
                    .collect(),
            ),
            Err(error) => CommandOutcome::error(error),
        },
        "cd" => {
            let result = lock_fs(fs).and_then(|guard| guard.change_dir(&tab.cwd, rest));
            match result {
                Ok(path) => {
                    tab.cwd = path;
                    CommandOutcome::output(Vec::new())
                }
                Err(error) => CommandOutcome::error(error),
            }
        }
        "cat" => match lock_fs(fs).and_then(|guard| guard.read_file(&tab.cwd, rest)) {
            Ok(contents) => CommandOutcome::output(
                contents
                    .lines()
                    .map(|line| OutputLine::new(LineKind::Output, line.to_string()))
                    .collect(),
            ),
            Err(error) => CommandOutcome::error(error),
        },
        "mkdir" => match lock_fs_mut(fs).and_then(|mut guard| guard.make_dir(&tab.cwd, rest)) {
            Ok(()) => CommandOutcome::output(Vec::new()),
            Err(error) => CommandOutcome::error(error),
        },
        "touch" => match lock_fs_mut(fs).and_then(|mut guard| guard.touch(&tab.cwd, rest)) {
            Ok(()) => CommandOutcome::output(Vec::new()),
            Err(error) => CommandOutcome::error(error),
        },
        "date" => CommandOutcome::text(
            LineKind::Output,
            Local::now().format("%a %b %d %H:%M:%S %Z %Y").to_string(),
        ),
        "whoami" => CommandOutcome::text(LineKind::Output, "user"),
        "exit" => CommandOutcome::exit(),
        "" => CommandOutcome::output(Vec::new()),
        other => CommandOutcome::error(format!("comando não encontrado: {other}")),
    }
}

fn lock_fs(fs: &Arc<Mutex<VirtualFs>>) -> Result<std::sync::MutexGuard<'_, VirtualFs>, String> {
    fs.lock()
        .map_err(|_| "filesystem virtual indisponível".to_string())
}

fn lock_fs_mut(fs: &Arc<Mutex<VirtualFs>>) -> Result<std::sync::MutexGuard<'_, VirtualFs>, String> {
    fs.lock()
        .map_err(|_| "filesystem virtual indisponível".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app_with_one_tab() -> TerminalApp {
        let mut app = TerminalApp {
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            rename: None,
            theme_mode: ThemeMode::Dark,
            theme: RdeTheme::from_tokens(config::builtin_theme(ThemeMode::Dark)),
            fs: Arc::new(Mutex::new(VirtualFs::new())),
            window: None,
            window_focused: true,
        };
        app.open_tab_state();
        app
    }

    #[test]
    fn each_tab_has_isolated_cwd_history_and_output() {
        let mut app = app_with_one_tab();
        let first_id = app.tabs[0].id;

        // Executa `cd Documents` na primeira aba.
        app.tabs[0].input = "cd Documents".into();
        let _ = app.submit_active();
        assert_eq!(app.tabs[0].cwd, "/home/user/Documents");
        assert!(app.tabs[0].history.contains(&"cd Documents".to_string()));

        // Nova aba começa em HOME e sem histórico.
        let _ = app.new_tab();
        let second_id = app.tabs[1].id;
        assert_ne!(first_id, second_id);
        assert_eq!(app.tabs[1].cwd, HOME);
        assert!(app.tabs[1].history.is_empty());
        assert_eq!(app.tabs[1].lines.len(), 1);

        // Voltar para a primeira preserva seu estado.
        let _ = app.update(Message::Tab(TabAction::Select(first_id)));
        assert_eq!(app.active, 0);
        assert_eq!(app.tabs[0].cwd, "/home/user/Documents");
    }

    #[test]
    fn last_tab_cannot_be_closed_and_exit_clears_it() {
        let mut app = app_with_one_tab();
        let id = app.tabs[0].id;
        let _ = app.close_tab(id);
        assert_eq!(app.tabs.len(), 1);

        app.tabs[0].input = "echo ola".into();
        let _ = app.submit_active();
        assert!(app.tabs[0].lines.iter().any(|line| line.text == "ola"));

        app.tabs[0].input = "exit".into();
        let _ = app.submit_active();
        assert_eq!(app.tabs.len(), 1);
        assert!(app.tabs[0].lines.is_empty());
    }

    #[test]
    fn history_navigation_restores_draft() {
        let mut app = app_with_one_tab();
        for command in ["echo um", "echo dois"] {
            app.tabs[0].input = command.into();
            let _ = app.submit_active();
        }
        app.tabs[0].input = "rascunho".into();
        assert!(app.tabs[0].history_previous());
        assert_eq!(app.tabs[0].input, "echo dois");
        assert!(app.tabs[0].history_previous());
        assert_eq!(app.tabs[0].input, "echo um");
        assert!(!app.tabs[0].history_previous());
        assert!(app.tabs[0].history_next());
        assert_eq!(app.tabs[0].input, "echo dois");
        assert!(app.tabs[0].history_next());
        assert_eq!(app.tabs[0].input, "rascunho");
    }

    #[test]
    fn virtual_fs_commands_work_through_execute_command() {
        let mut app = app_with_one_tab();
        let fs = Arc::clone(&app.fs);

        app.tabs[0].input = "mkdir testes".into();
        let _ = app.submit_active();
        app.tabs[0].input = "touch testes/arquivo.txt".into();
        let _ = app.submit_active();
        app.tabs[0].input = "ls testes".into();
        let _ = app.submit_active();
        assert!(
            app.tabs[0]
                .lines
                .iter()
                .any(|line| line.text == "arquivo.txt")
        );
        assert!(fs.lock().unwrap().list(HOME, "testes").is_ok());

        let outcome = execute_command(&fs, &mut app.tabs[0], "nao-existe");
        assert!(
            outcome
                .lines
                .iter()
                .any(|line| line.kind == LineKind::Error)
        );
    }
}
