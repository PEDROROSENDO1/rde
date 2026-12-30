//! Estado, mensagens e efeitos do terminal do RocketDesktop.
//!
//! Cada aba é uma sessão real em um pseudo-terminal (PTY) executando o shell
//! do usuário. A emulação VT (cores, cursor, tela alternativa, histórico,
//! seleção, mouse e redimensionamento) é feita pelo `alacritty_terminal` via
//! `iced_term`; este módulo só conecta abas, atalhos, tema e ciclo de vida.

use crate::config::{self, TerminalConfig};
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::widget::operation;
use iced::{Font, Subscription, Task, window};
use iced_term::actions::Action as TerminalWidgetAction;
use iced_term::bindings::{BindingAction, InputKind, KeyboardBinding};
use iced_term::settings::{BackendSettings, FontSettings, Settings, ThemeSettings};
use iced_term::{
    ColorPalette, Command as TerminalCommand, Event as TerminalEvent, TermMode, Terminal,
};
use rde_core::ThemeMode;
use rde_ui::RdeTheme;
use rde_ui::prelude::{color, color_rgba, mix};
use std::collections::HashMap;
use std::path::PathBuf;

pub const RENAME_INPUT_ID: &str = "rde_terminal_rename";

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

/// Atalhos globais capturados pela `Subscription` de teclado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    NewTab,
    CloseTab,
    Rename,
    Escape,
}

/// Mensagens de topo do aplicativo, segmentadas por responsabilidade.
#[derive(Debug, Clone)]
pub enum Message {
    Tab(TabAction),
    Shortcut(Shortcut),
    TerminalEvent(TerminalEvent),
    ThemeToggled,
    HeaderBar(rde_ui::HeaderBarAction),
    WindowResolved(Option<window::Id>),
    WindowResized(window::Id, iced::Size),
    WindowFocused(window::Id, bool),
}

/// Estado de uma aba: uma sessão de terminal real (PTY + emulador VT).
pub struct TerminalTab {
    pub id: u64,
    pub title: String,
    pub shell: String,
    pub term: Terminal,
}

pub struct TerminalApp {
    pub tabs: Vec<TerminalTab>,
    pub active: usize,
    next_id: u64,
    pub rename: Option<RenameDialog>,
    pub theme_mode: ThemeMode,
    pub theme: RdeTheme,
    window: Option<window::Id>,
    pub window_focused: bool,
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
            window: None,
            window_focused: true,
        };
        let mut task = window::oldest().map(Message::WindowResolved);
        if let Some(id) = app.open_tab_state() {
            task = Task::batch([app.focus_tab_task(id), task]);
        }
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

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subscriptions = vec![global_events_subscription()];
        for tab in &self.tabs {
            subscriptions.push(tab.term.subscription().map(Message::TerminalEvent));
        }
        Subscription::batch(subscriptions)
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Tab(action) => self.update_tab(action),
            Message::Shortcut(shortcut) => self.handle_shortcut(shortcut),
            Message::TerminalEvent(event) => self.update_terminal_event(event),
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
                if let Some(id) = id {
                    window::size(id).map(move |size| Message::WindowResized(id, size))
                } else {
                    Task::none()
                }
            }
            Message::WindowResized(id, size) => {
                self.window = Some(id);
                rde_ui::apply_window_blur(id, size, false)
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
            TabAction::Close(id) => self.close_tab(id, false),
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

    fn update_terminal_event(&mut self, event: TerminalEvent) -> Task<Message> {
        let TerminalEvent::BackendCall(term_id, cmd) = event;
        let action = match self.tab_mut(term_id) {
            Some(tab) => tab.term.handle(TerminalCommand::ProxyToBackend(cmd)),
            None => return Task::none(),
        };

        match action {
            TerminalWidgetAction::Shutdown => self.close_tab(term_id, true),
            TerminalWidgetAction::ChangeTitle(title) => {
                if let Some(tab) = self.tab_mut(term_id) {
                    let title = title.trim();
                    if !title.is_empty() {
                        tab.title = title.to_string();
                    }
                }
                Task::none()
            }
            TerminalWidgetAction::Ignore => Task::none(),
        }
    }

    fn handle_shortcut(&mut self, shortcut: Shortcut) -> Task<Message> {
        // Com o diálogo de renomear aberto, só Escape tem efeito no app.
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
                .map_or(Task::none(), |id| self.close_tab(id, true)),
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
        match self.open_tab_state() {
            Some(id) => self.focus_tab_task(id),
            None => Task::none(),
        }
    }

    fn open_tab_state(&mut self) -> Option<u64> {
        let id = self.next_id;
        let palette = palette_from_theme(&self.theme);
        match spawn_terminal(id, palette) {
            Ok((term, shell)) => {
                self.next_id += 1;
                self.tabs.push(TerminalTab {
                    id,
                    title: format!("Terminal {id}"),
                    shell,
                    term,
                });
                self.active = self.tabs.len() - 1;
                Some(id)
            }
            Err(error) => {
                tracing::error!(%error, "não foi possível iniciar uma sessão de terminal");
                eprintln!("rde-terminal: {error}");
                None
            }
        }
    }

    fn close_tab(&mut self, id: u64, close_window_on_last: bool) -> Task<Message> {
        let Some(index) = self.index_of(id) else {
            return Task::none();
        };
        if self.tabs.len() <= 1 {
            // A última aba só fecha junto com a janela (como no foot/gnome-console).
            return if close_window_on_last {
                self.close_window_task()
            } else {
                Task::none()
            };
        }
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

    fn close_window_task(&self) -> Task<Message> {
        match self.window {
            Some(id) => window::close(id),
            None => window::latest().and_then(window::close),
        }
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

    fn focus_active_task(&self) -> Task<Message> {
        match self.tabs.get(self.active) {
            Some(tab) => operation::focus(tab.term.widget_id().clone()),
            None => Task::none(),
        }
    }

    fn focus_tab_task(&self, id: u64) -> Task<Message> {
        match self.tab(id) {
            Some(tab) => operation::focus(tab.term.widget_id().clone()),
            None => Task::none(),
        }
    }

    fn toggle_theme(&mut self) {
        self.theme_mode = match self.theme_mode {
            ThemeMode::Dark => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
        };
        let tokens = config::builtin_theme(self.theme_mode);
        self.theme = RdeTheme::from_tokens(tokens.clone());
        let palette = palette_from_theme(&self.theme);
        for tab in &mut self.tabs {
            tab.term
                .handle(TerminalCommand::ChangeTheme(Box::new(palette.clone())));
        }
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

fn global_events_subscription() -> Subscription<Message> {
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
    let opened = window::open_events().map(|id| Message::WindowResolved(Some(id)));
    let resize = window::resize_events().map(|(id, size)| Message::WindowResized(id, size));
    Subscription::batch([events, opened, resize])
}

fn spawn_terminal(id: u64, palette: ColorPalette) -> Result<(Terminal, String), String> {
    let candidates = shell_candidates();
    let mut last_error = String::new();
    for program in candidates {
        let settings = terminal_settings(&program, palette.clone());
        match Terminal::new(id, settings) {
            Ok(mut term) => {
                term.handle(TerminalCommand::AddBindings(reserved_bindings()));
                return Ok((term, program));
            }
            Err(error) => last_error = format!("{program}: {error}"),
        }
    }
    Err(format!(
        "não foi possível iniciar nenhum shell ({last_error})"
    ))
}

fn shell_candidates() -> Vec<String> {
    let mut candidates = Vec::new();
    if let Ok(shell) = std::env::var("SHELL") {
        let shell = shell.trim().to_string();
        if !shell.is_empty() {
            candidates.push(shell);
        }
    }
    for fallback in ["/bin/bash", "/bin/sh"] {
        if !candidates.iter().any(|program| program == fallback) {
            candidates.push(fallback.to_string());
        }
    }
    candidates
}

fn terminal_settings(program: &str, palette: ColorPalette) -> Settings {
    let mut env = HashMap::new();
    env.insert("TERM".to_string(), "xterm-256color".to_string());
    env.insert("COLORTERM".to_string(), "truecolor".to_string());
    env.insert("TERM_PROGRAM".to_string(), "rde-terminal".to_string());

    let working_directory = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_dir());

    Settings {
        font: FontSettings {
            size: 14.0,
            scale_factor: 1.25,
            font_type: Font::MONOSPACE,
        },
        theme: ThemeSettings::new(Box::new(palette)),
        backend: BackendSettings {
            program: program.to_string(),
            args: Vec::new(),
            env,
            working_directory,
        },
    }
}

/// Atalhos da UI que não devem chegar ao shell (o app trata na subscription).
fn reserved_bindings() -> Vec<(KeyboardBinding, BindingAction)> {
    iced_term::generate_bindings!(
        KeyboardBinding;
        "t", Modifiers::SHIFT | Modifiers::COMMAND; BindingAction::Ignore;
        "w", Modifiers::SHIFT | Modifiers::COMMAND; BindingAction::Ignore;
        F2; BindingAction::Ignore;
    )
}

fn map_shortcut(key: Key<&str>, modifiers: Modifiers) -> Option<Shortcut> {
    let ctrl = modifiers.control();
    let shift = modifiers.shift();
    let alt = modifiers.alt();

    // Ctrl+Shift+T/W são atalhos da UI; Ctrl+T/W ficam para o shell.
    if ctrl && shift && !alt {
        if let Key::Character(character) = key {
            if character.eq_ignore_ascii_case("t") {
                return Some(Shortcut::NewTab);
            }
            if character.eq_ignore_ascii_case("w") {
                return Some(Shortcut::CloseTab);
            }
        }
    }

    match key {
        Key::Named(Named::F2) if !ctrl && !alt && !shift => Some(Shortcut::Rename),
        Key::Named(Named::Escape) => Some(Shortcut::Escape),
        _ => None,
    }
}

/// Converte os tokens do tema do RDE para a paleta do emulador de terminal.
pub fn palette_from_theme(theme: &RdeTheme) -> ColorPalette {
    let tokens = &theme.tokens;
    let dark = theme.is_dark();
    let bg = color_rgba(tokens.surfaces.window_bg_rgba);
    let fg = color(tokens.text_rgb);
    let red = color(tokens.surfaces.danger_rgb);
    let green = color(tokens.surfaces.success_rgb);
    let yellow = color(tokens.surfaces.warning_rgb);
    let blue = color(tokens.accent_rgb);
    let magenta = if dark {
        iced::Color::from_rgb8(0xc6, 0x78, 0xdd)
    } else {
        iced::Color::from_rgb8(0x9b, 0x3f, 0xb5)
    };
    let cyan = if dark {
        iced::Color::from_rgb8(0x56, 0xb6, 0xc2)
    } else {
        iced::Color::from_rgb8(0x00, 0x7b, 0x8a)
    };
    let black = if dark {
        mix(bg, fg, 0.15)
    } else {
        iced::Color::from_rgb8(0x1b, 0x1e, 0x23)
    };
    let white = iced::Color::from_rgb8(0xd8, 0xdc, 0xe3);
    let bright_black = mix(fg, bg, 0.45);

    let lighten = |c: iced::Color| mix(c, iced::Color::WHITE, if dark { 0.25 } else { 0.15 });
    let dim = |c: iced::Color| mix(c, bg, 0.4);

    palette_fields(
        bg,
        fg,
        black,
        red,
        green,
        yellow,
        blue,
        magenta,
        cyan,
        white,
        bright_black,
        lighten(red),
        lighten(green),
        lighten(yellow),
        lighten(blue),
        lighten(magenta),
        lighten(cyan),
        lighten(white),
        mix(fg, bg, 0.35),
        dim(black),
        dim(red),
        dim(green),
        dim(yellow),
        dim(blue),
        dim(magenta),
        dim(cyan),
        dim(white),
    )
}

#[allow(clippy::too_many_arguments)]
fn palette_fields(
    background: iced::Color,
    foreground: iced::Color,
    black: iced::Color,
    red: iced::Color,
    green: iced::Color,
    yellow: iced::Color,
    blue: iced::Color,
    magenta: iced::Color,
    cyan: iced::Color,
    white: iced::Color,
    bright_black: iced::Color,
    bright_red: iced::Color,
    bright_green: iced::Color,
    bright_yellow: iced::Color,
    bright_blue: iced::Color,
    bright_magenta: iced::Color,
    bright_cyan: iced::Color,
    bright_white: iced::Color,
    dim_foreground: iced::Color,
    dim_black: iced::Color,
    dim_red: iced::Color,
    dim_green: iced::Color,
    dim_yellow: iced::Color,
    dim_blue: iced::Color,
    dim_magenta: iced::Color,
    dim_cyan: iced::Color,
    dim_white: iced::Color,
) -> ColorPalette {
    ColorPalette {
        foreground: hex(foreground),
        background: hex(background),
        black: hex(black),
        red: hex(red),
        green: hex(green),
        yellow: hex(yellow),
        blue: hex(blue),
        magenta: hex(magenta),
        cyan: hex(cyan),
        white: hex(white),
        bright_black: hex(bright_black),
        bright_red: hex(bright_red),
        bright_green: hex(bright_green),
        bright_yellow: hex(bright_yellow),
        bright_blue: hex(bright_blue),
        bright_magenta: hex(bright_magenta),
        bright_cyan: hex(bright_cyan),
        bright_white: hex(bright_white),
        bright_foreground: None,
        dim_foreground: hex(dim_foreground),
        dim_black: hex(dim_black),
        dim_red: hex(dim_red),
        dim_green: hex(dim_green),
        dim_yellow: hex(dim_yellow),
        dim_blue: hex(dim_blue),
        dim_magenta: hex(dim_magenta),
        dim_cyan: hex(dim_cyan),
        dim_white: hex(dim_white),
    }
}

fn hex(color: iced::Color) -> String {
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}",
        channel(color.r),
        channel(color.g),
        channel(color.b)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_use_ctrl_shift_and_leave_ctrl_letters_to_the_shell() {
        let ctrl_shift = Modifiers::CTRL | Modifiers::SHIFT;
        assert_eq!(
            map_shortcut(Key::Character("t"), ctrl_shift),
            Some(Shortcut::NewTab)
        );
        assert_eq!(
            map_shortcut(Key::Character("w"), ctrl_shift),
            Some(Shortcut::CloseTab)
        );
        assert_eq!(map_shortcut(Key::Character("t"), Modifiers::CTRL), None);
        assert_eq!(map_shortcut(Key::Character("c"), Modifiers::CTRL), None);
        assert_eq!(
            map_shortcut(Key::Named(Named::F2), Modifiers::empty()),
            Some(Shortcut::Rename)
        );
        assert_eq!(
            map_shortcut(Key::Named(Named::Escape), Modifiers::empty()),
            Some(Shortcut::Escape)
        );
    }

    #[test]
    fn palette_uses_theme_background_and_valid_hex_colors() {
        let theme = RdeTheme::from_tokens(config::builtin_theme(ThemeMode::Dark));
        let palette = palette_from_theme(&theme);
        for color in [
            &palette.foreground,
            &palette.background,
            &palette.red,
            &palette.bright_blue,
            &palette.dim_white,
        ] {
            assert!(color.starts_with('#'));
            assert_eq!(color.len(), 7);
        }
        assert_eq!(
            palette.background,
            hex(color_rgba(theme.tokens.surfaces.window_bg_rgba))
        );
        assert_ne!(palette.foreground, palette.background);
    }

    #[test]
    fn terminal_settings_force_term_and_truecolor() {
        let theme = RdeTheme::from_tokens(config::builtin_theme(ThemeMode::Dark));
        let settings = terminal_settings("/bin/sh", palette_from_theme(&theme));
        assert_eq!(settings.backend.program, "/bin/sh");
        assert_eq!(
            settings.backend.env.get("TERM").map(String::as_str),
            Some("xterm-256color")
        );
        assert_eq!(
            settings.backend.env.get("COLORTERM").map(String::as_str),
            Some("truecolor")
        );
    }
}
