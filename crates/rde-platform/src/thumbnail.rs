//! Geração de miniaturas para o gerenciador de arquivos.
//!
//! O processamento é feito fora da UI, com limites rígidos de tamanho de
//! entrada e timeout para comandos externos. Imagens usam o crate `image` +
//! `fast_image_resize` (já adotados pelo workspace); vídeos usam `ffmpeg` e
//! PDFs usam `pdftoppm` (poppler), com fallback para `gs` quando disponível.
//! Qualquer falha devolve `Err` para que a UI mantenha o ícone padrão do tipo.

use crate::cmd;
use fast_image_resize as fir;
use image::{DynamicImage, ImageFormat, RgbaImage};
use std::fs;
use std::path::Path;
use std::time::Duration;

pub const DEFAULT_THUMBNAIL_SIZE: u32 = 256;

/// Formato de origem da miniatura.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThumbnailKind {
    Image,
    Video,
    Pdf,
}

impl ThumbnailKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Image => "imagem",
            Self::Video => "vídeo",
            Self::Pdf => "PDF",
        }
    }
}

const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_VIDEO_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const MAX_PDF_BYTES: u64 = 256 * 1024 * 1024;

/// Limite de tamanho de origem por tipo, exposto para a UI evitar enfileirar
/// arquivos que com certeza serão recusados.
pub fn max_source_bytes(kind: ThumbnailKind) -> u64 {
    match kind {
        ThumbnailKind::Image => MAX_IMAGE_BYTES,
        ThumbnailKind::Video => MAX_VIDEO_BYTES,
        ThumbnailKind::Pdf => MAX_PDF_BYTES,
    }
}
const MAX_IMAGE_DIMENSION: u32 = 16_384;
const MAX_IMAGE_PIXELS: u64 = 100_000_000;
const VIDEO_TIMEOUT: Duration = Duration::from_secs(8);
const PDF_TIMEOUT: Duration = Duration::from_secs(10);

/// Gera uma miniatura PNG em `output` a partir de `source`.
///
/// `output` deve terminar em `.png`; o chamador é responsável por gravar num
/// caminho temporário e renomear atomicamente para o cache final.
pub fn generate(
    source: &Path,
    output: &Path,
    kind: ThumbnailKind,
    max_size: u32,
) -> Result<(), String> {
    let max_size = max_size.max(32);
    match kind {
        ThumbnailKind::Image => generate_image(source, output, max_size),
        ThumbnailKind::Video => generate_video(source, output, max_size),
        ThumbnailKind::Pdf => generate_pdf(source, output, max_size),
    }
}

fn validate_source(source: &Path, max_bytes: u64) -> Result<u64, String> {
    let meta = fs::metadata(source)
        .map_err(|err| format!("não foi possível ler {}: {err}", source.display()))?;
    if !meta.is_file() {
        return Err(format!("{} não é um arquivo", source.display()));
    }
    let len = meta.len();
    if len == 0 {
        return Err("arquivo vazio".to_string());
    }
    if len > max_bytes {
        return Err(format!(
            "arquivo grande demais para miniatura ({} > {})",
            human_bytes(len),
            human_bytes(max_bytes)
        ));
    }
    Ok(len)
}

fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn generate_image(source: &Path, output: &Path, max_size: u32) -> Result<(), String> {
    validate_source(source, MAX_IMAGE_BYTES)?;
    if let Ok((width, height)) = image::image_dimensions(source) {
        if width == 0
            || height == 0
            || width > MAX_IMAGE_DIMENSION
            || height > MAX_IMAGE_DIMENSION
            || u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS
        {
            return Err(format!("dimensões grandes demais ({width}×{height})"));
        }
    }

    match decode_and_resize_image(source, output, max_size) {
        Ok(()) => Ok(()),
        Err(image_err) => {
            // Formatos não habilitados no crate `image` (ex.: AVIF/HEIC/SVG)
            // ainda podem ser rasterizados pelo ffmpeg quando instalado.
            if cmd::has_tool("ffmpeg") {
                let _ = fs::remove_file(output);
                ffmpeg_frame(source, output, max_size, Some("0"))
                    .map_err(|ffmpeg_err| format!("{image_err}; ffmpeg: {ffmpeg_err}"))
            } else {
                Err(image_err)
            }
        }
    }
}

fn decode_and_resize_image(source: &Path, output: &Path, max_size: u32) -> Result<(), String> {
    let decoded =
        image::open(source).map_err(|err| format!("falha ao decodificar imagem: {err}"))?;
    let rgba = decoded.to_rgba8();
    let (target_w, target_h) = fit_within(rgba.width(), rgba.height(), max_size);
    let resized = resize_rgba(&rgba, target_w, target_h)?;
    DynamicImage::ImageRgba8(resized)
        .save_with_format(output, ImageFormat::Png)
        .map_err(|err| format!("falha ao salvar miniatura: {err}"))?;
    Ok(())
}

fn fit_within(width: u32, height: u32, max_size: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (1, 1);
    }
    let scale = (max_size as f64 / width as f64).min(max_size as f64 / height as f64);
    let w = (width as f64 * scale).round().max(1.0) as u32;
    let h = (height as f64 * scale).round().max(1.0) as u32;
    (w.min(max_size), h.min(max_size))
}

fn resize_rgba(src: &RgbaImage, width: u32, height: u32) -> Result<RgbaImage, String> {
    if src.width() == width && src.height() == height {
        return Ok(src.clone());
    }
    let src_image = fir::images::Image::from_vec_u8(
        src.width(),
        src.height(),
        src.clone().into_raw(),
        fir::PixelType::U8x4,
    )
    .map_err(|err| format!("falha ao preparar imagem: {err}"))?;
    let mut dst_image = fir::images::Image::new(width, height, fir::PixelType::U8x4);
    let mut resizer = fir::Resizer::new();
    resizer
        .resize(&src_image, &mut dst_image, &fir::ResizeOptions::new())
        .map_err(|err| format!("falha ao redimensionar imagem: {err}"))?;
    RgbaImage::from_raw(width, height, dst_image.into_vec())
        .ok_or_else(|| "buffer redimensionado inválido".to_string())
}

fn generate_video(source: &Path, output: &Path, max_size: u32) -> Result<(), String> {
    validate_source(source, MAX_VIDEO_BYTES)?;
    if !cmd::has_tool("ffmpeg") {
        return Err("ffmpeg não encontrado — miniatura de vídeo indisponível".to_string());
    }
    let _ = fs::remove_file(output);
    match ffmpeg_frame(source, output, max_size, Some("1")) {
        Ok(()) if output.is_file() => Ok(()),
        _ => {
            let _ = fs::remove_file(output);
            ffmpeg_frame(source, output, max_size, Some("0"))
        }
    }
}

fn ffmpeg_frame(
    source: &Path,
    output: &Path,
    max_size: u32,
    seek: Option<&str>,
) -> Result<(), String> {
    let source = source
        .to_str()
        .ok_or_else(|| "caminho do arquivo não é UTF-8".to_string())?;
    let output = output
        .to_str()
        .ok_or_else(|| "caminho do cache não é UTF-8".to_string())?;
    let scale = format!(
        "scale='min({max_size},iw)':'min({max_size},ih)':force_original_aspect_ratio=decrease"
    );
    let mut args: Vec<&str> = vec![
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-threads",
        "1",
    ];
    if let Some(seek) = seek {
        args.extend(["-ss", seek]);
    }
    args.extend([
        "-i",
        source,
        "-map",
        "0:v:0",
        "-an",
        "-frames:v",
        "1",
        "-vf",
        &scale,
        "-f",
        "image2",
        "-y",
        output,
    ]);
    cmd::run_ok("ffmpeg", &args, None, VIDEO_TIMEOUT)?;
    if output_is_file(output) {
        Ok(())
    } else {
        Err("ffmpeg não gerou a miniatura".to_string())
    }
}

fn output_is_file(path: &str) -> bool {
    Path::new(path).is_file()
}

fn generate_pdf(source: &Path, output: &Path, max_size: u32) -> Result<(), String> {
    validate_source(source, MAX_PDF_BYTES)?;
    let source_str = source
        .to_str()
        .ok_or_else(|| "caminho do arquivo não é UTF-8".to_string())?;
    let output_str = output
        .to_str()
        .ok_or_else(|| "caminho do cache não é UTF-8".to_string())?;
    let _ = fs::remove_file(output);

    if cmd::has_tool("pdftoppm") {
        let prefix = output.with_extension("");
        let prefix_str = prefix
            .to_str()
            .ok_or_else(|| "caminho do cache não é UTF-8".to_string())?;
        let scale = max_size.to_string();
        let result = cmd::run(
            "pdftoppm",
            &[
                "-png",
                "-f",
                "1",
                "-l",
                "1",
                "-singlefile",
                "-scale-to",
                &scale,
                source_str,
                prefix_str,
            ],
            None,
            PDF_TIMEOUT,
        );
        if result.is_ok_and(|out| out.success) && output.is_file() {
            return Ok(());
        }
        let _ = fs::remove_file(output);
    }

    if cmd::has_tool("gs") {
        let output_arg = format!("-sOutputFile={output_str}");
        let result = cmd::run(
            "gs",
            &[
                "-q",
                "-dSAFER",
                "-dBATCH",
                "-dNOPAUSE",
                "-dFirstPage=1",
                "-dLastPage=1",
                "-sDEVICE=png16m",
                "-r48",
                &output_arg,
                source_str,
            ],
            None,
            PDF_TIMEOUT,
        );
        if result.is_ok_and(|out| out.success) && output.is_file() {
            normalize_png(output, max_size)?;
            return Ok(());
        }
        let _ = fs::remove_file(output);
    }

    Err(
        "nenhum gerador de miniatura de PDF disponível (instale poppler ou ghostscript)"
            .to_string(),
    )
}

fn normalize_png(path: &Path, max_size: u32) -> Result<(), String> {
    let (width, height) =
        image::image_dimensions(path).map_err(|err| format!("miniatura PDF inválida: {err}"))?;
    if width <= max_size && height <= max_size {
        return Ok(());
    }
    let resized = decode_and_resize_image_into(path, max_size)?;
    DynamicImage::ImageRgba8(resized)
        .save_with_format(path, ImageFormat::Png)
        .map_err(|err| format!("falha ao normalizar miniatura PDF: {err}"))
}

fn decode_and_resize_image_into(source: &Path, max_size: u32) -> Result<RgbaImage, String> {
    let decoded = image::open(source).map_err(|err| format!("falha ao abrir miniatura: {err}"))?;
    let rgba = decoded.to_rgba8();
    let (target_w, target_h) = fit_within(rgba.width(), rgba.height(), max_size);
    resize_rgba(&rgba, target_w, target_h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    #[test]
    fn generates_bounded_image_thumbnail() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("foto.png");
        let output = dir.path().join("thumb.png");
        let mut pixels = RgbaImage::new(640, 320);
        for (x, _, pixel) in pixels.enumerate_pixels_mut() {
            *pixel = Rgba([(x % 255) as u8, 120, 200, 255]);
        }
        DynamicImage::ImageRgba8(pixels)
            .save_with_format(&source, ImageFormat::Png)
            .unwrap();

        generate(&source, &output, ThumbnailKind::Image, 128).unwrap();
        let (w, h) = image::image_dimensions(&output).unwrap();
        assert!(w <= 128 && h <= 128);
        assert_eq!((w, h), (128, 64));
    }

    #[test]
    fn rejects_oversized_source() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("corrupto.png");
        fs::write(&source, b"nao e uma imagem").unwrap();
        let output = dir.path().join("thumb.png");
        assert!(generate(&source, &output, ThumbnailKind::Image, 128).is_err());
    }
}
