//! Configuração de captura de tela e gravação de vídeo do RDE.
//!
//! O arquivo fica em `~/.config/rocket/rde/capture.ron` (ou em
//! `$XDG_CONFIG_HOME/rocket/rde/capture.ron`) e é separado do `config.ron` do
//! shell para que ferramentas de linha de comando (`rde capture ...`) possam
//! usá-lo sem depender da interface. Ausente ou inválido, os padrões seguros
//! são usados.
//!
//! Atalhos globais não ficam aqui: eles pertencem ao compositor Pila e são
//! lidos de `~/.config/pila/config.toml` pelo módulo [`crate::hotkeys`].

use rde_core::{config_dir, write_atomic};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum VideoCodec {
    /// VP8 (`libvpx`), menor custo de CPU.
    Vp8,
    /// VP9 (`libvpx-vp9`), melhor compressão (padrão).
    #[default]
    Vp9,
}

impl VideoCodec {
    pub fn label(self) -> &'static str {
        match self {
            Self::Vp8 => "VP8",
            Self::Vp9 => "VP9",
        }
    }

    pub fn ffmpeg_encoder(self) -> &'static str {
        match self {
            Self::Vp8 => "libvpx",
            Self::Vp9 => "libvpx-vp9",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum AudioCodec {
    /// Opus (`libopus`), padrão para WebM.
    #[default]
    Opus,
    /// Vorbis (`libvorbis`), alternativa compatível com tocadores antigos.
    Vorbis,
}

impl AudioCodec {
    pub fn label(self) -> &'static str {
        match self {
            Self::Opus => "Opus",
            Self::Vorbis => "Vorbis",
        }
    }

    pub fn ffmpeg_encoder(self) -> &'static str {
        match self {
            Self::Opus => "libopus",
            Self::Vorbis => "libvorbis",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ScreenshotConfig {
    /// Usa WebP sem perdas (VP8L). Quando `true`, `quality` é ignorada.
    pub lossless: bool,
    /// Qualidade WebP com perdas, de 0 a 100.
    pub quality: u8,
    /// Inclui o ponteiro do mouse na captura (`grim -c`).
    pub include_cursor: bool,
}

impl Default for ScreenshotConfig {
    fn default() -> Self {
        Self {
            lossless: false,
            quality: 90,
            include_cursor: true,
        }
    }
}

/// Origem pedida ao portal ScreenCast do compositor.
///
/// No Pila, `Monitor` abre o seletor com os monitores, a opção "Todas as telas"
/// (quando há mais de um) e "Região"; `Window` abre o seletor de janelas.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum RecordingSource {
    /// Tela inteira, monitor específico ou região (escolhido no seletor do portal).
    #[default]
    Monitor,
    /// Uma janela escolhida no seletor do portal.
    Window,
}

impl RecordingSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Monitor => "Tela ou região",
            Self::Window => "Janela",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "monitor" | "screen" | "tela" | "regiao" | "region" => Some(Self::Monitor),
            "window" | "janela" => Some(Self::Window),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct RecordingConfig {
    pub video_codec: VideoCodec,
    pub audio_codec: AudioCodec,
    /// Origem padrão pedida ao portal (também usada pelo atalho global).
    pub source: RecordingSource,
    /// Captura o áudio do monitor padrão (sink do PulseAudio/PipeWire-Pulse).
    pub audio: bool,
    /// Taxa de quadros entregue ao encoder, de 1 a 120.
    pub fps: u32,
    /// Qualidade/CRF do VP8/VP9 (0 a 63; menor = melhor).
    pub quality: u8,
    /// Bitrate-alvo para VP8 e limite para o áudio, em kbps.
    pub video_bitrate_kbps: u32,
    pub audio_bitrate_kbps: u32,
    /// Inclui o cursor na captura do portal (`CursorMode::Embedded`).
    pub include_cursor: bool,
}

impl Default for RecordingConfig {
    fn default() -> Self {
        Self {
            video_codec: VideoCodec::Vp9,
            audio_codec: AudioCodec::Opus,
            source: RecordingSource::Monitor,
            audio: true,
            fps: 30,
            quality: 32,
            video_bitrate_kbps: 6000,
            audio_bitrate_kbps: 128,
            include_cursor: true,
        }
    }
}

/// Teclas globais sugeridas para o instalador de atalhos do Pila.
///
/// O compositor Pila é quem registra os atalhos globais em
/// `~/.config/pila/config.toml`; estes campos apenas dizem qual tecla o
/// instalador (`rde capture hotkeys install`) deve usar. Alterar aqui permite
/// personalizar captura e gravação sem editar manualmente o TOML do Pila.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct HotkeysConfig {
    /// Keysym/combinação do Pila para capturar a tela (ex.: `Print`).
    pub screenshot: String,
    /// Combinação do Pila para iniciar/parar a gravação (ex.: `Mod+Shift+R`).
    pub recording: String,
}

impl Default for HotkeysConfig {
    fn default() -> Self {
        Self {
            screenshot: "Print".to_string(),
            recording: "Mod+Shift+R".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(default)]
pub struct CaptureConfig {
    pub screenshot: ScreenshotConfig,
    pub recording: RecordingConfig,
    pub hotkeys: HotkeysConfig,
}

/// Caminho de `capture.ron` em `~/.config/rocket/rde/`.
pub fn path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("capture.ron"))
}

impl CaptureConfig {
    /// Corrige valores fora das faixas aceitas pelo encoder.
    pub fn normalize(&mut self) {
        self.screenshot.quality = self.screenshot.quality.min(100);
        self.recording.fps = self.recording.fps.clamp(1, 120);
        self.recording.quality = self.recording.quality.min(63);
        self.recording.video_bitrate_kbps = self.recording.video_bitrate_kbps.clamp(100, 100_000);
        self.recording.audio_bitrate_kbps = self.recording.audio_bitrate_kbps.clamp(16, 512);
        if self.hotkeys.screenshot.trim().is_empty() {
            self.hotkeys.screenshot = HotkeysConfig::default().screenshot;
        }
        if self.hotkeys.recording.trim().is_empty() {
            self.hotkeys.recording = HotkeysConfig::default().recording;
        }
        self.hotkeys.screenshot = self.hotkeys.screenshot.trim().to_string();
        self.hotkeys.recording = self.hotkeys.recording.trim().to_string();
    }

    pub fn load() -> Self {
        let Some(path) = path() else {
            return Self::default();
        };
        match Self::load_from(&path) {
            Ok(config) => config,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(err) => {
                tracing::warn!(path = %path.display(), %err, "capture.ron inválido; usando padrões");
                Self::default()
            }
        }
    }

    pub fn load_from(path: &Path) -> Result<Self, std::io::Error> {
        let text = fs::read_to_string(path)?;
        let mut config: Self = ron::from_str(&text).map_err(|err| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("erro ao interpretar {}: {err}", path.display()),
            )
        })?;
        config.normalize();
        Ok(config)
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        let mut config = self.clone();
        config.normalize();
        let text = ron::ser::to_string_pretty(&config, ron::ser::PrettyConfig::default())
            .map_err(|err| format!("falha ao serializar capture.ron: {err}"))?;
        write_atomic(path, &text)
            .map_err(|err| format!("falha ao gravar {}: {err}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_requested_codecs() {
        let cfg = CaptureConfig::default();
        assert!(!cfg.screenshot.lossless);
        assert_eq!(cfg.screenshot.quality, 90);
        assert_eq!(cfg.recording.video_codec, VideoCodec::Vp9);
        assert_eq!(cfg.recording.audio_codec, AudioCodec::Opus);
        assert_eq!(cfg.recording.source, RecordingSource::Monitor);
        assert_eq!(
            RecordingSource::parse("janela"),
            Some(RecordingSource::Window)
        );
        assert_eq!(cfg.recording.fps, 30);
        assert_eq!(cfg.hotkeys.screenshot, "Print");
        assert_eq!(cfg.hotkeys.recording, "Mod+Shift+R");
    }

    #[test]
    fn round_trip_and_normalize() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("capture.ron");
        let mut cfg = CaptureConfig::default();
        cfg.screenshot.lossless = true;
        cfg.screenshot.quality = 250;
        cfg.recording.video_codec = VideoCodec::Vp8;
        cfg.recording.audio_codec = AudioCodec::Vorbis;
        cfg.recording.fps = 0;
        cfg.recording.quality = 99;
        cfg.recording.video_bitrate_kbps = 1;
        cfg.save_to(&path).unwrap();

        let loaded = CaptureConfig::load_from(&path).unwrap();
        assert!(loaded.screenshot.lossless);
        assert_eq!(loaded.screenshot.quality, 100);
        assert_eq!(loaded.recording.video_codec, VideoCodec::Vp8);
        assert_eq!(loaded.recording.audio_codec, AudioCodec::Vorbis);
        assert_eq!(loaded.recording.fps, 1);
        assert_eq!(loaded.recording.quality, 63);
        assert_eq!(loaded.recording.video_bitrate_kbps, 100);
    }

    #[test]
    fn missing_file_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let err = CaptureConfig::load_from(&dir.path().join("nope.ron")).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
    }
}
