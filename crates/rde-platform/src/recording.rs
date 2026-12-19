//! Gravação de tela Wayland em WebM (VP8/VP9 + Opus/Vorbis).
//!
//! Pipeline 100% Wayland, sem X11:
//! 1. `xdg-desktop-portal` (`org.freedesktop.portal.ScreenCast`) — no Pila, o
//!    backend `portal` nativo — devolve um FD do PipeWire e a descrição do
//!    stream selecionado pelo usuário;
//! 2. `lamco-pipewire` lê os quadros do stream em uma thread dedicada;
//! 3. os quadros são normalizados para BGRA e enviados por stdin ao `ffmpeg`,
//!    que recebe opcionalmente o áudio do monitor padrão via PulseAudio/PipeWire
//!    (`pactl get-default-sink` + `.monitor`) e multiplexa em WebM.
//!
//! O arquivo vai para `~/Videos/recording_<timestamp>.webm` (respeitando
//! `XDG_VIDEOS_DIR`).
//!
//! Como o atalho global do Pila dispara um processo curto a cada toque, o
//! controle de "iniciar/parar" usa arquivos de estado em
//! `$XDG_RUNTIME_DIR/rde/`:
//! - `recording.state` — PID, status e caminho do arquivo em andamento;
//! - `recording.stop` — criado pelo toggle para pedir parada cooperativa.
//!
//! Isso evita sinais/X11 e garante que o `ffmpeg` finalize o WebM antes de o
//! processo sair.

use crate::capture::{feedback, next_recording_path, videos_dir};
use crate::capture_config::{
    AudioCodec, CaptureConfig, RecordingConfig, RecordingSource, VideoCodec,
};
use lamco_pipewire::format::convert_format;
use lamco_pipewire::{
    FrameBuffer, PipeWireThreadCommand, PipeWireThreadManager, PixelFormat, StreamConfig,
    VideoFrame,
};
use rde_core::{spawn_detached_with_pid, write_atomic};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::fd::IntoRawFd;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingStatus {
    pub active: bool,
    pub starting: bool,
    pub pid: Option<u32>,
    pub path: Option<PathBuf>,
}

impl RecordingStatus {
    pub fn inactive() -> Self {
        Self {
            active: false,
            starting: false,
            pid: None,
            path: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToggleOutcome {
    Started { pid: u32 },
    Stopped { path: Option<PathBuf> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PersistedState {
    pid: u32,
    status: String,
    path: Option<PathBuf>,
}

/// Diretório de estado em `$XDG_RUNTIME_DIR/rde` (ou fallback em `/tmp`).
pub fn runtime_state_dir() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| {
            std::env::temp_dir().join(format!("rde-runtime-{}", unsafe { libc::geteuid() }))
        });
    base.join("rde")
}

pub fn state_path() -> PathBuf {
    runtime_state_dir().join("recording.state")
}

pub fn stop_path() -> PathBuf {
    runtime_state_dir().join("recording.stop")
}

pub fn log_path() -> PathBuf {
    runtime_state_dir().join("recording.log")
}

fn ensure_state_dir() -> Result<(), String> {
    let dir = runtime_state_dir();
    fs::create_dir_all(&dir)
        .map_err(|err| format!("não foi possível criar {}: {err}", dir.display()))
}

fn write_state(state: &PersistedState) -> Result<(), String> {
    ensure_state_dir()?;
    let mut text = format!("pid={}\nstatus={}\n", state.pid, state.status);
    if let Some(path) = &state.path {
        text.push_str(&format!("path={}\n", path.display()));
    }
    write_atomic(&state_path(), &text)
        .map_err(|err| format!("não foi possível gravar o estado da gravação: {err}"))
}

fn read_state() -> Option<PersistedState> {
    let text = fs::read_to_string(state_path()).ok()?;
    let mut pid = None;
    let mut status = String::new();
    let mut path = None;
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "pid" => pid = value.trim().parse::<u32>().ok(),
            "status" => status = value.trim().to_string(),
            "path" if !value.trim().is_empty() => path = Some(PathBuf::from(value.trim())),
            _ => {}
        }
    }
    Some(PersistedState {
        pid: pid?,
        status,
        path,
    })
}

fn process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    Path::new(&format!("/proc/{pid}")).exists()
}

fn clear_state_if_pid(pid: u32) {
    if let Some(state) = read_state()
        && state.pid == pid
    {
        let _ = fs::remove_file(state_path());
    }
}

fn request_stop() {
    let _ = fs::remove_file(stop_path());
    // Cria o arquivo de parada; o conteúdo é irrelevante.
    if let Some(parent) = stop_path().parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(stop_path(), "stop\n");
}

fn stop_requested() -> bool {
    stop_path().exists()
}

/// Estado atual da gravação (limpa arquivos de estado de processos mortos).
pub fn status() -> RecordingStatus {
    let Some(state) = read_state() else {
        return RecordingStatus::inactive();
    };
    if !process_alive(state.pid) {
        clear_state_if_pid(state.pid);
        let _ = fs::remove_file(stop_path());
        return RecordingStatus::inactive();
    }
    RecordingStatus {
        active: state.status == "recording",
        starting: state.status == "starting",
        pid: Some(state.pid),
        path: state.path,
    }
}

pub fn is_recording_or_starting() -> bool {
    let status = status();
    status.active || status.starting
}

/// Alterna iniciar/parar usando a origem padrão de `capture.ron`. Uma tecla
/// só: se já há gravação, pede parada cooperativa e aguarda o `ffmpeg`
/// finalizar o WebM; senão lança o processo de gravação destacado.
pub fn toggle_recording() -> Result<ToggleOutcome, String> {
    let source = CaptureConfig::load().recording.source;
    toggle_recording_with_source(source)
}

/// Alterna iniciar/parar escolhendo a origem pedida ao portal ScreenCast.
pub fn toggle_recording_with_source(source: RecordingSource) -> Result<ToggleOutcome, String> {
    if let Some(outcome) = stop_if_active()? {
        return Ok(outcome);
    }
    start_recording_detached(source)
}

/// Inicia a gravação se não houver nenhuma ativa, usando a origem padrão.
pub fn start_recording() -> Result<ToggleOutcome, String> {
    let source = CaptureConfig::load().recording.source;
    start_recording_with_source(source)
}

/// Inicia a gravação se não houver nenhuma ativa na origem escolhida.
pub fn start_recording_with_source(source: RecordingSource) -> Result<ToggleOutcome, String> {
    if is_recording_or_starting() {
        return Err("já existe uma gravação em andamento".to_string());
    }
    start_recording_detached(source)
}

/// Para a gravação ativa, se houver.
pub fn stop_recording() -> Result<Option<ToggleOutcome>, String> {
    stop_if_active()
}

fn stop_if_active() -> Result<Option<ToggleOutcome>, String> {
    let current = status();
    if !(current.active || current.starting) {
        return Ok(None);
    }
    let Some(pid) = current.pid else {
        return Ok(None);
    };
    request_stop();
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        let still_alive = read_state().is_some_and(|state| state.pid == pid && process_alive(pid));
        if !still_alive {
            let _ = fs::remove_file(stop_path());
            return Ok(Some(ToggleOutcome::Stopped { path: current.path }));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    // O processo pode estar aguardando o diálogo do portal; o pedido de
    // parada ficou registrado e será aplicado assim que ele retomar.
    Ok(Some(ToggleOutcome::Stopped { path: current.path }))
}

fn recording_source_arg(source: RecordingSource) -> &'static str {
    match source {
        RecordingSource::Monitor => "monitor",
        RecordingSource::Window => "window",
    }
}

fn start_recording_detached(source: RecordingSource) -> Result<ToggleOutcome, String> {
    ensure_state_dir()?;
    let _ = fs::remove_file(stop_path());
    let _ = fs::remove_file(state_path());
    let exe = std::env::current_exe()
        .map_err(|err| format!("não foi possível localizar o executável rde: {err}"))?;
    let mut command = Command::new(exe);
    command
        .args([
            "capture",
            "record",
            "run",
            "--source",
            recording_source_arg(source),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let spawned_pid = spawn_detached_with_pid(command)
        .map_err(|err| format!("não foi possível iniciar o gravador: {err}"))?;

    // O processo filho grava o estado logo na primeira linha; aguarda um
    // instante para que um segundo toque do atalho já enxergue a gravação.
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(state) = read_state() {
            return Ok(ToggleOutcome::Started { pid: state.pid });
        }
        if Instant::now() >= deadline {
            return Ok(ToggleOutcome::Started { pid: spawned_pid });
        }
        // Se o filho morreu antes de escrever o estado, não finge sucesso.
        if !process_alive(spawned_pid) {
            return Err(
                "o processo de gravação encerrou antes de iniciar (veja a notificação de erro)"
                    .to_string(),
            );
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Ponto de entrada do processo filho (`rde capture record run`).
///
/// Mantém o estado atualizado, executa a captura e finaliza com notificação de
/// sucesso/erro. É separado para que o toggle retorne rápido à UI.
pub fn run_recording_process(source: RecordingSource) -> Result<(), String> {
    ensure_state_dir()?;
    let pid = std::process::id();
    write_state(&PersistedState {
        pid,
        status: "starting".to_string(),
        path: None,
    })?;

    let result = run_recording_inner(pid, source);
    clear_state_if_pid(pid);
    let _ = fs::remove_file(stop_path());

    match result {
        Ok(Some(saved)) => {
            feedback("Gravação de tela salva", &saved.display().to_string());
            Ok(())
        }
        Ok(None) => {
            feedback("Gravação cancelada", "Nada foi salvo.");
            Ok(())
        }
        Err(err) => {
            feedback("Falha na gravação de tela", &err);
            Err(err)
        }
    }
}

fn run_recording_inner(pid: u32, source: RecordingSource) -> Result<Option<PathBuf>, String> {
    let mut config = CaptureConfig::load();
    config.normalize();
    let recording = config.recording.clone();

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|err| format!("não foi possível criar runtime assíncrono: {err}"))?;

    rt.block_on(async move {
        use ashpd::desktop::PersistMode;
        use ashpd::desktop::screencast::{
            CursorMode, Screencast, SelectSourcesOptions, SourceType,
        };

        let proxy = Screencast::new()
            .await
            .map_err(|err| format!("portal ScreenCast indisponível: {err}"))?;
        let session = proxy
            .create_session(Default::default())
            .await
            .map_err(|err| format!("não foi possível criar a sessão ScreenCast: {err}"))?;
        let cursor_mode = if recording.include_cursor {
            CursorMode::EMBEDDED
        } else {
            CursorMode::HIDDEN
        };
        let requested_sources = match source {
            RecordingSource::Monitor => SourceType::MONITOR,
            RecordingSource::Window => SourceType::WINDOW,
        };
        proxy
            .select_sources(
                &session,
                SelectSourcesOptions::default()
                    .set_cursor_mode(cursor_mode)
                    .set_sources(requested_sources)
                    .set_multiple(false)
                    .set_restore_token(None)
                    .set_persist_mode(PersistMode::DoNot),
            )
            .await
            .map_err(|err| format!("não foi possível selecionar a fonte do ScreenCast: {err}"))?;

        let response = proxy
            .start(&session, None, Default::default())
            .await
            .map_err(|err| format!("não foi possível iniciar o ScreenCast: {err}"))?
            .response()
            .map_err(|err| format!("o portal recusou o ScreenCast: {err}"))?;
        let stream = response
            .streams()
            .first()
            .cloned()
            .ok_or_else(|| "o portal não entregou nenhum stream de tela".to_string())?;
        let node_id = stream.pipe_wire_node_id();
        let target_serial = stream.pipewire_serial();
        let declared_size = stream
            .size()
            .map(|(w, h)| (w.max(1) as u32, h.max(1) as u32));

        let fd = proxy
            .open_pipe_wire_remote(&session, Default::default())
            .await
            .map_err(|err| format!("não foi possível abrir o PipeWire remoto: {err}"))?;

        // O PipeWire é consumido numa thread bloqueante; a sessão/proxy do
        // portal continuam vivos neste runtime até a gravação terminar.
        tokio::task::spawn_blocking(move || {
            capture_pipeline(pid, fd, node_id, target_serial, declared_size, recording)
        })
        .await
        .map_err(|err| format!("tarefa de gravação falhou: {err}"))?
    })
}

fn capture_pipeline(
    pid: u32,
    fd: std::os::fd::OwnedFd,
    node_id: u32,
    target_serial: Option<u64>,
    declared_size: Option<(u32, u32)>,
    config: RecordingConfig,
) -> Result<Option<PathBuf>, String> {
    let (width, height) = declared_size.unwrap_or((1920, 1080));
    let mut pw = PipeWireThreadManager::new(fd.into_raw_fd())
        .map_err(|err| format!("não foi possível conectar ao PipeWire: {err}"))?;
    let stream_config = StreamConfig::new("rde-recording")
        .with_resolution(width, height)
        .with_framerate(config.fps)
        .with_dmabuf(false)
        .with_target_serial(target_serial);
    let (response_tx, response_rx) = mpsc::sync_channel(1);
    pw.send_command(PipeWireThreadCommand::CreateStream {
        stream_id: 1,
        node_id,
        config: stream_config,
        response_tx,
    })
    .map_err(|err| format!("falha ao criar stream PipeWire: {err}"))?;
    response_rx
        .recv_timeout(Duration::from_secs(15))
        .map_err(|_| "tempo esgotado aguardando o stream PipeWire".to_string())?
        .map_err(|err| format!("PipeWire recusou o stream: {err}"))?;

    // Espera o primeiro quadro válido para descobrir as dimensões reais do
    // stream (o picker pode entregar um monitor diferente do declarado).
    let deadline = Instant::now() + Duration::from_secs(15);
    let (width, height, mut latest) = loop {
        if stop_requested() {
            let _ = pw.shutdown();
            return Ok(None);
        }
        if let Some(frame) = pw.recv_frame_timeout(Duration::from_millis(100)) {
            if !frame.is_valid() {
                continue;
            }
            let bgra = frame_to_bgra(&frame)?;
            let width = frame.width;
            let height = frame.height;
            if width == 0 || height == 0 || bgra.len() != width as usize * height as usize * 4 {
                continue;
            }
            break (width, height, bgra);
        }
        if Instant::now() >= deadline {
            let _ = pw.shutdown();
            return Err(
                "nenhum quadro chegou do portal em 15 s (compositor suporta ScreenCast?)"
                    .to_string(),
            );
        }
    };

    let dir = videos_dir();
    fs::create_dir_all(&dir)
        .map_err(|err| format!("não foi possível criar {}: {err}", dir.display()))?;
    let path = next_recording_path(&dir);
    let log_file = open_log_file();

    let mut encoder = start_ffmpeg(&path, width, height, &config, log_file)?;
    write_state(&PersistedState {
        pid,
        status: "recording".to_string(),
        path: Some(path.clone()),
    })?;
    feedback(
        "Gravação de tela iniciada",
        &format!(
            "{} — {}×{} @ {} fps",
            path.display(),
            width,
            height,
            config.fps
        ),
    );

    let frame_duration = Duration::from_secs_f64(1.0 / f64::from(config.fps.max(1)));
    let mut next_frame = Instant::now();
    let mut write_failed = None;

    loop {
        if stop_requested() {
            break;
        }
        // Consome todos os quadros disponíveis, mantendo o mais recente.
        let mut got_frame = false;
        if let Some(frame) = pw.recv_frame_timeout(Duration::from_millis(4))
            && let Some(bgra) = valid_frame_to_bgra(&frame)
        {
            latest = bgra;
            got_frame = true;
        }
        while let Some(frame) = pw.try_recv_frame() {
            if let Some(bgra) = valid_frame_to_bgra(&frame) {
                latest = bgra;
                got_frame = true;
            }
        }

        let now = Instant::now();
        if now >= next_frame {
            if let Some(stdin) = encoder.stdin.as_mut()
                && let Err(err) = stdin.write_all(&latest)
            {
                write_failed = Some(err.to_string());
                break;
            }
            next_frame += frame_duration;
            if next_frame < now {
                next_frame = now + frame_duration;
            }
        } else if !got_frame {
            let remaining = next_frame.saturating_duration_since(now);
            std::thread::sleep(remaining.min(Duration::from_millis(4)));
        }
    }

    let _ = pw.shutdown();
    let finished = encoder.finish();
    match (write_failed, finished) {
        (Some(err), _) => {
            let _ = fs::remove_file(&path);
            Err(format!(
                "falha ao enviar quadros ao ffmpeg: {err}{}",
                log_tail()
            ))
        }
        (None, Err(err)) => {
            let _ = fs::remove_file(&path);
            Err(format!("{err}{}", log_tail()))
        }
        (None, Ok(())) => Ok(Some(path)),
    }
}

fn valid_frame_to_bgra(frame: &VideoFrame) -> Option<Vec<u8>> {
    if !frame.is_valid() {
        return None;
    }
    frame_to_bgra(frame).ok()
}

fn frame_to_bgra(frame: &VideoFrame) -> Result<Vec<u8>, String> {
    let width = frame.width;
    let height = frame.height;
    let pixels = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| "dimensões de quadro inválidas".to_string())?;
    let mut dst = vec![0u8; pixels * 4];
    let FrameBuffer::Memory(data) = &frame.buffer else {
        return Err("quadro DMA-BUF não pôde ser lido pela CPU".to_string());
    };
    if data.is_empty() {
        return Err("quadro vazio".to_string());
    }
    let dst_stride = width * 4;
    if matches!(frame.format, PixelFormat::BGRA | PixelFormat::BGRx)
        && frame.stride == dst_stride
        && data.len() >= dst.len()
    {
        let dst_len = dst.len();
        dst.copy_from_slice(&data[..dst_len]);
    } else {
        convert_format(
            data,
            &mut dst,
            frame.format,
            PixelFormat::BGRA,
            width,
            height,
            frame.stride,
            dst_stride,
        )
        .map_err(|err| format!("formato de quadro {:?} não suportado: {err}", frame.format))?;
    }
    if frame.is_bottom_up() {
        flip_rows_in_place(&mut dst, width as usize, height as usize);
    }
    Ok(dst)
}

fn flip_rows_in_place(buffer: &mut [u8], width: usize, height: usize) {
    let row = width * 4;
    if row == 0 || height < 2 || buffer.len() < row * height {
        return;
    }
    for y in 0..height / 2 {
        let top = y * row;
        let bottom = (height - 1 - y) * row;
        for i in 0..row {
            buffer.swap(top + i, bottom + i);
        }
    }
}

fn open_log_file() -> File {
    let path = log_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&path)
        .unwrap_or_else(|_| {
            OpenOptions::new()
                .write(true)
                .open("/dev/null")
                .expect("abrir /dev/null")
        })
}

fn log_tail() -> String {
    fs::read_to_string(log_path())
        .ok()
        .map(|text| {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                String::new()
            } else {
                let tail: Vec<&str> = trimmed.lines().rev().take(6).collect();
                format!(
                    "\nffmpeg: {}",
                    tail.into_iter().rev().collect::<Vec<_>>().join(" | ")
                )
            }
        })
        .unwrap_or_default()
}

struct Encoder {
    child: Child,
    stdin: Option<ChildStdin>,
}

impl Encoder {
    fn finish(mut self) -> Result<(), String> {
        // Fecha o stdin para o ffmpeg finalizar o WebM e aguarda o exit.
        drop(self.stdin.take());
        let status = self
            .child
            .wait()
            .map_err(|err| format!("falha ao aguardar ffmpeg: {err}"))?;
        if !status.success() {
            return Err(format!("ffmpeg encerrou com {status}"));
        }
        Ok(())
    }
}

fn start_ffmpeg(
    path: &Path,
    width: u32,
    height: u32,
    config: &RecordingConfig,
    log_file: File,
) -> Result<Encoder, String> {
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        "bgra".into(),
        "-s".into(),
        format!("{width}x{height}"),
        "-r".into(),
        config.fps.to_string(),
        "-i".into(),
        "pipe:0".into(),
    ];

    let audio = if config.audio {
        default_sink_monitor()
    } else {
        None
    };
    if let Some(monitor) = &audio {
        args.extend(["-f".into(), "pulse".into(), "-i".into(), monitor.clone()]);
    }

    args.extend([
        "-vf".into(),
        "pad=ceil(iw/2)*2:ceil(ih/2)*2,format=yuv420p".into(),
        "-c:v".into(),
        config.video_codec.ffmpeg_encoder().into(),
        "-b:v".into(),
        format!("{}k", config.video_bitrate_kbps.max(100)),
        "-crf".into(),
        config.quality.min(63).to_string(),
        "-deadline".into(),
        "realtime".into(),
        "-cpu-used".into(),
        "8".into(),
        "-g".into(),
        (config.fps.max(1) * 2).to_string(),
    ]);
    if matches!(config.video_codec, VideoCodec::Vp8) {
        args.extend([
            "-auto-alt-ref".into(),
            "0".into(),
            "-lag-in-frames".into(),
            "0".into(),
        ]);
    } else {
        args.extend(["-row-mt".into(), "1".into()]);
    }

    if audio.is_some() {
        let audio_encoder = match config.audio_codec {
            AudioCodec::Opus => "libopus",
            AudioCodec::Vorbis => "libvorbis",
        };
        args.extend([
            "-c:a".into(),
            audio_encoder.into(),
            "-b:a".into(),
            format!("{}k", config.audio_bitrate_kbps.max(16)),
            "-ar".into(),
            "48000".into(),
            "-ac".into(),
            "2".into(),
        ]);
    }
    args.extend([
        // Encerra também a entrada de áudio (que é infinita) quando o vídeo
        // em `pipe:0` recebe EOF ao fechar o stdin do ffmpeg.
        "-shortest".into(),
        "-f".into(),
        "webm".into(),
        path.to_string_lossy().into_owned(),
    ]);

    let mut command = Command::new("ffmpeg");
    command
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::from(log_file));
    let mut child = command.spawn().map_err(|err| match err.kind() {
        std::io::ErrorKind::NotFound => {
            "ffmpeg não encontrado — necessário para gravar WebM (VP8/VP9 + Opus/Vorbis)"
                .to_string()
        }
        _ => format!("falha ao executar ffmpeg: {err}"),
    })?;
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| "ffmpeg sem stdin disponível".to_string())?;
    Ok(Encoder {
        child,
        stdin: Some(stdin),
    })
}

/// Descobre o monitor do sink padrão para capturar o áudio do sistema.
fn default_sink_monitor() -> Option<String> {
    let output = Command::new("pactl")
        .args(["get-default-sink"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let sink = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if sink.is_empty() {
        None
    } else {
        Some(format!("{sink}.monitor"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_paths_live_under_runtime_dir() {
        let state = state_path();
        let stop = stop_path();
        assert!(state.ends_with("rde/recording.state"));
        assert!(stop.ends_with("rde/recording.stop"));
    }

    #[test]
    fn flip_rows_reverses_vertical_order() {
        let mut buffer = vec![
            1, 1, 1, 1, 2, 2, 2, 2, // linha 0
            3, 3, 3, 3, 4, 4, 4, 4, // linha 1
            5, 5, 5, 5, 6, 6, 6, 6, // linha 2
        ];
        flip_rows_in_place(&mut buffer, 2, 3);
        assert_eq!(&buffer[0..4], &[5, 5, 5, 5]);
        assert_eq!(&buffer[4..8], &[6, 6, 6, 6]);
        assert_eq!(&buffer[8..12], &[3, 3, 3, 3]);
        assert_eq!(&buffer[16..20], &[1, 1, 1, 1]);
    }

    #[test]
    fn bgra_frame_is_copied_tight() {
        let width = 2u32;
        let height = 2u32;
        let mut data = vec![0u8; (width * height * 4) as usize];
        for (index, byte) in data.iter_mut().enumerate() {
            *byte = (index % 251) as u8;
        }
        let frame = VideoFrame::with_data(
            1,
            width,
            height,
            width * 4,
            PixelFormat::BGRA,
            0,
            data.clone(),
        );
        let bgra = frame_to_bgra(&frame).unwrap();
        assert_eq!(bgra, data);
    }

    #[test]
    fn invalid_codec_mappings_are_correct() {
        assert_eq!(VideoCodec::Vp8.ffmpeg_encoder(), "libvpx");
        assert_eq!(VideoCodec::Vp9.ffmpeg_encoder(), "libvpx-vp9");
        assert_eq!(AudioCodec::Opus.ffmpeg_encoder(), "libopus");
        assert_eq!(AudioCodec::Vorbis.ffmpeg_encoder(), "libvorbis");
    }

    #[test]
    fn ffmpeg_webm_encoding_smoke() {
        // Valida que o ffmpeg do ambiente tem libvpx-vp9/libopus e cria um
        // WebM válido a partir do mesmo formato rawvideo usado no pipeline.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("smoke.webm");
        let config = RecordingConfig {
            fps: 10,
            audio: false,
            ..RecordingConfig::default()
        };
        let log = File::create(dir.path().join("ffmpeg.log")).unwrap();
        let mut encoder = match start_ffmpeg(&path, 64, 64, &config, log) {
            Ok(encoder) => encoder,
            Err(_) => return, // sem ffmpeg no ambiente de teste
        };
        for frame in 0..20u8 {
            let mut pixels = vec![0u8; 64 * 64 * 4];
            let (chunks, _) = pixels.as_chunks_mut::<4>();
            for pixel in chunks {
                pixel[0] = frame.wrapping_mul(10);
                pixel[3] = 255;
            }
            encoder.stdin.as_mut().unwrap().write_all(&pixels).unwrap();
            std::thread::sleep(Duration::from_millis(20));
        }
        encoder.finish().unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(&bytes[..4], b"\x1aE\xdf\xa3"); // EBML/WebM magic
        assert!(bytes.len() > 100);
    }

    #[test]
    fn ffmpeg_webm_audio_smoke_when_pulse_available() {
        if default_sink_monitor().is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audio.webm");
        let config = RecordingConfig {
            fps: 10,
            audio: true,
            ..RecordingConfig::default()
        };
        let log = File::create(dir.path().join("ffmpeg.log")).unwrap();
        let Ok(mut encoder) = start_ffmpeg(&path, 64, 64, &config, log) else {
            return;
        };
        let pixels = vec![0u8; 64 * 64 * 4];
        for _ in 0..10 {
            let Ok(()) = encoder
                .stdin
                .as_mut()
                .unwrap()
                .write_all(&pixels)
                .map_err(|_| ())
            else {
                // Sem servidor PulseAudio/PipeWire-Pulse ativo: ffmpeg sai ao
                // tentar abrir o monitor.
                let _ = encoder.finish();
                return;
            };
            std::thread::sleep(Duration::from_millis(30));
        }
        if encoder.finish().is_err() {
            return;
        }
        let bytes = fs::read(&path).unwrap();
        assert_eq!(&bytes[..4], b"\x1aE\xdf\xa3");
    }
}
