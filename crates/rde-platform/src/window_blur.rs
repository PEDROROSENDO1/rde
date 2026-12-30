//! Desfoque de fundo em janelas Wayland (`ext-background-effect-v1`).
//!
//! Permite que janelas `winit`/`iced` normais (`xdg_toplevel`) solicitem ao
//! compositor Pila o mesmo desfoque da dock apenas atrás de regiões específicas
//! (HeaderBar e Sidebar), mantendo o restante da janela opaco.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use wayland_backend::client::ObjectId;
use wayland_backend::sys::client::Backend;
use wayland_client::protocol::{
    wl_compositor::WlCompositor, wl_region::WlRegion, wl_registry, wl_surface::WlSurface,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols::ext::background_effect::v1::client::{
    ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1,
    ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1,
};

/// Retângulo lógico (coordenadas da superfície) onde o compositor deve
/// aplicar desfoque de fundo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlurRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Default)]
struct BlurRegistry {
    compositor: Option<WlCompositor>,
    manager: Option<ExtBackgroundEffectManagerV1>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for BlurRegistry {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            if interface == WlCompositor::interface().name && state.compositor.is_none() {
                state.compositor =
                    Some(registry.bind::<WlCompositor, _, _>(name, version.min(6), qh, ()));
            } else if interface == ExtBackgroundEffectManagerV1::interface().name
                && state.manager.is_none()
            {
                state.manager = Some(
                    registry.bind::<ExtBackgroundEffectManagerV1, _, _>(
                        name,
                        version.min(1),
                        qh,
                        (),
                    ),
                );
            }
        }
    }
}

impl Dispatch<WlCompositor, ()> for BlurRegistry {
    fn event(
        _: &mut Self,
        _: &WlCompositor,
        _: <WlCompositor as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlRegion, ()> for BlurRegistry {
    fn event(
        _: &mut Self,
        _: &WlRegion,
        _: <WlRegion as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtBackgroundEffectManagerV1, ()> for BlurRegistry {
    fn event(
        _: &mut Self,
        _: &ExtBackgroundEffectManagerV1,
        _: <ExtBackgroundEffectManagerV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtBackgroundEffectSurfaceV1, ()> for BlurRegistry {
    fn event(
        _: &mut Self,
        _: &ExtBackgroundEffectSurfaceV1,
        _: <ExtBackgroundEffectSurfaceV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

struct WaylandBlurCache {
    display_ptr: usize,
    conn: Connection,
    _event_queue: EventQueue<BlurRegistry>,
    qh: QueueHandle<BlurRegistry>,
    compositor: Option<WlCompositor>,
    manager: Option<ExtBackgroundEffectManagerV1>,
    effects: HashMap<usize, ExtBackgroundEffectSurfaceV1>,
}

impl WaylandBlurCache {
    fn new(display_ptr: *mut c_void) -> Self {
        // SAFETY: `display_ptr` vem do `RawDisplayHandle::Wayland` ativo do
        // winit/iced e permanece válido durante o ciclo de vida da janela.
        let backend = unsafe { Backend::from_foreign_display(display_ptr as *mut _) };
        let conn = Connection::from_backend(backend);
        let mut event_queue = conn.new_event_queue::<BlurRegistry>();
        let qh = event_queue.handle();
        let mut registry_state = BlurRegistry::default();
        let _registry = conn.display().get_registry(&qh, ());
        if let Err(err) = event_queue.roundtrip(&mut registry_state) {
            tracing::warn!(%err, "falha no roundtrip Wayland para ext-background-effect-v1");
        }
        Self {
            display_ptr: display_ptr as usize,
            conn,
            _event_queue: event_queue,
            qh,
            compositor: registry_state.compositor,
            manager: registry_state.manager,
            effects: HashMap::new(),
        }
    }
}

thread_local! {
    static BLUR_CACHE: RefCell<Option<WaylandBlurCache>> = const { RefCell::new(None) };
}

/// Aplica a região de desfoque em uma `wl_surface` a partir dos ponteiros
/// crus (`wl_display` e `wl_surface`) expostos pelo `RawDisplayHandle`/`RawWindowHandle`.
///
/// Falhas ou compositores sem `ext-background-effect-v1` são ignorados
/// silenciosamente.
pub fn set_wayland_blur_rects(
    display_ptr: *mut c_void,
    surface_ptr: *mut c_void,
    rects: &[BlurRect],
) {
    if display_ptr.is_null() || surface_ptr.is_null() {
        return;
    }

    BLUR_CACHE.with(|cell| {
        let mut slot = cell.borrow_mut();
        let needs_init = slot
            .as_ref()
            .is_none_or(|cache| cache.display_ptr != display_ptr as usize);
        if needs_init {
            *slot = Some(WaylandBlurCache::new(display_ptr));
        }
        let Some(cache) = slot.as_mut() else {
            return;
        };
        let (Some(compositor), Some(manager)) = (&cache.compositor, &cache.manager) else {
            return;
        };

        let key = surface_ptr as usize;
        if !cache.effects.contains_key(&key) {
            // SAFETY: `surface_ptr` vem do `RawWindowHandle::Wayland` ativo.
            let Ok(id) = (unsafe { ObjectId::from_ptr(WlSurface::interface(), surface_ptr as *mut _) })
            else {
                return;
            };
            let Ok(wl_surface) = WlSurface::from_id(&cache.conn, id) else {
                return;
            };
            let effect = manager.get_background_effect(&wl_surface, &cache.qh, ());
            cache.effects.insert(key, effect);
        }

        let Some(effect) = cache.effects.get(&key) else {
            return;
        };

        let valid_rects: Vec<&BlurRect> = rects
            .iter()
            .filter(|r| r.width > 0 && r.height > 0)
            .collect();

        if valid_rects.is_empty() {
            effect.set_blur_region(None);
        } else {
            let region = compositor.create_region(&cache.qh, ());
            for rect in valid_rects {
                region.add(rect.x, rect.y, rect.width, rect.height);
            }
            effect.set_blur_region(Some(&region));
            region.destroy();
        }
        let _ = cache.conn.flush();
    });
}
