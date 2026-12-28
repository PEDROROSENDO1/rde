//! Bloqueador de sessão nativo do RocketDesktop (`rde-lock`).
//!
//! Cobre todos os monitores via `ext-session-lock-v1` usando o mesmo layout da
//! tela de login, mantém os aplicativos abertos e pede a senha do usuário atual
//! (PAM) para desbloquear.

#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod app;
mod auth;
mod render;

fn main() {
    init_tracing();
    if let Err(err) = app::run() {
        tracing::error!(%err, "rde-lock encerrado com erro");
        eprintln!("rde-lock: {err}");
        std::process::exit(1);
    }
}

fn init_tracing() {
    use tracing_subscriber::EnvFilter;
    use tracing_subscriber::fmt::writer::MakeWriterExt as _;
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("rde_lock=info,warn"));
    let writer = std::io::stderr.and(rde_core::file_log_writer);
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_ansi(false)
        .with_writer(writer)
        .try_init();
}
