//! Binário do shell: só configura o alocador global e delega ao módulo
//! `shell`, que organiza estado/update/views por componente.

// O dhat substitui o mimalloc apenas quando o profiling de heap está ativo,
// pois o Rust permite um único `#[global_allocator]` por binário.
#[cfg(feature = "profile-dhat")]
#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

#[cfg(not(feature = "profile-dhat"))]
#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod capture_cli;
mod shell;
mod system;
mod ui;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(args.first().map(String::as_str), Some("capture")) {
        if let Err(err) = capture_cli::run(&args[1..]) {
            eprintln!("rde capture: {err}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if matches!(args.first().map(String::as_str), Some("toggle-launcher")) {
        if let Err(err) = rde_platform::ipc::toggle_launcher() {
            eprintln!("rde toggle-launcher: {err}");
            std::process::exit(1);
        }
        return Ok(());
    }
    shell::run()
}
