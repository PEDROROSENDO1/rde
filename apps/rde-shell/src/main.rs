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

mod shell;
mod system;
mod ui;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    shell::run()
}
