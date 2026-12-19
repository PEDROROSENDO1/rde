//! Captura de tela Wayland e codificação em WebP.
//!
//! A captura usa o protocolo Wayland `wlr-screencopy` através do `grim`
//! (nunca X11/XWayland). Quando o comando é disparado por um atalho do Pila,
//! `PILA_OUTPUT` identifica o monitor sob o ponteiro e é repassado via
//! `grim -o`. O PNG intermediário é convertido para WebP:
//! - sem perdas: encoder WebP nativo da crate `image` (VP8L);
//! - com perdas: `ffmpeg`/`libwebp` com a qualidade configurada.
//!
//! O arquivo final vai para `~/Pictures/screenshot_<timestamp>.webp`.

use crate::capture_config::{CaptureConfig, ScreenshotConfig};
use image::{ExtendedColorType, ImageEncoder};
use rde_core::write_atomic_bytes;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const APP_NAME: &str = "RocketDesktop";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenshotSaved {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub lossless: bool,
    pub bytes: usize,
}

/// Pasta de destino das capturas (`$XDG_PICTURES_DIR`/`~/Pictures`).
pub fn pictures_dir() -> PathBuf {
    dirs::picture_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join("Pictures")))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Pasta de destino das gravações (`$XDG_VIDEOS_DIR`/`~/Videos`).
pub fn videos_dir() -> PathBuf {
    dirs::video_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join("Videos")))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Nome livre para `screenshot_<timestamp>.webp`, sem sobrescrever capturas
/// feitas no mesmo segundo.
pub fn next_screenshot_path(dir: &Path) -> PathBuf {
    unique_timestamped_path(dir, "screenshot", "webp")
}

/// Nome livre para `recording_<timestamp>.webm`.
pub fn next_recording_path(dir: &Path) -> PathBuf {
    unique_timestamped_path(dir, "recording", "webm")
}

fn unique_timestamped_path(dir: &Path, prefix: &str, extension: &str) -> PathBuf {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let first = dir.join(format!("{prefix}_{stamp}.{extension}"));
    if !first.exists() {
        return first;
    }
    for index in 1..10_000 {
        let candidate = dir.join(format!("{prefix}_{stamp}_{index}.{extension}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!(
        "{prefix}_{stamp}_{}.{extension}",
        std::process::id()
    ))
}

/// O que capturar no screenshot.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ScreenshotTarget {
    /// Tela inteira (ou o monitor de `PILA_OUTPUT` quando disparado pelo Pila).
    #[default]
    Screen,
    /// Região escolhida interativamente com `slurp`.
    Region,
    /// Janela de um toplevel identificada pelo ID do compositor (Pila IPC).
    Window(String),
}

impl ScreenshotTarget {
    /// Converte opções de linha de comando (`--region`, `--window <id>`).
    pub fn parse_args(args: &[String]) -> Result<Self, String> {
        let mut target = Self::Screen;
        let mut index = 0;
        while index < args.len() {
            match args[index].as_str() {
                "--region" | "--regiao" => {
                    target = Self::Region;
                    index += 1;
                }
                "--window" | "--janela" => {
                    let id = args
                        .get(index + 1)
                        .ok_or_else(|| "--window exige o identificador da janela".to_string())?;
                    target = Self::Window(id.clone());
                    index += 2;
                }
                other if other.starts_with("--window=") => {
                    target = Self::Window(other["--window=".len()..].to_string());
                    index += 1;
                }
                other => {
                    return Err(format!(
                        "opção desconhecida `{other}` (use --region ou --window <id>)"
                    ));
                }
            }
        }
        Ok(target)
    }
}

/// `true` quando o erro veio de um cancelamento do usuário (ex.: Esc no slurp).
pub fn is_cancelled(err: &str) -> bool {
    err.contains("cancelada")
}

/// Captura a tela inteira e grava o WebP usando a configuração padrão
/// carregada de `capture.ron`.
pub fn take_screenshot() -> Result<ScreenshotSaved, String> {
    take_screenshot_target(ScreenshotTarget::Screen)
}

/// Captura o alvo escolhido (tela, região ou janela) e grava WebP em
/// `~/Pictures/screenshot_<timestamp>.webp`.
pub fn take_screenshot_target(target: ScreenshotTarget) -> Result<ScreenshotSaved, String> {
    let mut config = CaptureConfig::load();
    config.normalize();
    let dir = pictures_dir();
    fs::create_dir_all(&dir)
        .map_err(|err| format!("não foi possível criar {}: {err}", dir.display()))?;
    let path = next_screenshot_path(&dir);
    let saved = capture_to_path_with_target(&config.screenshot, &path, target)?;
    feedback(
        "Captura de tela salva",
        &format!(
            "{} ({}×{})",
            saved.path.display(),
            saved.width,
            saved.height
        ),
    );
    Ok(saved)
}

/// Captura a tela inteira e salva em um caminho explícito (usado por testes e
/// pela CLI).
pub fn capture_to_path(options: &ScreenshotConfig, path: &Path) -> Result<ScreenshotSaved, String> {
    capture_to_path_with_target(options, path, ScreenshotTarget::Screen)
}

/// Captura um alvo específico e salva em um caminho explícito.
pub fn capture_to_path_with_target(
    options: &ScreenshotConfig,
    path: &Path,
    target: ScreenshotTarget,
) -> Result<ScreenshotSaved, String> {
    let png = capture_png_target(options.include_cursor, target)?;
    let webp = encode_webp(&png, options)?;
    let (width, height) = png_dimensions(&png).unwrap_or((0, 0));
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|err| format!("não foi possível criar {}: {err}", parent.display()))?;
    }
    write_atomic_bytes(path, &webp)
        .map_err(|err| format!("não foi possível gravar {}: {err}", path.display()))?;
    Ok(ScreenshotSaved {
        path: path.to_path_buf(),
        width,
        height,
        lossless: options.lossless,
        bytes: webp.len(),
    })
}

/// Executa `grim` para a tela inteira e devolve os bytes PNG da captura.
pub fn capture_png(include_cursor: bool) -> Result<Vec<u8>, String> {
    capture_png_target(include_cursor, ScreenshotTarget::Screen)
}

/// Executa `grim` para o alvo pedido e devolve os bytes PNG.
///
/// - `Screen`: `grim` (com `-o $PILA_OUTPUT` quando presente);
/// - `Region`: pergunta a geometria ao `slurp` e usa `grim -g <geometria>`;
/// - `Window`: usa `grim -T <id>` (toplevel estrangeiro do compositor).
pub fn capture_png_target(
    include_cursor: bool,
    target: ScreenshotTarget,
) -> Result<Vec<u8>, String> {
    let mut args: Vec<String> = Vec::new();
    match target {
        ScreenshotTarget::Screen => {
            if let Ok(output) = std::env::var("PILA_OUTPUT") {
                let output = output.trim();
                if !output.is_empty() {
                    args.push("-o".into());
                    args.push(output.to_string());
                }
            }
        }
        ScreenshotTarget::Region => {
            let geometry = select_region()?;
            args.push("-g".into());
            args.push(geometry);
        }
        ScreenshotTarget::Window(id) => {
            if !valid_window_id(&id) {
                return Err("identificador de janela inválido".to_string());
            }
            args.push("-T".into());
            args.push(id);
        }
    }
    if include_cursor {
        args.push("-c".into());
    }
    args.extend(["-t".into(), "png".into(), "-".into()]);

    let result = Command::new("grim")
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|err| match err.kind() {
            std::io::ErrorKind::NotFound => {
                "grim não encontrado — instale grim (cliente Wayland wlr-screencopy)".to_string()
            }
            _ => format!("falha ao executar grim: {err}"),
        })?;
    if !result.status.success() {
        let stderr = String::from_utf8_lossy(&result.stderr);
        let reason = stderr.trim().lines().last().unwrap_or("erro desconhecido");
        return Err(format!("grim falhou: {reason}"));
    }
    if result.stdout.is_empty() {
        return Err("grim não retornou imagem (sessão Wayland ativa?)".to_string());
    }
    Ok(result.stdout)
}

fn valid_window_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('-')
        && !id.chars().any(|ch| ch.is_whitespace() || ch.is_control())
}

/// Pede ao `slurp` a região selecionada, no formato aceito por `grim -g`.
fn select_region() -> Result<String, String> {
    let result = Command::new("slurp")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|err| match err.kind() {
            std::io::ErrorKind::NotFound => {
                "slurp não encontrado — instale slurp para capturar uma região".to_string()
            }
            _ => format!("falha ao executar slurp: {err}"),
        })?;
    if !result.status.success() {
        // Cancelar (Esc/clique) não é uma falha; a UI/CLI silencia este caso.
        return Err("seleção de região cancelada".to_string());
    }
    let geometry = String::from_utf8_lossy(&result.stdout).trim().to_string();
    if geometry.is_empty() {
        return Err("seleção de região cancelada".to_string());
    }
    Ok(geometry)
}

/// Converte o PNG capturado para WebP conforme `options`.
pub fn encode_webp(png: &[u8], options: &ScreenshotConfig) -> Result<Vec<u8>, String> {
    if options.lossless {
        encode_webp_lossless(png)
    } else {
        encode_webp_lossy(png, options.quality)
    }
}

fn encode_webp_lossless(png: &[u8]) -> Result<Vec<u8>, String> {
    let image = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .map_err(|err| format!("PNG inválido recebido do grim: {err}"))?;
    let rgba = image.to_rgba8();
    let (width, height) = (rgba.width(), rgba.height());
    let mut output = Vec::new();
    image::codecs::webp::WebPEncoder::new_lossless(&mut output)
        .write_image(rgba.as_raw(), width, height, ExtendedColorType::Rgba8)
        .map_err(|err| format!("falha ao codificar WebP sem perdas: {err}"))?;
    Ok(output)
}

fn encode_webp_lossy(png: &[u8], quality: u8) -> Result<Vec<u8>, String> {
    let quality = quality.min(100);
    let mut child = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "image2pipe",
            "-c:v",
            "png",
            "-i",
            "-",
            "-c:v",
            "libwebp",
            "-lossless",
            "0",
            "-quality",
            &quality.to_string(),
            "-f",
            "webp",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| match err.kind() {
            std::io::ErrorKind::NotFound => {
                "ffmpeg não encontrado — necessário para WebP com perdas e gravação".to_string()
            }
            _ => format!("falha ao executar ffmpeg: {err}"),
        })?;

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(png);
    }
    let output = child
        .wait_with_output()
        .map_err(|err| format!("falha ao aguardar ffmpeg: {err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let reason = stderr.trim().lines().last().unwrap_or("erro desconhecido");
        return Err(format!("ffmpeg falhou ao gerar WebP: {reason}"));
    }
    if output.stdout.is_empty() {
        return Err("ffmpeg não gerou dados WebP".to_string());
    }
    Ok(output.stdout)
}

fn png_dimensions(png: &[u8]) -> Option<(u32, u32)> {
    if png.len() >= 24 && &png[..8] == b"\x89PNG\r\n\x1a\n" && &png[12..16] == b"IHDR" {
        let width = u32::from_be_bytes(png[16..20].try_into().ok()?);
        let height = u32::from_be_bytes(png[20..24].try_into().ok()?);
        Some((width, height))
    } else {
        None
    }
}

/// Notificação visual pelo daemon de notificações da sessão (D-Bus, Wayland).
/// Falhas silenciosas são esperadas em ambientes sem `notify-send`/mako.
pub fn feedback(summary: &str, body: &str) {
    if std::env::var("RDE_CAPTURE_NOTIFY").is_ok_and(|value| value == "0") {
        return;
    }
    let _ = Command::new("notify-send")
        .args(["-a", APP_NAME, "-t", "3500", summary, body])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_paths_do_not_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let first = next_screenshot_path(dir.path());
        assert_eq!(first.extension().and_then(|e| e.to_str()), Some("webp"));
        assert!(
            first
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("screenshot_")
        );
        fs::write(&first, b"x").unwrap();
        let second = next_screenshot_path(dir.path());
        assert_ne!(first, second);
        assert!(!second.exists());
        let video = next_recording_path(dir.path());
        assert!(video.to_string_lossy().ends_with(".webm"));
    }

    #[test]
    fn lossless_webp_round_trips_pixels() {
        let image = image::RgbaImage::from_fn(16, 8, |x, y| {
            image::Rgba([(x * 15) as u8, (y * 30) as u8, 180, 255])
        });
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(image.clone())
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();

        let webp = encode_webp(
            &png,
            &ScreenshotConfig {
                lossless: true,
                quality: 10,
                include_cursor: false,
            },
        )
        .unwrap();
        assert_eq!(&webp[..4], b"RIFF");
        assert_eq!(&webp[8..12], b"WEBP");
        let decoded = image::load_from_memory_with_format(&webp, image::ImageFormat::WebP).unwrap();
        assert_eq!(decoded.to_rgba8(), image);
    }

    #[test]
    fn png_dimensions_reads_ihdr() {
        let mut png = vec![0u8; 24];
        png[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        png[12..16].copy_from_slice(b"IHDR");
        png[16..20].copy_from_slice(&1920u32.to_be_bytes());
        png[20..24].copy_from_slice(&1080u32.to_be_bytes());
        assert_eq!(png_dimensions(&png), Some((1920, 1080)));
    }

    #[test]
    fn screenshot_target_parses_cli_args() {
        let args = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            ScreenshotTarget::parse_args(&args(&[])).unwrap(),
            ScreenshotTarget::Screen
        );
        assert_eq!(
            ScreenshotTarget::parse_args(&args(&["--region"])).unwrap(),
            ScreenshotTarget::Region
        );
        assert_eq!(
            ScreenshotTarget::parse_args(&args(&["--window", "abc123"])).unwrap(),
            ScreenshotTarget::Window("abc123".to_string())
        );
        assert_eq!(
            ScreenshotTarget::parse_args(&args(&["--window=xyz"])).unwrap(),
            ScreenshotTarget::Window("xyz".to_string())
        );
        assert!(ScreenshotTarget::parse_args(&args(&["--window"])).is_err());
        assert!(ScreenshotTarget::parse_args(&args(&["--nope"])).is_err());
    }

    #[test]
    fn window_ids_are_validated() {
        assert!(valid_window_id("zjE9A7V1Lhe57RP2uDDkHgVjrSngzQMG"));
        assert!(!valid_window_id(""));
        assert!(!valid_window_id("-o"));
        assert!(!valid_window_id("has space"));
    }
}
