//! Watchers event-driven via `notify` (inotify).
//!
//! Em vez de acordar o shell periodicamente para checar `mtime`, o shell recebe
//! um evento quando:
//!
//! - `config.ron`/`theme.ron` mudam (inclusive edições externas do Settings);
//! - um `.desktop` é criado, removido ou editado (instalação de apps).
//!
//! Ambos usam debounce para coalescer a rajada de eventos típica de editores.
//! Os streams devolvem `()`; o shell converte em `Message::ConfigChanged` ou
//! `Message::AppsChanged`.

use futures::Stream;
use futures::channel::mpsc;
use notify::{EventKind, RecursiveMode, Watcher};
use rde_core::{cache_dir, config_dir};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

const DEBOUNCE: Duration = Duration::from_millis(180);
const APP_DEBOUNCE: Duration = Duration::from_millis(250);
const DIR_DEBOUNCE: Duration = Duration::from_millis(160);
const DEVICE_DEBOUNCE: Duration = Duration::from_millis(300);
/// Teto absoluto do debounce: sob rajadas contínuas emitimos mesmo assim, em
/// vez de adiar a notificação indefinidamente.
const MAX_DEBOUNCE: Duration = Duration::from_secs(1);
/// Intervalo de checagem para perceber que a subscription foi descartada
/// enquanto o diretório observado está sem eventos (evita threads órfãs).
const WATCH_IDLE_TICK: Duration = Duration::from_secs(1);

/// Stream que emite quando `config.ron`/`theme.ron` ou `pila/config.toml` mudam.
pub fn config_watch() -> impl Stream<Item = ()> {
    let mut targets = match config_dir() {
        Some(dir) => {
            // Garante que o diretório exista para o inotify conseguir observar.
            let _ = std::fs::create_dir_all(&dir);
            vec![(dir, RecursiveMode::NonRecursive)]
        }
        None => Vec::new(),
    };
    if let Some(pila_dir) = crate::hotkeys::pila_config_path().parent() {
        if pila_dir.is_dir() {
            targets.push((pila_dir.to_path_buf(), RecursiveMode::NonRecursive));
        }
    }

    watch_paths(targets, is_config_file, DEBOUNCE)
}

/// Stream que emite quando o conjunto de aplicativos instalados muda.
pub fn apps_watch() -> impl Stream<Item = ()> {
    watch_paths(application_dirs(), is_desktop_file, APP_DEBOUNCE)
}

/// Stream que emite quando o estado da gravação muda em
/// `$XDG_RUNTIME_DIR/rde` (`recording.state`/`recording.stop`).
pub fn recording_watch() -> impl Stream<Item = ()> + use<> {
    let dir = crate::recording::runtime_state_dir();
    let _ = std::fs::create_dir_all(&dir);
    watch_paths(
        vec![(dir, RecursiveMode::NonRecursive)],
        is_recording_state_file,
        Duration::from_millis(40),
    )
}

fn is_recording_state_file(path: &Path) -> bool {
    matches!(
        path.file_name().and_then(|name| name.to_str()),
        Some("recording.state" | "recording.stop")
    )
}

/// Stream que emite quando o bloqueador de sessão nativo (`rde-lock`) cria ou
/// remove `$XDG_RUNTIME_DIR/rde/lock.state`.
pub fn lock_watch() -> impl Stream<Item = ()> + use<> {
    let dir = crate::lock::runtime_state_dir();
    let _ = std::fs::create_dir_all(&dir);
    watch_paths(
        vec![(dir, RecursiveMode::NonRecursive)],
        |path| path.file_name().and_then(|name| name.to_str()) == Some(crate::lock::LOCK_STATE_FILE),
        Duration::from_millis(40),
    )
}

/// Stream que emite quando `~/.cache/rocket/rde/update-progress.json` é
/// criado ou atualizado pelo worker de atualização (shell ou Settings).
pub fn update_watch() -> impl Stream<Item = ()> + use<> {
    let targets = match cache_dir() {
        Some(dir) => {
            let _ = std::fs::create_dir_all(&dir);
            vec![(dir, RecursiveMode::NonRecursive)]
        }
        None => Vec::new(),
    };
    watch_paths(targets, is_update_state_file, Duration::from_millis(50))
}

fn is_update_state_file(path: &Path) -> bool {
    path.file_name().and_then(|name| name.to_str()) == Some("update-progress.json")
}

/// Stream que emite quando o conteúdo de `dir` muda (criação, remoção,
/// renomeação ou edição de entradas). Usado pelo gerenciador de arquivos para
/// recarregar a pasta atual sem polling.
///
/// O diretório é observado de forma não recursiva; o stream encerra quando a
/// subscription é descartada.
pub fn dir_watch(dir: &Path) -> impl Stream<Item = ()> + use<> {
    let targets = if dir.is_dir() {
        vec![(dir.to_path_buf(), RecursiveMode::NonRecursive)]
    } else {
        Vec::new()
    };
    watch_paths(targets, |_| true, DIR_DEBOUNCE)
}

/// Stream que emite quando nós de dispositivos de bloco aparecem/somem em
/// `/dev` (conexão ou remoção de pendrives, criação de partições etc.).
pub fn devices_watch() -> impl Stream<Item = ()> + use<> {
    watch_paths(
        vec![(PathBuf::from("/dev"), RecursiveMode::NonRecursive)],
        is_block_device_event,
        DEVICE_DEBOUNCE,
    )
}

fn is_block_device_event(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    ["sd", "vd", "xvd", "nvme", "mmcblk", "dm-", "md", "sr"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

/// Diretórios `applications` dos XDG_DATA_HOME/DIRS, vistos recursivamente
/// para cobrir subdiretórios de flatpak.
fn application_dirs() -> Vec<(PathBuf, RecursiveMode)> {
    let dirs = xdg::BaseDirectories::new();
    let mut seen = BTreeSet::new();
    let mut targets = Vec::new();

    let home = dirs.get_data_home().map(|home| home.join("applications"));
    if let Some(home) = &home {
        // Criar o diretório do usuário permite detectar o primeiro app instalado.
        let _ = std::fs::create_dir_all(home);
        push_dir(home, &mut seen, &mut targets);
    }

    for dir in dirs.get_data_dirs() {
        push_dir(&dir.join("applications"), &mut seen, &mut targets);
    }

    targets
}

fn push_dir(
    path: &Path,
    seen: &mut BTreeSet<PathBuf>,
    targets: &mut Vec<(PathBuf, RecursiveMode)>,
) {
    if !path.is_dir() || !seen.insert(path.to_path_buf()) {
        return;
    }
    targets.push((path.to_path_buf(), RecursiveMode::Recursive));
}

fn is_config_file(path: &Path) -> bool {
    matches!(
        path.file_name().and_then(|name| name.to_str()),
        Some("config.ron" | "theme.ron" | "config.toml")
    )
}

fn is_desktop_file(path: &Path) -> bool {
    path.extension().and_then(|ext| ext.to_str()) == Some("desktop")
}

/// Observa `targets` e emite `()` com debounce quando um evento relevante
/// ocorre. Roda em thread própria; encerra quando a subscription é descartada.
fn watch_paths(
    targets: Vec<(PathBuf, RecursiveMode)>,
    relevant: fn(&Path) -> bool,
    debounce: Duration,
) -> impl Stream<Item = ()> {
    // Capacidade 1: rajadas já são coalescidas pelo debounce; se a UI estiver
    // ocupada, não faz sentido enfileirar vários avisos idênticos.
    let (mut sender, receiver) = mpsc::channel(1);
    let debounce = debounce.min(MAX_DEBOUNCE);

    std::thread::spawn(move || {
        if targets.is_empty() {
            return;
        }

        let (event_tx, event_rx) = std::sync::mpsc::channel();
        let mut watcher = match notify::recommended_watcher(move |result| {
            let _ = event_tx.send(result);
        }) {
            Ok(watcher) => watcher,
            Err(err) => {
                tracing::warn!(%err, "não foi possível criar o watcher");
                return;
            }
        };

        let mut watched_any = false;
        for (path, mode) in targets {
            match watcher.watch(&path, mode) {
                Ok(()) => watched_any = true,
                Err(err) => {
                    tracing::debug!(path = %path.display(), %err, "não foi possível observar");
                }
            }
        }

        if !watched_any {
            return;
        }

        loop {
            let result = match event_rx.recv_timeout(WATCH_IDLE_TICK) {
                Ok(result) => result,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if sender.is_closed() {
                        break;
                    }
                    continue;
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            };
            let event = match result {
                Ok(event) => event,
                Err(err) => {
                    tracing::debug!(%err, "erro do watcher; seguindo");
                    continue;
                }
            };

            if !matches!(
                event.kind,
                EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
            ) {
                continue;
            }

            if !event.paths.iter().any(|path| relevant(path)) {
                continue;
            }

            // Debounce dirigido por eventos: espera até a fila ficar quieta por
            // `debounce`, em vez de dormir um tempo fixo e perder eventos que
            // cheguem logo depois. O teto evita starvation se algo ficar
            // emitindo eventos continuamente.
            let mut last_event = std::time::Instant::now();
            let hard_deadline = last_event + MAX_DEBOUNCE;
            loop {
                let quiet_deadline = (last_event + debounce).min(hard_deadline);
                let remaining = quiet_deadline.saturating_duration_since(std::time::Instant::now());
                if remaining.is_zero() {
                    break;
                }
                match event_rx.recv_timeout(remaining) {
                    Ok(_) => last_event = std::time::Instant::now(),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => break,
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }

            match sender.try_send(()) {
                Ok(()) => {}
                Err(err) if err.is_disconnected() => break,
                // Já existe um aviso pendente; a UI vai processá-lo.
                Err(_) => {}
            }
        }
    });

    receiver
}

#[cfg(test)]
mod tests {
    use super::{dir_watch, is_block_device_event, is_config_file, is_desktop_file};
    use futures::StreamExt as _;
    use std::path::Path;
    use std::time::Duration;

    #[test]
    fn recognizes_block_device_events() {
        assert!(is_block_device_event(Path::new("/dev/sdc")));
        assert!(is_block_device_event(Path::new("/dev/sdc1")));
        assert!(is_block_device_event(Path::new("/dev/nvme0n1p1")));
        assert!(is_block_device_event(Path::new("/dev/mmcblk0p1")));
        assert!(is_block_device_event(Path::new("/dev/dm-0")));
        assert!(!is_block_device_event(Path::new("/dev/null")));
        assert!(!is_block_device_event(Path::new("/dev/shm")));
    }

    #[test]
    fn recognizes_relevant_files() {
        assert!(is_config_file(Path::new("/tmp/config.ron")));
        assert!(is_config_file(Path::new("/tmp/theme.ron")));
        assert!(!is_config_file(Path::new("/tmp/notes.txt")));
        assert!(is_desktop_file(Path::new("/tmp/app.desktop")));
        assert!(!is_desktop_file(Path::new("/tmp/app.svg")));
    }

    #[test]
    fn dir_watch_emits_when_contents_change() {
        let dir = tempfile::tempdir().unwrap();
        let stream = dir_watch(dir.path());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let event = futures::executor::block_on(async move {
                let mut stream = Box::pin(stream);
                stream.next().await
            });
            if event.is_some() {
                let _ = tx.send(());
            }
        });

        // Dá tempo para o watcher ser registrado no inotify.
        std::thread::sleep(Duration::from_millis(150));
        std::fs::write(dir.path().join("novo.txt"), "conteúdo").unwrap();

        assert!(rx.recv_timeout(Duration::from_secs(3)).is_ok());
    }
}
