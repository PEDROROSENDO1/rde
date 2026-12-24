//! Binário do gerenciador de arquivos do RocketDesktop.

#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod app;
mod config;
mod fs;
mod marquee;
mod ops;
mod thumbs;
mod view;

fn main() -> iced::Result {
    init_tracing();
    app::run()
}

fn init_tracing() {
    use tracing_subscriber::EnvFilter;

    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("rde_files=info,warn"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}
