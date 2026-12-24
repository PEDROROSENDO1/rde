//! Modo luz laranja: controle de temperatura de cor via `wlr-gamma-control`.
//!
//! O compositor `pila` expõe `zwlr_gamma_control_manager_v1`; cada monitor
//! aceita uma rampa de gamma por canal RGB. O worker abaixo mantém uma única
//! conexão Wayland viva enquanto o filtro está ativo (ao desconectar, o
//! compositor restaura o gamma linear) e recebe a temperatura desejada por
//! canal de mensagens. O shell decide *quando* aplicar (modo sempre ativo ou
//! janela programada no relógio local); este módulo só converte a temperatura
//! em rampas e as envia.

use std::collections::HashMap;
use std::io::Write;
use std::os::fd::AsFd;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use chrono::{Local, Timelike};
use rde_core::{MAX_TEMPERATURE_K, MIN_TEMPERATURE_K};
use wayland_client::globals::{GlobalList, registry_queue_init};
use wayland_client::protocol::{wl_output, wl_registry};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols_wlr::gamma_control::v1::client::zwlr_gamma_control_manager_v1::ZwlrGammaControlManagerV1;
use wayland_protocols_wlr::gamma_control::v1::client::zwlr_gamma_control_v1::{
    self as gamma, ZwlrGammaControlV1,
};

/// Minutos desde a meia-noite no relógio local do sistema.
pub fn local_minutes_now() -> u16 {
    let now = Local::now();
    (now.hour() * 60 + now.minute()) as u16
}

/// Converte a temperatura de cor (Kelvin) em fatores RGB normalizados
/// (aproximação de corpo negro de Tanner Helland).
///
/// `6500 K` é praticamente neutro `(1, 1, 1)`; temperaturas menores reduzem
/// verde e, principalmente, azul, deixando a tela alaranjada.
pub fn temperature_rgb(kelvin: u16) -> (f64, f64, f64) {
    let k = f64::from(kelvin.clamp(MIN_TEMPERATURE_K, MAX_TEMPERATURE_K));
    let t = k / 100.0;

    let red = if t <= 66.0 {
        255.0
    } else {
        329.698_727_446 * (t - 60.0).powf(-0.133_204_759_2)
    };
    let green = if t <= 66.0 {
        99.470_802_586_1 * t.ln() - 161.119_568_166_1
    } else {
        288.122_169_528_3 * (t - 60.0).powf(-0.075_514_849_2)
    };
    let blue = if t >= 66.0 {
        255.0
    } else if t <= 19.0 {
        0.0
    } else {
        138.517_731_223_1 * (t - 10.0).ln() - 305.044_792_730_7
    };

    let norm = |value: f64| (value / 255.0).clamp(0.0, 1.0);
    (norm(red), norm(green), norm(blue))
}

/// Monta o arquivo de rampas de gamma no formato do `wlr-gamma-control`:
/// três tabelas `u16` em endianness nativa (`tamanho` entradas cada), na
/// ordem vermelho, verde, azul. `None` gera a rampa linear (sem filtro).
pub fn build_gamma_ramp(size: u32, temperature_k: Option<u16>) -> Vec<u8> {
    if size == 0 {
        return Vec::new();
    }
    let (red, green, blue) = temperature_k
        .map(temperature_rgb)
        .unwrap_or((1.0, 1.0, 1.0));
    let mut bytes = Vec::with_capacity(size as usize * 3 * 2);
    for channel in [red, green, blue] {
        for index in 0..size {
            let x = if size <= 1 {
                0.0
            } else {
                f64::from(index) / f64::from(size - 1)
            };
            let value = (x * channel * 65535.0).round().clamp(0.0, 65535.0) as u16;
            bytes.extend_from_slice(&value.to_ne_bytes());
        }
    }
    bytes
}

struct ControlEntry {
    control: ZwlrGammaControlV1,
    size: Option<u32>,
    failed: bool,
    warm_applied: bool,
}

struct NightLightState {
    manager: ZwlrGammaControlManagerV1,
    desired: Option<u16>,
    outputs: HashMap<u32, wl_output::WlOutput>,
    controls: HashMap<u32, ControlEntry>,
    pending_apply: bool,
}

impl Dispatch<wl_registry::WlRegistry, wayland_client::globals::GlobalListContents>
    for NightLightState
{
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &wayland_client::globals::GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_output::WlOutput, u32> for NightLightState {
    fn event(
        _: &mut Self,
        _: &wl_output::WlOutput,
        _: wl_output::Event,
        _: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrGammaControlManagerV1, ()> for NightLightState {
    fn event(
        _: &mut Self,
        _: &ZwlrGammaControlManagerV1,
        _: <ZwlrGammaControlManagerV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrGammaControlV1, u32> for NightLightState {
    fn event(
        state: &mut Self,
        _: &ZwlrGammaControlV1,
        event: gamma::Event,
        output_name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(entry) = state.controls.get_mut(output_name) else {
            return;
        };
        match event {
            gamma::Event::GammaSize { size } => {
                entry.size = Some(size);
                state.pending_apply = true;
            }
            gamma::Event::Failed => {
                entry.failed = true;
            }
            _ => {}
        }
    }
}

struct NightLightClient {
    connection: Connection,
    queue: EventQueue<NightLightState>,
    state: NightLightState,
    globals: GlobalList,
}

impl NightLightClient {
    fn connect(desired: Option<u16>) -> Result<Self, String> {
        let connection = Connection::connect_to_env()
            .map_err(|err| format!("não foi possível conectar ao Wayland: {err}"))?;
        let (globals, queue) = registry_queue_init::<NightLightState>(&connection)
            .map_err(|err| format!("falha ao ler os globais Wayland: {err}"))?;
        let qh = queue.handle();
        let manager = globals
            .bind::<ZwlrGammaControlManagerV1, NightLightState, _>(&qh, 1..=1, ())
            .map_err(|_| {
                "o compositor não oferece wlr-gamma-control (modo luz laranja indisponível)"
                    .to_string()
            })?;
        let state = NightLightState {
            manager,
            desired,
            outputs: HashMap::new(),
            controls: HashMap::new(),
            pending_apply: true,
        };
        let mut client = Self {
            connection,
            queue,
            state,
            globals,
        };
        client.sync_outputs()?;
        client
            .queue
            .roundtrip(&mut client.state)
            .map_err(|err| format!("falha ao preparar o controle de gamma: {err}"))?;
        // Os pedidos `get_gamma_control` enviados no sync_outputs só foram
        // despachados no roundtrip acima; mais um garante a chegada dos
        // eventos `gamma_size`.
        client
            .queue
            .roundtrip(&mut client.state)
            .map_err(|err| format!("falha ao consultar o tamanho do gamma: {err}"))?;
        client.apply_all()?;
        Ok(client)
    }

    /// Reconhece `wl_output` novos/removidos no compositor e cria/derruba os
    /// respectivos controles de gamma.
    fn sync_outputs(&mut self) -> Result<(), String> {
        let qh = self.queue.handle();
        let globals = self.globals.contents().clone_list();
        let live: std::collections::HashSet<u32> = globals
            .iter()
            .filter(|global| global.interface == "wl_output")
            .map(|global| global.name)
            .collect();

        let removed: Vec<u32> = self
            .state
            .outputs
            .keys()
            .filter(|name| !live.contains(name))
            .copied()
            .collect();
        for name in removed {
            self.state.outputs.remove(&name);
            if let Some(entry) = self.state.controls.remove(&name) {
                entry.control.destroy();
            }
        }

        for global in globals
            .iter()
            .filter(|global| global.interface == "wl_output")
        {
            if self.state.outputs.contains_key(&global.name) {
                continue;
            }
            let version = global.version.min(4);
            let output = self
                .globals
                .registry()
                .bind::<wl_output::WlOutput, u32, NightLightState>(
                    global.name,
                    version,
                    &qh,
                    global.name,
                );
            let control = self
                .state
                .manager
                .get_gamma_control(&output, &qh, global.name);
            self.state.outputs.insert(global.name, output);
            self.state.controls.insert(
                global.name,
                ControlEntry {
                    control,
                    size: None,
                    failed: false,
                    warm_applied: false,
                },
            );
            self.state.pending_apply = true;
        }

        self.connection
            .flush()
            .map_err(|err| format!("falha ao enviar os pedidos de gamma: {err}"))
    }

    fn apply_all(&mut self) -> Result<(), String> {
        let connection = &self.connection;
        let desired = self.state.desired;
        for entry in self.state.controls.values_mut() {
            if entry.failed {
                continue;
            }
            let Some(size) = entry.size else {
                continue;
            };
            if size < 2 {
                continue;
            }
            if desired.is_none() && !entry.warm_applied {
                continue;
            }
            let bytes = build_gamma_ramp(size, desired);
            let mut file = tempfile::tempfile()
                .map_err(|err| format!("falha ao criar arquivo de rampa: {err}"))?;
            file.write_all(&bytes)
                .map_err(|err| format!("falha ao escrever a rampa de gamma: {err}"))?;
            entry.control.set_gamma(file.as_fd());
            connection
                .flush()
                .map_err(|err| format!("falha ao aplicar a rampa de gamma: {err}"))?;
            entry.warm_applied = desired.is_some();
        }
        Ok(())
    }

    fn set_desired(&mut self, desired: Option<u16>) -> Result<(), String> {
        self.state.desired = desired;
        self.state.pending_apply = true;
        self.sync_outputs()?;
        self.queue
            .roundtrip(&mut self.state)
            .map_err(|err| format!("falha ao atualizar o controle de gamma: {err}"))?;
        if self.state.pending_apply {
            self.apply_all()?;
            self.state.pending_apply = false;
        }
        Ok(())
    }

    /// Mantém eventos do compositor em dia (monitores novos/removidos e
    /// perda do controle) sem reaplicar rampas quando nada mudou.
    fn pump(&mut self) -> Result<(), String> {
        self.sync_outputs()?;
        self.queue
            .roundtrip(&mut self.state)
            .map_err(|err| format!("falha ao acompanhar o controle de gamma: {err}"))?;
        self.sync_outputs()?;
        if self.state.pending_apply {
            self.apply_all()?;
            self.state.pending_apply = false;
        }
        Ok(())
    }
}

/// Handle enviado ao shell para pedir a temperatura efetiva (`Some(kelvin)`)
/// ou desligar o filtro (`None`).
pub struct NightLightHandle {
    sender: mpsc::Sender<Option<u16>>,
    last: Option<u16>,
}

impl NightLightHandle {
    /// Inicia o worker em thread própria; ele só abre conexão Wayland quando
    /// houver uma temperatura para aplicar.
    pub fn spawn() -> Self {
        let (sender, receiver) = mpsc::channel::<Option<u16>>();
        let spawned = std::thread::Builder::new()
            .name("rde-nightlight".to_string())
            .spawn(move || nightlight_worker(receiver));
        if let Err(err) = spawned {
            tracing::warn!(%err, "não foi possível iniciar o worker do modo luz laranja");
        }
        Self { sender, last: None }
    }

    /// Atualiza a temperatura desejada; ignora envios repetidos.
    pub fn set_temperature(&mut self, temperature: Option<u16>) {
        if self.last == temperature {
            return;
        }
        self.last = temperature;
        if let Err(err) = self.sender.send(temperature) {
            tracing::debug!(%err, "worker do modo luz laranja indisponível");
        }
    }
}

fn nightlight_worker(receiver: mpsc::Receiver<Option<u16>>) {
    let mut desired: Option<u16> = None;
    let mut client: Option<NightLightClient> = None;
    let mut logged_failure = false;

    loop {
        let message = receiver.recv_timeout(Duration::from_secs(2));
        let mut changed = false;
        match message {
            Ok(next) => {
                if next != desired {
                    desired = next;
                    changed = true;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }

        if desired.is_none() {
            if let Some(mut active) = client.take() {
                let _ = active.set_desired(None);
                tracing::debug!("modo luz laranja desligado");
            }
            continue;
        }

        if client.is_none() {
            match NightLightClient::connect(desired) {
                Ok(connected) => {
                    tracing::info!(temperature_k = ?desired, "modo luz laranja ativo");
                    logged_failure = false;
                    client = Some(connected);
                    continue;
                }
                Err(err) => {
                    if !logged_failure {
                        tracing::warn!(%err, "não foi possível ativar o modo luz laranja");
                        logged_failure = true;
                    } else {
                        tracing::debug!(%err, "nova tentativa do modo luz laranja falhou");
                    }
                    continue;
                }
            }
        }

        if let Some(active) = client.as_mut() {
            let result = if changed {
                active.set_desired(desired)
            } else {
                active.pump()
            };
            if let Err(err) = result {
                tracing::warn!(%err, "controle de gamma do modo luz laranja perdido; reconectando");
                client = None;
            }
        }
    }
    // Dropar `client` fecha a conexão: o compositor restaura o gamma linear.
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp_values(bytes: &[u8]) -> Vec<u16> {
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_ne_bytes(*pair))
            .collect()
    }

    #[test]
    fn neutral_temperature_is_almost_white() {
        let (r, g, b) = temperature_rgb(MAX_TEMPERATURE_K);
        assert!((r - 1.0).abs() < 0.001);
        assert!((g - 1.0).abs() < 0.01);
        assert!((b - 1.0).abs() < 0.03);
    }

    #[test]
    fn warm_temperature_is_orange() {
        let (r, g, b) = temperature_rgb(3000);
        assert!(r > g && g > b, "{r} {g} {b}");
        assert!(b < 0.6, "azul deveria cair bastante: {b}");
        let (r2, g2, b2) = temperature_rgb(MIN_TEMPERATURE_K);
        assert!(r2 >= r && g2 < g && b2 < b, "2000 K mais quente que 3000 K");
    }

    #[test]
    fn ramp_has_three_channels_in_order() {
        let size = 8u32;
        let bytes = build_gamma_ramp(size, None);
        assert_eq!(bytes.len() as u32, size * 3 * 2);
        let values = ramp_values(&bytes);
        for channel in 0..3 {
            let start = channel * size as usize;
            let ramp = &values[start..start + size as usize];
            assert_eq!(ramp[0], 0);
            assert_eq!(ramp[ramp.len() - 1], 65535);
            assert!(ramp.windows(2).all(|pair| pair[0] <= pair[1]));
        }

        let warm = ramp_values(&build_gamma_ramp(size, Some(3000)));
        let max_per_channel = |channel: usize| {
            let start = channel * size as usize;
            warm[start..start + size as usize]
                .iter()
                .copied()
                .max()
                .unwrap()
        };
        assert_eq!(max_per_channel(0), 65535);
        assert!(max_per_channel(1) < 65535);
        assert!(max_per_channel(2) < max_per_channel(1));
    }

    #[test]
    fn empty_ramp_is_empty() {
        assert!(build_gamma_ramp(0, Some(3000)).is_empty());
    }

    #[test]
    fn local_minutes_is_in_range() {
        assert!(local_minutes_now() < 24 * 60);
    }
}
