//! Tela de login minimalista do RocketDesktop (`rde-greeter`).

#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod auth;
mod hover_tile;

use auth::{LoginError, SystemUser};
use chrono::Local;
use hover_tile::HoverTile;
use iced::keyboard;
use iced::widget::{
    Space, column, container, image, mouse_area, row, stack, text as iced_text, text_input,
};
use iced::{
    Alignment, Background, Border, Color, ContentFit, Element, Length, Padding, Shadow, Size,
    Subscription, Task, Theme, Vector, time, window,
};
use rde_core::{GreeterConfig, ThemeMode, ThemeTokens};
use rde_platform::{PowerAction, PowerCapabilities, avatar, power, status};
use rde_ui::fonts::{BUNDLED_FONTS, bold_font, ui_font};
use rde_ui::prelude::*;
use std::path::{Path, PathBuf};
use std::time::Duration;
use zeroize::Zeroizing;

const PASSWORD_INPUT_ID: &str = "rde-greeter-password";
const USER_TILE_WIDTH: f32 = 138.0;
const USER_AVATAR_SIZE: f32 = 64.0;
const USER_RING_GAP: f32 = 5.0;
const USER_RING_WIDTH: f32 = 2.0;
const USER_NAME_MAX_CHARS: usize = 16;
const PASSWORD_NAME_MAX_CHARS: usize = 28;

#[derive(Debug, Clone)]
enum Message {
    SelectUser(usize),
    ClearSelection,
    PasswordChanged(String),
    SubmitLogin,
    LoginFinished {
        request: u64,
        result: Result<(), LoginError>,
    },
    Tick,
    Escape,
    Quit,
    TogglePowerMenu,
    ClosePowerMenu,
    Power(PowerAction),
    PowerFinished(Result<String, String>),
    Noop,
}

struct GreeterApp {
    config: GreeterConfig,
    theme: RdeTheme,
    users: Vec<SystemUser>,
    user_avatars: Vec<Option<image::Handle>>,
    selected_user: Option<usize>,
    password: Zeroizing<String>,
    status: String,
    status_is_error: bool,
    authenticating: bool,
    /// Caminho do socket do greetd validado no boot; `None` em preview ou
    /// quando o `GREETD_SOCK` está ausente/inacessível (autenticação desabilitada).
    socket_path: Option<PathBuf>,
    socket_error: Option<String>,
    power_capabilities: PowerCapabilities,
    power_menu_open: bool,
    power_busy: Option<PowerAction>,
    power_status: Option<(bool, String)>,
    login_request: u64,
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
        let user_avatars = users
            .iter()
            .map(|user| avatar::avatar_for_user(&user.username).map(image::Handle::from_path))
            .collect();
        let preview = auth::preview_requested();
        let (socket_path, socket_error) = if preview {
            (
                None,
                Some(
                    "Modo de pré-visualização: a autenticação só funciona quando o greeter é iniciado pelo greetd."
                        .to_string(),
                ),
            )
        } else {
            match auth::greetd_socket_path() {
                Ok(path) => (Some(path), None),
                Err(reason) => (None, Some(reason)),
            }
        };

        (
            Self {
                config,
                theme,
                users,
                user_avatars,
                selected_user: None,
                password: Zeroizing::new(String::new()),
                status: String::new(),
                status_is_error: false,
                authenticating: false,
                socket_path,
                socket_error,
                power_capabilities: status::power_capabilities(),
                power_menu_open: false,
                power_busy: None,
                power_status: None,
                login_request: 0,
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

    fn can_authenticate(&self) -> bool {
        self.socket_path.is_some()
    }

    fn has_power_actions(&self) -> bool {
        self.power_capabilities.any_power_action()
    }

    fn cancel_login(&mut self) {
        self.authenticating = false;
        self.login_request = self.login_request.wrapping_add(1);
        self.password.clear();
    }

    fn clear_selection(&mut self) {
        self.cancel_login();
        self.selected_user = None;
        self.status.clear();
        self.status_is_error = false;
    }

    fn close_power_menu(&mut self) {
        self.power_menu_open = false;
        if self.power_busy.is_none() {
            self.power_status = None;
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::SelectUser(index) => {
                if index < self.users.len() {
                    self.cancel_login();
                    self.selected_user = Some(index);
                    self.password.clear();
                    self.status.clear();
                    self.status_is_error = false;
                    if self.can_authenticate() {
                        return iced::widget::operation::focus(PASSWORD_INPUT_ID);
                    }
                }
                Task::none()
            }
            Message::ClearSelection => {
                self.clear_selection();
                Task::none()
            }
            Message::PasswordChanged(value) => {
                if self.can_authenticate() && !self.authenticating {
                    *self.password = value;
                }
                Task::none()
            }
            Message::SubmitLogin => {
                if self.authenticating || !self.can_authenticate() {
                    return Task::none();
                }
                let Some(user) = self.selected_user.and_then(|idx| self.users.get(idx)) else {
                    return Task::none();
                };
                let username = user.username.clone();
                self.authenticating = true;
                self.set_status("Autenticando…", false);
                self.login_request = self.login_request.wrapping_add(1);
                let request = self.login_request;
                let password = std::mem::replace(&mut self.password, Zeroizing::new(String::new()));
                Task::perform(
                    async move {
                        let result = auth::login(username, password);
                        (request, result)
                    },
                    |(request, result)| Message::LoginFinished { request, result },
                )
            }
            Message::LoginFinished { request, result } => {
                if request != self.login_request {
                    // Se o greetd já aceitou o start_session de uma tentativa
                    // cancelada, ainda precisamos encerrar para ele assumir o VT.
                    if result.is_ok() {
                        std::process::exit(0);
                    }
                    return Task::none();
                }
                self.authenticating = false;
                self.password.clear();
                match result {
                    Ok(()) => {
                        // O greetd inicia a sessão do usuário assim que este processo encerra.
                        std::process::exit(0);
                    }
                    Err(error) => {
                        let message = if error.auth_failed {
                            error.message
                        } else {
                            // Falha de socket/protocolo: desabilita novas tentativas
                            // e mantém uma saída clara (Esc/power menu), sem travar.
                            self.socket_path = None;
                            self.socket_error = Some(error.message.clone());
                            format!("Não foi possível entrar: {}", error.message)
                        };
                        self.set_status(message, true);
                        if self.can_authenticate() {
                            return iced::widget::operation::focus(PASSWORD_INPUT_ID);
                        }
                        Task::none()
                    }
                }
            }
            Message::Tick => {
                self.now = Local::now();
                Task::none()
            }
            Message::Escape => {
                if self.power_menu_open {
                    self.close_power_menu();
                    return Task::none();
                }
                if !self.can_authenticate() {
                    return iced::exit();
                }
                if self.selected_user.is_some() {
                    self.clear_selection();
                }
                Task::none()
            }
            Message::Quit => iced::exit(),
            Message::TogglePowerMenu => {
                if self.power_menu_open {
                    self.close_power_menu();
                    return Task::none();
                }
                // Reconsulta o logind/hardware ao abrir para não oferecer ação obsoleta.
                self.power_capabilities = status::power_capabilities();
                if !self.has_power_actions() {
                    return Task::none();
                }
                self.power_menu_open = true;
                self.power_status = None;
                Task::none()
            }
            Message::ClosePowerMenu => {
                self.close_power_menu();
                Task::none()
            }
            Message::Power(action) => {
                if self.power_busy.is_some() || !self.power_capabilities.supports(action) {
                    return Task::none();
                }
                self.power_busy = Some(action);
                self.power_status = Some((true, format!("Executando: {}…", action.label())));
                Task::perform(
                    async move { power::perform_action(action) },
                    Message::PowerFinished,
                )
            }
            Message::PowerFinished(result) => {
                let action = self.power_busy.take();
                self.power_status = Some(match result {
                    Ok(message) => (true, message),
                    Err(error) => {
                        let prefix = action
                            .map(|action| {
                                format!("Não foi possível {}: ", action.label().to_lowercase())
                            })
                            .unwrap_or_else(|| "Falha na ação de energia: ".to_string());
                        (false, format!("{prefix}{error}"))
                    }
                });
                Task::none()
            }
            Message::Noop => Task::none(),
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
            } => Some(Message::Escape),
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

        let main_area = match self
            .selected_user
            .and_then(|idx| self.users.get(idx).map(|user| (idx, user)))
        {
            Some((idx, user)) => self.password_view(
                theme,
                user,
                self.user_avatars
                    .get(idx)
                    .and_then(|avatar| avatar.as_ref()),
                has_bg,
            ),
            None => self.users_view(theme, has_bg),
        };
        center_col = center_col.push(main_area);

        if let Some(reason) = &self.socket_error {
            center_col = center_col.push(self.preview_banner(theme, has_bg, reason));
        }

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

        let base: Element<'_, Message> = if let Some(handle) = &self.background {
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
        };

        let mut layers = stack![base].width(Length::Fill).height(Length::Fill);
        if self.power_menu_open {
            // Camada transparente que fecha o popup ao clicar fora dele.
            let dismiss = mouse_area(
                container(Space::new())
                    .width(Length::Fill)
                    .height(Length::Fill),
            )
            .on_press(Message::ClosePowerMenu);
            layers = layers.push(dismiss);
        }
        if self.has_power_actions() {
            layers = layers.push(self.power_overlay(theme, has_bg));
        }
        layers.into()
    }

    fn preview_banner<'a>(
        &self,
        theme: &'a RdeTheme,
        has_bg: bool,
        reason: &'a str,
    ) -> Element<'a, Message> {
        let text_color = if has_bg {
            Color::WHITE
        } else {
            theme.text_secondary()
        };
        let button_fg = if has_bg {
            Color::WHITE
        } else {
            theme.text_primary()
        };
        let close = pressable(
            container(
                iced_text("Fechar (Esc)")
                    .size(11.5)
                    .font(ui_font(&theme.tokens))
                    .color(button_fg),
            )
            .padding(Padding::from([5.0, 12.0])),
            Some(Message::Quit),
            move |hover, press| container::Style {
                background: Some(Background::Color(alpha(
                    button_fg,
                    0.12 + hover * 0.10 + press * 0.06,
                ))),
                border: Border {
                    color: alpha(button_fg, 0.18),
                    width: 1.0,
                    radius: 999.0.into(),
                },
                ..container::Style::default()
            },
        );
        let card = container(
            column![
                iced_text(reason)
                    .size(12.0)
                    .font(ui_font(&theme.tokens))
                    .color(text_color)
                    .align_x(Alignment::Center),
                Space::new().height(8),
                close,
            ]
            .align_x(Alignment::Center),
        )
        .padding(Padding::from([10.0, 14.0]))
        .style(move |_| container::Style {
            background: Some(Background::Color(if has_bg {
                alpha(Color::from_rgb(0.07, 0.08, 0.11), 0.72)
            } else {
                alpha(theme.card(), 0.9)
            })),
            border: Border {
                color: alpha(
                    if has_bg {
                        Color::WHITE
                    } else {
                        theme.text_primary()
                    },
                    0.14,
                ),
                width: 1.0,
                radius: theme.radius_card().into(),
            },
            ..container::Style::default()
        });
        card.into()
    }

    fn power_overlay<'a>(&'a self, theme: &'a RdeTheme, has_bg: bool) -> Element<'a, Message> {
        let mut col = column![].spacing(10).align_x(Alignment::End);
        if self.power_menu_open {
            col = col.push(self.power_popup(theme));
        }
        col = col.push(self.power_button(theme, has_bg));
        container(col)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::End)
            .align_y(Alignment::End)
            .padding(Padding::from([24.0, 24.0]))
            .into()
    }

    fn power_button<'a>(&'a self, theme: &'a RdeTheme, has_bg: bool) -> Element<'a, Message> {
        let fg = if has_bg {
            Color::WHITE
        } else {
            theme.text_primary()
        };
        let content = container(
            row![
                icons::icon(icons::power().clone(), 16.0, fg),
                Space::new().width(8),
                iced_text("Energia")
                    .size(12.5)
                    .font(bold_font(&theme.tokens))
                    .color(fg),
            ]
            .align_y(Alignment::Center),
        )
        .padding(Padding::from([8.0, 14.0]))
        .align_x(Alignment::Center);

        pressable(
            content,
            Some(Message::TogglePowerMenu),
            move |hover, press| container::Style {
                background: Some(Background::Color(if has_bg {
                    alpha(
                        Color::from_rgb(0.07, 0.08, 0.11),
                        0.72 + hover * 0.12 + press * 0.06,
                    )
                } else {
                    alpha(theme.card(), 0.86 + hover * 0.10 + press * 0.04)
                })),
                border: Border {
                    color: if self.power_menu_open {
                        alpha(theme.accent(), 0.8)
                    } else if has_bg {
                        alpha(Color::WHITE, 0.18)
                    } else {
                        alpha(theme.text_primary(), 0.12)
                    },
                    width: 1.0,
                    radius: 999.0.into(),
                },
                shadow: Shadow {
                    color: alpha(Color::BLACK, 0.22),
                    offset: Vector::new(0.0, 4.0),
                    blur_radius: 14.0,
                },
                ..container::Style::default()
            },
        )
    }

    fn power_popup<'a>(&'a self, theme: &'a RdeTheme) -> Element<'a, Message> {
        let actions = [
            (PowerAction::PowerOff, self.power_capabilities.power_off),
            (PowerAction::Reboot, self.power_capabilities.reboot),
            (PowerAction::Suspend, self.power_capabilities.suspend),
            (PowerAction::Hibernate, self.power_capabilities.hibernate),
        ];

        let mut items = column![].spacing(2).width(Length::Fill);
        let mut shown = 0usize;
        for (action, supported) in actions {
            if !supported {
                continue;
            }
            shown += 1;
            let icon = match action {
                PowerAction::PowerOff => icons::power().clone(),
                PowerAction::Reboot => icons::rotate_cw().clone(),
                PowerAction::Suspend => icons::moon().clone(),
                PowerAction::Hibernate => icons::hibernate().clone(),
                PowerAction::Lock => continue,
            };
            let message = self.power_busy.is_none().then_some(Message::Power(action));
            items = items.push(menu_item(
                theme,
                MenuItemProps::new(action.label(), message)
                    .icon(icon)
                    .danger(matches!(action, PowerAction::PowerOff))
                    .height(36.0)
                    .icon_size(16.0)
                    .horizontal_padding(10.0),
            ));
        }

        if shown == 0 {
            items = items.push(text(
                theme,
                "Nenhuma ação de energia disponível neste sistema.",
                11.5,
                theme.text_muted(),
            ));
        }

        let mut body = column![
            text(theme, "ENERGIA", 10.5, theme.text_muted()),
            Space::new().height(6),
            items,
        ]
        .width(Length::Fill);

        if let Some((ok, message)) = &self.power_status {
            body = body
                .push(Space::new().height(6))
                .push(menu_divider(theme))
                .push(Space::new().height(6))
                .push(text(
                    theme,
                    message.as_str(),
                    11.0,
                    if *ok { theme.success() } else { theme.danger() },
                ));
        }

        let card = container(body)
            .width(Length::Fixed(236.0))
            .padding(Padding::from([8.0, 8.0]))
            .style(move |_| style::popover(theme));
        // Absorve cliques dentro do cartão para não fechar o menu.
        mouse_area(card).on_press(Message::Noop).into()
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
            let avatar = self
                .user_avatars
                .get(idx)
                .and_then(|avatar| avatar.as_ref());
            list = list.push(self.user_tile(theme, idx, user, avatar, has_bg));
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
        avatar_image: Option<&'a image::Handle>,
        has_bg: bool,
    ) -> Element<'a, Message> {
        let initial = user.initial();
        let avatar = self.avatar_visual(theme, &initial, avatar_image, USER_AVATAR_SIZE);
        let ring_outer = USER_AVATAR_SIZE + 2.0 * (USER_RING_GAP + USER_RING_WIDTH);

        let name_color = if has_bg {
            alpha(Color::WHITE, 0.78)
        } else {
            theme.text_secondary()
        };
        let hover_name_color = if has_bg {
            Color::WHITE
        } else {
            theme.text_primary()
        };
        let ring_color = if has_bg || theme.is_dark() {
            Color::WHITE
        } else {
            theme.text_primary()
        };

        let display_name = truncate_name(&user.display_name, USER_NAME_MAX_CHARS);
        let avatar_box = container(avatar)
            .width(Length::Fixed(ring_outer))
            .height(Length::Fixed(ring_outer))
            .align_x(Alignment::Center)
            .align_y(Alignment::Center);
        let content = column![
            avatar_box,
            Space::new().height(6),
            iced_text(display_name)
                .size(14.0)
                .font(bold_font(&theme.tokens))
                .align_x(Alignment::Center),
        ]
        .spacing(0)
        .align_x(Alignment::Center)
        .width(Length::Fixed(USER_TILE_WIDTH));

        HoverTile::new(
            content,
            Some(Message::SelectUser(index)),
            ring_outer,
            ring_outer / 2.0,
            ring_color,
            name_color,
            hover_name_color,
        )
        .into()
    }

    fn password_view<'a>(
        &'a self,
        theme: &'a RdeTheme,
        user: &'a SystemUser,
        avatar_image: Option<&'a image::Handle>,
        has_bg: bool,
    ) -> Element<'a, Message> {
        let radius = self.config.input_radius;
        let initial = user.initial();
        let avatar = self.avatar_visual(theme, &initial, avatar_image, 72.0);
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
        let display_name = truncate_name(&user.display_name, PASSWORD_NAME_MAX_CHARS);

        let can_authenticate = self.can_authenticate();
        let mut input = text_input("Senha", self.password.as_str())
            .id(PASSWORD_INPUT_ID)
            .font(ui_font(&theme.tokens))
            .secure(true)
            .size(style::INPUT_TEXT_SIZE)
            .line_height(style::INPUT_LINE_HEIGHT)
            .padding(Padding::from([0.0, 16.0]))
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
        if can_authenticate {
            input = input
                .on_input(Message::PasswordChanged)
                .on_submit(Message::SubmitLogin);
        }

        let submit_label = if !can_authenticate {
            "Autenticação indisponível"
        } else if self.authenticating {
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
            .height(Length::Fixed(style::CONTROL_HEIGHT))
            .padding(Padding::from([0.0, 26.0]))
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
            (can_authenticate && !self.authenticating).then_some(Message::SubmitLogin),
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
            Some(Message::ClearSelection),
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
            iced_text(display_name)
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

    fn avatar_visual<'a>(
        &self,
        theme: &'a RdeTheme,
        initial: &str,
        avatar_image: Option<&image::Handle>,
        size: f32,
    ) -> Element<'a, Message> {
        if let Some(handle) = avatar_image {
            return container(
                image(handle.clone())
                    .width(Length::Fixed(size))
                    .height(Length::Fixed(size))
                    .content_fit(ContentFit::Cover)
                    .border_radius(size / 2.0),
            )
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .style(move |_| container::Style {
                border: Border {
                    color: alpha(Color::WHITE, 0.18),
                    width: 1.0,
                    radius: (size / 2.0).into(),
                },
                shadow: Shadow {
                    color: alpha(Color::BLACK, 0.28),
                    offset: Vector::new(0.0, 4.0),
                    blur_radius: 14.0,
                },
                ..container::Style::default()
            })
            .into();
        }
        self.avatar_circle(theme, initial.to_string(), size)
    }

    fn avatar_circle<'a>(
        &self,
        theme: &'a RdeTheme,
        initial: String,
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
                color: alpha(Color::WHITE, 0.18),
                width: 1.0,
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

fn truncate_name(name: &str, max_chars: usize) -> String {
    let trimmed = name.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = trimmed.chars().take(keep).collect();
    out.push('…');
    out
}

fn init_tracing() {
    use tracing_subscriber::EnvFilter;
    use tracing_subscriber::fmt::writer::MakeWriterExt as _;
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("rde_greeter=info,warn"));
    let writer = std::io::stderr.and(rde_core::file_log_writer);
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_ansi(false)
        .with_writer(writer)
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
            // Sempre fechável pelo compositor: em preview/Settings o Esc e o
            // botão "Fechar (Esc)" encerram sem deixar o usuário preso.
            closeable: true,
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
