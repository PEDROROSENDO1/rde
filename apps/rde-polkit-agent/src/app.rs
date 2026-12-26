//! Estado e atualização do agente de autenticação Polkit do RDE.
//!
//! Roda como um `iced::daemon` sem janela inicial: cada solicitação do polkitd
//! abre uma janela de diálogo própria e a fecha ao terminar (funciona também em
//! Wayland, onde janelas ocultas não são suportadas).

use crate::agent::{self, UiEvent};
use crate::view;
use futures::StreamExt as _;
use iced::keyboard::{Key, key::Named};
use iced::{Color, Size, Subscription, Task, window};
use iced_layershell::actions::ActionCallback;
use iced_layershell::reexport::{Anchor, KeyboardInteractivity, Layer};
use iced_layershell::settings::{LayerShellSettings, Settings as LayerSettings, StartMode};
use rde_core::{RdeConfig, ThemeTokens};
use rde_ui::RdeTheme;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use zeroize::Zeroize;

pub const PASSWORD_INPUT_ID: &str = "rde_polkit_password";

static EVENT_RECEIVER: OnceLock<Mutex<Option<futures::channel::mpsc::UnboundedReceiver<UiEvent>>>> =
    OnceLock::new();

pub struct AuthSession {
    pub cookie: String,
    pub action_id: String,
    pub message: String,
    pub details: Vec<(String, String)>,
    pub username: String,
    pub prompt: String,
    pub echo: bool,
    pub error: Option<String>,
    pub info: Option<String>,
    pub password: String,
    pub waiting: bool,
    responder: std::sync::mpsc::Sender<String>,
    cancel: Arc<AtomicBool>,
}

impl Drop for AuthSession {
    fn drop(&mut self) {
        self.password.zeroize();
        self.cancel.store(true, Ordering::SeqCst);
    }
}

#[iced_layershell::to_layer_message(multi)]
#[derive(Clone, Debug)]
pub enum Message {
    Agent(UiEvent),
    Input(String),
    Submit,
    Cancel,
    CloseRequested(window::Id),
    MainWindowResolved(Option<window::Id>),
}

pub struct AgentApp {
    pub theme: RdeTheme,
    pub sessions: VecDeque<AuthSession>,
    pub layer_shell: bool,
    window: Option<window::Id>,
    layer_active: bool,
}

impl AgentApp {
    pub fn boot() -> (Self, Task<Message>) {
        let config = RdeConfig::load();
        let theme = RdeTheme::from_tokens(ThemeTokens::load_for(config.theme_mode));

        let (tx, rx) = futures::channel::mpsc::unbounded::<UiEvent>();
        let _ = EVENT_RECEIVER.set(Mutex::new(Some(rx)));
        rde_core::append_log("polkit", "agente Polkit iniciado");
        if let Err(err) = agent::spawn_service(tx) {
            tracing::warn!(%err, "não foi possível iniciar o agente Polkit");
            rde_core::append_log(
                "polkit",
                &format!("não foi possível iniciar o agente Polkit: {err}"),
            );
        }

        let layer_shell = use_layer_shell();
        let app = Self {
            theme,
            sessions: VecDeque::new(),
            layer_shell,
            window: None,
            layer_active: false,
        };
        let task = if layer_shell {
            window::oldest().map(Message::MainWindowResolved)
        } else {
            Task::none()
        };
        (app, task)
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let agent_events = Subscription::run(event_stream).map(Message::Agent);
        let close_requests = window::close_requests().map(Message::CloseRequested);
        let keyboard = iced::event::listen_with(|event, status, _window| match event {
            iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, .. })
                if matches!(key.as_ref(), Key::Named(Named::Escape))
                    && status != iced::event::Status::Captured =>
            {
                Some(Message::Cancel)
            }
            _ => None,
        });
        let close_requests = if self.layer_shell {
            Subscription::none()
        } else {
            close_requests
        };
        Subscription::batch([agent_events, close_requests, keyboard])
    }

    pub fn active(&self) -> Option<&AuthSession> {
        self.sessions.front()
    }

    pub fn active_mut(&mut self) -> Option<&mut AuthSession> {
        self.sessions.front_mut()
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        let task = self.update_inner(message);
        if self.layer_shell {
            Task::batch([task, self.sync_layer()])
        } else {
            task
        }
    }

    fn update_inner(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::MainWindowResolved(id) => {
                if self.layer_shell {
                    self.window = id;
                }
            }
            Message::CloseRequested(id) => {
                if self.window == Some(id) {
                    self.window = None;
                }
                if let Some(mut session) = self.sessions.pop_front() {
                    session.cancel.store(true, Ordering::SeqCst);
                    session.password.zeroize();
                }
                if !self.sessions.is_empty() {
                    return self.open_window();
                }
            }
            Message::Agent(event) => match event {
                UiEvent::Begin {
                    cookie,
                    action_id,
                    message,
                    details,
                    identities,
                    responder,
                    cancel,
                    ..
                } => {
                    let username = identities
                        .iter()
                        .find(|identity| identity.kind == "unix-user")
                        .map(|identity| identity.username.clone())
                        .unwrap_or_else(|| "usuário".to_string());
                    rde_core::append_log(
                        "polkit",
                        &format!(
                            "autenticação solicitada: ação={action_id} usuário={username} mensagem={message:?}"
                        ),
                    );
                    let was_empty = self.sessions.is_empty();
                    self.sessions.push_back(AuthSession {
                        cookie,
                        action_id,
                        message,
                        details,
                        username,
                        prompt: "Senha:".to_string(),
                        echo: false,
                        error: None,
                        info: None,
                        password: String::new(),
                        waiting: true,
                        responder,
                        cancel,
                    });
                    if was_empty {
                        return self.open_window();
                    }
                }
                UiEvent::Prompt { cookie, text, echo } => {
                    let is_active = self
                        .active()
                        .is_some_and(|session| session.cookie == cookie);
                    if let Some(session) = self.find_session_mut(&cookie) {
                        session.prompt = text.trim_end().to_string();
                        session.echo = echo;
                        session.waiting = false;
                    }
                    if is_active {
                        return focus_password();
                    }
                }
                UiEvent::Info { cookie, text } => {
                    if let Some(session) = self.find_session_mut(&cookie) {
                        session.info = Some(text);
                    }
                }
                UiEvent::Error { cookie, text } => {
                    let is_active = self
                        .active()
                        .is_some_and(|session| session.cookie == cookie);
                    if let Some(session) = self.find_session_mut(&cookie) {
                        session.error = Some(text);
                        session.waiting = false;
                    }
                    if is_active {
                        return focus_password();
                    }
                }
                UiEvent::Finished { cookie, success } => {
                    tracing::debug!(%cookie, success, "sessão de autenticação encerrada");
                    rde_core::append_log(
                        "polkit",
                        &format!("autenticação encerrada: cookie={cookie} sucesso={success}"),
                    );
                    if let Some(index) = self
                        .sessions
                        .iter()
                        .position(|session| session.cookie == cookie)
                    {
                        let was_active = index == 0;
                        if let Some(mut removed) = self.sessions.remove(index) {
                            removed.password.zeroize();
                        }
                        if was_active {
                            if !self.sessions.is_empty() {
                                return focus_password();
                            }
                            return self.close_window();
                        }
                    }
                }
            },
            Message::Input(value) => {
                if let Some(session) = self.active_mut() {
                    session.password.zeroize();
                    session.password = value;
                    if session.error.is_some() {
                        session.error = None;
                    }
                }
            }
            Message::Submit => {
                if let Some(session) = self.active_mut() {
                    if session.waiting {
                        return Task::none();
                    }
                    rde_core::append_log(
                        "polkit",
                        &format!("senha enviada para autenticação: ação={}", session.action_id),
                    );
                    let password = std::mem::take(&mut session.password);
                    session.waiting = true;
                    session.error = None;
                    if session.responder.send(password).is_err() {
                        session.waiting = false;
                        session.error = Some("A sessão de autenticação foi encerrada.".to_string());
                        return focus_password();
                    }
                }
            }
            Message::Cancel => {
                rde_core::append_log("polkit", "autenticação cancelada pelo usuário");
                return self.cancel_active();
            }
            // Ações internas geradas por `#[to_layer_message]` são tratadas
            // pelo runtime do iced_layershell.
            _ => {}
        }
        Task::none()
    }

    /// Ativa/desativa a superfície overlay persistente (input e teclado) no
    /// modo layer-shell. Fechada, ela não recebe cliques nem teclado.
    fn sync_layer(&mut self) -> Task<Message> {
        if !self.layer_shell {
            return Task::none();
        }
        let Some(id) = self.window else {
            return Task::none();
        };
        let active = !self.sessions.is_empty();
        if self.layer_active == active {
            return Task::none();
        }
        self.layer_active = active;
        Task::batch([
            Task::done(Message::SetInputRegion {
                id,
                callback: if active {
                    full_input_region()
                } else {
                    empty_input_region()
                },
            }),
            Task::done(Message::KeyboardInteractivityChange {
                id,
                keyboard_interactivity: if active {
                    KeyboardInteractivity::Exclusive
                } else {
                    KeyboardInteractivity::None
                },
            }),
        ])
    }

    fn find_session_mut(&mut self, cookie: &str) -> Option<&mut AuthSession> {
        self.sessions
            .iter_mut()
            .find(|session| session.cookie == cookie)
    }

    fn cancel_active(&mut self) -> Task<Message> {
        if let Some(mut session) = self.sessions.pop_front() {
            session.cancel.store(true, Ordering::SeqCst);
            session.password.zeroize();
        }
        if self.sessions.is_empty() {
            self.close_window()
        } else {
            focus_password()
        }
    }

    fn open_window(&mut self) -> Task<Message> {
        if self.layer_shell {
            return focus_password();
        }
        if self.window.is_some() {
            return focus_password();
        }
        let (id, open_task) = window::open(window_settings());
        self.window = Some(id);
        let open: Task<Message> = open_task.discard();
        Task::batch([open, focus_password()])
    }

    fn close_window(&mut self) -> Task<Message> {
        if self.layer_shell {
            return Task::none();
        }
        let Some(id) = self.window.take() else {
            return Task::none();
        };
        window::close(id)
    }
}

fn use_layer_shell() -> bool {
    if std::env::var_os("RDE_POLKIT_AGENT_WINDOWED").is_some() {
        return false;
    }
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty())
}

fn full_input_region() -> ActionCallback {
    ActionCallback::new(|region| region.add(0, 0, 1_000_000, 1_000_000))
}

fn empty_input_region() -> ActionCallback {
    ActionCallback::new(|_| {})
}

fn window_settings() -> window::Settings {
    window::Settings {
        size: Size::new(500.0, 430.0),
        min_size: Some(Size::new(440.0, 360.0)),
        position: window::Position::Centered,
        decorations: false,
        resizable: false,
        minimizable: false,
        ..window::Settings::default()
    }
}

fn focus_password() -> Task<Message> {
    let focus: Task<Message> = iced::widget::operation::focus(PASSWORD_INPUT_ID);
    let end: Task<Message> = iced::widget::operation::move_cursor_to_end(PASSWORD_INPUT_ID);
    Task::batch([focus, end])
}

fn event_stream() -> impl futures::Stream<Item = UiEvent> {
    let receiver = EVENT_RECEIVER
        .get()
        .and_then(|lock| lock.lock().ok().and_then(|mut guard| guard.take()));
    futures::stream::unfold(receiver, |state| async move {
        let mut receiver = state?;
        receiver.next().await.map(|event| (event, Some(receiver)))
    })
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    if use_layer_shell() {
        match run_layershell() {
            Ok(()) => return Ok(()),
            Err(err) => {
                tracing::warn!(%err, "falha no overlay layer-shell; usando janela comum");
            }
        }
    }
    run_windowed()?;
    Ok(())
}

fn run_windowed() -> iced::Result {
    let mut daemon = iced::daemon(AgentApp::boot, AgentApp::update, view::view_window)
        .title("Autenticação necessária — RocketDesktop")
        .subscription(AgentApp::subscription)
        .theme(|app: &AgentApp, _window| {
            if app.theme.is_dark() {
                iced::Theme::Dark
            } else {
                iced::Theme::Light
            }
        });

    for font in rde_ui::fonts::BUNDLED_FONTS {
        daemon = daemon.font(font);
    }

    daemon.run()
}

fn run_layershell() -> iced_layershell::Result {
    let mut application = iced_layershell::build_pattern::daemon(
        AgentApp::boot,
        || "rde-polkit-agent".to_string(),
        AgentApp::update,
        view::view_layer,
    )
    .subscription(AgentApp::subscription)
    .style(|_, _| iced::theme::Style {
        background_color: Color::TRANSPARENT,
        text_color: Color::WHITE,
    })
    .settings(LayerSettings {
        layer_settings: LayerShellSettings {
            anchor: Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right,
            layer: Layer::Overlay,
            exclusive_zone: -1,
            // 0x0 com âncoras nos quatro lados = preenche todo o output.
            size: Some((0, 0)),
            margin: (0, 0, 0, 0),
            keyboard_interactivity: KeyboardInteractivity::None,
            start_mode: StartMode::Active,
            events_transparent: true,
        },
        ..LayerSettings::default()
    });

    for font in rde_ui::fonts::BUNDLED_FONTS {
        application = application.font(font);
    }

    application.run()
}
