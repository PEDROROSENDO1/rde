//! Modelo de sistema de arquivos do gerenciador de arquivos.
//!
//! Toda a lógica que não depende de GPU/UI fica aqui: leitura de diretórios,
//! filtro/ordenação, formatação, operações de cópia/movimento, lixeira,
//! locais do usuário e interpretação de argumentos (`rde-files <pasta>` ou
//! `file://...`). Assim dá para testar sem abrir janela.

use chrono::{DateTime, Datelike, Local};
use rde_core::spawn_detached;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SortKey {
    #[default]
    Name,
    Size,
    Modified,
    Kind,
}

impl SortKey {
    pub const ALL: [Self; 4] = [Self::Name, Self::Size, Self::Modified, Self::Kind];

    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Nome",
            Self::Size => "Tamanho",
            Self::Modified => "Modificado",
            Self::Kind => "Tipo",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryCategory {
    Folder,
    Image,
    Audio,
    Video,
    Archive,
    AppImage,
    Code,
    Document,
    Pdf,
    Spreadsheet,
    Generic,
}

impl EntryCategory {
    fn classify(is_dir: bool, extension: Option<&str>) -> Self {
        if is_dir {
            return Self::Folder;
        }
        let Some(ext) = extension else {
            return Self::Generic;
        };
        match ext {
            "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "svg" | "tif" | "tiff" | "heic"
            | "avif" | "ico" => Self::Image,
            "mp3" | "flac" | "wav" | "ogg" | "oga" | "m4a" | "aac" | "opus" | "wma" => Self::Audio,
            "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" | "flv" | "m4v" | "mpg" | "mpeg" => {
                Self::Video
            }
            "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "zst" | "tgz" | "tbz2" | "txz"
            | "iso" | "deb" | "rpm" => Self::Archive,
            "appimage" => Self::AppImage,
            "rs" | "py" | "js" | "ts" | "jsx" | "tsx" | "c" | "h" | "cpp" | "hpp" | "cc"
            | "cxx" | "java" | "go" | "rb" | "php" | "lua" | "sh" | "bash" | "zsh" | "fish"
            | "html" | "css" | "scss" | "json" | "yaml" | "yml" | "toml" | "xml" | "sql" => {
                Self::Code
            }
            "pdf" => Self::Pdf,
            "csv" | "tsv" | "xls" | "xlsx" | "ods" | "xlsm" => Self::Spreadsheet,
            "txt" | "md" | "doc" | "docx" | "odt" | "rtf" | "tex" | "log" => Self::Document,
            _ => Self::Generic,
        }
    }
}

/// Filtro por tipo/categoria de entrada, aplicado junto com a busca textual.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TypeFilter {
    #[default]
    All,
    Folders,
    Files,
    Images,
    Videos,
    Audio,
    Pdf,
    Documents,
    Archives,
    Code,
}

impl TypeFilter {
    pub const ALL: [Self; 10] = [
        Self::All,
        Self::Folders,
        Self::Files,
        Self::Images,
        Self::Videos,
        Self::Audio,
        Self::Pdf,
        Self::Documents,
        Self::Archives,
        Self::Code,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "Todos",
            Self::Folders => "Pastas",
            Self::Files => "Arquivos",
            Self::Images => "Imagens",
            Self::Videos => "Vídeos",
            Self::Audio => "Áudio",
            Self::Pdf => "PDFs",
            Self::Documents => "Documentos",
            Self::Archives => "Compactados",
            Self::Code => "Código",
        }
    }

    fn matches(self, entry: &EntryInfo) -> bool {
        match self {
            Self::All => true,
            Self::Folders => entry.is_dir,
            Self::Files => !entry.is_dir,
            Self::Images => entry.category == EntryCategory::Image,
            Self::Videos => entry.category == EntryCategory::Video,
            Self::Audio => entry.category == EntryCategory::Audio,
            Self::Pdf => entry.category == EntryCategory::Pdf,
            Self::Documents => matches!(
                entry.category,
                EntryCategory::Document | EntryCategory::Pdf | EntryCategory::Spreadsheet
            ),
            Self::Archives => entry.category == EntryCategory::Archive,
            Self::Code => entry.category == EntryCategory::Code,
        }
    }
}

/// Filtro por data de modificação.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DateFilter {
    #[default]
    Any,
    Today,
    Last7Days,
    Last30Days,
    Older,
}

impl DateFilter {
    pub const ALL: [Self; 5] = [
        Self::Any,
        Self::Today,
        Self::Last7Days,
        Self::Last30Days,
        Self::Older,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Any => "Qualquer data",
            Self::Today => "Hoje",
            Self::Last7Days => "7 dias",
            Self::Last30Days => "30 dias",
            Self::Older => "30+ dias",
        }
    }

    fn matches(self, entry: &EntryInfo, now: DateTime<Local>) -> bool {
        if self == Self::Any {
            return true;
        }
        let Some(modified) = entry.modified else {
            return false;
        };
        let now_system: SystemTime = now.into();
        let age = now_system
            .duration_since(modified)
            .unwrap_or(Duration::ZERO);
        match self {
            Self::Any => true,
            Self::Today => DateTime::<Local>::from(modified).date_naive() == now.date_naive(),
            Self::Last7Days => age <= Duration::from_secs(7 * 24 * 60 * 60),
            Self::Last30Days => age <= Duration::from_secs(30 * 24 * 60 * 60),
            Self::Older => age > Duration::from_secs(30 * 24 * 60 * 60),
        }
    }
}

/// Filtro por tamanho (aplicado somente a arquivos; pastas não têm tamanho).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SizeFilter {
    #[default]
    Any,
    Small,
    Medium,
    Large,
}

impl SizeFilter {
    pub const ALL: [Self; 4] = [Self::Any, Self::Small, Self::Medium, Self::Large];
    const MIB: u64 = 1024 * 1024;

    pub fn label(self) -> &'static str {
        match self {
            Self::Any => "Qualquer tamanho",
            Self::Small => "< 1 MB",
            Self::Medium => "1–100 MB",
            Self::Large => "> 100 MB",
        }
    }

    fn matches(self, entry: &EntryInfo) -> bool {
        match self {
            Self::Any => true,
            _ if entry.is_dir => false,
            Self::Small => entry.size < Self::MIB,
            Self::Medium => entry.size >= Self::MIB && entry.size < 100 * Self::MIB,
            Self::Large => entry.size >= 100 * Self::MIB,
        }
    }
}

/// Conjunto de filtros ativos no cabeçalho (tipo, data e tamanho).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Filters {
    pub kind: TypeFilter,
    pub date: DateFilter,
    pub size: SizeFilter,
}

impl Filters {
    pub fn is_active(&self) -> bool {
        self.kind != TypeFilter::All || self.date != DateFilter::Any || self.size != SizeFilter::Any
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    fn matches(&self, entry: &EntryInfo, now: DateTime<Local>) -> bool {
        self.kind.matches(entry) && self.date.matches(entry, now) && self.size.matches(entry)
    }
}

#[derive(Debug, Clone)]
pub struct EntryInfo {
    pub path: PathBuf,
    pub name: String,
    /// Nome em minúsculas para comparação/filtro sem alocar no caminho quente.
    pub sort_name: String,
    /// Tipo já normalizado para ordenar sem alocar por comparação.
    pub sort_kind: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub broken_link: bool,
    pub hidden: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub size_label: String,
    pub modified_label: String,
    pub kind_label: String,
    pub category: EntryCategory,
    /// Ícone extraído em cache de um AppImage (PNG/SVG), quando disponível.
    pub appimage_icon: Option<PathBuf>,
    /// Se o arquivo tem formato de compactado suportado para extração.
    pub extractable_archive: bool,
}

/// Lê todas as entradas de `dir`, incluindo ocultos (o filtro é aplicado na
/// view/estado). Erros por entrada são ignorados para não derrubar a listagem
/// inteira por causa de um link quebrado ou arquivo que sumiu no meio.
pub fn read_directory(dir: &Path) -> Result<Vec<EntryInfo>, String> {
    let reader = fs::read_dir(dir).map_err(|err| {
        format!(
            "Não foi possível abrir {}: {}",
            dir.display(),
            io_reason(&err)
        )
    })?;
    let now = Local::now();
    let mut entries = Vec::new();

    for item in reader {
        let Ok(item) = item else { continue };
        let path = item.path();
        let name = item.file_name().to_string_lossy().into_owned();

        // `DirEntry::metadata` não segue symlinks e usa o `d_type`/`fstatat`
        // direto da entrada, evitando um segundo `stat` por arquivo comum.
        let Ok(link_meta) = item.metadata() else {
            continue;
        };
        let is_symlink = link_meta.file_type().is_symlink();
        let (is_dir, broken_link, size, modified) = if is_symlink {
            match fs::metadata(&path) {
                Ok(meta) if meta.is_dir() => (true, false, 0, meta.modified().ok()),
                Ok(meta) => (false, false, meta.len(), meta.modified().ok()),
                Err(_) => (false, true, link_meta.len(), link_meta.modified().ok()),
            }
        } else if link_meta.is_dir() {
            (true, false, 0, link_meta.modified().ok())
        } else {
            (false, false, link_meta.len(), link_meta.modified().ok())
        };

        let hidden = name.starts_with('.');
        let extension = if is_dir {
            None
        } else {
            path.extension()
                .and_then(|ext| ext.to_str())
                .map(str::to_lowercase)
        };
        let category = EntryCategory::classify(is_dir, extension.as_deref());
        let kind_label = if broken_link {
            "Link quebrado".to_string()
        } else if is_symlink {
            "Link simbólico".to_string()
        } else if is_dir {
            "Pasta".to_string()
        } else if category == EntryCategory::AppImage {
            "AppImage".to_string()
        } else {
            extension
                .as_deref()
                .map(str::to_uppercase)
                .unwrap_or_else(|| "Arquivo".to_string())
        };
        let appimage_icon = if category == EntryCategory::AppImage {
            rde_platform::appimage::cached_icon(&path)
        } else {
            None
        };
        let extractable_archive = !is_dir && rde_platform::archive::detect(&path).is_some();

        let sort_kind = kind_label.to_lowercase();
        entries.push(EntryInfo {
            sort_name: name.to_lowercase(),
            sort_kind,
            path,
            name,
            is_dir,
            is_symlink,
            broken_link,
            hidden,
            size,
            modified,
            size_label: if is_dir {
                "—".to_string()
            } else {
                format_size(size)
            },
            modified_label: format_modified(modified, now),
            kind_label,
            category,
            appimage_icon,
            extractable_archive,
        });
    }

    // A ordenação é feita sob demanda (`visible_indices`), já considerando
    // ocultos e busca; não vale ordenar duas vezes ao abrir uma pasta grande.
    Ok(entries)
}

/// Ordena todos os índices de `entries` conforme a chave/direção atuais.
/// Chamado só quando a pasta ou a ordenação muda; filtrar/buscar não reordena.
pub fn sorted_indices(entries: &[EntryInfo], sort_key: SortKey, ascending: bool) -> Vec<usize> {
    let mut indices: Vec<usize> = (0..entries.len()).collect();
    indices.sort_by(|&a, &b| compare_entries(&entries[a], &entries[b], sort_key, ascending));
    indices
}

/// Filtra ocultos/busca mantendo a ordem já calculada em `sorted`.
#[cfg(test)]
pub fn visible_indices_from_sorted(
    entries: &[EntryInfo],
    sorted: &[usize],
    show_hidden: bool,
    query: &str,
) -> Vec<usize> {
    visible_indices_filtered(entries, sorted, show_hidden, query, Filters::default())
}

/// Filtra ocultos, busca textual e filtros de tipo/data/tamanho mantendo a
/// ordem já calculada em `sorted`.
pub fn visible_indices_filtered(
    entries: &[EntryInfo],
    sorted: &[usize],
    show_hidden: bool,
    query: &str,
    filters: Filters,
) -> Vec<usize> {
    let needle = query.trim().to_lowercase();
    let tokens: Vec<&str> = needle.split_whitespace().collect();
    let now = Local::now();
    sorted
        .iter()
        .copied()
        .filter(|&index| {
            entries.get(index).is_some_and(|entry| {
                (show_hidden || !entry.hidden)
                    && tokens.iter().all(|token| entry.sort_name.contains(token))
                    && filters.matches(entry, now)
            })
        })
        .collect()
}

/// Filtra por ocultos/busca e devolve os índices ordenados de `entries`.
///
/// Manter os índices em cache no app evita reordenar a pasta inteira a cada
/// repaint; só a visão atual é filtrada.
#[cfg(test)]
pub fn visible_indices(
    entries: &[EntryInfo],
    show_hidden: bool,
    query: &str,
    sort_key: SortKey,
    ascending: bool,
) -> Vec<usize> {
    let sorted = sorted_indices(entries, sort_key, ascending);
    visible_indices_from_sorted(entries, &sorted, show_hidden, query)
}

/// Filtra por ocultos/busca e ordena, mantendo pastas sempre antes dos
/// arquivos (em ordem ascendente ou descendente dentro de cada grupo).
#[cfg(test)]
pub fn visible_entries<'a>(
    entries: &'a [EntryInfo],
    show_hidden: bool,
    query: &str,
    sort_key: SortKey,
    ascending: bool,
) -> Vec<&'a EntryInfo> {
    visible_indices(entries, show_hidden, query, sort_key, ascending)
        .into_iter()
        .map(|index| &entries[index])
        .collect()
}

fn compare_entries(a: &EntryInfo, b: &EntryInfo, key: SortKey, ascending: bool) -> Ordering {
    if a.is_dir != b.is_dir {
        return if a.is_dir {
            Ordering::Less
        } else {
            Ordering::Greater
        };
    }

    let by_name = || {
        a.sort_name
            .cmp(&b.sort_name)
            .then_with(|| a.name.cmp(&b.name))
    };
    let ord = match key {
        SortKey::Name => by_name(),
        SortKey::Size => a.size.cmp(&b.size).then_with(by_name),
        SortKey::Modified => a.modified.cmp(&b.modified).then_with(by_name),
        SortKey::Kind => a.sort_kind.cmp(&b.sort_kind).then_with(by_name),
    };
    if ascending { ord } else { ord.reverse() }
}

pub fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0usize;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit]).replace('.', ",")
    }
}

pub fn format_modified(time: Option<SystemTime>, now: DateTime<Local>) -> String {
    let Some(time) = time else {
        return "—".to_string();
    };
    let dt: DateTime<Local> = time.into();
    let today = now.date_naive();
    let date = dt.date_naive();

    if date == today {
        format!("Hoje {}", dt.format("%H:%M"))
    } else if today.pred_opt() == Some(date) {
        format!("Ontem {}", dt.format("%H:%M"))
    } else if dt.year() == now.year() {
        dt.format("%d/%m %H:%M").to_string()
    } else {
        dt.format("%d/%m/%Y %H:%M").to_string()
    }
}

/// Valida um nome de entrada (usado em criar pasta e renomear).
pub fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        Err("O nome não pode ficar vazio.".to_string())
    } else if name == "." || name == ".." {
        Err("“.” e “..” são nomes reservados.".to_string())
    } else if name.contains('/') {
        Err("O nome não pode conter “/”.".to_string())
    } else if name.contains('\0') {
        Err("O nome contém um caractere inválido.".to_string())
    } else {
        Ok(())
    }
}

/// Remove seleções aninhadas (ex.: pasta + arquivo dentro dela), evitando
/// mover/copiar o mesmo conteúdo duas vezes e falhar no meio da operação.
pub fn prune_nested(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = paths.into_iter().collect();
    paths.sort_by(|a, b| {
        a.components()
            .count()
            .cmp(&b.components().count())
            .then_with(|| a.cmp(b))
    });

    let mut kept: Vec<PathBuf> = Vec::with_capacity(paths.len());
    let mut kept_set: HashSet<PathBuf> = HashSet::with_capacity(paths.len());
    for path in paths {
        if path
            .ancestors()
            .skip(1)
            .any(|parent| kept_set.contains(parent))
        {
            continue;
        }
        kept_set.insert(path.clone());
        kept.push(path);
    }
    kept
}

pub fn create_folder(parent: &Path, name: &str) -> Result<PathBuf, String> {
    validate_name(name)?;
    let dest = parent.join(name);
    match fs::create_dir(&dest) {
        Ok(()) => Ok(dest),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
            Err(format!("Já existe um item chamado “{name}”."))
        }
        Err(err) => Err(io_context("criar a pasta", &dest, &err)),
    }
}

pub fn suggest_folder_name(parent: &Path) -> String {
    let base = "Nova pasta";
    if !path_lexists(&parent.join(base)) {
        return base.to_string();
    }
    for n in 2.. {
        let candidate = format!("{base} {n}");
        if !path_lexists(&parent.join(&candidate)) {
            return candidate;
        }
    }
    unreachable!()
}

pub fn rename_entry(path: &Path, new_name: &str) -> Result<PathBuf, String> {
    validate_name(new_name)?;
    let parent = path
        .parent()
        .ok_or_else(|| "Não foi possível localizar a pasta do item.".to_string())?;
    let dest = parent.join(new_name);
    if dest == path {
        return Ok(dest);
    }
    if path_lexists(&dest) {
        return Err(format!("Já existe um item chamado “{new_name}”."));
    }
    fs::rename(path, &dest).map_err(|err| io_context("renomear", path, &err))?;
    Ok(dest)
}

#[derive(Debug, Clone)]
pub struct ClipboardOp {
    pub paths: Vec<PathBuf>,
    pub cut: bool,
}

/// Progresso de uma colagem/cópia em andamento.
#[derive(Debug, Clone, Default)]
pub struct PasteProgress {
    pub current_name: String,
    pub done_items: usize,
    pub total_items: usize,
    pub done_bytes: u64,
    pub total_bytes: u64,
}

/// Cola itens copiados/recortados em `dest_dir`, resolvendo colisões de nome.
/// Devolve os caminhos criados (para selecioná-los na view).
#[cfg(test)]
pub fn paste_into(op: &ClipboardOp, dest_dir: &Path) -> Result<Vec<PathBuf>, String> {
    paste_into_with_progress(op, dest_dir, &mut |_| {})
}

/// Variante com callback de progresso; usada pela fila de operações em thread
/// própria para manter a UI livre e mostrar barra de progresso.
pub fn paste_into_with_progress(
    op: &ClipboardOp,
    dest_dir: &Path,
    on_progress: &mut dyn FnMut(PasteProgress),
) -> Result<Vec<PathBuf>, String> {
    if !dest_dir.is_dir() {
        return Err(format!(
            "A pasta de destino {} não existe mais.",
            dest_dir.display()
        ));
    }

    let sources = prune_nested(op.paths.iter().cloned());
    let canonical_dest = fs::canonicalize(dest_dir).unwrap_or_else(|_| dest_dir.to_path_buf());
    let mut tasks: Vec<(PathBuf, PathBuf, u64)> = Vec::new();
    let mut total_bytes = 0u64;
    for source in &sources {
        if !path_lexists(source) {
            return Err(format!("“{}” não existe mais.", source.display()));
        }
        if op.cut && source.parent() == Some(dest_dir) {
            // Recortar e colar na mesma pasta não muda nada.
            continue;
        }
        let canonical_source = fs::canonicalize(source).unwrap_or_else(|_| source.clone());
        if source == dest_dir
            || dest_dir.starts_with(source)
            || canonical_dest == canonical_source
            || canonical_dest.starts_with(&canonical_source)
        {
            return Err(format!(
                "Não é possível colar “{}” dentro dela mesma.",
                source
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| source.display().to_string())
            ));
        }
        let Some(name) = source.file_name() else {
            continue;
        };
        let size = tree_size(source).map_err(|err| io_context("ler", source, &err))?;
        let dest = unique_destination(dest_dir, name);
        total_bytes = total_bytes.saturating_add(size);
        tasks.push((source.clone(), dest, size));
    }

    let total_items = tasks.len();
    let mut progress = PasteProgress {
        current_name: String::new(),
        done_items: 0,
        total_items,
        done_bytes: 0,
        total_bytes,
    };
    on_progress(progress.clone());

    let mut created = Vec::new();
    for (source, dest, size) in tasks {
        progress.current_name = file_display_name(&source);
        on_progress(progress.clone());
        let result = if op.cut {
            move_entry_progress(&source, &dest, size, &mut progress, on_progress)
        } else {
            copy_entry_progress(&source, &dest, &mut progress, on_progress)
        };
        if let Err(err) = result {
            let _ = remove_entry(&dest);
            let action = if op.cut { "mover" } else { "copiar" };
            let mut message = io_context(action, &source, &err);
            if !created.is_empty() {
                message.push_str(&format!(
                    " ({} {} já processado(s) antes do erro)",
                    created.len(),
                    if created.len() == 1 { "item" } else { "itens" }
                ));
            }
            return Err(message);
        }
        created.push(dest);
        progress.done_items += 1;
        on_progress(progress.clone());
    }
    Ok(created)
}

fn file_display_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Soma o tamanho dos arquivos regulares de uma árvore (sem seguir symlinks).
/// Serve para a barra de progresso ter um total em bytes antes de começar.
fn tree_size(path: &Path) -> io::Result<u64> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        return Ok(0);
    }
    if meta.is_file() {
        return Ok(meta.len());
    }
    if !meta.is_dir() {
        return Ok(0);
    }
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let meta = entry.metadata()?;
            let file_type = meta.file_type();
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_dir() {
                stack.push(entry.path());
            } else if file_type.is_file() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    Ok(total)
}

/// Próximo nome livre em `dir`: `arquivo.txt` → `arquivo (2).txt`, mantendo a
/// extensão; pastas/arquivos sem extensão recebem ` (2)` no fim.
pub fn unique_destination(dir: &Path, name: &OsStr) -> PathBuf {
    let candidate = dir.join(name);
    if !path_lexists(&candidate) {
        return candidate;
    }

    let name = name.to_string_lossy();
    let split = name
        .rsplit_once('.')
        .filter(|(stem, ext)| !stem.is_empty() && !ext.is_empty());
    let (stem, ext) = match split {
        Some((stem, ext)) => (stem.to_string(), Some(ext.to_string())),
        None => (name.into_owned(), None),
    };

    for n in 2.. {
        let file = match &ext {
            Some(ext) => format!("{stem} ({n}).{ext}"),
            None => format!("{stem} ({n})"),
        };
        let candidate = dir.join(file);
        if !path_lexists(&candidate) {
            return candidate;
        }
    }
    unreachable!()
}

const COPY_BUFFER_SIZE: usize = 1024 * 1024;

fn copy_entry_progress(
    source: &Path,
    dest: &Path,
    progress: &mut PasteProgress,
    on_progress: &mut dyn FnMut(PasteProgress),
) -> io::Result<()> {
    let meta = fs::symlink_metadata(source)?;
    let file_type = meta.file_type();

    if file_type.is_symlink() {
        let target = fs::read_link(source)?;
        symlink(target, dest)
    } else if file_type.is_dir() {
        fs::create_dir(dest)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            copy_entry_progress(
                &entry.path(),
                &dest.join(entry.file_name()),
                progress,
                on_progress,
            )?;
        }
        // Permissões são preservadas de forma best-effort: pendrives FAT/
        // exFAT/NTFS podem recusar chmod, o que não deve abortar a cópia.
        let _ = fs::set_permissions(dest, meta.permissions());
        Ok(())
    } else if file_type.is_file() {
        progress.current_name = file_display_name(source);
        let mut input = fs::File::open(source)?;
        let mut output = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dest)?;
        let mut buffer = vec![0u8; COPY_BUFFER_SIZE];
        loop {
            let read = input.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            output.write_all(&buffer[..read])?;
            progress.done_bytes = progress.done_bytes.saturating_add(read as u64);
            on_progress(progress.clone());
        }
        output.flush()?;
        let _ = fs::set_permissions(dest, meta.permissions());
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "tipo de arquivo especial não suportado",
        ))
    }
}

fn move_entry_progress(
    source: &Path,
    dest: &Path,
    size: u64,
    progress: &mut PasteProgress,
    on_progress: &mut dyn FnMut(PasteProgress),
) -> io::Result<()> {
    match fs::rename(source, dest) {
        Ok(()) => {
            progress.done_bytes = progress.done_bytes.saturating_add(size);
            on_progress(progress.clone());
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::CrossesDevices => {
            copy_entry_progress(source, dest, progress, on_progress)?;
            if let Err(err) = remove_entry(source) {
                let _ = remove_entry(dest);
                return Err(err);
            }
            Ok(())
        }
        Err(err) => Err(err),
    }
}

/// Move com `rename`, caindo para copiar+remover quando origem e destino estão
/// em sistemas de arquivos diferentes (ex.: mover para a lixeira do home).
fn move_entry(source: &Path, dest: &Path) -> io::Result<()> {
    let mut progress = PasteProgress::default();
    move_entry_progress(source, dest, 0, &mut progress, &mut |_| {})
}

fn remove_entry(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

pub fn trash_root() -> Option<PathBuf> {
    dirs::data_dir().map(|dir| dir.join("Trash"))
}

/// Move os itens para `$XDG_DATA_HOME/Trash` (ou `~/.local/share/Trash`),
/// seguindo o freedesktop.org Trash specification.
pub fn move_to_trash(paths: &[PathBuf]) -> Result<(), String> {
    let root = trash_root()
        .ok_or_else(|| "Não foi possível localizar o diretório de dados do usuário.".to_string())?;
    for path in prune_nested(paths.iter().cloned()) {
        move_to_trash_in(&path, &root)
            .map_err(|err| io_context("mover para a lixeira", &path, &err))?;
    }
    Ok(())
}

/// Variante testável de [`move_to_trash`], com raiz explícita da lixeira.
pub fn move_to_trash_in(path: &Path, trash: &Path) -> io::Result<()> {
    let files_dir = trash.join("files");
    let info_dir = trash.join("info");
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    if absolute.starts_with(&files_dir) || absolute.starts_with(&info_dir) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "o item já está na lixeira",
        ));
    }

    fs::create_dir_all(&files_dir)?;
    fs::create_dir_all(&info_dir)?;

    let name = path.file_name().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "caminho sem nome de arquivo")
    })?;
    let unique = unique_trash_name(&files_dir, &info_dir, name);
    let dest = files_dir.join(&unique);
    let info_path = info_dir.join(format!("{unique}.trashinfo"));

    let now: DateTime<Local> = Local::now();
    let info = format!(
        "[Trash Info]\nPath={}\nDeletionDate={}\n",
        percent_encode_path(&absolute),
        now.format("%Y-%m-%dT%H:%M:%S")
    );

    fs::write(&info_path, info)?;
    if let Err(err) = move_entry(path, &dest) {
        let _ = remove_entry(&dest);
        let _ = fs::remove_file(&info_path);
        return Err(err);
    }
    Ok(())
}

fn unique_trash_name(files_dir: &Path, info_dir: &Path, name: &OsStr) -> String {
    let base = name.to_string_lossy();

    let is_free = |candidate: &str| {
        !path_lexists(&files_dir.join(candidate))
            && !path_lexists(&info_dir.join(format!("{candidate}.trashinfo")))
    };
    if is_free(&base) {
        return base.into_owned();
    }
    for n in 2.. {
        let candidate = format!("{base}.{n}");
        if is_free(&candidate) {
            return candidate;
        }
    }
    unreachable!()
}

/// Codifica um caminho absoluto como exigido em `Path=` do `.trashinfo`
/// (URL-encoded, preservando as barras separadoras).
pub fn percent_encode_path(path: &Path) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::new();
    for &byte in path.as_os_str().as_bytes() {
        let keep = byte == b'/'
            || byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if keep {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 0x0F) as usize] as char);
        }
    }
    out
}

pub fn percent_decode(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hi = hex_value(*bytes.get(index + 1)?)?;
            let lo = hex_value(*bytes.get(index + 2)?)?;
            out.push((hi << 4) | lo);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    Some(out)
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Interpreta um argumento de localização: caminho comum (com `~`) ou URI
/// `file:///...` (usado por `Exec=rde-files %U`).
pub fn parse_location_arg(arg: &str) -> Option<PathBuf> {
    if let Some(rest) = arg.strip_prefix("file://") {
        let path_part = rest.strip_prefix("localhost").unwrap_or(rest);
        let bytes = percent_decode(path_part)?;
        if !bytes.starts_with(b"/") {
            return None;
        }
        Some(PathBuf::from(OsString::from_vec(bytes)))
    } else if arg.is_empty() {
        None
    } else {
        Some(expand_tilde(Path::new(arg)))
    }
}

pub fn expand_tilde(path: &Path) -> PathBuf {
    if path == Path::new("~") {
        return dirs::home_dir().unwrap_or_else(|| path.to_path_buf());
    }
    if let Ok(rest) = path.strip_prefix("~")
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest);
    }
    path.to_path_buf()
}

/// Resolve um caminho digitado ou argumento para a pasta a abrir e, quando o
/// alvo é um arquivo, o item que deve ficar selecionado.
pub fn resolve_target(base: &Path, input: &str) -> Result<(PathBuf, Option<PathBuf>), String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("Informe um caminho.".to_string());
    }
    let raw = parse_location_arg(trimmed).ok_or_else(|| "Caminho inválido.".to_string())?;
    let candidate = if raw.is_absolute() {
        raw
    } else {
        base.join(raw)
    };
    let followed =
        fs::metadata(&candidate).map_err(|_| format!("“{}” não existe.", candidate.display()))?;

    if followed.is_dir() {
        let canonical = fs::canonicalize(&candidate).unwrap_or(candidate);
        Ok((canonical, None))
    } else {
        let parent = candidate
            .parent()
            .ok_or_else(|| "Não foi possível localizar a pasta do arquivo.".to_string())?;
        let canonical = fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
        let name = candidate
            .file_name()
            .ok_or_else(|| "Caminho sem nome de arquivo.".to_string())?;
        Ok((canonical.clone(), Some(canonical.join(name))))
    }
}

pub fn initial_location(args: impl IntoIterator<Item = OsString>) -> (PathBuf, Option<PathBuf>) {
    let base = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    for arg in args {
        let text = arg.to_string_lossy();
        if text.starts_with('-') {
            continue;
        }
        let parsed = match arg.to_str() {
            Some(text) => parse_location_arg(text),
            None => Some(PathBuf::from(arg.clone())),
        };
        if let Some(path) = parsed {
            let base_input = if path.is_absolute() {
                path.to_string_lossy().into_owned()
            } else {
                base.join(&path).to_string_lossy().into_owned()
            };
            if let Ok((dir, select)) = resolve_target(&base, &base_input) {
                return (dir, select);
            }
        }
    }
    (default_dir(), None)
}

pub fn default_dir() -> PathBuf {
    let dir = dirs::home_dir()
        .filter(|path| path.is_dir())
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("/"));
    dir.canonicalize().unwrap_or(dir)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceKind {
    Home,
    Desktop,
    Documents,
    Downloads,
    Pictures,
    Music,
    Videos,
    Trash,
    Root,
    Mount,
}

#[derive(Debug, Clone)]
pub struct Place {
    pub label: String,
    pub path: PathBuf,
    pub kind: PlaceKind,
}

pub fn user_places() -> Vec<Place> {
    let candidates = [
        ("Início", PlaceKind::Home, dirs::home_dir()),
        ("Área de trabalho", PlaceKind::Desktop, dirs::desktop_dir()),
        ("Documentos", PlaceKind::Documents, dirs::document_dir()),
        ("Downloads", PlaceKind::Downloads, dirs::download_dir()),
        ("Imagens", PlaceKind::Pictures, dirs::picture_dir()),
        ("Músicas", PlaceKind::Music, dirs::audio_dir()),
        ("Vídeos", PlaceKind::Videos, dirs::video_dir()),
    ];

    let mut places = Vec::new();
    let mut seen = HashSet::new();
    for (label, kind, path) in candidates {
        let Some(path) = path.filter(|path| path.is_dir()) else {
            continue;
        };
        let path = path.canonicalize().unwrap_or(path);
        if seen.insert(path.clone()) {
            places.push(Place {
                label: label.to_string(),
                path,
                kind,
            });
        }
    }

    if let Some(trash) = trash_root() {
        let files = trash.join("files");
        // Cria a estrutura padrão da lixeira para que ela apareça desde o
        // primeiro boot (mesmo vazia), como nos gerenciadores usuais.
        let _ = fs::create_dir_all(&files);
        let _ = fs::create_dir_all(trash.join("info"));
        if files.is_dir() {
            let path = files.canonicalize().unwrap_or(files);
            if seen.insert(path.clone()) {
                places.push(Place {
                    label: "Lixeira".to_string(),
                    path,
                    kind: PlaceKind::Trash,
                });
            }
        }
    }
    places
}

pub fn system_places() -> Vec<Place> {
    let root = PathBuf::from("/");
    let mut places = vec![Place {
        label: "Sistema de arquivos".to_string(),
        path: root.clone(),
        kind: PlaceKind::Root,
    }];
    let mut seen = HashSet::from([root]);

    if let Ok(text) = fs::read_to_string("/proc/mounts") {
        for (mount_point, fs_type) in parse_mounts(&text) {
            if is_pseudo_fs(&fs_type) {
                continue;
            }
            let is_removable_place = mount_point.starts_with("/media/")
                || mount_point.starts_with("/run/media/")
                || mount_point.starts_with("/mnt/");
            if !is_removable_place || !mount_point.is_dir() || !seen.insert(mount_point.clone()) {
                continue;
            }
            let label = mount_point
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|name| !name.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| mount_point.display().to_string());
            places.push(Place {
                label,
                path: mount_point,
                kind: PlaceKind::Mount,
            });
        }
    }
    places
}

pub fn parse_mounts(text: &str) -> Vec<(PathBuf, String)> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let _device = fields.next()?;
            let raw_mount = fields.next()?;
            let fs_type = fields.next()?.to_string();
            let mount = unescape_mount(raw_mount);
            Some((PathBuf::from(mount), fs_type))
        })
        .collect()
}

fn unescape_mount(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\' && index + 3 < bytes.len() {
            let digits = [bytes[index + 1], bytes[index + 2], bytes[index + 3]];
            if digits.iter().all(|digit| (b'0'..=b'7').contains(digit)) {
                let value = (digits[0] - b'0') * 64 + (digits[1] - b'0') * 8 + (digits[2] - b'0');
                out.push(value);
                index += 4;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn is_pseudo_fs(fs_type: &str) -> bool {
    matches!(
        fs_type,
        "proc"
            | "sysfs"
            | "devtmpfs"
            | "devpts"
            | "tmpfs"
            | "cgroup"
            | "cgroup2"
            | "pstore"
            | "securityfs"
            | "debugfs"
            | "tracefs"
            | "configfs"
            | "fusectl"
            | "mqueue"
            | "hugetlbfs"
            | "binfmt_misc"
            | "autofs"
            | "rpc_pipefs"
            | "nsfs"
            | "efivarfs"
            | "ramfs"
    )
}

/// Abre um arquivo com o aplicativo padrão do desktop (`xdg-open`, com
/// fallback para `gio open`). O processo é desanexado e não bloqueia a UI.
pub fn open_with_default(path: &Path) -> Result<(), String> {
    let mut xdg = Command::new("xdg-open");
    xdg.arg(path);
    match spawn_detached(xdg) {
        Ok(()) => return Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(format!(
                "Não foi possível abrir “{}”: {err}",
                path.display()
            ));
        }
    }

    let mut gio = Command::new("gio");
    gio.arg("open").arg(path);
    match spawn_detached(gio) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            Err("Nenhum aplicativo padrão encontrado (instale xdg-utils ou gio).".to_string())
        }
        Err(err) => Err(format!(
            "Não foi possível abrir “{}”: {err}",
            path.display()
        )),
    }
}

fn path_lexists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

fn io_reason(err: &io::Error) -> String {
    if let Some(code) = err.raw_os_error() {
        let known = match code {
            1 => Some("operação não permitida"),
            13 => Some("permissão negada"),
            18 => Some("sistemas de arquivos diferentes"),
            22 => Some("nome ou argumento inválido para o sistema de arquivos de destino"),
            27 => Some("arquivo grande demais para o sistema de arquivos de destino"),
            28 => Some("sem espaço livre suficiente no destino"),
            30 => Some("sistema de arquivos de destino somente leitura"),
            36 => Some("nome de arquivo longo demais"),
            _ => None,
        };
        if let Some(reason) = known {
            return reason.to_string();
        }
    }
    match err.kind() {
        io::ErrorKind::PermissionDenied => "permissão negada".to_string(),
        io::ErrorKind::NotFound => "não encontrado".to_string(),
        io::ErrorKind::AlreadyExists => "já existe".to_string(),
        _ => err.to_string(),
    }
}

fn io_context(action: &str, path: &Path, err: &io::Error) -> String {
    format!(
        "Não foi possível {action} {}: {}",
        path.display(),
        io_reason(err)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone as _;
    use std::time::Duration;

    fn entry(name: &str, is_dir: bool, size: u64, modified: Option<SystemTime>) -> EntryInfo {
        let kind_label = if is_dir {
            "Pasta".to_string()
        } else {
            name.rsplit_once('.')
                .map(|(_, ext)| ext.to_uppercase())
                .unwrap_or_else(|| "Arquivo".to_string())
        };
        EntryInfo {
            path: PathBuf::from("/tmp").join(name),
            sort_name: name.to_lowercase(),
            sort_kind: kind_label.to_lowercase(),
            name: name.to_string(),
            is_dir,
            is_symlink: false,
            broken_link: false,
            hidden: name.starts_with('.'),
            size,
            modified,
            size_label: if is_dir {
                "—".to_string()
            } else {
                format_size(size)
            },
            modified_label: String::new(),
            kind_label,
            category: EntryCategory::classify(is_dir, None),
            appimage_icon: None,
            extractable_archive: false,
        }
    }

    #[test]
    fn sorts_folders_first_and_respects_direction() {
        let base = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
        let entries = vec![
            entry("b.txt", false, 20, Some(base + Duration::from_secs(20))),
            entry("a.txt", false, 10, Some(base + Duration::from_secs(10))),
            entry("Pasta", true, 0, None),
            entry("outra", true, 0, None),
        ];

        let names: Vec<&str> = visible_entries(&entries, true, "", SortKey::Name, true)
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(names, vec!["outra", "Pasta", "a.txt", "b.txt"]);

        let desc: Vec<&str> = visible_entries(&entries, true, "", SortKey::Size, false)
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(desc, vec!["Pasta", "outra", "b.txt", "a.txt"]);

        let dates: Vec<&str> = visible_entries(&entries, true, "", SortKey::Modified, false)
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(dates, vec!["Pasta", "outra", "b.txt", "a.txt"]);
    }

    #[test]
    fn visible_indices_match_visible_entries() {
        let entries = vec![
            entry("b.txt", false, 20, None),
            entry(".oculto", false, 1, None),
            entry("Pasta", true, 0, None),
            entry("a.rs", false, 10, None),
        ];
        for (key, asc) in [
            (SortKey::Name, true),
            (SortKey::Size, false),
            (SortKey::Kind, true),
            (SortKey::Modified, false),
        ] {
            for show_hidden in [false, true] {
                let indices = visible_indices(&entries, show_hidden, "", key, asc);
                let refs: Vec<&EntryInfo> = indices.iter().map(|&i| &entries[i]).collect();
                let expected = visible_entries(&entries, show_hidden, "", key, asc);
                assert_eq!(refs.len(), expected.len());
                assert!(refs.iter().zip(&expected).all(|(a, b)| a.path == b.path));
            }
        }
        assert_eq!(
            visible_indices(&entries, false, "RS", SortKey::Name, true).len(),
            1
        );
    }

    #[test]
    fn prunes_nested_selection_paths() {
        let paths = vec![
            PathBuf::from("/tmp/a/b/c.txt"),
            PathBuf::from("/tmp/a"),
            PathBuf::from("/tmp/a/b"),
            PathBuf::from("/tmp/outro.txt"),
        ];
        assert_eq!(
            prune_nested(paths),
            vec![PathBuf::from("/tmp/a"), PathBuf::from("/tmp/outro.txt")]
        );

        let similar = vec![PathBuf::from("/tmp/a"), PathBuf::from("/tmp/ab")];
        assert_eq!(prune_nested(similar).len(), 2);
    }

    #[test]
    fn filters_hidden_and_search_tokens() {
        let entries = vec![
            entry(".oculto", false, 1, None),
            entry("Relatório final.pdf", false, 1, None),
            entry("foto.png", false, 1, None),
        ];

        let visible = visible_entries(&entries, false, "", SortKey::Name, true);
        assert_eq!(visible.len(), 2);
        assert!(visible.iter().all(|entry| !entry.hidden));

        let visible = visible_entries(&entries, true, "", SortKey::Name, true);
        assert_eq!(visible.len(), 3);

        let found = visible_entries(&entries, false, "  relatório PDF ", SortKey::Name, true);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Relatório final.pdf");
    }

    #[test]
    fn formats_sizes_and_dates() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(1023), "1023 B");
        assert_eq!(format_size(1024), "1,0 KB");
        assert_eq!(format_size(1536), "1,5 KB");
        assert_eq!(format_size(10 * 1024 * 1024), "10,0 MB");
        assert_eq!(format_size(150 * 1024 * 1024), "150 MB");

        let now = Local.with_ymd_and_hms(2026, 3, 15, 12, 0, 0).unwrap();
        let today: SystemTime = Local.with_ymd_and_hms(2026, 3, 15, 9, 5, 0).unwrap().into();
        let yesterday: SystemTime = Local
            .with_ymd_and_hms(2026, 3, 14, 23, 40, 0)
            .unwrap()
            .into();
        let earlier: SystemTime = Local.with_ymd_and_hms(2025, 12, 1, 8, 0, 0).unwrap().into();
        assert_eq!(format_modified(Some(today), now), "Hoje 09:05");
        assert_eq!(format_modified(Some(yesterday), now), "Ontem 23:40");
        assert_eq!(format_modified(Some(earlier), now), "01/12/2025 08:00");
        assert_eq!(format_modified(None, now), "—");
    }

    #[test]
    fn validates_names() {
        assert!(validate_name("").is_err());
        assert!(validate_name(".").is_err());
        assert!(validate_name("..").is_err());
        assert!(validate_name("a/b").is_err());
        assert!(validate_name("a\0b").is_err());
        assert!(validate_name("Relatório 2026.txt").is_ok());
        assert!(validate_name("Nova pasta").is_ok());
    }

    #[test]
    fn creates_and_renames_entries() {
        let dir = tempfile::tempdir().unwrap();
        let created = create_folder(dir.path(), "Nova pasta").unwrap();
        assert!(created.is_dir());
        assert!(create_folder(dir.path(), "Nova pasta").is_err());
        assert_eq!(suggest_folder_name(dir.path()), "Nova pasta 2");

        let renamed = rename_entry(&created, "Documentos").unwrap();
        assert!(renamed.is_dir());
        assert!(!created.exists());
        assert!(rename_entry(&renamed, "Documentos").unwrap() == renamed);
        let other = create_folder(dir.path(), "Outra").unwrap();
        assert!(rename_entry(&renamed, "Outra").is_err());
        assert!(other.is_dir());
    }

    #[test]
    fn reads_directory_with_hidden_and_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("nota.txt"), b"olaaa").unwrap();
        fs::write(dir.path().join(".oculto"), b"x").unwrap();
        fs::create_dir(dir.path().join("Sub")).unwrap();
        symlink(dir.path().join("nota.txt"), dir.path().join("link")).unwrap();
        symlink(dir.path().join("sumiu"), dir.path().join("quebrado")).unwrap();

        let entries = read_directory(dir.path()).unwrap();
        assert_eq!(entries.len(), 5);
        let nota = entries
            .iter()
            .find(|entry| entry.name == "nota.txt")
            .unwrap();
        assert_eq!(nota.size, 5);
        assert_eq!(nota.size_label, "5 B");
        assert!(!nota.hidden);
        assert_eq!(nota.kind_label, "TXT");
        assert_eq!(nota.category, EntryCategory::Document);

        let oculto = entries
            .iter()
            .find(|entry| entry.name == ".oculto")
            .unwrap();
        assert!(oculto.hidden);

        let sub = entries.iter().find(|entry| entry.name == "Sub").unwrap();
        assert!(sub.is_dir);
        assert_eq!(sub.size_label, "—");

        let link = entries.iter().find(|entry| entry.name == "link").unwrap();
        assert!(link.is_symlink);
        assert!(!link.broken_link);
        assert!(!link.is_dir);

        let quebrado = entries
            .iter()
            .find(|entry| entry.name == "quebrado")
            .unwrap();
        assert!(quebrado.broken_link);
        assert_eq!(quebrado.kind_label, "Link quebrado");
    }

    #[test]
    fn paste_reports_bytes_progress() {
        let root = tempfile::tempdir().unwrap();
        let src = root.path().join("src");
        let dest = root.path().join("dest");
        fs::create_dir(&src).unwrap();
        fs::create_dir(&dest).unwrap();
        let data = vec![7u8; 2 * 1024 * 1024 + 123];
        fs::write(src.join("grande.bin"), &data).unwrap();

        let op = ClipboardOp {
            paths: vec![src.join("grande.bin")],
            cut: false,
        };
        let mut snapshots: Vec<PasteProgress> = Vec::new();
        let created = paste_into_with_progress(&op, &dest, &mut |progress| {
            snapshots.push(progress);
        })
        .unwrap();
        assert_eq!(created, vec![dest.join("grande.bin")]);
        assert_eq!(fs::read(dest.join("grande.bin")).unwrap().len(), data.len());
        assert!(snapshots.len() >= 2);
        let last = snapshots.last().unwrap();
        assert_eq!(last.total_items, 1);
        assert_eq!(last.done_items, 1);
        assert_eq!(last.total_bytes, data.len() as u64);
        assert_eq!(last.done_bytes, data.len() as u64);
        assert!(snapshots.iter().any(|p| p.current_name == "grande.bin"));
    }

    #[test]
    fn maps_common_os_errors_in_portuguese() {
        assert!(io_reason(&io::Error::from_raw_os_error(28)).contains("sem espaço livre"));
        assert!(io_reason(&io::Error::from_raw_os_error(30)).contains("somente leitura"));
        assert!(io_reason(&io::Error::from_raw_os_error(36)).contains("longo demais"));
    }

    #[test]
    fn copies_and_moves_with_collision_names() {
        let root = tempfile::tempdir().unwrap();
        let src = root.path().join("src");
        let dest = root.path().join("dest");
        fs::create_dir_all(src.join("pasta")).unwrap();
        fs::create_dir(&dest).unwrap();
        fs::write(src.join("a.txt"), b"a").unwrap();
        fs::write(src.join("pasta").join("b.txt"), b"b").unwrap();
        symlink(src.join("a.txt"), src.join("atalho")).unwrap();

        let op = ClipboardOp {
            paths: vec![src.join("a.txt"), src.join("pasta"), src.join("atalho")],
            cut: false,
        };
        let created = paste_into(&op, &dest).unwrap();
        assert_eq!(created.len(), 3);
        assert_eq!(fs::read(dest.join("a.txt")).unwrap(), b"a");
        assert_eq!(fs::read(dest.join("pasta").join("b.txt")).unwrap(), b"b");
        assert!(
            fs::symlink_metadata(dest.join("atalho"))
                .unwrap()
                .file_type()
                .is_symlink()
        );

        let created = paste_into(&op, &dest).unwrap();
        assert!(dest.join("a (2).txt").is_file());
        assert!(dest.join("pasta (2)").join("b.txt").is_file());
        assert!(created.iter().any(|path| path.ends_with("a (2).txt")));

        // Recortar para a mesma pasta não duplica nem some.
        let cut_same = ClipboardOp {
            paths: vec![dest.join("a.txt")],
            cut: true,
        };
        assert!(paste_into(&cut_same, &dest).unwrap().is_empty());
        assert!(dest.join("a.txt").is_file());

        // Recortar para outra pasta move.
        let other = root.path().join("outra");
        fs::create_dir(&other).unwrap();
        let moved = paste_into(&cut_same, &other).unwrap();
        assert_eq!(moved, vec![other.join("a.txt")]);
        assert!(other.join("a.txt").is_file());
        assert!(!dest.join("a.txt").exists());

        // Copiar pasta para dentro dela mesma falha.
        let recursive = ClipboardOp {
            paths: vec![src.join("pasta")],
            cut: false,
        };
        assert!(paste_into(&recursive, &src.join("pasta")).is_err());
    }

    #[test]
    fn moves_to_trash_and_writes_info() {
        let root = tempfile::tempdir().unwrap();
        let trash = root.path().join("Trash");
        let work = root.path().join("work");
        fs::create_dir(&work).unwrap();
        let file = work.join("meu arquivo.txt");
        fs::write(&file, b"conteudo").unwrap();

        move_to_trash_in(&file, &trash).unwrap();
        assert!(!file.exists());
        assert_eq!(
            fs::read(trash.join("files").join("meu arquivo.txt")).unwrap(),
            b"conteudo"
        );
        let info =
            fs::read_to_string(trash.join("info").join("meu arquivo.txt.trashinfo")).unwrap();
        assert!(info.starts_with("[Trash Info]\n"));
        assert!(info.contains("Path=/"));
        assert!(info.contains("meu%20arquivo.txt"));
        assert!(info.contains("DeletionDate="));

        // Colisão de nome recebe sufixo `.2`.
        let second = work.join("meu arquivo.txt");
        fs::write(&second, b"outro").unwrap();
        move_to_trash_in(&second, &trash).unwrap();
        assert_eq!(
            fs::read(trash.join("files").join("meu arquivo.txt.2")).unwrap(),
            b"outro"
        );
        assert!(
            trash
                .join("info")
                .join("meu arquivo.txt.2.trashinfo")
                .is_file()
        );
    }

    #[test]
    fn encodes_and_decodes_paths() {
        assert_eq!(
            percent_encode_path(Path::new("/home/ana/Meus arquivos/ação.txt")),
            "/home/ana/Meus%20arquivos/a%C3%A7%C3%A3o.txt"
        );
        assert_eq!(
            percent_decode("/home/ana/Meus%20arquivos/a%C3%A7%C3%A3o.txt").unwrap(),
            "/home/ana/Meus arquivos/ação.txt".as_bytes()
        );
        assert!(percent_decode("%ZZ").is_none());
        assert!(percent_decode("%2").is_none());

        assert_eq!(
            parse_location_arg("file:///tmp/meu%20dir"),
            Some(PathBuf::from("/tmp/meu dir"))
        );
        assert_eq!(
            parse_location_arg("file://localhost/tmp/a%2Bb"),
            Some(PathBuf::from("/tmp/a+b"))
        );
        assert_eq!(parse_location_arg(""), None);
    }

    #[test]
    fn resolves_targets_for_dirs_and_files() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("sub");
        fs::create_dir(&sub).unwrap();
        let file = sub.join("arquivo.txt");
        fs::write(&file, b"x").unwrap();

        let (target, selected) = resolve_target(dir.path(), "sub").unwrap();
        assert_eq!(target, sub.canonicalize().unwrap());
        assert!(selected.is_none());

        let (target, selected) = resolve_target(dir.path(), "sub/arquivo.txt").unwrap();
        assert_eq!(target, sub.canonicalize().unwrap());
        assert_eq!(selected, Some(target.join("arquivo.txt")));

        assert!(resolve_target(dir.path(), "nao-existe").is_err());
        assert!(resolve_target(dir.path(), "  ").is_err());
    }

    #[test]
    fn filters_sorted_indices_without_changing_order() {
        let entries = vec![
            entry("beta.txt", false, 20, None),
            entry("Alpha.md", false, 10, None),
            entry("pasta", true, 0, None),
        ];
        let sorted = sorted_indices(&entries, SortKey::Name, true);
        let filtered = visible_indices_from_sorted(&entries, &sorted, false, "a");
        let names: Vec<&str> = filtered
            .iter()
            .map(|&index| entries[index].name.as_str())
            .collect();
        assert_eq!(names, vec!["pasta", "Alpha.md", "beta.txt"]);
    }

    #[test]
    fn marks_extractable_archives_and_refuses_double_trash() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("work");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("nota.txt"), b"x").unwrap();
        fs::write(dir.join("pacote.tar.gz"), b"x").unwrap();

        let entries = read_directory(&dir).unwrap();
        let archive = entries
            .iter()
            .find(|entry| entry.name == "pacote.tar.gz")
            .unwrap();
        assert!(archive.extractable_archive);
        let note = entries
            .iter()
            .find(|entry| entry.name == "nota.txt")
            .unwrap();
        assert!(!note.extractable_archive);

        let trash = root.path().join("Trash");
        let file = dir.join("nota.txt");
        move_to_trash_in(&file, &trash).unwrap();
        let trashed = trash.join("files").join("nota.txt");
        let err = move_to_trash_in(&trashed, &trash).unwrap_err();
        assert!(err.to_string().contains("lixeira"));
        assert!(trashed.is_file());
    }

    #[test]
    fn parses_mounts_and_unescapes_spaces() {
        let text = "\
/dev/sda1 / ext4 rw 0 0
tmpfs /tmp tmpfs rw 0 0
/dev/sdb1 /media/ana/Pendrive\\040USB vfat rw 0 0
proc /proc proc rw 0 0
";
        let mounts = parse_mounts(text);
        assert_eq!(mounts.len(), 4);
        assert_eq!(mounts[2].0, PathBuf::from("/media/ana/Pendrive USB"));
        assert_eq!(mounts[2].1, "vfat");
    }
}
