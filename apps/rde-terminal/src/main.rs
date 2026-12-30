//! Binário do terminal do RocketDesktop.
//!
//! O app é uma janela iced comum (não layer-shell), com abas de sessões
//! reais em pseudo-terminais (PTY) rodando o shell do usuário.

#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod app;
mod config;
mod view;

use app::TerminalApp;
use iced::{Size, window};

fn main() -> iced::Result {
    init_tracing();

    let mut application = iced::application(TerminalApp::boot, TerminalApp::update, view::view)
        .title(TerminalApp::window_title)
        .subscription(TerminalApp::subscription)
        .theme(|app: &TerminalApp| {
            if app.theme.is_dark() {
                iced::Theme::Dark
            } else {
                iced::Theme::Light
            }
        })
        .style(|app: &TerminalApp, _| iced::theme::Style {
            background_color: iced::Color::TRANSPARENT,
            text_color: app.theme.text_primary(),
        })
        .window(window::Settings {
            size: Size::new(960.0, 620.0),
            min_size: Some(Size::new(680.0, 420.0)),
            position: window::Position::Centered,
            // CSD: barra de título desenhada pelo app (header_bar.rs).
            decorations: false,
            transparent: true,
            platform_specific: window::settings::PlatformSpecific {
                application_id: "rde-terminal".to_string(),
                ..Default::default()
            },
            ..window::Settings::default()
        });

    for font in rde_ui::fonts::BUNDLED_FONTS {
        application = application.font(font);
    }

    application.run()
}

fn init_tracing() {
    use tracing_subscriber::EnvFilter;
    use tracing_subscriber::fmt::writer::MakeWriterExt as _;

    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("rde_terminal=info,warn"));
    let writer = std::io::stderr.and(rde_core::file_log_writer);
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_ansi(false)
        .with_writer(writer)
        .try_init();
}
