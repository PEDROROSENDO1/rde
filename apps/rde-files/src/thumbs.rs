//! Miniaturas assíncronas com cache em memória/em disco.
//!
//! - **Pool limitado**: um número fixo de threads worker (1–3, conforme CPUs)
//!   processa imagens/vídeos/PDFs fora da UI.
//! - **Sob demanda**: a UI envia apenas os itens do viewport atual; ao rolar ou
//!   navegar, o conjunto `wanted` é substituído e jobs antigos são ignorados
//!   ou descartados antes de começar.
//! - **Cache em camadas**: LRU em memória para handles `iced::image::Handle` e
//!   PNG persistente em `~/.cache/rocket/rde-files/thumbnails`, com chave
//!   estável derivada de caminho + tamanho + mtime + tipo + versão.
//! - **Degradação graciosa**: erro vira uma entrada negativa em memória; a UI
//!   continua mostrando o ícone padrão do tipo.

use crate::fs::{EntryCategory, EntryInfo};
use iced::futures::channel::mpsc;
use iced::widget::image;
use rde_platform::thumbnail::{self, ThumbnailKind};
use std::collections::{HashMap, HashSet, VecDeque};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::UNIX_EPOCH;

pub const THUMBNAIL_SIZE: u32 = 256;
const MEMORY_CACHE_CAPACITY: usize = 512;
const CACHE_VERSION: &[u8] = b"rde-files-thumb-v1";

/// Handle pronto para desenhar ou marcação negativa para não repetir extração.
#[derive(Debug, Clone)]
pub enum ThumbCacheEntry {
    Ready(image::Handle),
    Failed,
}

/// Job de miniatura enviado ao pool.
#[derive(Debug, Clone)]
pub struct ThumbJob {
    pub path: PathBuf,
    pub key: String,
    pub kind: ThumbnailKind,
    pub cache_path: PathBuf,
    pub epoch: u64,
}

/// Evento devolvido pelo worker para a UI.
#[derive(Debug, Clone)]
pub struct ThumbEvent {
    pub epoch: u64,
    pub path: PathBuf,
    pub key: String,
    pub result: Result<PathBuf, String>,
}

/// Por que uma entrada da pasta tem miniatura e qual o seu arquivo de cache.
pub struct ThumbRequest {
    pub key: String,
    pub cache_path: PathBuf,
    pub kind: ThumbnailKind,
}

fn cache_dir() -> &'static PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        dirs::cache_dir()
            .unwrap_or_else(|| PathBuf::from("/tmp"))
            .join("rocket")
            .join("rde-files")
            .join("thumbnails")
    })
}

fn entry_thumbnail_kind(entry: &EntryInfo) -> Option<ThumbnailKind> {
    if entry.is_dir || entry.broken_link {
        return None;
    }
    match entry.category {
        EntryCategory::Image => {
            // SVG já é nítido no ícone vetorial e o crate `image` não o
            // rasteriza; evitar disparar ffmpeg só para falhar em pastas de
            // ícones enormes.
            let is_svg = entry
                .path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"));
            (!is_svg).then_some(ThumbnailKind::Image)
        }
        EntryCategory::Video => Some(ThumbnailKind::Video),
        EntryCategory::Pdf => Some(ThumbnailKind::Pdf),
        _ => None,
    }
}

/// Monta a chave/caminho de cache para uma entrada, ou `None` quando o tipo
/// não tem miniatura ou o arquivo excede o limite de segurança do extrator.
pub fn request_for_entry(entry: &EntryInfo) -> Option<ThumbRequest> {
    let kind = entry_thumbnail_kind(entry)?;
    if entry.size > thumbnail::max_source_bytes(kind) {
        return None;
    }
    let key = cache_key(entry, kind);
    let cache_path = cache_dir().join(format!("{key}.png"));
    Some(ThumbRequest {
        key,
        cache_path,
        kind,
    })
}

/// Chave estável (FNV-1a de 128 bits em dois acumuladores) derivada dos
/// metadados que invalidam a miniatura: versão do formato, caminho, tamanho
/// e mtime (segundos + nanossegundos).
fn cache_key(entry: &EntryInfo, kind: ThumbnailKind) -> String {
    let mut hasher = KeyHasher::new();
    hasher.write(CACHE_VERSION);
    hasher.write(&[match kind {
        ThumbnailKind::Image => 1,
        ThumbnailKind::Video => 2,
        ThumbnailKind::Pdf => 3,
    }]);
    hasher.write(entry.path.as_os_str().as_bytes());
    hasher.write(&entry.size.to_le_bytes());
    let (secs, nanos) = match entry.modified {
        Some(time) => match time.duration_since(UNIX_EPOCH) {
            Ok(duration) => (duration.as_secs(), duration.subsec_nanos()),
            Err(_) => (0, 0),
        },
        None => (0, 0),
    };
    hasher.write(&secs.to_le_bytes());
    hasher.write(&nanos.to_le_bytes());
    format!("{:016x}{:016x}", hasher.h1, hasher.h2)
}

struct KeyHasher {
    h1: u64,
    h2: u64,
}

impl KeyHasher {
    const P1: u64 = 0x0000_0100_0000_01b3;
    const P2: u64 = 0x0000_0100_0000_01b5;

    fn new() -> Self {
        Self {
            h1: 0xcbf2_9ce4_8422_2325,
            h2: 0x9e37_79b9_7f4a_7c15,
        }
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.h1 ^= u64::from(byte);
            self.h1 = self.h1.wrapping_mul(Self::P1);
            self.h2 ^= u64::from(byte).wrapping_add(0x9e37_79b9);
            self.h2 = self.h2.rotate_left(5).wrapping_mul(Self::P2);
        }
        // Separador entre campos para evitar ambiguidade entre strings/bytes.
        self.h1 ^= 0xff;
        self.h1 = self.h1.wrapping_mul(Self::P1);
        self.h2 ^= 0xff;
        self.h2 = self.h2.wrapping_mul(Self::P2);
    }
}

/// Cache LRU em memória, limitado a [`MEMORY_CACHE_CAPACITY`] entradas.
#[derive(Debug)]
pub struct ThumbCache {
    capacity: usize,
    tick: u64,
    map: HashMap<PathBuf, CachedEntry>,
    order: VecDeque<(u64, PathBuf, String)>,
}

#[derive(Debug)]
struct CachedEntry {
    key: String,
    entry: ThumbCacheEntry,
    tick: u64,
}

impl Default for ThumbCache {
    fn default() -> Self {
        Self {
            capacity: MEMORY_CACHE_CAPACITY,
            tick: 0,
            map: HashMap::new(),
            order: VecDeque::new(),
        }
    }
}

impl ThumbCache {
    pub fn lookup(&self, path: &Path, key: &str) -> Option<ThumbCacheEntry> {
        let cached = self.map.get(path)?;
        (cached.key == key).then(|| cached.entry.clone())
    }

    pub fn touch(&mut self, path: &Path, key: &str) {
        let Some(cached) = self.map.get_mut(path) else {
            return;
        };
        if cached.key != key {
            return;
        }
        self.tick = self.tick.wrapping_add(1);
        cached.tick = self.tick;
        self.order
            .push_back((self.tick, path.to_path_buf(), key.to_string()));
        if self.order.len() > self.capacity.saturating_mul(4) {
            self.compact_order();
        }
    }

    pub fn insert_ready(&mut self, path: PathBuf, key: String, cache_path: PathBuf) {
        let handle = image::Handle::from_path(cache_path);
        self.insert(path, key, ThumbCacheEntry::Ready(handle));
    }

    pub fn insert_failed(&mut self, path: PathBuf, key: String) {
        self.insert(path, key, ThumbCacheEntry::Failed);
    }

    fn insert(&mut self, path: PathBuf, key: String, entry: ThumbCacheEntry) {
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        self.map.insert(
            path.clone(),
            CachedEntry {
                key: key.clone(),
                entry,
                tick,
            },
        );
        self.order.push_back((tick, path, key));
        while self.map.len() > self.capacity {
            let Some((old_tick, old_path, old_key)) = self.order.pop_front() else {
                break;
            };
            if self
                .map
                .get(&old_path)
                .is_some_and(|cached| cached.tick == old_tick && cached.key == old_key)
            {
                self.map.remove(&old_path);
            }
        }
    }

    fn compact_order(&mut self) {
        let mut entries: Vec<_> = self
            .map
            .iter()
            .map(|(path, cached)| (cached.tick, path.clone(), cached.key.clone()))
            .collect();
        entries.sort_by_key(|entry| entry.0);
        self.order = entries.into();
    }
}

#[derive(Debug)]
struct QueueState {
    epoch: u64,
    queue: VecDeque<ThumbJob>,
    wanted: HashSet<String>,
    pending: HashSet<(u64, String)>,
    running: HashSet<(u64, String)>,
}

#[derive(Debug)]
struct SharedQueue {
    state: Mutex<QueueState>,
    ready: Condvar,
    sender: mpsc::UnboundedSender<ThumbEvent>,
}

impl SharedQueue {
    fn still_wanted(&self, job: &ThumbJob) -> bool {
        let Ok(state) = self.state.lock() else {
            return false;
        };
        state.epoch == job.epoch && state.wanted.contains(&job.key)
    }
}

/// Pool de workers e fila com cancelamento por época/conjunto visível.
#[derive(Debug, Clone)]
pub struct ThumbQueue {
    shared: Arc<SharedQueue>,
}

impl ThumbQueue {
    pub fn start() -> (Self, mpsc::UnboundedReceiver<ThumbEvent>) {
        let (sender, receiver) = mpsc::unbounded::<ThumbEvent>();
        let shared = Arc::new(SharedQueue {
            state: Mutex::new(QueueState {
                epoch: 0,
                queue: VecDeque::new(),
                wanted: HashSet::new(),
                pending: HashSet::new(),
                running: HashSet::new(),
            }),
            ready: Condvar::new(),
            sender,
        });

        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2)
            .clamp(1, 3);
        for index in 0..workers {
            let worker_shared = Arc::clone(&shared);
            let _ = std::thread::Builder::new()
                .name(format!("rde-files-thumbs-{index}"))
                .spawn(move || worker_loop(worker_shared));
        }

        (Self { shared }, receiver)
    }

    /// Substitui o conjunto de miniaturas desejadas (itens renderizados) e
    /// enfileira somente as chaves que ainda não estão em andamento.
    pub fn set_wanted(&self, epoch: u64, jobs: Vec<ThumbJob>) {
        let mut state = lock_state(&self.shared);
        if state.epoch != epoch {
            state.epoch = epoch;
            state.queue.clear();
            state.pending.clear();
            state.wanted.clear();
            state.running.clear();
        }
        state.wanted = jobs.iter().map(|job| job.key.clone()).collect();
        // Descarta da fila o que saiu do viewport; jobs em execução terminam
        // e publicam no cache em disco, mas não bloqueiam os novos visíveis.
        let wanted = state.wanted.clone();
        let epoch_now = state.epoch;
        state
            .queue
            .retain(|job| job.epoch == epoch_now && wanted.contains(&job.key));
        let queued: HashSet<(u64, String)> = state
            .queue
            .iter()
            .map(|job| (job.epoch, job.key.clone()))
            .collect();
        let running = state.running.clone();
        state
            .pending
            .retain(|key| queued.contains(key) || running.contains(key));
        for job in jobs {
            let pending_key = (job.epoch, job.key.clone());
            if state.pending.insert(pending_key) {
                state.queue.push_back(job);
            }
        }
        drop(state);
        self.shared.ready.notify_all();
    }

    /// Cancela jobs pendentes e invalida eventos de épocas anteriores.
    pub fn reset(&self, epoch: u64) {
        let mut state = lock_state(&self.shared);
        state.epoch = epoch;
        state.queue.clear();
        state.pending.clear();
        state.wanted.clear();
        state.running.clear();
        drop(state);
        self.shared.ready.notify_all();
    }
}

fn lock_state(shared: &SharedQueue) -> std::sync::MutexGuard<'_, QueueState> {
    shared
        .state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn worker_loop(shared: Arc<SharedQueue>) {
    loop {
        let job = {
            let mut state = lock_state(&shared);
            loop {
                let mut next = None;
                while let Some(candidate) = state.queue.pop_front() {
                    let key = (candidate.epoch, candidate.key.clone());
                    if candidate.epoch == state.epoch && state.wanted.contains(&candidate.key) {
                        state.running.insert(key);
                        next = Some(candidate);
                        break;
                    }
                    state.pending.remove(&key);
                }
                if let Some(job) = next {
                    break job;
                }
                state = shared
                    .ready
                    .wait(state)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
        };

        let pending_key = (job.epoch, job.key.clone());
        // Se o item saiu do viewport/navegação antes de começar, não executa
        // e não gera evento (nem marca falha indevida no cache da UI).
        if !shared.still_wanted(&job) {
            let mut state = lock_state(&shared);
            state.running.remove(&pending_key);
            state.pending.remove(&pending_key);
            continue;
        }

        let result = process_job(&job);
        {
            let mut state = lock_state(&shared);
            state.running.remove(&pending_key);
            state.pending.remove(&pending_key);
        }

        let _ = shared.sender.unbounded_send(ThumbEvent {
            epoch: job.epoch,
            path: job.path,
            key: job.key,
            result,
        });
    }
}

fn process_job(job: &ThumbJob) -> Result<PathBuf, String> {
    if job.cache_path.is_file()
        && std::fs::metadata(&job.cache_path).is_ok_and(|meta| meta.len() > 0)
    {
        return Ok(job.cache_path.clone());
    }
    let dir = job
        .cache_path
        .parent()
        .ok_or_else(|| "caminho de cache inválido".to_string())?;
    std::fs::create_dir_all(dir)
        .map_err(|err| format!("não foi possível criar o cache de miniaturas: {err}"))?;

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp_name = format!("{}.tmp-{}-{}.png", job.key, std::process::id(), counter);
    let temp_path = dir.join(temp_name);
    let _ = std::fs::remove_file(&temp_path);

    let generated = thumbnail::generate(&job.path, &temp_path, job.kind, THUMBNAIL_SIZE);
    match generated {
        Ok(()) => {
            // `rename` no mesmo diretório é atômico no Unix; se outro worker
            // já publicou o mesmo cache, o resultado é equivalente.
            match std::fs::rename(&temp_path, &job.cache_path) {
                Ok(()) => Ok(job.cache_path.clone()),
                Err(err) => {
                    let _ = std::fs::remove_file(&temp_path);
                    // Pode ter havido corrida e o destino já existir válido.
                    if job.cache_path.is_file() {
                        Ok(job.cache_path.clone())
                    } else {
                        Err(format!("falha ao publicar miniatura: {err}"))
                    }
                }
            }
        }
        Err(err) => {
            let _ = std::fs::remove_file(&temp_path);
            Err(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::EntryInfo;
    use std::time::Duration;

    fn sample_entry(path: &str, size: u64) -> EntryInfo {
        EntryInfo {
            path: PathBuf::from(path),
            name: "foto.png".to_string(),
            sort_name: "foto.png".to_string(),
            sort_kind: "png".to_string(),
            is_dir: false,
            is_symlink: false,
            broken_link: false,
            hidden: false,
            size,
            modified: Some(UNIX_EPOCH + Duration::from_secs(1_700_000_000)),
            size_label: String::new(),
            modified_label: String::new(),
            kind_label: "PNG".to_string(),
            category: EntryCategory::Image,
            appimage_icon: None,
            extractable_archive: false,
        }
    }

    #[test]
    fn cache_key_changes_with_metadata() {
        let a = sample_entry("/tmp/foto.png", 10);
        let b = sample_entry("/tmp/foto.png", 11);
        let mut c = sample_entry("/tmp/foto.png", 10);
        c.modified = Some(UNIX_EPOCH + Duration::from_secs(1_700_000_001));
        let ka = cache_key(&a, ThumbnailKind::Image);
        let kb = cache_key(&b, ThumbnailKind::Image);
        let kc = cache_key(&c, ThumbnailKind::Image);
        assert_ne!(ka, kb);
        assert_ne!(ka, kc);
        assert_eq!(
            ka,
            cache_key(&sample_entry("/tmp/foto.png", 10), ThumbnailKind::Image)
        );
    }

    #[test]
    fn memory_cache_is_bounded() {
        let mut cache = ThumbCache {
            capacity: 2,
            ..ThumbCache::default()
        };
        cache.insert_failed(PathBuf::from("/a"), "1".into());
        cache.insert_failed(PathBuf::from("/b"), "2".into());
        cache.insert_failed(PathBuf::from("/c"), "3".into());
        assert!(cache.lookup(Path::new("/a"), "1").is_none());
        assert!(cache.lookup(Path::new("/c"), "3").is_some());
    }
}
