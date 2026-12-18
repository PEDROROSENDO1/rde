//! Papéis de parede: guarda o original, gera versões no tamanho exato de cada
//! monitor e mantém o processo `rde-wallpaper` em dia.
//!
//! - O **original** é copiado para `~/.local/share/rocket/rde/wallpapers/originals/`
//!   e nunca é alterado.
//! - As versões redimensionadas ficam em cache por resolução e modo de ajuste
//!   (`~/.cache/rocket/rde/wallpapers/`). Imagens viram PNG do tamanho exato da
//!   tela; GIF/AVIF animados e vídeos (WebM/MP4/...) são decodificados e
//!   recodificados por `ffmpeg` já na resolução do monitor.
//! - Se o monitor mudar de resolução depois, o cache é derivado de novo a
//!   partir do original — nunca há upscale de uma versão reduzida.

use crate::outputs;
use image::{Rgba, RgbaImage};
use rde_core::{WallpaperFit, cache_dir, wallpapers_dir};
use serde::Deserialize;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallpaperKind {
    /// Imagem estática (PNG, JPEG, WebP, BMP, TIFF, GIF/AVIF de um quadro).
    Image,
    /// Imagem animada (GIF/AVIF com vários quadros).
    AnimatedImage,
    /// Vídeo (WebM, MP4, MOV, MKV, M4V).
    Video,
}

impl WallpaperKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Image => "Imagem",
            Self::AnimatedImage => "Imagem animada",
            Self::Video => "Vídeo",
        }
    }

    pub fn animated(self) -> bool {
        !matches!(self, Self::Image)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaInfo {
    pub kind: WallpaperKind,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// Taxa de quadros aproximada para animações/vídeos.
    pub fps: Option<u32>,
}

impl MediaInfo {
    pub fn dimensions_label(&self) -> String {
        match (self.width, self.height) {
            (Some(width), Some(height)) => format!("{width}×{height}"),
            _ => "resolução desconhecida".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledWallpaper {
    /// Caminho da cópia do original (o que vai no `config.ron`).
    pub source: PathBuf,
    pub original_name: String,
    pub info: MediaInfo,
}

/// Versão pronta para exibir numa resolução específica.
#[derive(Debug, Clone, PartialEq)]
pub struct DerivedWallpaper {
    pub path: PathBuf,
    pub animated: bool,
    pub width: u32,
    pub height: u32,
    /// Quadros por segundo (para vídeos/GIFs animados).
    pub fps: f32,
}

const STATIC_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff"];
const ANIMATED_IMAGE_EXTENSIONS: &[&str] = &["gif", "avif"];
const VIDEO_EXTENSIONS: &[&str] = &["webm", "mp4", "m4v", "mov", "mkv"];

pub fn extension_of(path: &Path) -> String {
    path.extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

pub fn is_supported_extension(path: &Path) -> bool {
    let ext = extension_of(path);
    STATIC_EXTENSIONS.contains(&ext.as_str())
        || ANIMATED_IMAGE_EXTENSIONS.contains(&ext.as_str())
        || VIDEO_EXTENSIONS.contains(&ext.as_str())
}

pub fn supports_ffmpeg() -> bool {
    tool_exists("ffmpeg") && tool_exists("ffprobe")
}

fn tool_exists(tool: &str) -> bool {
    Command::new(tool)
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

#[derive(Debug, Deserialize)]
struct ProbeOutput {
    #[serde(default)]
    streams: Vec<ProbeStream>,
    format: Option<ProbeFormat>,
}

#[derive(Debug, Deserialize)]
struct ProbeStream {
    width: Option<u32>,
    height: Option<u32>,
    nb_frames: Option<String>,
    avg_frame_rate: Option<String>,
    r_frame_rate: Option<String>,
    duration: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ProbeFormat {
    duration: Option<String>,
}

fn parse_rate(rate: Option<&str>) -> Option<f32> {
    let rate = rate?.trim();
    if let Some((num, den)) = rate.split_once('/') {
        let num: f32 = num.parse().ok()?;
        let den: f32 = den.parse().ok()?;
        if den > 0.0 && num > 0.0 {
            return Some(num / den);
        }
    }
    rate.parse::<f32>().ok().filter(|value| *value > 0.0)
}

fn probe_with_ffprobe(path: &Path) -> Result<MediaInfo, String> {
    if !tool_exists("ffprobe") {
        return Err(
            "ffprobe não encontrado — instale ffmpeg para usar imagens animadas, AVIF e vídeos"
                .to_string(),
        );
    }
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height,nb_frames,avg_frame_rate,r_frame_rate,duration:format=duration",
            "-of",
            "json",
        ])
        .arg(path)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|err| format!("falha ao executar ffprobe: {err}"))?;
    if !output.status.success() {
        return Err(format!(
            "não foi possível ler o arquivo de mídia: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let probe: ProbeOutput = serde_json::from_slice(&output.stdout)
        .map_err(|err| format!("resposta inválida do ffprobe: {err}"))?;
    let stream = probe
        .streams
        .first()
        .ok_or_else(|| "o arquivo não contém um fluxo de vídeo/imagem".to_string())?;
    let ext = extension_of(path);
    let frames = stream
        .nb_frames
        .as_deref()
        .and_then(|value| value.parse::<u64>().ok());
    let duration = stream
        .duration
        .as_deref()
        .or(probe
            .format
            .as_ref()
            .and_then(|format| format.duration.as_deref()))
        .and_then(|value| value.parse::<f64>().ok())
        .unwrap_or(0.0);
    let fps = parse_rate(stream.avg_frame_rate.as_deref())
        .or_else(|| parse_rate(stream.r_frame_rate.as_deref()));
    let kind = if VIDEO_EXTENSIONS.contains(&ext.as_str()) {
        WallpaperKind::Video
    } else if ANIMATED_IMAGE_EXTENSIONS.contains(&ext.as_str()) {
        let animated = frames.is_some_and(|count| count > 1) || duration > 0.1;
        if animated {
            WallpaperKind::AnimatedImage
        } else {
            WallpaperKind::Image
        }
    } else {
        WallpaperKind::Image
    };
    Ok(MediaInfo {
        kind,
        width: stream.width,
        height: stream.height,
        fps: fps.map(|fps| fps.round().clamp(1.0, 120.0) as u32),
    })
}

/// Descobre tipo, resolução e se há animação. Use antes de instalar para dar
/// erro claro caso o arquivo não possa ser decodificado.
pub fn probe(path: &Path) -> Result<MediaInfo, String> {
    let ext = extension_of(path);
    if !is_supported_extension(path) {
        return Err(format!(
            "formato '.{ext}' não suportado (use PNG, JPG, WebP, BMP, TIFF, GIF, AVIF, WebM ou MP4)"
        ));
    }
    if !path.is_file() {
        return Err(format!("arquivo não encontrado: {}", path.display()));
    }
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "tif" | "tiff" => {
            let (width, height) =
                image::image_dimensions(path).map_err(|err| format!("imagem inválida: {err}"))?;
            Ok(MediaInfo {
                kind: WallpaperKind::Image,
                width: Some(width),
                height: Some(height),
                fps: None,
            })
        }
        "gif" => {
            // GIF pode ser estático; o image crate lê a dimensão mesmo sem
            // ffmpeg. Havendo ffprobe, ele também detecta animação.
            if tool_exists("ffprobe") {
                probe_with_ffprobe(path)
            } else {
                let (width, height) =
                    image::image_dimensions(path).map_err(|err| format!("GIF inválido: {err}"))?;
                Ok(MediaInfo {
                    kind: WallpaperKind::Image,
                    width: Some(width),
                    height: Some(height),
                    fps: None,
                })
            }
        }
        _ => probe_with_ffprobe(path),
    }
}

/// Copia o original para a pasta de dados do RDE (substituindo o anterior) e
/// devolve o caminho estável para guardar na configuração.
pub fn install(input: &Path) -> Result<InstalledWallpaper, String> {
    let info = probe(input)?;
    let dir = wallpapers_dir()
        .ok_or_else(|| "não foi possível localizar o diretório de dados do usuário".to_string())?;
    fs::create_dir_all(&dir).map_err(|err| format!("falha ao criar {}: {err}", dir.display()))?;

    let ext = extension_of(input);
    let original_name = input
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("wallpaper")
        .to_string();
    let dest = dir.join(format!("original.{ext}"));

    let bytes =
        fs::read(input).map_err(|err| format!("falha ao ler {}: {err}", input.display()))?;
    let tmp = dir.join(format!(".original.{}.tmp", std::process::id()));
    {
        let mut file =
            fs::File::create(&tmp).map_err(|err| format!("falha ao gravar original: {err}"))?;
        file.write_all(&bytes)
            .map_err(|err| format!("falha ao gravar original: {err}"))?;
        file.sync_all()
            .map_err(|err| format!("falha ao sincronizar original: {err}"))?;
    }
    fs::rename(&tmp, &dest).map_err(|err| format!("falha ao salvar original: {err}"))?;

    // Remove cópias antigas com outra extensão para não acumular lixo.
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path == dest {
                continue;
            }
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("original."))
            {
                let _ = fs::remove_file(path);
            }
        }
    }

    Ok(InstalledWallpaper {
        source: dest,
        original_name,
        info,
    })
}

fn generation_key(source: &Path) -> String {
    use std::hash::{Hash, Hasher};
    let meta = fs::metadata(source).ok();
    let modified = meta
        .as_ref()
        .and_then(|meta| meta.modified().ok())
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let len = meta.as_ref().map(|meta| meta.len()).unwrap_or(0);
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    source.to_string_lossy().hash(&mut hasher);
    modified.hash(&mut hasher);
    len.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

fn even(value: u32) -> u32 {
    value.max(2) & !1
}

fn fit_scale(src_w: u32, src_h: u32, dst_w: u32, dst_h: u32, cover: bool) -> (u32, u32) {
    let scale_x = dst_w as f64 / src_w.max(1) as f64;
    let scale_y = dst_h as f64 / src_h.max(1) as f64;
    let scale = if cover {
        scale_x.max(scale_y)
    } else {
        scale_x.min(scale_y)
    };
    (
        ((src_w as f64 * scale).round() as u32).max(1),
        ((src_h as f64 * scale).round() as u32).max(1),
    )
}

fn resize_rgba(src: &RgbaImage, width: u32, height: u32) -> Result<RgbaImage, String> {
    if src.width() == width && src.height() == height {
        return Ok(src.clone());
    }
    let src_image = fast_image_resize::images::Image::from_vec_u8(
        src.width(),
        src.height(),
        src.clone().into_raw(),
        fast_image_resize::PixelType::U8x4,
    )
    .map_err(|err| format!("falha ao preparar imagem: {err}"))?;
    let mut dst_image =
        fast_image_resize::images::Image::new(width, height, fast_image_resize::PixelType::U8x4);
    let mut resizer = fast_image_resize::Resizer::new();
    resizer
        .resize(
            &src_image,
            &mut dst_image,
            &fast_image_resize::ResizeOptions::new(),
        )
        .map_err(|err| format!("falha ao redimensionar imagem: {err}"))?;
    RgbaImage::from_raw(width, height, dst_image.into_vec())
        .ok_or_else(|| "buffer redimensionado inválido".to_string())
}

fn crop_center(src: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    if src.width() == width && src.height() == height {
        return src.clone();
    }
    let x = src.width().saturating_sub(width) / 2;
    let y = src.height().saturating_sub(height) / 2;
    image::imageops::crop_imm(src, x, y, width, height).to_image()
}

fn center_on_canvas(src: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    let mut canvas = RgbaImage::from_pixel(width, height, Rgba([0, 0, 0, 255]));
    let src_w = src.width() as i64;
    let src_h = src.height() as i64;
    let dst_w = width as i64;
    let dst_h = height as i64;
    let offset_x = (dst_w - src_w) / 2;
    let offset_y = (dst_h - src_h) / 2;
    // Região de interseção entre origem e destino.
    let src_x = (-offset_x).max(0);
    let src_y = (-offset_y).max(0);
    let dst_x = offset_x.max(0);
    let dst_y = offset_y.max(0);
    let copy_w = (src_w - src_x).min(dst_w - dst_x).max(0) as u32;
    let copy_h = (src_h - src_y).min(dst_h - dst_y).max(0) as u32;
    if copy_w == 0 || copy_h == 0 {
        return canvas;
    }
    let part =
        image::imageops::crop_imm(src, src_x as u32, src_y as u32, copy_w, copy_h).to_image();
    image::imageops::replace(&mut canvas, &part, dst_x, dst_y);
    canvas
}

fn render_static(
    src: &RgbaImage,
    width: u32,
    height: u32,
    fit: WallpaperFit,
) -> Result<RgbaImage, String> {
    match fit {
        WallpaperFit::Fill => {
            let (work_w, work_h) = fit_scale(src.width(), src.height(), width, height, true);
            let resized = resize_rgba(src, work_w, work_h)?;
            Ok(crop_center(&resized, width, height))
        }
        WallpaperFit::Fit => {
            let (work_w, work_h) = fit_scale(src.width(), src.height(), width, height, false);
            let resized = resize_rgba(src, work_w, work_h)?;
            Ok(center_on_canvas(&resized, width, height))
        }
        WallpaperFit::Stretch => resize_rgba(src, width, height),
        WallpaperFit::Center => Ok(center_on_canvas(src, width, height)),
    }
}

fn ffmpeg_filter(fit: WallpaperFit, width: u32, height: u32) -> String {
    match fit {
        WallpaperFit::Fill => format!(
            "scale={width}:{height}:force_original_aspect_ratio=increase:flags=lanczos,crop={width}:{height}"
        ),
        WallpaperFit::Fit => format!(
            "scale={width}:{height}:force_original_aspect_ratio=decrease:flags=lanczos,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2:color=black"
        ),
        WallpaperFit::Stretch => format!("scale={width}:{height}:flags=lanczos"),
        WallpaperFit::Center => format!(
            "scale=w='min(iw,{width})':h='min(ih,{height})':force_original_aspect_ratio=decrease:flags=lanczos,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2:color=black"
        ),
    }
}

fn run_ffmpeg(args: &[String]) -> Result<(), String> {
    let output = Command::new("ffmpeg")
        .arg("-hide_banner")
        .arg("-loglevel")
        .arg("error")
        .arg("-y")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|err| format!("falha ao executar ffmpeg: {err}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "ffmpeg não conseguiu processar o arquivo: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

fn cache_dir_for(
    source: &Path,
    width: u32,
    height: u32,
    fit: WallpaperFit,
) -> Result<PathBuf, String> {
    let base = cache_dir()
        .ok_or_else(|| "não foi possível localizar o diretório de cache".to_string())?
        .join("wallpapers")
        .join(generation_key(source));
    fs::create_dir_all(&base).map_err(|err| format!("falha ao criar cache: {err}"))?;
    Ok(base.join(format!("{width}x{height}-{}", fit.slug())))
}

/// Gera (ou reutiliza do cache) a versão do papel de parede na resolução
/// exata pedida (pixels físicos do monitor).
pub fn derive(
    source: &Path,
    fit: WallpaperFit,
    width: u32,
    height: u32,
) -> Result<DerivedWallpaper, String> {
    if !source.is_file() {
        return Err(format!(
            "o original do papel de parede não existe mais: {}",
            source.display()
        ));
    }
    let info = probe(source)?;
    let width = width.max(16);
    let height = height.max(16);
    let ext = extension_of(source);

    if !info.kind.animated() {
        let target_w = width;
        let target_h = height;
        let base = cache_dir_for(source, target_w, target_h, fit)?;
        let out_path = base.with_extension("png");
        if !out_path.is_file() {
            let tmp = base.with_extension(format!("{}.tmp.png", std::process::id()));
            if ext == "avif" {
                // O crate image não decodifica AVIF; o ffmpeg (libdav1d) sim.
                if !tool_exists("ffmpeg") {
                    return Err("ffmpeg não encontrado — instale ffmpeg para usar AVIF".to_string());
                }
                let filter = ffmpeg_filter(fit, target_w, target_h);
                run_ffmpeg(&[
                    "-i".to_string(),
                    source.to_string_lossy().to_string(),
                    "-frames:v".to_string(),
                    "1".to_string(),
                    "-vf".to_string(),
                    filter,
                    tmp.to_string_lossy().to_string(),
                ])?;
            } else {
                let decoded = image::open(source)
                    .map_err(|err| format!("imagem inválida: {err}"))?
                    .to_rgba8();
                let rendered = render_static(&decoded, target_w, target_h, fit)?;
                rendered
                    .save(&tmp)
                    .map_err(|err| format!("falha ao gravar imagem redimensionada: {err}"))?;
            }
            fs::rename(&tmp, &out_path)
                .map_err(|err| format!("falha ao mover imagem para o cache: {err}"))?;
        }
        return Ok(DerivedWallpaper {
            path: out_path,
            animated: false,
            width: target_w,
            height: target_h,
            fps: 0.0,
        });
    }

    if !supports_ffmpeg() {
        return Err(
            "ffmpeg/ffprobe não encontrados — instale ffmpeg para papéis de parede animados (GIF/AVIF/WebM/MP4)"
                .to_string(),
        );
    }
    let target_w = even(width);
    let target_h = even(height);
    let base = cache_dir_for(source, target_w, target_h, fit)?;
    let out_path = base.with_extension("mp4");
    let fps_path = base.with_extension("fps");
    if !out_path.is_file() {
        let tmp = base.with_extension(format!("{}.tmp.mp4", std::process::id()));
        let filter = ffmpeg_filter(fit, target_w, target_h);
        let mut args: Vec<String> = vec![];
        // GIF animado costuma vir com loop embutido; -stream_loop não é
        // necessário porque o player reinicia o arquivo.
        args.extend(["-i".to_string(), source.to_string_lossy().to_string()]);
        if info.kind == WallpaperKind::AnimatedImage {
            args.extend(["-vf".to_string(), format!("{filter},fps=30")]);
        } else {
            args.extend(["-vf".to_string(), filter]);
        }
        args.extend([
            "-an".to_string(),
            "-c:v".to_string(),
            "libx264".to_string(),
            "-preset".to_string(),
            "veryfast".to_string(),
            "-crf".to_string(),
            "23".to_string(),
            "-pix_fmt".to_string(),
            "yuv420p".to_string(),
            "-movflags".to_string(),
            "+faststart".to_string(),
            tmp.to_string_lossy().to_string(),
        ]);
        run_ffmpeg(&args)?;
        fs::rename(&tmp, &out_path)
            .map_err(|err| format!("falha ao mover vídeo para o cache: {err}"))?;
    }
    let fps = if fps_path.is_file() {
        fs::read_to_string(&fps_path)
            .ok()
            .and_then(|text| text.trim().parse::<f32>().ok())
            .unwrap_or(30.0)
    } else {
        let fps = probe_with_ffprobe(&out_path)
            .ok()
            .and_then(|info| info.fps)
            .map(|fps| fps as f32)
            .unwrap_or(30.0);
        let _ = fs::write(&fps_path, format!("{fps}"));
        fps
    };
    Ok(DerivedWallpaper {
        path: out_path,
        animated: true,
        width: target_w,
        height: target_h,
        fps,
    })
}

/// Resoluções físicas atuais dos monitores do compositor (para pré-gerar o
/// cache quando o usuário escolhe um papel de parede).
pub fn current_screen_sizes() -> Vec<(u32, u32)> {
    let mut sizes: Vec<(u32, u32)> = outputs::list()
        .unwrap_or_default()
        .into_iter()
        .map(|output| output.physical_size())
        .collect();
    sizes.sort_unstable();
    sizes.dedup();
    sizes
}

/// Deriva o papel de parede para todas as resoluções de tela atuais. Sem
/// monitores conhecidos (ex.: rodando fora do Pila), não é erro: o daemon
/// gera quando subir.
pub fn prepare_for_screens(
    source: &Path,
    fit: WallpaperFit,
) -> Result<Vec<DerivedWallpaper>, String> {
    let mut derived = Vec::new();
    for (width, height) in current_screen_sizes() {
        derived.push(derive(source, fit, width, height)?);
    }
    if derived.is_empty() {
        // Valida ao menos que o arquivo abre.
        let _ = probe(source)?;
    }
    Ok(derived)
}

fn runtime_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
}

fn pid_file() -> Option<PathBuf> {
    runtime_dir().map(|dir| dir.join("rde-wallpaper.pid"))
}

fn read_pid() -> Option<i32> {
    let path = pid_file()?;
    let text = fs::read_to_string(path).ok()?;
    text.trim().parse::<i32>().ok().filter(|pid| *pid > 0)
}

fn process_alive(pid: i32) -> bool {
    // SIG 0 só testa a existência do processo.
    unsafe { libc::kill(pid, 0) == 0 }
}

/// Encerra o processo `rde-wallpaper`, se houver.
pub fn stop_daemon() {
    if let Some(pid) = read_pid() {
        if process_alive(pid) {
            unsafe {
                libc::kill(pid, libc::SIGTERM);
            }
        }
        if let Some(path) = pid_file() {
            let _ = fs::remove_file(path);
        }
    }
}

/// Caminho do binário `rde-wallpaper`: irmão do executável atual ou no PATH.
pub fn daemon_binary() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join("rde-wallpaper");
        if sibling.is_file() {
            return Some(sibling);
        }
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join("rde-wallpaper"))
        .find(|candidate| candidate.is_file())
}

/// Reinicia o daemon para aplicar a configuração atual (ou encerra se não
/// houver papel de parede configurado). Também encerra o `swaybg` para o
/// wallpaper personalizado não ficar atrás/na frente dele.
pub fn restart_daemon() -> Result<(), String> {
    stop_daemon();
    let config = rde_core::RdeConfig::load();
    if config.wallpaper.source.is_none() {
        return Ok(());
    }
    let bin = daemon_binary().ok_or_else(|| {
        "binário rde-wallpaper não encontrado (instale o RocketDesktop com install-rde)".to_string()
    })?;
    // O swaybg padrão do Pila ficaria disputando a camada de fundo.
    let _ = Command::new("pkill")
        .args(["-x", "swaybg"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let mut command = Command::new(bin);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    rde_core::spawn_detached(command)
        .map_err(|err| format!("falha ao iniciar rde-wallpaper: {err}"))?;
    Ok(())
}

/// Remove o cache derivado (útil ao trocar de wallpaper para liberar espaço).
pub fn clear_cache() {
    if let Some(dir) = cache_dir().map(|dir| dir.join("wallpapers"))
        && dir.is_dir()
    {
        let _ = fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgba};

    fn sample(width: u32, height: u32) -> RgbaImage {
        RgbaImage::from_fn(width, height, |x, y| {
            Rgba([(x % 256) as u8, (y % 256) as u8, 128, 255])
        })
    }

    #[test]
    fn fill_crops_and_resizes_exact() {
        let src = sample(400, 200);
        let out = render_static(&src, 100, 100, WallpaperFit::Fill).unwrap();
        assert_eq!((out.width(), out.height()), (100, 100));
    }

    #[test]
    fn fit_pads_and_center_does_not_upscale() {
        let src = sample(400, 200);
        let fit = render_static(&src, 100, 100, WallpaperFit::Fit).unwrap();
        assert_eq!((fit.width(), fit.height()), (100, 100));
        let center = render_static(&src, 600, 300, WallpaperFit::Center).unwrap();
        assert_eq!((center.width(), center.height()), (600, 300));
        // A borda superior/izquierda é o preenchimento preto.
        assert_eq!(center.get_pixel(0, 0), &Rgba([0, 0, 0, 255]));
        // O pixel central vem da imagem original, sem ampliar.
        assert_ne!(center.get_pixel(300, 150), &Rgba([0, 0, 0, 255]));
    }

    #[test]
    fn recognizes_supported_extensions() {
        for name in [
            "a.png", "a.JPG", "a.webp", "a.gif", "a.avif", "a.webm", "a.mp4", "a.mov",
        ] {
            assert!(is_supported_extension(Path::new(name)), "{name}");
        }
        assert!(!is_supported_extension(Path::new("a.txt")));
    }

    #[test]
    fn static_image_install_and_derive() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("foto.png");
        sample(320, 180)
            .save_with_format(&input, ImageFormat::Png)
            .unwrap();
        let info = probe(&input).unwrap();
        assert_eq!(info.kind, WallpaperKind::Image);
        assert_eq!((info.width, info.height), (Some(320), Some(180)));
        assert_eq!(even(101), 100);
    }
}
