//! Monitores via `wlr-output-management` (o mesmo protocolo usado pelo
//! `wlr-randr` e pelo Pila): lista modos/taxas de atualização e aplica
//! resolução, taxa, escala e liga/desliga.
//!
//! Cada chamada abre uma conexão Wayland curta, faz o roundtrip necessário e
//! fecha. As configurações aplicadas são lembradas pelo próprio Pila por
//! conjunto de monitores conectados.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum,
    globals::{GlobalListContents, registry_queue_init},
    protocol::wl_registry,
};
use wayland_protocols_wlr::output_management::v1::client::{
    zwlr_output_configuration_head_v1::ZwlrOutputConfigurationHeadV1,
    zwlr_output_configuration_v1::{self as configuration, ZwlrOutputConfigurationV1},
    zwlr_output_head_v1::{self as head, AdaptiveSyncState, ZwlrOutputHeadV1},
    zwlr_output_manager_v1::{self as manager, ZwlrOutputManagerV1},
    zwlr_output_mode_v1::{self as mode, ZwlrOutputModeV1},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorMode {
    pub width: i32,
    pub height: i32,
    /// mHz (ex.: 60000 = 60 Hz, 59940 = 59,94 Hz).
    pub refresh_mhz: i32,
    pub preferred: bool,
}

impl MonitorMode {
    pub fn label(&self) -> String {
        format!(
            "{}×{} @ {}",
            self.width,
            self.height,
            format_refresh(self.refresh_mhz)
        )
    }
}

/// Formata a taxa de atualização como Hz, sem zeros à direita.
pub fn format_refresh(refresh_mhz: i32) -> String {
    let hz = f64::from(refresh_mhz) / 1000.0;
    let rounded = (hz * 100.0).round() / 100.0;
    if (rounded - rounded.round()).abs() < 0.005 {
        format!("{} Hz", rounded.round() as i64)
    } else {
        format!("{rounded:.2} Hz")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    pub name: String,
    pub make: String,
    pub model: String,
    pub description: String,
    pub enabled: bool,
    pub current_mode: Option<(i32, i32, i32)>,
    pub modes: Vec<MonitorMode>,
    pub position: (i32, i32),
    pub scale: f64,
    pub adaptive_sync: Option<bool>,
}

impl Monitor {
    pub fn title(&self) -> String {
        let description = self.description.trim();
        if !description.is_empty() {
            description.to_string()
        } else if !self.make.trim().is_empty() || !self.model.trim().is_empty() {
            format!("{} {}", self.make.trim(), self.model.trim())
                .trim()
                .to_string()
        } else {
            self.name.clone()
        }
    }

    /// Resoluções distintas oferecidas (em ordem decrescente de área).
    pub fn resolutions(&self) -> Vec<(i32, i32)> {
        let mut sizes: Vec<(i32, i32)> = self
            .modes
            .iter()
            .map(|mode| (mode.width, mode.height))
            .collect();
        sizes.sort_by_key(|(width, height)| (width * height, *width));
        sizes.dedup();
        sizes.reverse();
        sizes
    }

    /// Taxas disponíveis para a resolução escolhida, em ordem decrescente.
    pub fn refreshes_for(&self, width: i32, height: i32) -> Vec<i32> {
        let mut refreshes: Vec<i32> = self
            .modes
            .iter()
            .filter(|mode| mode.width == width && mode.height == height)
            .map(|mode| mode.refresh_mhz)
            .collect();
        refreshes.sort_unstable_by(|a, b| b.cmp(a));
        refreshes.dedup();
        refreshes
    }

    /// Índice do modo mais próximo do pedido (mesma resolução, taxa mais
    /// próxima; se a resolução sumiu, o preferido/atual).
    pub fn mode_index(&self, width: i32, height: i32, refresh_mhz: i32) -> Option<usize> {
        let exact = self
            .modes
            .iter()
            .enumerate()
            .filter(|(_, mode)| mode.width == width && mode.height == height)
            .min_by_key(|(_, mode)| (mode.refresh_mhz - refresh_mhz).abs());
        if let Some((index, _)) = exact {
            return Some(index);
        }
        self.modes
            .iter()
            .position(|mode| mode.preferred)
            .or_else(|| {
                self.current_mode.and_then(|(width, height, refresh)| {
                    self.modes.iter().position(|mode| {
                        mode.width == width && mode.height == height && mode.refresh_mhz == refresh
                    })
                })
            })
            .or_else(|| (!self.modes.is_empty()).then_some(0))
    }
}

/// O que aplicar a um monitor. `mode` é `None` para manter o modo atual.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorSetting {
    pub name: String,
    pub enabled: bool,
    pub mode: Option<(i32, i32, i32)>,
}

#[derive(Debug, Default, Clone)]
struct RawMode {
    width: i32,
    height: i32,
    refresh_mhz: i32,
    preferred: bool,
}

#[derive(Debug, Default, Clone)]
struct RawHead {
    name: String,
    description: String,
    make: String,
    model: String,
    enabled: bool,
    modes: Vec<u32>,
    current_mode: Option<u32>,
    position: (i32, i32),
    scale: f64,
    adaptive_sync: Option<bool>,
}

struct State {
    manager: Option<ZwlrOutputManagerV1>,
    manager_version: u32,
    heads: HashMap<u32, RawHead>,
    head_order: Vec<u32>,
    head_proxies: HashMap<u32, ZwlrOutputHeadV1>,
    modes: HashMap<u32, RawMode>,
    mode_proxies: HashMap<u32, ZwlrOutputModeV1>,
    serial: u32,
    config_id: Option<u32>,
    config_status: Option<Result<(), String>>,
    manager_finished: bool,
}

impl State {
    fn new() -> Self {
        Self {
            manager: None,
            manager_version: 0,
            heads: HashMap::new(),
            head_order: Vec::new(),
            head_proxies: HashMap::new(),
            modes: HashMap::new(),
            mode_proxies: HashMap::new(),
            serial: 0,
            config_id: None,
            config_status: None,
            manager_finished: false,
        }
    }

    fn monitors(&self) -> Vec<Monitor> {
        let mut monitors: Vec<Monitor> = self
            .head_order
            .iter()
            .filter_map(|id| self.heads.get(id).map(|raw| self.monitor_from(raw)))
            .collect();
        monitors.sort_by(|a, b| a.position.cmp(&b.position).then(a.name.cmp(&b.name)));
        monitors
    }

    fn monitor_from(&self, raw: &RawHead) -> Monitor {
        let modes: Vec<MonitorMode> = raw
            .modes
            .iter()
            .filter_map(|id| self.modes.get(id))
            .map(|mode| MonitorMode {
                width: mode.width,
                height: mode.height,
                refresh_mhz: mode.refresh_mhz,
                preferred: mode.preferred,
            })
            .collect();
        let current_mode = raw
            .current_mode
            .and_then(|id| self.modes.get(&id))
            .map(|mode| (mode.width, mode.height, mode.refresh_mhz));
        Monitor {
            name: raw.name.clone(),
            make: raw.make.clone(),
            model: raw.model.clone(),
            description: raw.description.clone(),
            enabled: raw.enabled,
            current_mode,
            modes,
            position: raw.position,
            scale: raw.scale,
            adaptive_sync: raw.adaptive_sync,
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrOutputManagerV1, ()> for State {
    wayland_client::event_created_child!(State, ZwlrOutputManagerV1, [
        manager::EVT_HEAD_OPCODE => (ZwlrOutputHeadV1, ()),
    ]);

    fn event(
        state: &mut Self,
        _: &ZwlrOutputManagerV1,
        event: manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            manager::Event::Head { head } => {
                let id = head.id().protocol_id();
                state.head_proxies.insert(id, head);
                state.head_order.push(id);
                state.heads.entry(id).or_default();
            }
            manager::Event::Done { serial } => {
                state.serial = serial;
            }
            manager::Event::Finished => {
                state.manager_finished = true;
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwlrOutputHeadV1, ()> for State {
    wayland_client::event_created_child!(State, ZwlrOutputHeadV1, [
        head::EVT_MODE_OPCODE => (ZwlrOutputModeV1, ()),
    ]);

    fn event(
        state: &mut Self,
        head: &ZwlrOutputHeadV1,
        event: head::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let head_id = head.id().protocol_id();
        let raw = state.heads.entry(head_id).or_default();
        match event {
            head::Event::Name { name } => raw.name = name,
            head::Event::Description { description } => raw.description = description,
            head::Event::PhysicalSize { .. } => {}
            head::Event::Mode { mode } => {
                let mode_id = mode.id().protocol_id();
                raw.modes.push(mode_id);
                state.mode_proxies.insert(mode_id, mode);
                state.modes.entry(mode_id).or_default();
            }
            head::Event::Enabled { enabled } => raw.enabled = enabled != 0,
            head::Event::CurrentMode { mode } => {
                raw.current_mode = Some(mode.id().protocol_id());
            }
            head::Event::Position { x, y } => raw.position = (x, y),
            head::Event::Transform { .. } => {}
            head::Event::Scale { scale } => raw.scale = scale,
            head::Event::Finished => {}
            head::Event::Make { make } => raw.make = make,
            head::Event::Model { model } => raw.model = model,
            head::Event::SerialNumber { .. } => {}
            head::Event::AdaptiveSync { state: sync } => {
                raw.adaptive_sync = Some(matches!(sync, WEnum::Value(AdaptiveSyncState::Enabled)));
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwlrOutputModeV1, ()> for State {
    fn event(
        state: &mut Self,
        mode_object: &ZwlrOutputModeV1,
        event: mode::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let raw = state
            .modes
            .entry(mode_object.id().protocol_id())
            .or_default();
        match event {
            mode::Event::Size { width, height } => {
                raw.width = width;
                raw.height = height;
            }
            mode::Event::Refresh { refresh } => raw.refresh_mhz = refresh,
            mode::Event::Preferred => raw.preferred = true,
            mode::Event::Finished => {}
            _ => {}
        }
    }
}

impl Dispatch<ZwlrOutputConfigurationV1, ()> for State {
    fn event(
        state: &mut Self,
        resource: &ZwlrOutputConfigurationV1,
        event: configuration::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.config_id != Some(resource.id().protocol_id()) {
            return;
        }
        match event {
            configuration::Event::Succeeded => state.config_status = Some(Ok(())),
            configuration::Event::Failed => {
                state.config_status = Some(Err(
                    "o compositor recusou a configuração (modo não suportado pelo monitor ou backend)"
                        .to_string(),
                ));
            }
            configuration::Event::Cancelled => {
                state.config_status = Some(Err(
                    "configuração cancelada (os monitores mudaram)".to_string()
                ));
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwlrOutputConfigurationHeadV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ZwlrOutputConfigurationHeadV1,
        _: wayland_protocols_wlr::output_management::v1::client::zwlr_output_configuration_head_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

fn connect() -> Result<(Connection, wayland_client::EventQueue<State>, State), String> {
    let connection = Connection::connect_to_env()
        .map_err(|err| format!("não foi possível conectar ao Wayland: {err}"))?;
    let (globals, event_queue) = registry_queue_init::<State>(&connection)
        .map_err(|err| format!("falha ao ler os globais Wayland: {err}"))?;
    let qh = event_queue.handle();
    let manager = globals
        .bind::<ZwlrOutputManagerV1, State, _>(&qh, 1..=4, ())
        .map_err(|_| "o compositor não oferece wlr-output-management".to_string())?;
    let version = manager.version();
    let mut state = State::new();
    state.manager = Some(manager);
    state.manager_version = version;
    Ok((connection, event_queue, state))
}

/// Lista todos os monitores conhecidos pelo compositor (inclusive os
/// desligados), com seus modos e taxas.
pub fn list() -> Result<Vec<Monitor>, String> {
    let (_connection, mut queue, mut state) = connect()?;
    queue
        .roundtrip(&mut state)
        .map_err(|err| format!("falha ao consultar monitores: {err}"))?;
    if let Some(manager) = state.manager.take() {
        manager.stop();
    }
    let _ = queue.roundtrip(&mut state);
    Ok(state.monitors())
}

/// Aplica liga/desliga e modo (resolução + taxa) para os monitores listados.
/// Monitores sem entrada em `settings` mantêm o estado atual.
pub fn apply(settings: &[MonitorSetting]) -> Result<(), String> {
    let (connection, mut queue, mut state) = connect()?;
    queue
        .roundtrip(&mut state)
        .map_err(|err| format!("falha ao consultar monitores: {err}"))?;
    let serial = state.serial;
    let Some(manager) = state.manager.clone() else {
        return Err("wlr-output-management indisponível".to_string());
    };

    let config = manager.create_configuration(serial, &queue.handle(), ());
    state.config_id = Some(config.id().protocol_id());

    let desired: HashMap<&str, &MonitorSetting> = settings
        .iter()
        .map(|setting| (setting.name.as_str(), setting))
        .collect();

    let head_ids = state.head_order.clone();
    for head_id in head_ids {
        let Some(raw) = state.heads.get(&head_id) else {
            continue;
        };
        let Some(head_proxy) = state.head_proxies.get(&head_id) else {
            continue;
        };
        let Some(setting) = desired.get(raw.name.as_str()) else {
            // Mantém o estado atual: o protocolo exige todos os heads.
            if raw.enabled {
                let head_config = config.enable_head(head_proxy, &queue.handle(), ());
                if let Some(mode_id) = raw.current_mode
                    && let Some(mode_proxy) = state.mode_proxies.get(&mode_id)
                {
                    head_config.set_mode(mode_proxy);
                }
            } else {
                config.disable_head(head_proxy);
            }
            continue;
        };

        if !setting.enabled {
            config.disable_head(head_proxy);
            continue;
        }

        let head_config = config.enable_head(head_proxy, &queue.handle(), ());
        if let Some((width, height, refresh_mhz)) = setting.mode {
            let mode_id =
                raw.modes
                    .iter()
                    .copied()
                    .find(|mode_id| {
                        state.modes.get(mode_id).is_some_and(|mode| {
                            mode.width == width
                                && mode.height == height
                                && mode.refresh_mhz == refresh_mhz
                        })
                    })
                    .or_else(|| {
                        raw.modes
                            .iter()
                            .copied()
                            .filter(|mode_id| {
                                state.modes.get(mode_id).is_some_and(|mode| {
                                    mode.width == width && mode.height == height
                                })
                            })
                            .min_by_key(|mode_id| {
                                state
                                    .modes
                                    .get(mode_id)
                                    .map(|mode| (mode.refresh_mhz - refresh_mhz).abs())
                                    .unwrap_or(i32::MAX)
                            })
                    });
            if let Some(mode_id) = mode_id
                && let Some(mode_proxy) = state.mode_proxies.get(&mode_id)
            {
                head_config.set_mode(mode_proxy);
            }
        } else if let Some(mode_id) = raw.current_mode
            && let Some(mode_proxy) = state.mode_proxies.get(&mode_id)
        {
            head_config.set_mode(mode_proxy);
        }
    }

    config.apply();
    let _ = connection.flush();

    let deadline = Instant::now() + Duration::from_secs(5);
    while state.config_status.is_none() && Instant::now() < deadline {
        queue
            .roundtrip(&mut state)
            .map_err(|err| format!("falha ao aplicar configuração: {err}"))?;
    }
    // Deixa o `done`/`finished` que acompanha o resultado chegar.
    let _ = queue.roundtrip(&mut state);
    config.destroy();
    manager.stop();
    let _ = queue.roundtrip(&mut state);

    match state.config_status {
        Some(Ok(())) => Ok(()),
        Some(Err(err)) => Err(err),
        None => Err("tempo esgotado aguardando o compositor aplicar a configuração".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor() -> Monitor {
        Monitor {
            name: "DP-1".into(),
            make: "Dell".into(),
            model: "U2415".into(),
            description: "Dell U2415 (DP-1)".into(),
            enabled: true,
            current_mode: Some((1920, 1200, 60000)),
            modes: vec![
                MonitorMode {
                    width: 1920,
                    height: 1200,
                    refresh_mhz: 60000,
                    preferred: true,
                },
                MonitorMode {
                    width: 1920,
                    height: 1200,
                    refresh_mhz: 50000,
                    preferred: false,
                },
                MonitorMode {
                    width: 1280,
                    height: 720,
                    refresh_mhz: 60000,
                    preferred: false,
                },
            ],
            position: (0, 0),
            scale: 1.0,
            adaptive_sync: None,
        }
    }

    #[test]
    fn groups_resolutions_and_refreshes() {
        let monitor = monitor();
        assert_eq!(monitor.resolutions(), vec![(1920, 1200), (1280, 720)]);
        assert_eq!(monitor.refreshes_for(1920, 1200), vec![60000, 50000]);
        assert_eq!(monitor.mode_index(1920, 1200, 50000), Some(1));
        assert_eq!(monitor.mode_index(1280, 720, 60000), Some(2));
    }

    #[test]
    fn formats_refresh() {
        assert_eq!(format_refresh(60000), "60 Hz");
        assert_eq!(format_refresh(59940), "59.94 Hz");
        assert_eq!(format_refresh(143981), "143.98 Hz");
    }
}
