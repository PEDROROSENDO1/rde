//! Binário do editor de texto do RocketDesktop.
//!
//! O app usa `iced::application` com abas de documentos, `text_editor`,
//! diálogos modais de arquivo/renomear/confirmar fechamento, busca/substituição
//! e persistência de sessão em `~/.config/rocket/text-editor/cache/session.json`.

#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod app;
mod config;
mod search;
mod session;
mod view;

use app::EditorApp;
use iced::{Size, window};

fn main() -> iced::Result {
    init_tracing();

    let mut application = iced::application(EditorApp::boot, EditorApp::update, view::view)
        .title(EditorApp::window_title)
        .subscription(EditorApp::subscription)
        .exit_on_close_request(false)
        .theme(|app: &EditorApp| {
            if app.theme.is_dark() {
                iced::Theme::Dark
            } else {
                iced::Theme::Light
            }
        })
        .style(|app: &EditorApp, _| iced::theme::Style {
            background_color: iced::Color::TRANSPARENT,
            text_color: app.theme.text_primary(),
        })
        .window(window::Settings {
            size: Size::new(1080.0, 700.0),
            min_size: Some(Size::new(760.0, 480.0)),
            position: window::Position::Centered,
            // CSD: barra de título desenhada pelo app (header_bar.rs).
            decorations: false,
            transparent: true,
            platform_specific: window::settings::PlatformSpecific {
                application_id: "rde-editor".to_string(),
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
        .unwrap_or_else(|_| EnvFilter::new("rde_editor=info,warn"));
    let writer = std::io::stderr.and(rde_core::file_log_writer);
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_ansi(false)
        .with_writer(writer)
        .try_init();
}
