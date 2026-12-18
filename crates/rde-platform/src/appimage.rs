//! Suporte a aplicativos AppImage: leitura de metadados/ícone embutidos,
//! instalação no menu de aplicativos do usuário e execução com permissão.

use rde_core::write_atomic;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);
static CACHE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppImageInfo {
    pub desktop_id: String,
    pub name: String,
    pub comment: String,
    pub exec: String,
    pub terminal: bool,
    pub categories: Vec<String>,
    pub startup_wm_class: String,
    pub icon_path: Option<PathBuf>,
    pub source: PathBuf,
}

impl AppImageInfo {
    fn fallback(path: &Path) -> Self {
        let stem = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .filter(|stem| !stem.is_empty())
            .unwrap_or("AppImage")
            .to_string();
        Self {
            desktop_id: sanitize_id(&stem),
            name: stem,
            comment: "Aplicativo AppImage".to_string(),
            exec: String::new(),
            terminal: false,
            categories: vec!["Utility".to_string()],
            startup_wm_class: String::new(),
            icon_path: None,
            source: path.to_path_buf(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledAppImage {
    pub id: String,
    pub name: String,
    pub desktop_path: PathBuf,
    pub binary_path: PathBuf,
    pub icon_path: Option<PathBuf>,
}

/// Verifica apenas pelo nome (usado na listagem de diretórios).
pub fn is_appimage_name(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("appimage"))
}

pub fn is_appimage_path(path: &Path) -> bool {
    path.is_file()
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(is_appimage_name)
}

/// Confere a assinatura ELF + `AI\x01`/`AI\x02` usada pelo runtime AppImage.
pub fn has_appimage_magic(path: &Path) -> bool {
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    let mut header = [0u8; 11];
    if file.read_exact(&mut header).is_err() {
        return false;
    }
    header[0..4] == *b"\x7fELF" && (header[8..11] == *b"AI\x01" || header[8..11] == *b"AI\x02")
}

fn cache_root() -> Option<PathBuf> {
    rde_core::cache_dir().map(|dir| dir.join("rde-files").join("appimages"))
}

fn cache_dir_for(path: &Path) -> Option<PathBuf> {
    let root = cache_root()?;
    // FNV-1a de 64 bits: estável entre versões/execuções, ao contrário de
    // `DefaultHasher` (que não garante estabilidade entre versões do Rust).
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in path.as_os_str().as_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    Some(root.join(format!("{hash:016x}")))
}

fn fingerprint(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    let nanos = meta
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some(format!("{}:{}", meta.len(), nanos))
}

fn load_cached(path: &Path) -> Option<AppImageInfo> {
    let dir = cache_dir_for(path)?;
    let stamp = fs::read_to_string(dir.join("stamp")).ok()?;
    if stamp.trim() != fingerprint(path)? {
        return None;
    }
    let meta_text = fs::read_to_string(dir.join("meta.json")).ok()?;
    let mut info: AppImageInfo = serde_json::from_str(&meta_text).ok()?;
    if let Some(icon) = &info.icon_path
        && !icon.is_file()
    {
        return None;
    }
    info.source = path.to_path_buf();
    // Nunca reaproveita o nome/id de uma origem antiga com o mesmo hash
    // (improvável, mas mantém o caminho atual coerente).
    Some(info)
}

/// Retorna o ícone já extraído e em cache para um AppImage, sem executá-lo.
pub fn cached_icon(path: &Path) -> Option<PathBuf> {
    load_cached(path).and_then(|info| info.icon_path)
}

struct PermissionGuard {
    path: PathBuf,
    original: Option<fs::Permissions>,
}

impl PermissionGuard {
    fn ensure_executable(path: &Path) -> Result<Self, String> {
        let meta = fs::metadata(path).map_err(|err| err.to_string())?;
        let mode = meta.permissions().mode();
        if mode & 0o111 == 0o111 {
            return Ok(Self {
                path: path.to_path_buf(),
                original: None,
            });
        }
        let original = meta.permissions();
        let mut new_permissions = original.clone();
        new_permissions.set_mode(mode | 0o111);
        fs::set_permissions(path, new_permissions).map_err(|err| {
            format!(
                "Não foi possível dar permissão de execução a {}: {err}",
                path.display()
            )
        })?;
        Ok(Self {
            path: path.to_path_buf(),
            original: Some(original),
        })
    }
}

impl Drop for PermissionGuard {
    fn drop(&mut self) {
        if let Some(original) = &self.original {
            let _ = fs::set_permissions(&self.path, original.clone());
        }
    }
}

fn extract_pattern(executable: &Path, workdir: &Path, pattern: &str) -> Result<(), String> {
    let output = Command::new(executable)
        .arg("--appimage-extract")
        .arg(pattern)
        .current_dir(workdir)
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|err| format!("Não foi possível extrair dados do AppImage: {err}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let reason = stderr
            .lines()
            .rev()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("falha na extração");
        Err(format!("Não foi possível ler o AppImage: {reason}"))
    }
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, out);
        } else if path.is_file() {
            out.push(path);
        }
    }
}

fn unescape_desktop_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('s') => out.push(' '),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn decode_desktop(text: &str) -> Option<(String, AppImageInfo)> {
    let mut name = None;
    let mut comment = String::new();
    let mut icon_name = String::new();
    let mut exec = String::new();
    let mut terminal = false;
    let mut categories = Vec::new();
    let mut startup_wm_class = String::new();
    let mut in_entry = false;

    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "Name" => {
                if name.is_none() {
                    name = Some(unescape_desktop_value(value));
                }
            }
            "Comment" => comment = unescape_desktop_value(value),
            "Icon" => icon_name = value.to_string(),
            "Exec" => exec = value.to_string(),
            "Terminal" => terminal = value.eq_ignore_ascii_case("true"),
            "Categories" => {
                categories = value
                    .split(';')
                    .map(str::trim)
                    .filter(|part| !part.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            "StartupWMClass" => startup_wm_class = value.to_string(),
            _ => {}
        }
    }

    let name = name?.trim().to_string();
    if name.is_empty() {
        return None;
    }
    let info = AppImageInfo {
        desktop_id: String::new(),
        name,
        comment,
        exec,
        terminal,
        categories,
        startup_wm_class,
        icon_path: None,
        source: PathBuf::new(),
    };
    Some((icon_name, info))
}

fn choose_icon(files: &[PathBuf], icon_name: &str, root: &Path) -> Option<PathBuf> {
    let wanted = Path::new(icon_name)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(icon_name)
        .to_lowercase();
    let wanted_base = icon_name.to_lowercase();
    let mut best: Option<(u32, u64, PathBuf)> = None;
    for file in files {
        let ext = file
            .extension()
            .and_then(|ext| ext.to_str())
            .map(str::to_lowercase);
        let Some(ext) = ext.filter(|ext| ext == "png" || ext == "svg") else {
            continue;
        };
        let name = file
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_lowercase();
        let stem = file
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or_default()
            .to_lowercase();
        let mut score = 0u32;
        if !wanted.is_empty() && stem == wanted {
            score += 100;
        }
        if !wanted_base.is_empty() && name == wanted_base {
            score += 120;
        }
        if file == &root.join(".DirIcon") {
            score += 90;
        }
        if ext == "png" {
            score += 10;
        }
        if file.parent() == Some(root) {
            score += 15;
        }
        let size = fs::metadata(file).map(|meta| meta.len()).unwrap_or(0);
        if best
            .as_ref()
            .is_none_or(|(best_score, best_size, _)| (score, size) > (*best_score, *best_size))
        {
            best = Some((score, size, file.clone()));
        }
    }
    best.map(|(_, _, path)| path)
}

/// Lê (ou extrai do cache) nome, `.desktop` e ícone embutidos do AppImage.
pub fn inspect_appimage(path: &Path) -> Result<AppImageInfo, String> {
    let _guard = CACHE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(cached) = load_cached(path) {
        return Ok(cached);
    }
    let meta = fs::metadata(path)
        .map_err(|err| format!("Não foi possível acessar {}: {err}", path.display()))?;
    if !meta.is_file() {
        return Err("O item selecionado não é um arquivo.".to_string());
    }
    if !has_appimage_magic(path) {
        return Err(format!(
            "“{}” não parece um AppImage válido.",
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string())
        ));
    }

    let Some(entry_dir) = cache_dir_for(path) else {
        return Err("Não foi possível localizar o diretório de cache.".to_string());
    };
    let Some(cache_root) = cache_root() else {
        return Err("Não foi possível localizar o diretório de cache.".to_string());
    };
    fs::create_dir_all(&cache_root)
        .map_err(|err| format!("Não foi possível preparar o cache de AppImages: {err}"))?;
    let temp = tempfile::Builder::new()
        .prefix("inspect-")
        .tempdir_in(&cache_root)
        .map_err(|err| format!("Não foi possível preparar a extração do AppImage: {err}"))?;

    let _permission = PermissionGuard::ensure_executable(path)?;
    extract_pattern(path, temp.path(), "*.desktop")?;
    // Ícones podem falhar em AppImages antigos/sem ícone; não impede o uso.
    let _ = extract_pattern(path, temp.path(), "*.png");
    let _ = extract_pattern(path, temp.path(), "*.svg");
    let _ = extract_pattern(path, temp.path(), ".DirIcon");

    let root = temp.path().join("squashfs-root");
    let mut files = Vec::new();
    collect_files(&root, &mut files);

    let mut desktop_files: Vec<PathBuf> = files
        .iter()
        .filter(|file| {
            file.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("desktop"))
        })
        .cloned()
        .collect();
    desktop_files.sort_by_key(|file| {
        (
            usize::from(file.parent() != Some(root.as_path())),
            file.to_string_lossy().into_owned(),
        )
    });

    let desktop_path = desktop_files.first();
    let mut icon_name = String::new();
    let mut info = if let Some((icon, mut info)) = desktop_path
        .and_then(|desktop| fs::read_to_string(desktop).ok())
        .and_then(|text| decode_desktop(&text))
    {
        icon_name = icon;
        info.desktop_id = desktop_path
            .and_then(|desktop| desktop.file_stem())
            .and_then(|stem| stem.to_str())
            .map(str::to_string)
            .unwrap_or_default();
        info.source = path.to_path_buf();
        info
    } else {
        AppImageInfo::fallback(path)
    };
    if icon_name.trim().is_empty() {
        icon_name = info.name.clone();
    }

    let source_icon = choose_icon(&files, &icon_name, &root);
    let mut cached_icon = None;
    if let Some(source_icon) = source_icon {
        let ext = source_icon
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("png")
            .to_lowercase();
        fs::create_dir_all(&entry_dir).map_err(|err| err.to_string())?;
        let icon_dest = entry_dir.join(format!("icon.{ext}"));
        fs::copy(&source_icon, &icon_dest)
            .map_err(|err| format!("Não foi possível salvar o ícone do AppImage: {err}"))?;
        cached_icon = Some(icon_dest);
    }
    info.icon_path = cached_icon;
    if info.desktop_id.trim().is_empty() {
        info.desktop_id = sanitize_id(
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("appimage"),
        );
    }
    if info.name.trim().is_empty() {
        info.name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("AppImage")
            .to_string();
    }
    if info.categories.is_empty() {
        info.categories = vec!["Utility".to_string()];
    }

    let meta_text = serde_json::to_string_pretty(&info)
        .map_err(|err| format!("Não foi possível salvar metadados do AppImage: {err}"))?;
    fs::create_dir_all(&entry_dir).map_err(|err| err.to_string())?;
    write_atomic(&entry_dir.join("meta.json"), &meta_text)
        .map_err(|err| format!("Não foi possível salvar metadados do AppImage: {err}"))?;
    if let Some(stamp) = fingerprint(path) {
        let _ = write_atomic(&entry_dir.join("stamp"), &stamp);
    }
    Ok(info)
}

/// Garante permissão de execução (equivalente a `chmod +x`).
pub fn ensure_executable(path: &Path) -> Result<(), String> {
    let meta = fs::metadata(path)
        .map_err(|err| format!("Não foi possível acessar {}: {err}", path.display()))?;
    let mode = meta.permissions().mode();
    if mode & 0o111 == 0o111 {
        return Ok(());
    }
    let mut permissions = meta.permissions();
    permissions.set_mode(mode | 0o111);
    fs::set_permissions(path, permissions).map_err(|err| {
        format!(
            "Não foi possível dar permissão de execução a {}: {err}",
            path.display()
        )
    })
}

/// Dá permissão de execução e inicia o AppImage em segundo plano.
pub fn launch_appimage(path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!("O aplicativo {} não existe mais.", path.display()));
    }
    if !has_appimage_magic(path) {
        return Err(format!(
            "“{}” não parece um AppImage válido.",
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string())
        ));
    }
    ensure_executable(path)?;
    let mut command = Command::new(path);
    if let Some(parent) = path.parent() {
        command.current_dir(parent);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    rde_core::spawn_detached(command).map_err(|err| {
        format!(
            "Não foi possível iniciar “{}”: {err}",
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string())
        )
    })
}

fn sanitize_id(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
            out.push(ch);
        } else if ch.is_whitespace() {
            out.push('-');
        }
    }
    let out = out.trim_matches(['-', '.']).to_string();
    if out.is_empty() {
        "appimage".to_string()
    } else {
        out
    }
}

fn png_dimensions(path: &Path) -> Option<(u32, u32)> {
    let mut file = fs::File::open(path).ok()?;
    let mut bytes = [0u8; 24];
    file.read_exact(&mut bytes).ok()?;
    if &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    (width > 0 && height > 0).then_some((width, height))
}

fn desktop_escape(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace(['\n', '\r', '\t'], " ")
        .trim()
        .to_string()
}

fn desktop_exec(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let mut quoted = String::from("\"");
    for ch in raw.chars() {
        match ch {
            '\\' | '"' | '`' | '$' => {
                quoted.push('\\');
                quoted.push(ch);
            }
            '%' => quoted.push_str("%%"),
            _ => quoted.push(ch),
        }
    }
    quoted.push('"');
    format!("{quoted} %U")
}

fn desktop_entry_contents(
    info: &AppImageInfo,
    binary_path: &Path,
    icon: &str,
    desktop_id: &str,
) -> String {
    let categories = if info.categories.is_empty() {
        "Utility;".to_string()
    } else {
        let joined = info
            .categories
            .iter()
            .map(|category| {
                category
                    .chars()
                    .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
                    .collect::<String>()
            })
            .filter(|category| !category.is_empty())
            .collect::<Vec<_>>()
            .join(";");
        format!("{joined};")
    };
    let mut lines = vec![
        "[Desktop Entry]".to_string(),
        "Type=Application".to_string(),
        format!("Name={}", desktop_escape(&info.name)),
        format!(
            "Comment={}",
            desktop_escape(if info.comment.trim().is_empty() {
                "Aplicativo AppImage"
            } else {
                &info.comment
            })
        ),
        format!("Exec={}", desktop_exec(binary_path)),
        format!("Icon={}", desktop_escape(icon)),
        format!("Terminal={}", if info.terminal { "true" } else { "false" }),
        format!("Categories={categories}"),
        format!("X-AppImage-ID={desktop_id}"),
        format!(
            "X-AppImage-Source={}",
            desktop_escape(&info.source.to_string_lossy())
        ),
    ];
    if !info.startup_wm_class.trim().is_empty() {
        lines.push(format!(
            "StartupWMClass={}",
            desktop_escape(&info.startup_wm_class)
        ));
    }
    lines.join("\n") + "\n"
}

/// Instala o AppImage em `~/.local/bin`, copia o ícone para o tema do usuário
/// e cria `~/.local/share/applications/<id>.desktop` para aparecer no
/// Launchpad e no menu de aplicativos.
pub fn install_appimage(source: &Path) -> Result<InstalledAppImage, String> {
    let info = inspect_appimage(source)?;
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| "Não foi possível localizar a pasta do usuário.".to_string())?;
    let data_home = xdg::BaseDirectories::new()
        .get_data_home()
        .unwrap_or_else(|| home.join(".local").join("share"));
    let bin_dir = home.join(".local").join("bin");
    let apps_dir = data_home.join("applications");
    let icons_root = data_home.join("icons").join("hicolor");

    fs::create_dir_all(&bin_dir)
        .map_err(|err| format!("Não foi possível criar {}: {err}", bin_dir.display()))?;
    fs::create_dir_all(&apps_dir)
        .map_err(|err| format!("Não foi possível criar {}: {err}", apps_dir.display()))?;

    let id = sanitize_id(if info.desktop_id.trim().is_empty() {
        source
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("appimage")
    } else {
        &info.desktop_id
    });
    let binary_path = bin_dir.join(format!("{id}.AppImage"));
    let desktop_path = apps_dir.join(format!("{id}.desktop"));
    if desktop_path.exists() {
        let existing = fs::read_to_string(&desktop_path).unwrap_or_default();
        if !existing.contains("X-AppImage-ID=") {
            return Err(format!(
                "Já existe um atalho em {} com este identificador; renomeie o AppImage antes de instalar.",
                desktop_path.display()
            ));
        }
    }

    let same_file = binary_path == source
        || match (fs::canonicalize(&binary_path), fs::canonicalize(source)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        };
    if !same_file {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let tmp = bin_dir.join(format!(
            ".{id}.AppImage.tmp-{}-{sequence}",
            std::process::id()
        ));
        fs::copy(source, &tmp).map_err(|err| {
            let _ = fs::remove_file(&tmp);
            format!("Não foi possível copiar o AppImage: {err}")
        })?;
        let mut permissions = fs::metadata(&tmp)
            .map_err(|err| err.to_string())?
            .permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&tmp, permissions).map_err(|err| {
            let _ = fs::remove_file(&tmp);
            format!("Não foi possível dar permissão ao AppImage instalado: {err}")
        })?;
        fs::rename(&tmp, &binary_path).map_err(|err| {
            let _ = fs::remove_file(&tmp);
            format!("Não foi possível instalar o AppImage: {err}")
        })?;
    } else {
        let mut permissions = fs::metadata(&binary_path)
            .map_err(|err| err.to_string())?
            .permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&binary_path, permissions)
            .map_err(|err| format!("Não foi possível dar permissão ao AppImage: {err}"))?;
    }

    let mut installed_icon = None;
    let icon_value = if let Some(icon_source) = &info.icon_path {
        let ext = icon_source
            .extension()
            .and_then(|ext| ext.to_str())
            .map(str::to_lowercase)
            .unwrap_or_else(|| "png".to_string());
        let folder = if ext == "svg" {
            "scalable".to_string()
        } else {
            let dimension = png_dimensions(icon_source)
                .map(|(width, height)| width.max(height))
                .unwrap_or(256);
            let snapped = [16u32, 24, 32, 48, 64, 128, 256, 512]
                .into_iter()
                .find(|size| *size >= dimension)
                .unwrap_or(512);
            format!("{snapped}x{snapped}")
        };
        let icon_dir = icons_root.join(folder).join("apps");
        if fs::create_dir_all(&icon_dir).is_ok() {
            let target = icon_dir.join(format!("{id}.{ext}"));
            if fs::copy(icon_source, &target).is_ok() {
                installed_icon = Some(target.clone());
                target.to_string_lossy().into_owned()
            } else {
                icon_source.to_string_lossy().into_owned()
            }
        } else {
            icon_source.to_string_lossy().into_owned()
        }
    } else {
        "application-x-executable".to_string()
    };

    let contents = desktop_entry_contents(&info, &binary_path, &icon_value, &id);
    write_atomic(&desktop_path, &contents).map_err(|err| {
        format!(
            "Não foi possível criar o atalho em {}: {err}",
            desktop_path.display()
        )
    })?;

    Ok(InstalledAppImage {
        id,
        name: info.name,
        desktop_path,
        binary_path,
        icon_path: installed_icon,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_appimage_names() {
        assert!(is_appimage_name("App.AppImage"));
        assert!(is_appimage_name("app.appimage"));
        assert!(!is_appimage_name("app.AppImage.txt"));
        assert!(!is_appimage_name("app.iso"));
    }

    #[test]
    fn sanitizes_desktop_ids() {
        assert_eq!(sanitize_id("My App!"), "My-App");
        assert_eq!(sanitize_id("foo_bar-1.0"), "foo_bar-1.0");
        assert_eq!(sanitize_id("!!!"), "appimage");
    }

    #[test]
    fn parses_embedded_desktop_entries() {
        let text = r#"
[Desktop Entry]
Type=Application
Name=Meu App
Comment=Descrição
Exec=meuapp %F
Icon=meuapp
Terminal=false
Categories=Utility;Graphics;
StartupWMClass=meuapp
"#;
        let (icon, info) = decode_desktop(text).unwrap();
        assert_eq!(icon, "meuapp");
        assert_eq!(info.name, "Meu App");
        assert_eq!(info.comment, "Descrição");
        assert_eq!(info.categories, vec!["Utility", "Graphics"]);
        assert!(!info.terminal);
    }

    #[test]
    fn builds_desktop_entry_with_quoted_exec_and_absolute_icon() {
        let info = AppImageInfo {
            desktop_id: "meuapp".to_string(),
            name: "Meu App".to_string(),
            comment: "Teste".to_string(),
            exec: "meuapp".to_string(),
            terminal: false,
            categories: vec!["Utility".to_string()],
            startup_wm_class: String::new(),
            icon_path: None,
            source: PathBuf::from("/tmp/Meu App.AppImage"),
        };
        let content = desktop_entry_contents(
            &info,
            Path::new("/home/user/.local/bin/meuapp.AppImage"),
            "/home/user/.local/share/icons/meuapp.png",
            "meuapp",
        );
        assert!(content.contains("Exec=\"/home/user/.local/bin/meuapp.AppImage\" %U"));
        assert!(content.contains("Icon=/home/user/.local/share/icons/meuapp.png"));
        assert!(content.contains("Categories=Utility;"));
        assert!(content.contains("Type=Application"));
        assert!(
            !content.contains("/tmp/Meu App.AppImage\n") || content.contains("X-AppImage-Source=")
        );
    }

    #[test]
    fn ensures_execute_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("app.AppImage");
        fs::write(&file, b"teste").unwrap();
        let mut perms = fs::metadata(&file).unwrap().permissions();
        perms.set_mode(0o644);
        fs::set_permissions(&file, perms).unwrap();
        ensure_executable(&file).unwrap();
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o111,
            0o111
        );
    }
}
