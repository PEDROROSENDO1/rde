//! Bloqueador de sessão nativo (`rde-lock`) sobre `ext-session-lock-v1`.
//!
//! Mantém os aplicativos abertos: o Pila apenas cobre as telas com as
//! superfícies de bloqueio e entrega teclado/ponteiro exclusivamente a este
//! cliente. Ao autenticar a senha do usuário atual via PAM, a trava é liberada
//! e a sessão volta exatamente ao estado anterior.

use crate::render::{self, RenderModel};
use crate::auth;
use calloop::channel::{self, Sender as ChannelSender};
use calloop::timer::{TimeoutAction, Timer};
use calloop::{EventLoop, LoopHandle};
use calloop_wayland_source::WaylandSource;
use chrono::Local;
use rde_core::{GreeterConfig, ThemeMode, ThemeTokens};
use rde_platform::lock::LockStateGuard;
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::registry_handlers;
use smithay_client_toolkit::seat::keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers};
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind, PointerHandler};
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::session_lock::{
    SessionLock, SessionLockHandler, SessionLockState, SessionLockSurface,
    SessionLockSurfaceConfigure,
};
use smithay_client_toolkit::shm::slot::{Buffer as SlotBuffer, SlotPool};
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{
    delegate_compositor, delegate_keyboard, delegate_output, delegate_pointer, delegate_registry,
    delegate_seat, delegate_session_lock, delegate_shm,
};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tiny_skia::{Pixmap, PixmapMut};
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::{
    wl_buffer, wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{Connection, Proxy, QueueHandle};
use zeroize::Zeroizing;

const BTN_LEFT: u32 = 0x110;

struct LockSurfaceEntry {
    lock_surface: SessionLockSurface,
    output: wl_output::WlOutput,
    logical_size: (u32, u32),
    scale: i32,
    /// Fundo estático já composto (imagem + escurecimento ou cor sólida).
    base: Option<Pixmap>,
    base_has_bg: bool,
    pool: Option<SlotPool>,
    pool_size: (u32, u32),
    /// Último buffer `wl_shm` anexado; é reutilizado para atualizações sujas.
    buffer: Option<SlotBuffer>,
    /// Cena RGBA persistente apenas no fallback ARGB8888 (compositores sem
    /// formato RGBA direto).
    scene: Option<Pixmap>,
    configured: bool,
}

struct AuthDone(Result<(), String>);

pub struct LockApp {
    loop_handle: LoopHandle<'static, Self>,
    conn: Connection,
    registry_state: RegistryState,
    output_state: OutputState,
    compositor_state: CompositorState,
    shm: Shm,
    seat_state: SeatState,
    session_lock_state: SessionLockState,
    session_lock: Option<SessionLock>,
    surfaces: Vec<LockSurfaceEntry>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    auth_tx: ChannelSender<AuthDone>,
    config: GreeterConfig,
    tokens: ThemeTokens,
    background_source: Option<PathBuf>,
    renderer: render::Renderer,
    shm_format: wl_shm::Format,
    /// O compositor aceita `Abgr8888`/`Xbgr8888` (RGBA direto no `wl_shm`,
    /// sem cópia nem troca de canais)?
    direct_rgba: bool,
    username: String,
    display_name: String,
    password: Zeroizing<String>,
    authenticating: bool,
    status: Option<String>,
    status_is_error: bool,
    hover_button: bool,
    modifiers: Modifiers,
    now: chrono::DateTime<Local>,
    exit: bool,
    lock_guard: Option<LockStateGuard>,
}

fn truncate_chars(value: &str, max: usize) -> String {
    let trimmed = value.trim();
    if trimmed.chars().count() <= max {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn current_user() -> (String, String) {
    // SAFETY: getuid não recebe ponteiros e é sempre seguro.
    let uid = unsafe { libc::getuid() };
    if let Some(user) = rde_platform::list_human_users()
        .into_iter()
        .find(|user| user.uid == uid)
    {
        return (user.username, user.display_name);
    }
    let username = std::env::var("USER")
        .ok()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| uid.to_string());
    (username.clone(), username)
}

pub fn run() -> Result<(), String> {
    if let Some(pid) = rde_platform::lock::active_lock_pid() {
        return Err(format!("a sessão já está bloqueada (rde-lock pid {pid})"));
    }
    let lock_guard = LockStateGuard::acquire()?;

    let config = GreeterConfig::load_for_greeter();
    let mut tokens = match config.theme_mode {
        ThemeMode::Dark => ThemeTokens::rde_dark(),
        ThemeMode::Light => ThemeTokens::rde_light(),
    };
    tokens.normalize();
    let background_source = config
        .background_image
        .as_deref()
        .map(Path::new)
        .filter(|path| path.is_file())
        .map(Path::to_path_buf);

    let (username, display_name) = current_user();
    let display_name = truncate_chars(&display_name, 28);

    let connection = Connection::connect_to_env()
        .map_err(|err| format!("não foi possível conectar ao Wayland: {err}"))?;
    let (globals, mut event_queue) = registry_queue_init::<LockApp>(&connection)
        .map_err(|err| format!("falha ao inicializar o registro Wayland: {err}"))?;
    let qh = event_queue.handle();
    let compositor_state = CompositorState::bind(&globals, &qh)
        .map_err(|err| format!("wl_compositor indisponível: {err}"))?;
    let output_state = OutputState::new(&globals, &qh);
    let registry_state = RegistryState::new(&globals);
    let shm = Shm::bind(&globals, &qh).map_err(|err| format!("wl_shm indisponível: {err}"))?;
    let seat_state = SeatState::new(&globals, &qh);
    let session_lock_state = SessionLockState::new(&globals, &qh);

    let mut event_loop: EventLoop<'static, LockApp> = EventLoop::try_new()
        .map_err(|err| format!("falha ao criar o loop de eventos: {err}"))?;
    let loop_handle = event_loop.handle();
    let (auth_tx, auth_channel) = channel::channel::<AuthDone>();

    let mut app = LockApp {
        loop_handle,
        conn: connection.clone(),
        registry_state,
        output_state,
        compositor_state,
        shm,
        seat_state,
        session_lock_state,
        session_lock: None,
        surfaces: Vec::new(),
        keyboard: None,
        pointer: None,
        auth_tx,
        config,
        tokens,
        background_source,
        renderer: render::Renderer::new(),
        shm_format: wl_shm::Format::Argb8888,
        direct_rgba: false,
        username,
        display_name,
        password: Zeroizing::new(String::new()),
        authenticating: false,
        status: None,
        status_is_error: false,
        hover_button: false,
        modifiers: Modifiers::default(),
        now: Local::now(),
        exit: false,
        lock_guard: Some(lock_guard),
    };

    // Popula outputs e seats antes de pedir a trava. Aproveita o roundtrip
    // para descobrir se o compositor aceita RGBA direto no `wl_shm`.
    event_queue
        .roundtrip(&mut app)
        .map_err(|err| format!("falha no roundtrip inicial: {err}"))?;
    let (shm_format, direct_rgba) = select_shm_format(app.shm.formats());
    app.shm_format = shm_format;
    app.direct_rgba = direct_rgba;
    tracing::debug!(?shm_format, direct_rgba, "formato de buffer do bloqueador");

    let lock = app
        .session_lock_state
        .lock(&qh)
        .map_err(|err| format!("o compositor não oferece ext-session-lock: {err}"))?;
    app.session_lock = Some(lock);

    let outputs: Vec<wl_output::WlOutput> = app.output_state.outputs().collect();
    for output in outputs {
        app.create_lock_surface(&qh, &output);
    }

    let loop_handle = app.loop_handle.clone();
    loop_handle
        .insert_source(auth_channel, |event, _, app: &mut LockApp| {
            if let channel::Event::Msg(done) = event {
                app.auth_finished(done);
            }
        })
        .map_err(|err| format!("falha ao registrar o canal de autenticação: {err}"))?;

    let _ = WaylandSource::new(connection.clone(), event_queue)
        .insert(loop_handle.clone())
        .map_err(|err| format!("falha ao registrar o Wayland no loop: {err}"))?;

    let timer = Timer::from_duration(Duration::from_secs(1));
    let _ = loop_handle.insert_source(timer, |_, _, app: &mut LockApp| {
        let now = Local::now();
        let changed = render::time_text(now) != render::time_text(app.now);
        app.now = now;
        if changed && app.config.show_clock {
            app.redraw_all(render::Dirty::CLOCK);
        }
        TimeoutAction::ToDuration(Duration::from_secs(1))
    });
    let _ = connection.flush();

    while !app.exit {
        if let Err(err) = event_loop.dispatch(Some(Duration::from_millis(250)), &mut app) {
            tracing::debug!(%err, "loop do rde-lock encerrado");
            break;
        }
    }

    if let Some(lock) = app.session_lock.take() {
        lock.unlock();
        let _ = connection.roundtrip();
    }
    app.lock_guard.take();
    tracing::info!("rde-lock encerrado");
    Ok(())
}

impl LockApp {
    fn create_lock_surface(&mut self, qh: &QueueHandle<Self>, output: &wl_output::WlOutput) {
        if self
            .surfaces
            .iter()
            .any(|entry| entry.output.id() == output.id())
        {
            return;
        }
        let Some(lock) = self.session_lock.as_ref() else {
            return;
        };
        let surface = self.compositor_state.create_surface(qh);
        let lock_surface = lock.create_lock_surface(surface, output, qh);
        let scale = self
            .output_state
            .info(output)
            .map(|info| info.scale_factor.max(1))
            .unwrap_or(1);
        self.surfaces.push(LockSurfaceEntry {
            lock_surface,
            output: output.clone(),
            logical_size: (0, 0),
            scale,
            base: None,
            base_has_bg: false,
            pool: None,
            pool_size: (0, 0),
            buffer: None,
            scene: None,
            configured: false,
        });
    }

    fn surface_index(&self, surface: &wl_surface::WlSurface) -> Option<usize> {
        self.surfaces
            .iter()
            .position(|entry| entry.lock_surface.wl_surface() == surface)
    }

    fn render_model(&self, has_background: bool) -> RenderModel {
        let now = self.now;
        RenderModel {
            username: self.username.clone(),
            display_name: self.display_name.clone(),
            password_len: self.password.chars().count(),
            authenticating: self.authenticating,
            status: self.status.clone(),
            status_is_error: self.status_is_error,
            hover_button: self.hover_button,
            time: render::time_text(now),
            date: render::date_text_pt(now),
            show_clock: self.config.show_clock,
            input_radius: self.config.input_radius,
            has_background,
            family: render::family_name(&self.tokens),
        }
    }

    fn redraw_all(&mut self, dirty: render::Dirty) {
        for index in 0..self.surfaces.len() {
            self.draw_surface(index, dirty);
        }
    }

    fn draw_surface(&mut self, index: usize, dirty: render::Dirty) {
        if index >= self.surfaces.len() || !self.surfaces[index].configured {
            return;
        }
        let (logical_w, logical_h) = self.surfaces[index].logical_size;
        if logical_w == 0 || logical_h == 0 {
            return;
        }
        let scale_int = self.surfaces[index].scale.max(1) as u32;
        let scale = scale_int as f32;
        let phys_w = logical_w.saturating_mul(scale_int).max(1);
        let phys_h = logical_h.saturating_mul(scale_int).max(1);
        let expected = phys_w as usize * phys_h as usize * 4;
        let mut dirty = dirty;

        let need_base = self.surfaces[index]
            .base
            .as_ref()
            .is_none_or(|base| base.width() != phys_w || base.height() != phys_h);
        if need_base {
            let (base, has_bg) = render::build_base(
                &self.tokens,
                self.background_source.as_deref(),
                self.config.background_dim,
                phys_w,
                phys_h,
            );
            let entry = &mut self.surfaces[index];
            entry.base = Some(base);
            entry.base_has_bg = has_bg;
            entry.buffer = None;
            entry.scene = None;
            dirty = render::Dirty::FULL;
        }

        let pool_reset = {
            let entry = &self.surfaces[index];
            entry.pool_size != (phys_w, phys_h) || entry.pool.is_none()
        };
        if pool_reset {
            let entry = &mut self.surfaces[index];
            entry.pool = SlotPool::new(expected, &self.shm).ok();
            entry.pool_size = (phys_w, phys_h);
            entry.buffer = None;
            entry.scene = None;
            dirty = render::Dirty::FULL;
        }

        if !self.direct_rgba {
            let scene_reset = self.surfaces[index]
                .scene
                .as_ref()
                .is_none_or(|scene| scene.width() != phys_w || scene.height() != phys_h);
            if scene_reset {
                let Some(base) = self.surfaces[index].base.clone() else {
                    return;
                };
                let entry = &mut self.surfaces[index];
                entry.scene = Some(base);
                entry.buffer = None;
                dirty = render::Dirty::FULL;
            }
        }

        let has_bg = self.surfaces[index].base_has_bg;
        let model = self.render_model(has_bg);
        let direct_rgba = self.direct_rgba;
        let shm_format = self.shm_format;
        let LockApp {
            surfaces,
            renderer,
            tokens,
            ..
        } = self;
        let entry = &mut surfaces[index];
        let LockSurfaceEntry {
            lock_surface,
            pool,
            buffer,
            scene,
            base,
            ..
        } = entry;
        let (Some(pool), Some(base)) = (pool.as_mut(), base.as_ref()) else {
            return;
        };
        let surface = lock_surface.wl_surface();
        let existing = buffer.take();
        let new_buffer = paint_buffer(
            surface,
            pool,
            existing,
            scene,
            direct_rgba,
            shm_format,
            renderer,
            tokens,
            &model,
            base,
            phys_w,
            phys_h,
            scale,
            dirty,
        );
        *buffer = new_buffer;
    }

    fn clear_error(&mut self) -> bool {
        if self.status_is_error {
            self.status = None;
            self.status_is_error = false;
            true
        } else {
            false
        }
    }

    fn submit(&mut self) {
        if self.authenticating {
            return;
        }
        if self.password.is_empty() {
            self.status = Some("Digite sua senha.".to_string());
            self.status_is_error = true;
            self.redraw_all(render::Dirty::STATUS);
            return;
        }
        let password = std::mem::replace(&mut self.password, Zeroizing::new(String::new()));
        let username = self.username.clone();
        let tx = self.auth_tx.clone();
        self.authenticating = true;
        self.status = None;
        self.status_is_error = false;
        self.redraw_all(
            render::Dirty::INPUT
                .union(render::Dirty::BUTTON)
                .union(render::Dirty::STATUS),
        );
        let spawned = std::thread::Builder::new()
            .name("rde-lock-auth".to_string())
            .spawn(move || {
                let result = auth::authenticate(&username, password.as_str());
                let _ = tx.send(AuthDone(result));
            });
        if let Err(err) = spawned {
            tracing::warn!(%err, "não foi possível iniciar a autenticação");
            self.authenticating = false;
            self.status = Some("Não foi possível iniciar a autenticação.".to_string());
            self.status_is_error = true;
            self.password.clear();
            self.redraw_all(
                render::Dirty::INPUT
                    .union(render::Dirty::BUTTON)
                    .union(render::Dirty::STATUS),
            );
        }
    }

    fn auth_finished(&mut self, done: AuthDone) {
        match done.0 {
            Ok(()) => {
                tracing::info!("autenticação concluída; desbloqueando sessão");
                self.authenticating = false;
                self.password.clear();
                self.lock_guard.take();
                self.exit = true;
                if let Some(lock) = self.session_lock.take() {
                    lock.unlock();
                    let _ = self.conn.roundtrip();
                }
            }
            Err(message) => {
                tracing::info!(%message, "autenticação recusada");
                self.authenticating = false;
                self.password.clear();
                self.status = Some(message);
                self.status_is_error = true;
                self.redraw_all(
                    render::Dirty::INPUT
                        .union(render::Dirty::BUTTON)
                        .union(render::Dirty::STATUS),
                );
            }
        }
    }

    fn handle_key(&mut self, event: KeyEvent) {
        if self.authenticating {
            return;
        }
        let sym = event.keysym;
        if sym == Keysym::Return || sym == Keysym::KP_Enter {
            self.submit();
            return;
        }
        if sym == Keysym::BackSpace {
            if self.password.pop().is_some() {
                let mut dirty = render::Dirty::INPUT;
                if self.clear_error() {
                    dirty = dirty.union(render::Dirty::STATUS);
                }
                self.redraw_all(dirty);
            }
            return;
        }
        if sym == Keysym::Escape {
            if !self.password.is_empty() {
                self.password.clear();
                let mut dirty = render::Dirty::INPUT;
                if self.clear_error() {
                    dirty = dirty.union(render::Dirty::STATUS);
                }
                self.redraw_all(dirty);
            } else if self.status.is_some() {
                self.clear_error();
                self.status = None;
                self.redraw_all(render::Dirty::STATUS);
            }
            return;
        }
        if self.modifiers.ctrl || self.modifiers.logo {
            if sym == Keysym::u || sym == Keysym::U {
                let changed = !self.password.is_empty();
                self.password.clear();
                let cleared = self.clear_error();
                if changed || cleared {
                    let mut dirty = render::Dirty::INPUT;
                    if cleared {
                        dirty = dirty.union(render::Dirty::STATUS);
                    }
                    self.redraw_all(dirty);
                }
            }
            return;
        }
        if let Some(text) = event.utf8.as_deref() {
            let mut changed = false;
            for ch in text.chars() {
                if ch.is_control() {
                    continue;
                }
                self.password.push(ch);
                changed = true;
            }
            if changed {
                let mut dirty = render::Dirty::INPUT;
                if self.clear_error() {
                    dirty = dirty.union(render::Dirty::STATUS);
                }
                self.redraw_all(dirty);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_buffer(
    surface: &wl_surface::WlSurface,
    pool: &mut SlotPool,
    existing: Option<SlotBuffer>,
    scene: &mut Option<Pixmap>,
    direct_rgba: bool,
    format: wl_shm::Format,
    renderer: &mut render::Renderer,
    tokens: &ThemeTokens,
    model: &RenderModel,
    base: &Pixmap,
    phys_w: u32,
    phys_h: u32,
    scale: f32,
    dirty: render::Dirty,
) -> Option<SlotBuffer> {
    let stride = phys_w as i32 * 4;

    if let Some(buffer) = existing {
        if direct_rgba {
            if buffer.canvas(pool).is_some() {
                let rect = {
                    let canvas = buffer.canvas(pool).expect("canvas livre");
                    render_direct(
                        renderer, tokens, model, base, canvas, phys_w, phys_h, scale, dirty,
                    )
                };
                if let Some(rect) = rect {
                    attach_commit(&buffer, surface, rect, phys_w, phys_h);
                }
                return Some(buffer);
            }
        } else if buffer.canvas(pool).is_some() {
            let rect = {
                let Some(scene_pixmap) = scene.as_mut() else {
                    return Some(buffer);
                };
                let Some(mut target) =
                    PixmapMut::from_bytes(scene_pixmap.data_mut(), phys_w, phys_h)
                else {
                    return Some(buffer);
                };
                renderer.render_region(
                    tokens, model, base, &mut target, phys_w, phys_h, scale, dirty,
                )
            };
            if let Some(rect) = rect {
                let Some(scene_ref) = scene.as_ref() else {
                    return Some(buffer);
                };
                if let Some(canvas) = buffer.canvas(pool) {
                    copy_scene_to_argb(scene_ref, canvas, phys_w, rect);
                }
                attach_commit(&buffer, surface, rect, phys_w, phys_h);
            }
            return Some(buffer);
        }
        // Buffer ainda está sendo lido pelo compositor: o descarte agenda a
        // destruição no release e um novo buffer é criado abaixo.
    }

    let (new_buffer, canvas) =
        pool.create_buffer(phys_w as i32, phys_h as i32, stride, format)
            .ok()?;
    if direct_rgba {
        let rect = render_direct(
            renderer,
            tokens,
            model,
            base,
            canvas,
            phys_w,
            phys_h,
            scale,
            render::Dirty::FULL,
        );
        if let Some(rect) = rect {
            attach_commit(&new_buffer, surface, rect, phys_w, phys_h);
        }
    } else {
        let rect = {
            let Some(scene_pixmap) = scene.as_mut() else {
                return Some(new_buffer);
            };
            let Some(mut target) =
                PixmapMut::from_bytes(scene_pixmap.data_mut(), phys_w, phys_h)
            else {
                return Some(new_buffer);
            };
            renderer.render_region(
                tokens,
                model,
                base,
                &mut target,
                phys_w,
                phys_h,
                scale,
                render::Dirty::FULL,
            )
        };
        if let Some(rect) = rect {
            let Some(scene_ref) = scene.as_ref() else {
                return Some(new_buffer);
            };
            copy_scene_to_argb(scene_ref, canvas, phys_w, rect);
            attach_commit(&new_buffer, surface, rect, phys_w, phys_h);
        }
    }
    Some(new_buffer)
}

#[allow(clippy::too_many_arguments)]
fn render_direct(
    renderer: &mut render::Renderer,
    tokens: &ThemeTokens,
    model: &RenderModel,
    base: &Pixmap,
    canvas: &mut [u8],
    phys_w: u32,
    phys_h: u32,
    scale: f32,
    dirty: render::Dirty,
) -> Option<render::RectPx> {
    let mut target = PixmapMut::from_bytes(canvas, phys_w, phys_h)?;
    renderer.render_region(tokens, model, base, &mut target, phys_w, phys_h, scale, dirty)
}

fn copy_scene_to_argb(scene: &Pixmap, canvas: &mut [u8], width: u32, rect: render::RectPx) {
    let stride = width as usize * 4;
    let src = scene.data();
    let start_x = rect.x0 as usize * 4;
    let end_x = rect.x1 as usize * 4;
    for y in rect.y0 as usize..rect.y1 as usize {
        let row = y * stride;
        let start = row + start_x;
        let end = row + end_x;
        if end > canvas.len() || end > src.len() {
            continue;
        }
        let src_row = &src[start..end];
        let dst_row = &mut canvas[start..end];
        for (dst, pixel) in dst_row
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(src_row.as_chunks::<4>().0)
        {
            dst[0] = pixel[2];
            dst[1] = pixel[1];
            dst[2] = pixel[0];
            dst[3] = pixel[3];
        }
    }
}

fn attach_commit(
    buffer: &SlotBuffer,
    surface: &wl_surface::WlSurface,
    rect: render::RectPx,
    phys_w: u32,
    phys_h: u32,
) {
    if buffer.attach_to(surface).is_err() {
        return;
    }
    if rect.x0 == 0 && rect.y0 == 0 && rect.x1 == phys_w as i32 && rect.y1 == phys_h as i32 {
        surface.damage_buffer(0, 0, phys_w as i32, phys_h as i32);
    } else {
        surface.damage_buffer(rect.x0, rect.y0, rect.width(), rect.height());
    }
    surface.commit();
}

/// Escolhe o formato `wl_shm` mais rápido que o compositor oferece. Formatos
/// `*bgr8888` têm os bytes R,G,B (com alpha ou padding) na mesma ordem do
/// `tiny-skia`, permitindo desenhar direto no buffer compartilhado.
fn select_shm_format(formats: &[wl_shm::Format]) -> (wl_shm::Format, bool) {
    if formats.contains(&wl_shm::Format::Abgr8888) {
        (wl_shm::Format::Abgr8888, true)
    } else if formats.contains(&wl_shm::Format::Xbgr8888) {
        (wl_shm::Format::Xbgr8888, true)
    } else {
        (wl_shm::Format::Argb8888, false)
    }
}

impl CompositorHandler for LockApp {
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

impl OutputHandler for LockApp {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        if self.session_lock.is_some() {
            self.create_lock_surface(qh, &output);
            let _ = self.conn.flush();
        }
    }

    fn update_output(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        let Some(index) = self
            .surfaces
            .iter()
            .position(|entry| entry.output.id() == output.id())
        else {
            return;
        };
        let new_scale = self
            .output_state
            .info(&output)
            .map(|info| info.scale_factor.max(1))
            .unwrap_or(1);
        if self.surfaces[index].scale != new_scale {
            let entry = &mut self.surfaces[index];
            entry.scale = new_scale;
            entry.pool = None;
            entry.pool_size = (0, 0);
            entry.base = None;
            entry.base_has_bg = false;
            entry.buffer = None;
            entry.scene = None;
            entry.lock_surface.wl_surface().set_buffer_scale(new_scale);
            self.draw_surface(index, render::Dirty::FULL);
        }
    }

    fn output_destroyed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        let output_id = output.id();
        self.surfaces.retain(|entry| entry.output.id() != output_id);
    }
}

impl SeatHandler for LockApp {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}

    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard
            && self.keyboard.is_none()
            && let Ok(keyboard) = self.seat_state.get_keyboard(qh, &seat, None)
        {
            self.keyboard = Some(keyboard);
        }
        if capability == Capability::Pointer
            && self.pointer.is_none()
            && let Ok(pointer) = self.seat_state.get_pointer(qh, &seat)
        {
            self.pointer = Some(pointer);
        }
    }

    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard
            && let Some(keyboard) = self.keyboard.take()
        {
            keyboard.release();
        }
        if capability == Capability::Pointer
            && let Some(pointer) = self.pointer.take()
        {
            pointer.release();
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl KeyboardHandler for LockApp {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
    ) {
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.handle_key(event);
    }

    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.handle_key(event);
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: KeyEvent,
    ) {
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        modifiers: Modifiers,
        _: RawModifiers,
        _: u32,
    ) {
        self.modifiers = modifiers;
    }
}

impl PointerHandler for LockApp {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            let Some(index) = self.surface_index(&event.surface) else {
                continue;
            };
            let (width, height) = self.surfaces[index].logical_size;
            if width == 0 || height == 0 {
                continue;
            }
            let has_bg = self.surfaces[index].base_has_bg;
            let model = self.render_model(has_bg);
            let geometry = render::layout(&model, width as f32, height as f32);
            let inside = geometry
                .button
                .contains(event.position.0 as f32, event.position.1 as f32);
            match event.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    if inside != self.hover_button {
                        self.hover_button = inside;
                        self.redraw_all(render::Dirty::BUTTON);
                    }
                }
                PointerEventKind::Leave { .. } => {
                    if self.hover_button {
                        self.hover_button = false;
                        self.redraw_all(render::Dirty::BUTTON);
                    }
                }
                PointerEventKind::Press { button, .. } if button == BTN_LEFT && inside => {
                    self.submit();
                }
                _ => {}
            }
        }
    }
}

impl SessionLockHandler for LockApp {
    fn locked(&mut self, _: &Connection, _: &QueueHandle<Self>, _: SessionLock) {
        tracing::info!("sessão bloqueada (ext-session-lock confirmado pelo compositor)");
    }

    fn finished(&mut self, _: &Connection, _: &QueueHandle<Self>, _: SessionLock) {
        tracing::warn!("bloqueio recusado ou encerrado pelo compositor");
        self.exit = true;
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: SessionLockSurface,
        configure: SessionLockSurfaceConfigure,
        _: u32,
    ) {
        let Some(index) = self
            .surfaces
            .iter()
            .position(|entry| entry.lock_surface.wl_surface() == surface.wl_surface())
        else {
            return;
        };
        let (width, height) = configure.new_size;
        let width = width.max(1);
        let height = height.max(1);
        let scale = self.output_state.info(&self.surfaces[index].output)
            .map(|info| info.scale_factor.max(1))
            .unwrap_or(1);
        let entry = &mut self.surfaces[index];
        let size_changed = entry.logical_size != (width, height) || entry.scale != scale;
        entry.logical_size = (width, height);
        entry.scale = scale;
        entry.configured = true;
        entry.lock_surface.wl_surface().set_buffer_scale(scale);
        if size_changed {
            entry.pool = None;
            entry.pool_size = (0, 0);
            entry.base = None;
            entry.base_has_bg = false;
            entry.buffer = None;
            entry.scene = None;
        }
        self.draw_surface(index, render::Dirty::FULL);
    }
}

impl ShmHandler for LockApp {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for LockApp {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }

    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(LockApp);
delegate_output!(LockApp);
delegate_seat!(LockApp);
delegate_keyboard!(LockApp);
delegate_pointer!(LockApp);
delegate_session_lock!(LockApp);
delegate_shm!(LockApp);
delegate_registry!(LockApp);
wayland_client::delegate_noop!(LockApp: ignore wl_shm_pool::WlShmPool);
wayland_client::delegate_noop!(LockApp: ignore wl_buffer::WlBuffer);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_fastest_advertised_shm_format() {
        assert_eq!(
            select_shm_format(&[wl_shm::Format::Argb8888, wl_shm::Format::Abgr8888]),
            (wl_shm::Format::Abgr8888, true)
        );
        assert_eq!(
            select_shm_format(&[wl_shm::Format::Xrgb8888, wl_shm::Format::Xbgr8888]),
            (wl_shm::Format::Xbgr8888, true)
        );
        assert_eq!(
            select_shm_format(&[wl_shm::Format::Argb8888, wl_shm::Format::Xrgb8888]),
            (wl_shm::Format::Argb8888, false)
        );
    }

    #[test]
    fn argb_fallback_swaps_channels_only_inside_dirty_rect() {
        let mut scene = Pixmap::new(3, 2).unwrap();
        {
            let mut target = scene.as_mut();
            for y in 0..2 {
                for x in 0..3 {
                    let color = [x as u8 * 10, y as u8 * 20, 99, 255];
                    let rect = tiny_skia::Rect::from_xywh(x as f32, y as f32, 1.0, 1.0).unwrap();
                    let paint = tiny_skia::Paint {
                        shader: tiny_skia::Shader::SolidColor(tiny_skia::Color::from_rgba8(
                            color[0], color[1], color[2], color[3],
                        )),
                        ..Default::default()
                    };
                    target.fill_rect(rect, &paint, tiny_skia::Transform::identity(), None);
                }
            }
        }
        let mut canvas = vec![0u8; 3 * 2 * 4];
        copy_scene_to_argb(
            &scene,
            &mut canvas,
            3,
            render::RectPx {
                x0: 1,
                y0: 0,
                x1: 2,
                y1: 1,
            },
        );
        // Só o pixel (1,0) foi atualizado, com R/B trocados (BGR(A)).
        assert_eq!(&canvas[4..8], &[99, 0, 10, 255]);
        assert_eq!(&canvas[0..4], &[0, 0, 0, 0]);
        assert_eq!(&canvas[8..12], &[0, 0, 0, 0]);
    }
}
