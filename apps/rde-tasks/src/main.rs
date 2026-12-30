//! Binário do gerenciador de tarefas do RocketDesktop.
//!
//! A janela é uma aplicação iced comum (não layer-shell), com CSD desenhada
//! pelo app (`decorations: false`). O monitoramento lê `/proc`, `statvfs` e
//! `systemctl` em tarefas bloqueantes fora da thread da interface.

#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod app;
mod sys;
mod view;

use app::TasksApp;
use iced::{Size, window};

fn main() -> iced::Result {
    init_tracing();

    let mut application = iced::application(TasksApp::boot, TasksApp::update, view::view)
        .title("Tarefas — RocketDesktop")
        .subscription(TasksApp::subscription)
        .theme(|app: &TasksApp| {
            if app.theme.is_dark() {
                iced::Theme::Dark
            } else {
                iced::Theme::Light
            }
        })
        .style(|app: &TasksApp, _| iced::theme::Style {
            background_color: iced::Color::TRANSPARENT,
            text_color: app.theme.text_primary(),
        })
        .window(window::Settings {
            size: Size::new(1180.0, 760.0),
            min_size: Some(Size::new(900.0, 520.0)),
            position: window::Position::Centered,
            // CSD: a barra de título é desenhada pelo app (header_bar.rs).
            decorations: false,
            transparent: true,
            platform_specific: window::settings::PlatformSpecific {
                application_id: "rde-tasks".to_string(),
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

    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("rde_tasks=info,warn"));
    let writer = std::io::stderr.and(rde_core::file_log_writer);
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_ansi(false)
        .with_writer(writer)
        .try_init();
}
