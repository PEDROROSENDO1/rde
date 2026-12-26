//! Daemon do papel de parede do RocketDesktop.
//!
//! Cria uma superfície layer-shell (`Background`) por monitor e desenha a
//! versão derivada do papel de parede no tamanho exato do monitor. Imagens
//! estáticas são pixels parados (sem redraw contínuo); GIF/AVIF animados e
//! vídeos WebM/MP4 são reproduzidos por um processo `ffmpeg` por saída, com os
//! quadros crus já redimensionados para a resolução da tela.
//!
//! O original nunca é lido diretamente para desenhar: `rde-platform::wallpaper`
//! gera/consulta o cache por resolução e o daemon recria o cache quando o
//! monitor muda de modo/resolução.

use std::{
    fs,
    io::Read,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use calloop::{
    EventLoop, LoopHandle,
    timer::{TimeoutAction, Timer},
};
use rde_core::{RdeConfig, WallpaperFit};
use rde_platform::wallpaper::{self, DerivedWallpaper};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_compositor, delegate_layer, delegate_output, delegate_registry, delegate_shm,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
    },
    shm::{Shm, ShmHandler, slot::SlotPool},
};
use wayland_client::{
    Connection, QueueHandle,
    globals::registry_queue_init,
    protocol::{wl_output, wl_shm, wl_surface},
};

struct FrameSlot {
    buffer: Vec<u8>,
    dirty: bool,
    ended: bool,
}

struct Animation {
    frame: Arc<Mutex<FrameSlot>>,
    child: Arc<Mutex<Child>>,
    stop: Arc<AtomicBool>,
    fps: f32,
    last_draw: Instant,
    width: u32,
    height: u32,
}

impl Drop for Animation {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

enum OutputMedia {
    Static {
        /// Pixels no formato wl_shm ARGB8888 (BGRA, pré-multiplicado).
        pixels: Vec<u8>,
        width: u32,
        height: u32,
    },
    Animated(Animation),
}

struct OutputEntry {
    output: wl_output::WlOutput,
    layer: LayerSurface,
    configured: bool,
    pool: Option<SlotPool>,
    pool_size: (u32, u32),
    media: Option<OutputMedia>,
}

struct State {
    registry_state: RegistryState,
    output_state: OutputState,
    compositor: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,
    loop_handle: LoopHandle<'static, State>,
    entries: Vec<OutputEntry>,
    source: PathBuf,
    fit: WallpaperFit,
    timer_armed: bool,
    exit: bool,
}

fn main() {
    use tracing_subscriber::EnvFilter;
    use tracing_subscriber::fmt::writer::MakeWriterExt as _;
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("rde_wallpaper=info,warn"));
    let writer = std::io::stderr.and(rde_core::file_log_writer);
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_ansi(false)
        .with_writer(writer)
        .try_init();

    if let Err(err) = run() {
        tracing::error!(%err, "rde-wallpaper encerrado com erro");
        eprintln!("rde-wallpaper: {err}");
        std::process::exit(1);
    }
}

fn pid_file() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|dir| !dir.is_empty())
        .map(|dir| PathBuf::from(dir).join("rde-wallpaper.pid"))
}

fn run() -> Result<(), String> {
    let config = RdeConfig::load();
    let Some(source) = config.wallpaper.source.clone() else {
        // Nada configurado: o papel de parede padrão do Pila/swaybg continua.
        return Ok(());
    };
    let fit = config.wallpaper.fit;
    let source = PathBuf::from(source);
    let connection = Connection::connect_to_env()
        .map_err(|err| format!("não foi possível conectar ao Wayland: {err}"))?;
    let (globals, mut event_queue) = registry_queue_init::<State>(&connection)
        .map_err(|err| format!("falha ao inicializar o registro Wayland: {err}"))?;
    let qh = event_queue.handle();

    let compositor = CompositorState::bind(&globals, &qh)
        .map_err(|err| format!("wl_compositor indisponível: {err}"))?;
    let layer_shell = LayerShell::bind(&globals, &qh)
        .map_err(|err| format!("wlr-layer-shell indisponível (Pila necessário): {err}"))?;
    let shm = Shm::bind(&globals, &qh).map_err(|err| format!("wl_shm indisponível: {err}"))?;

    let mut event_loop: EventLoop<'static, State> =
        EventLoop::try_new().map_err(|err| format!("falha ao criar o loop de eventos: {err}"))?;
    let loop_handle = event_loop.handle();

    let mut state = State {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        compositor,
        layer_shell,
        shm,
        loop_handle: loop_handle.clone(),
        entries: Vec::new(),
        source,
        fit,
        timer_armed: false,
        exit: false,
    };

    // Primeiro roundtrip: recebe os outputs e informações dos monitores.
    event_queue
        .roundtrip(&mut state)
        .map_err(|err| format!("falha no roundtrip inicial: {err}"))?;
    // Garante uma superfície por output (inclusive se `new_output` não foi
    // chamado para algum deles).
    let outputs: Vec<wl_output::WlOutput> = state.output_state.outputs().collect();
    for output in outputs {
        state.ensure_surface(&qh, &output);
    }
    // Segundo roundtrip: recebe os `configure` iniciais e desenha.
    event_queue
        .roundtrip(&mut state)
        .map_err(|err| format!("falha ao receber o configure inicial: {err}"))?;
    event_queue
        .roundtrip(&mut state)
        .map_err(|err| format!("falha ao configurar as superfícies: {err}"))?;

    let pid_path = pid_file();
    if let Some(path) = &pid_path {
        let _ = fs::write(path, format!("{}\n", std::process::id()));
    }

    calloop_wayland_source::WaylandSource::new(connection, event_queue)
        .insert(loop_handle.clone())
        .map_err(|err| format!("falha ao registrar o Wayland no loop: {err}"))?;

    while !state.exit {
        if let Err(err) = event_loop.dispatch(None, &mut state) {
            tracing::debug!(%err, "loop encerrado");
            break;
        }
    }

    if let Some(path) = &pid_path {
        let _ = fs::remove_file(path);
    }
    Ok(())
}

impl State {
    fn has_animation(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| matches!(entry.media, Some(OutputMedia::Animated(_))))
    }

    fn ensure_timer(&mut self) {
        if self.timer_armed || !self.has_animation() {
            return;
        }
        self.timer_armed = true;
        let timer = Timer::from_duration(Duration::from_millis(16));
        let result = self.loop_handle.insert_source(timer, |_, _, state| {
            state.draw_animations();
            if state.has_animation() {
                TimeoutAction::ToDuration(Duration::from_millis(16))
            } else {
                state.timer_armed = false;
                TimeoutAction::Drop
            }
        });
        if let Err(err) = result {
            tracing::warn!(%err, "não foi possível agendar o timer de animação");
            self.timer_armed = false;
        }
    }

    fn ensure_surface(&mut self, qh: &QueueHandle<Self>, output: &wl_output::WlOutput) {
        if self.entries.iter().any(|entry| entry.output == *output) {
            return;
        }
        let surface = self.compositor.create_surface(qh);
        let layer = self.layer_shell.create_layer_surface(
            qh,
            surface,
            Layer::Background,
            Some("rde-wallpaper"),
            Some(output),
        );
        layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.set_size(0, 0);
        layer.commit();
        self.entries.push(OutputEntry {
            output: output.clone(),
            layer,
            configured: false,
            pool: None,
            pool_size: (0, 0),
            media: None,
        });
    }

    fn entry_index_for_layer(&self, layer: &LayerSurface) -> Option<usize> {
        self.entries.iter().position(|entry| entry.layer == *layer)
    }

    fn scale_for_output(&self, output: &wl_output::WlOutput) -> u32 {
        self.output_state
            .info(output)
            .map(|info| u32::try_from(info.scale_factor).unwrap_or(1).max(1))
            .unwrap_or(1)
    }

    fn setup_entry(&mut self, index: usize, logical: (u32, u32)) {
        let output = self.entries[index].output.clone();
        let scale = self.scale_for_output(&output);
        let width = logical.0.saturating_mul(scale).max(1);
        let height = logical.1.saturating_mul(scale).max(1);
        let surface = self.entries[index].layer.wl_surface().clone();
        let _ = self.entries[index].layer.set_buffer_scale(scale);
        let _ = &surface;
        self.entries[index].configured = true;
        self.entries[index].media = None;

        match wallpaper::derive(&self.source, self.fit, width, height) {
            Ok(derived) => {
                if derived.animated {
                    match start_animation(&derived) {
                        Ok(animation) => {
                            self.entries[index].media = Some(OutputMedia::Animated(animation));
                            self.ensure_timer();
                        }
                        Err(err) => {
                            tracing::warn!(%err, "falha ao iniciar animação do papel de parede")
                        }
                    }
                } else {
                    match load_static(&derived) {
                        Ok((pixels, w, h)) => {
                            self.entries[index].media = Some(OutputMedia::Static {
                                pixels,
                                width: w,
                                height: h,
                            });
                            self.draw_static(index);
                        }
                        Err(err) => tracing::warn!(%err, "falha ao carregar papel de parede"),
                    }
                }
            }
            Err(err) => {
                tracing::warn!(%err, "falha ao preparar papel de parede para {width}x{height}")
            }
        }
    }

    fn draw_static(&mut self, index: usize) {
        let Some(OutputMedia::Static {
            pixels,
            width,
            height,
        }) = self.entries[index].media.as_ref()
        else {
            return;
        };
        let pixels = pixels.clone();
        let width = *width;
        let height = *height;
        draw_pixels(&mut self.entries[index], &self.shm, &pixels, width, height);
    }

    fn draw_animations(&mut self) {
        let now = Instant::now();
        for index in 0..self.entries.len() {
            let frame_bytes = match self.entries[index].media.as_ref() {
                Some(OutputMedia::Animated(animation)) => {
                    let interval = Duration::from_secs_f32(1.0 / animation.fps.max(1.0));
                    if now.duration_since(animation.last_draw) < interval {
                        continue;
                    }
                    let frame = animation.frame.lock().ok();
                    let Some(mut slot) = frame else { continue };
                    if !slot.dirty {
                        continue;
                    }
                    slot.dirty = false;
                    if slot.ended {
                        continue;
                    }
                    let pixels = std::mem::take(&mut slot.buffer);
                    (pixels, animation.width, animation.height)
                }
                _ => continue,
            };
            let (pixels, width, height) = frame_bytes;
            draw_pixels(&mut self.entries[index], &self.shm, &pixels, width, height);
            if let Some(OutputMedia::Animated(animation)) = self.entries[index].media.as_mut() {
                animation.last_draw = now;
                if let Ok(mut slot) = animation.frame.lock() {
                    // Devolve o buffer antigo para o leitor reutilizar.
                    let mut old = pixels;
                    std::mem::swap(&mut slot.buffer, &mut old);
                }
            }
        }
    }
}

/// Copia os pixels BGRA já no tamanho do buffer para um `wl_buffer` novo e
/// apresenta na superfície.
fn draw_pixels(entry: &mut OutputEntry, shm: &Shm, pixels: &[u8], width: u32, height: u32) {
    if width == 0 || height == 0 {
        return;
    }
    let expected = width as usize * height as usize * 4;
    if pixels.len() < expected {
        return;
    }
    if entry.pool_size != (width, height) || entry.pool.is_none() {
        entry.pool = SlotPool::new(expected, shm).ok();
        entry.pool_size = (width, height);
    }
    let Some(pool) = entry.pool.as_mut() else {
        return;
    };
    let stride = width as i32 * 4;
    let Ok((buffer, canvas)) = pool.create_buffer(
        width as i32,
        height as i32,
        stride,
        wl_shm::Format::Argb8888,
    ) else {
        return;
    };
    canvas[..expected].copy_from_slice(&pixels[..expected]);
    let surface = entry.layer.wl_surface();
    surface.damage_buffer(0, 0, width as i32, height as i32);
    if buffer.attach_to(surface).is_ok() {
        entry.layer.commit();
    }
}

fn load_static(derived: &DerivedWallpaper) -> Result<(Vec<u8>, u32, u32), String> {
    let image = image::open(&derived.path)
        .map_err(|err| format!("falha ao abrir {}: {err}", derived.path.display()))?
        .to_rgba8();
    let (width, height) = image.dimensions();
    let rgba = image.into_raw();
    let mut bgra = vec![0u8; rgba.len()];
    let (rgba_pixels, _) = rgba.as_chunks::<4>();
    let (bgra_pixels, _) = bgra.as_chunks_mut::<4>();
    for (src, dst) in rgba_pixels.iter().zip(bgra_pixels.iter_mut()) {
        let alpha = u32::from(src[3]);
        // ARGB8888 no wl_shm é pré-multiplicado em little-endian (BGRA).
        dst[0] = ((u32::from(src[2]) * alpha) / 255) as u8;
        dst[1] = ((u32::from(src[1]) * alpha) / 255) as u8;
        dst[2] = ((u32::from(src[0]) * alpha) / 255) as u8;
        dst[3] = src[3];
    }
    Ok((bgra, width, height))
}

fn start_animation(derived: &DerivedWallpaper) -> Result<Animation, String> {
    let width = derived.width;
    let height = derived.height;
    let frame_bytes = width as usize * height as usize * 4;
    let mut child = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-re",
            "-stream_loop",
            "-1",
            "-i",
        ])
        .arg(&derived.path)
        .args(["-an", "-f", "rawvideo", "-pix_fmt", "bgra", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("falha ao iniciar ffmpeg: {err}"))?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| "ffmpeg sem stdout".to_string())?;
    let frame = Arc::new(Mutex::new(FrameSlot {
        buffer: vec![0u8; frame_bytes],
        dirty: false,
        ended: false,
    }));
    let stop = Arc::new(AtomicBool::new(false));
    let child = Arc::new(Mutex::new(child));
    let frame_thread = Arc::clone(&frame);
    let stop_thread = Arc::clone(&stop);
    let mut scratch = vec![0u8; frame_bytes];
    std::thread::spawn(move || {
        while !stop_thread.load(Ordering::Relaxed) {
            if stdout.read_exact(&mut scratch).is_err() {
                break;
            }
            if let Ok(mut slot) = frame_thread.lock() {
                std::mem::swap(&mut slot.buffer, &mut scratch);
                slot.dirty = true;
            }
        }
        if let Ok(mut slot) = frame_thread.lock() {
            slot.ended = true;
        }
    });
    Ok(Animation {
        frame,
        child,
        stop,
        fps: derived.fps.max(1.0),
        last_draw: Instant::now() - Duration::from_secs(1),
        width,
        height,
    })
}

impl CompositorHandler for State {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: i32,
    ) {
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for State {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(&mut self, _: &Connection, qh: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.ensure_surface(qh, &output);
    }

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {
        // Mudanças de modo/resolução chegam como um novo `configure` na
        // superfície layer-shell; nada a fazer aqui.
    }

    fn output_destroyed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        self.entries.retain(|entry| entry.output != output);
    }
}

impl LayerShellHandler for State {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        if let Some(index) = self.entry_index_for_layer(layer) {
            self.entries.remove(index);
        }
        if self.entries.is_empty() {
            self.exit = true;
        }
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        let Some(index) = self.entry_index_for_layer(layer) else {
            return;
        };
        let mut logical = configure.new_size;
        if logical.0 == 0 || logical.1 == 0 {
            let output = self.entries[index].output.clone();
            if let Some(info) = self.output_state.info(&output) {
                let scale = u32::try_from(info.scale_factor).unwrap_or(1).max(1);
                if let Some((width, height)) = info.logical_size {
                    logical = (
                        u32::try_from(width).unwrap_or(0).max(1),
                        u32::try_from(height).unwrap_or(0).max(1),
                    );
                } else if let Some(mode) = info.modes.iter().find(|mode| mode.current) {
                    logical = (
                        (mode.dimensions.0 as u32 / scale).max(1),
                        (mode.dimensions.1 as u32 / scale).max(1),
                    );
                }
            }
        }
        if logical.0 == 0 || logical.1 == 0 {
            logical = (640, 360);
        }
        self.setup_entry(index, logical);
    }
}

impl ShmHandler for State {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for State {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }

    registry_handlers!(OutputState);
}

delegate_compositor!(State);
delegate_output!(State);
delegate_shm!(State);
delegate_layer!(State);
delegate_registry!(State);
