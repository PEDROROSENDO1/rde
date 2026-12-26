//! Agente de autenticação Polkit do RocketDesktop.

#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod agent;
mod app;
mod view;

fn main() {
    init_tracing();
    if std::env::args().any(|arg| arg == "--check") {
        match agent::check_registration() {
            Ok(subject) => {
                println!("agente Polkit registrável com sucesso ({subject})");
                std::process::exit(0);
            }
            Err(err) => {
                eprintln!("falha ao registrar agente Polkit: {err}");
                std::process::exit(1);
            }
        }
    }
    if !acquire_single_instance() {
        std::process::exit(0);
    }
    if let Err(err) = app::run() {
        eprintln!("rde-polkit-agent: {err}");
        std::process::exit(1);
    }
}

/// Evita duas instâncias do agente (ex.: shell + sessão reiniciada). O lock é
/// um PID em `$XDG_RUNTIME_DIR`; PIDs mortos são reaproveitados.
fn acquire_single_instance() -> bool {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let path = runtime.join("rde-polkit-agent.pid");
    if let Ok(text) = std::fs::read_to_string(&path)
        && let Ok(pid) = text.trim().parse::<u32>()
        && pid != std::process::id()
        && std::path::Path::new(&format!("/proc/{pid}")).exists()
    {
        return false;
    }
    std::fs::write(&path, std::process::id().to_string()).is_ok()
}

fn init_tracing() {
    use tracing_subscriber::EnvFilter;
    use tracing_subscriber::fmt::writer::MakeWriterExt as _;
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("rde_polkit_agent=info,warn"));
    let writer = std::io::stderr.and(rde_core::file_log_writer);
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_ansi(false)
        .with_writer(writer)
        .try_init();
}
