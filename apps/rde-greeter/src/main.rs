//! Tela de login minimalista do RocketDesktop (`rde-greeter`).

#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod auth;

use auth::{LoginError, SystemUser};
use chrono::Local;
use iced::keyboard;
use iced::widget::{Space, column, container, image, row, stack, text as iced_text, text_input};
use iced::{
    Alignment, Background, Border, Color, ContentFit, Element, Length, Padding, Shadow, Size,
    Subscription, Task, Theme, Vector, time, window,
};
use rde_core::{GreeterConfig, ThemeMode, ThemeTokens};
use rde_ui::fonts::{BUNDLED_FONTS, bold_font, ui_font};
use rde_ui::prelude::*;
use std::path::Path;
use std::time::Duration;
use zeroize::Zeroizing;

const PASSWORD_INPUT_ID: &str = "rde-greeter-password";

#[derive(Debug, Clone)]
enum Message {
    SelectUser(usize),
    ClearSelection,
    PasswordChanged(String),
    SubmitLogin,
    LoginFinished(Result<(), LoginError>),
    Tick,
}

struct GreeterApp {
    config: GreeterConfig,
    theme: RdeTheme,
    users: Vec<SystemUser>,
    selected_user: Option<usize>,
    password: Zeroizing<String>,
    status: String,
    status_is_error: bool,
    authenticating: bool,
    background: Option<image::Handle>,
    now: chrono::DateTime<Local>,
}

impl GreeterApp {
    fn boot() -> (Self, Task<Message>) {
        let config = GreeterConfig::load_for_greeter();
        let mut tokens = match config.theme_mode {
            ThemeMode::Dark => ThemeTokens::rde_dark(),
            ThemeMode::Light => ThemeTokens::rde_light(),
        };
        tokens.normalize();
        let theme = RdeTheme::from_tokens(tokens);

        let background = config
            .background_image
            .as_deref()
            .map(Path::new)
            .filter(|path| path.is_file())
            .map(image::Handle::from_path);

        let users = auth::list_human_users();

        (
            Self {
                config,
                theme,
                users,
                selected_user: None,
                password: Zeroizing::new(String::new()),
                status: String::new(),
                status_is_error: false,
                authenticating: false,
                background,
                now: Local::now(),
            },
            Task::none(),
        )
    }

    fn set_status(&mut self, message: impl Into<String>, is_error: bool) {
        self.status = message.into();
        self.status_is_error = is_error;
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::SelectUser(index) => {
                if index < self.users.len() && !self.authenticating {
                    self.selected_user = Some(index);
                    self.password.clear();
                    self.status.clear();
                    self.status_is_error = false;
                    return iced::widget::operation::focus(PASSWORD_INPUT_ID);
                }
                Task::none()
            }
            Message::ClearSelection => {
                if !self.authenticating {
                    self.selected_user = None;
                    self.password.clear();
                    self.status.clear();
                    self.status_is_error = false;
                }
                Task::none()
            }
            Message::PasswordChanged(value) => {
                *self.password = value;
                Task::none()
            }
            Message::SubmitLogin => {
                if self.authenticating {
                    return Task::none();
                }
                let Some(user) = self.selected_user.and_then(|idx| self.users.get(idx)) else {
                    return Task::none();
                };
                let username = user.username.clone();
                self.authenticating = true;
                self.set_status("Autenticando…", false);
                let password = std::mem::replace(&mut self.password, Zeroizing::new(String::new()));
                Task::perform(
                    async move { auth::login(username, password) },
                    Message::LoginFinished,
                )
            }
            Message::LoginFinished(Ok(())) => {
                // O greetd inicia a sessão do usuário assim que este processo encerra.
                std::process::exit(0);
            }
            Message::LoginFinished(Err(error)) => {
                self.authenticating = false;
                self.password.clear();
                let message = if error.auth_failed {
                    error.message
                } else {
                    format!("Não foi possível entrar: {}", error.message)
                };
                self.set_status(message, true);
                iced::widget::operation::focus(PASSWORD_INPUT_ID)
            }
            Message::Tick => {
                self.now = Local::now();
                Task::none()
            }
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        let clock = if self.config.show_clock {
            time::every(Duration::from_secs(15)).map(|_| Message::Tick)
        } else {
            Subscription::none()
        };

        let keys = keyboard::listen().filter_map(|event| match event {
            keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Escape),
                ..
            } => Some(Message::ClearSelection),
            _ => None,
        });

        Subscription::batch([clock, keys])
    }

    fn view(&self) -> Element<'_, Message> {
        let theme = &self.theme;
        let has_bg = self.background.is_some();

        let mut center_col = column![].spacing(24).align_x(Alignment::Center);

        if self.config.show_clock {
            center_col = center_col.push(self.clock_view(theme, has_bg));
        }

        let main_area = match self.selected_user.and_then(|idx| self.users.get(idx)) {
            Some(user) => self.password_view(theme, user, has_bg),
            None => self.users_view(theme, has_bg),
        };
        center_col = center_col.push(main_area);

        let foreground = container(
            column![
                Space::new().height(Length::Fill),
                center_col,
                Space::new().height(Length::Fill),
            ]
            .align_x(Alignment::Center)
            .width(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center);

        if let Some(handle) = &self.background {
            let dim = self.config.background_dim;
            let bg_img = image(handle.clone())
                .width(Length::Fill)
                .height(Length::Fill)
                .content_fit(ContentFit::Cover);
            let overlay = container(Space::new())
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Color(alpha(Color::BLACK, dim))),
                    ..container::Style::default()
                });
            stack![bg_img, overlay, foreground]
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        } else {
            let bg_color = color_rgba(theme.tokens.surfaces.window_bg_rgba);
            container(foreground)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Color(bg_color)),
                    text_color: Some(theme.text_primary()),
                    ..container::Style::default()
                })
                .into()
        }
    }

    fn clock_view<'a>(&'a self, theme: &'a RdeTheme, has_bg: bool) -> Element<'a, Message> {
        let time_str = self.now.format("%H:%M").to_string();
        let date_str = self.now.format("%A, %d de %B").to_string();
        let primary = if has_bg {
            Color::WHITE
        } else {
            theme.text_primary()
        };
        let secondary = if has_bg {
            alpha(Color::WHITE, 0.78)
        } else {
            theme.text_secondary()
        };

        column![
            iced_text(time_str)
                .size(64.0)
                .font(bold_font(&theme.tokens))
                .color(primary),
            iced_text(date_str)
                .size(15.0)
                .font(ui_font(&theme.tokens))
                .color(secondary),
        ]
        .spacing(2)
        .align_x(Alignment::Center)
        .into()
    }

    fn users_view<'a>(&'a self, theme: &'a RdeTheme, has_bg: bool) -> Element<'a, Message> {
        if self.users.is_empty() {
            let color = if has_bg {
                Color::WHITE
            } else {
                theme.text_secondary()
            };
            return iced_text("Nenhum usuário encontrado no sistema.")
                .size(14.0)
                .font(ui_font(&theme.tokens))
                .color(color)
                .into();
        }

        let mut list = row![].spacing(16).align_y(Alignment::Center);
        for (idx, user) in self.users.iter().enumerate() {
            list = list.push(self.user_tile(theme, idx, user, has_bg));
        }

        container(list)
            .width(Length::Shrink)
            .align_x(Alignment::Center)
            .into()
    }

    fn user_tile<'a>(
        &'a self,
        theme: &'a RdeTheme,
        index: usize,
        user: &'a SystemUser,
        has_bg: bool,
    ) -> Element<'a, Message> {
        let radius = self.config.input_radius.max(12.0);
        let avatar = self.avatar_circle(theme, &user.initial, 64.0);
        let name_color = if has_bg {
            Color::WHITE
        } else {
            theme.text_primary()
        };

        let content = column![
            avatar,
            iced_text(&user.display_name)
                .size(14.5)
                .font(bold_font(&theme.tokens))
                .color(name_color),
        ]
        .spacing(10)
        .align_x(Alignment::Center);

        let card = container(content)
            .width(Length::Fixed(132.0))
            .padding(Padding::from([18.0, 14.0]))
            .align_x(Alignment::Center);

        pressable(
            card,
            Some(Message::SelectUser(index)),
            move |hover, press| {
                let base_alpha = if has_bg { 0.42 } else { 0.65 };
                let bg = if has_bg {
                    alpha(
                        Color::from_rgb(0.08, 0.09, 0.12),
                        base_alpha + hover * 0.16 + press * 0.08,
                    )
                } else {
                    alpha(theme.card(), 0.72 + hover * 0.18 + press * 0.08)
                };
                container::Style {
                    background: Some(Background::Color(bg)),
                    border: Border {
                        color: if hover > 0.1 {
                            alpha(theme.accent(), 0.7)
                        } else {
                            alpha(Color::WHITE, if has_bg { 0.14 } else { 0.08 })
                        },
                        width: 1.0,
                        radius: radius.into(),
                    },
                    shadow: Shadow {
                        color: alpha(Color::BLACK, 0.25),
                        offset: Vector::new(0.0, 6.0),
                        blur_radius: 18.0,
                    },
                    ..container::Style::default()
                }
            },
        )
    }

    fn password_view<'a>(
        &'a self,
        theme: &'a RdeTheme,
        user: &'a SystemUser,
        has_bg: bool,
    ) -> Element<'a, Message> {
        let radius = self.config.input_radius;
        let avatar = self.avatar_circle(theme, &user.initial, 72.0);
        let name_color = if has_bg {
            Color::WHITE
        } else {
            theme.text_primary()
        };
        let muted_color = if has_bg {
            alpha(Color::WHITE, 0.72)
        } else {
            theme.text_muted()
        };

        let input = text_input("Senha", self.password.as_str())
            .id(PASSWORD_INPUT_ID)
            .font(ui_font(&theme.tokens))
            .secure(true)
            .on_input(Message::PasswordChanged)
            .on_submit(Message::SubmitLogin)
            .padding(Padding::from([12.0, 18.0]))
            .width(Length::Fixed(280.0))
            .align_x(Alignment::Center)
            .style(move |_, status| {
                let mut st = style::text_input(theme, radius);
                if has_bg {
                    st.background =
                        Background::Color(alpha(Color::from_rgb(0.07, 0.08, 0.11), 0.72));
                    st.value = Color::WHITE;
                    st.placeholder = alpha(Color::WHITE, 0.55);
                }
                if matches!(status, text_input::Status::Focused { .. }) {
                    st.border.color = theme.accent();
                    st.border.width = 1.5;
                } else {
                    st.border.color = alpha(
                        if has_bg {
                            Color::WHITE
                        } else {
                            theme.text_primary()
                        },
                        0.18,
                    );
                }
                st
            });

        let submit_label = if self.authenticating {
            "Entrando…"
        } else {
            "Entrar"
        };
        let submit_btn = pressable(
            container(
                iced_text(submit_label)
                    .size(13.5)
                    .font(bold_font(&theme.tokens))
                    .color(readable_on(theme.accent())),
            )
            .padding(Padding::from([9.0, 26.0]))
            .align_x(Alignment::Center),
            (!self.authenticating).then_some(Message::SubmitLogin),
            move |hover, press| container::Style {
                background: Some(Background::Color(mix(
                    theme.accent(),
                    Color::WHITE,
                    hover * 0.12 + press * 0.06,
                ))),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: radius.into(),
                },
                ..container::Style::default()
            },
        );

        let back_btn = pressable(
            container(
                iced_text("Trocar usuário")
                    .size(12.0)
                    .font(ui_font(&theme.tokens))
                    .color(muted_color),
            )
            .padding(Padding::from([4.0, 12.0])),
            (!self.authenticating).then_some(Message::ClearSelection),
            move |hover, _| container::Style {
                background: Some(Background::Color(if hover > 0.1 {
                    alpha(Color::WHITE, 0.08)
                } else {
                    Color::TRANSPARENT
                })),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 999.0.into(),
                },
                ..container::Style::default()
            },
        );

        let mut col = column![
            avatar,
            iced_text(&user.display_name)
                .size(17.0)
                .font(bold_font(&theme.tokens))
                .color(name_color),
            Space::new().height(4),
            input,
            submit_btn,
            back_btn,
        ]
        .spacing(12)
        .align_x(Alignment::Center);

        if !self.status.is_empty() {
            let status_color = if self.status_is_error {
                theme.danger()
            } else {
                muted_color
            };
            col = col.push(
                iced_text(&self.status)
                    .size(12.5)
                    .font(ui_font(&theme.tokens))
                    .color(status_color)
                    .align_x(Alignment::Center),
            );
        }

        container(col)
            .width(Length::Shrink)
            .align_x(Alignment::Center)
            .into()
    }

    fn avatar_circle<'a>(
        &self,
        theme: &'a RdeTheme,
        initial: &'a str,
        size: f32,
    ) -> Element<'a, Message> {
        let accent = theme.accent();
        container(
            iced_text(initial)
                .size(size * 0.40)
                .font(bold_font(&theme.tokens))
                .color(readable_on(accent)),
        )
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(move |_| container::Style {
            background: Some(Background::Color(accent)),
            border: Border {
                color: alpha(Color::WHITE, 0.22),
                width: 1.5,
                radius: 999.0.into(),
            },
            shadow: Shadow {
                color: alpha(Color::BLACK, 0.28),
                offset: Vector::new(0.0, 4.0),
                blur_radius: 14.0,
            },
            ..container::Style::default()
        })
        .into()
    }

    fn theme(&self) -> Theme {
        Theme::Dark
    }
}

fn init_tracing() {
    use tracing_subscriber::EnvFilter;
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("rde_greeter=info,warn"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}

fn main() -> iced::Result {
    init_tracing();
    let mut app = iced::application(GreeterApp::boot, GreeterApp::update, GreeterApp::view)
        .title("RocketDesktop Greeter")
        .theme(GreeterApp::theme)
        .subscription(GreeterApp::subscription)
        .window(window::Settings {
            size: Size::new(1920.0, 1080.0),
            fullscreen: true,
            decorations: false,
            resizable: false,
            minimizable: false,
            closeable: false,
            platform_specific: window::settings::PlatformSpecific {
                application_id: "rde-greeter".to_string(),
                ..Default::default()
            },
            ..Default::default()
        });

    for font in BUNDLED_FONTS {
        app = app.font(font);
    }

    app.run()
}
