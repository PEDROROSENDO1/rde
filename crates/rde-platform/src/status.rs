//! Leitura de status do sistema sem subprocessos.
//!
//! Bateria e rede vêm de `/sys`; volume é mantido pelo shell e aplicado no
//! sistema via `pactl`/`wpctl` quando disponíveis. O objetivo é ter um único
//! ponto de leitura, barato e sem polling agressivo.

use crate::battery::{self, BatteryStatus};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq)]
pub struct HardwareStatus {
    pub battery: Option<BatteryStatus>,
    pub volume: u8,
    pub muted: bool,
    pub mic_volume: u8,
    pub mic_muted: bool,
    pub network: NetworkStatus,
    pub brightness: u8,
    /// O sistema possui hardware Wi-Fi (não apenas Ethernet).
    pub wifi_supported: bool,
    /// Há backlight controlável (prático apenas em notebooks).
    pub brightness_supported: bool,
    /// Ações de energia oferecidas pelo kernel/systemd.
    pub power: PowerCapabilities,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PowerCapabilities {
    pub suspend: bool,
    pub hibernate: bool,
    pub reboot: bool,
    pub power_off: bool,
}

impl Default for PowerCapabilities {
    fn default() -> Self {
        Self {
            suspend: false,
            hibernate: false,
            reboot: true,
            power_off: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkStatus {
    pub connected: bool,
}

impl Default for HardwareStatus {
    fn default() -> Self {
        Self {
            battery: None,
            volume: 62,
            muted: false,
            mic_volume: 80,
            mic_muted: false,
            network: NetworkStatus { connected: true },
            brightness: 80,
            wifi_supported: false,
            brightness_supported: false,
            power: PowerCapabilities::default(),
        }
    }
}

impl HardwareStatus {
    /// Reamostra bateria, rede e capacidades de hardware; mantém volume/brilho
    /// controlados pelo shell.
    pub fn refresh(&mut self) {
        self.battery = battery::read();
        self.network = read_network();
        self.wifi_supported = crate::network::wifi_supported();
        self.brightness_supported = has_backlight() && self.battery.is_some();
        self.power = read_power_capabilities();
    }

    /// Reespelha os níveis reais do sink e do microfone padrão (chamado no
    /// boot e no tick lento para mudanças feitas por outros apps/settings).
    pub fn sync_audio_levels(&mut self) {
        if let Some((volume, muted)) = audio_state() {
            self.volume = volume;
            self.muted = muted;
        }
        if let Some((volume, muted)) = source_state() {
            self.mic_volume = volume;
            self.mic_muted = muted;
        }
    }
}

/// Lê os estados de energia suportados em `/sys/power/state`
/// (`freeze/mem/disk`). Sem hibernação configurada o kernel não anuncia
/// `disk`, então o menu não deve oferecê-la.
pub fn power_capabilities() -> PowerCapabilities {
    read_power_capabilities()
}

fn read_power_capabilities() -> PowerCapabilities {
    let states = fs::read_to_string("/sys/power/state")
        .map(|value| {
            value
                .split_whitespace()
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let has = |state: &str| states.iter().any(|value| value == state);

    PowerCapabilities {
        suspend: has("mem") || has("freeze"),
        hibernate: has("disk"),
        reboot: true,
        power_off: true,
    }
}

/// Existe um dispositivo de backlight controlável em `/sys/class/backlight`.
fn has_backlight() -> bool {
    let Ok(entries) = fs::read_dir("/sys/class/backlight") else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if read_trim(&path.join("max_brightness"))
            .and_then(|value| value.parse::<u32>().ok())
            .is_some_and(|max| max > 0)
        {
            return true;
        }
    }
    false
}

fn read_network() -> NetworkStatus {
    let Ok(entries) = fs::read_dir("/sys/class/net") else {
        return NetworkStatus { connected: false };
    };

    let mut best: Option<(String, bool)> = None;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name == "lo" {
            continue;
        }
        let path = entry.path();
        let operstate = read_trim(&path.join("operstate")).unwrap_or_default();
        let wireless = path.join("wireless").exists();
        let up = operstate == "up";
        if up {
            // Prefere Wi-Fi quando ambos estão ativos.
            if best
                .as_ref()
                .is_none_or(|(_, was_wireless)| wireless && !was_wireless)
            {
                best = Some((name, wireless));
            }
        }
    }

    match best {
        Some(_) => NetworkStatus { connected: true },
        None => NetworkStatus { connected: false },
    }
}

fn read_trim(path: &PathBuf) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|value| value.trim().to_string())
}

// -- Áudio e brilho -----------------------------------------------------------
//
// O estado exibido é mantido pelo shell (resposta instantânea ao arrastar o
// slider). Estas funções espelham o valor para o sistema no fim da interação.

fn has_tool(tool: &str) -> bool {
    fn probe(tool: &str) -> bool {
        Command::new(tool)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }

    static PACTL: OnceLock<bool> = OnceLock::new();
    static WPCTL: OnceLock<bool> = OnceLock::new();
    match tool {
        "pactl" => *PACTL.get_or_init(|| probe("pactl")),
        "wpctl" => *WPCTL.get_or_init(|| probe("wpctl")),
        "brightnessctl" => {
            static BRIGHTNESS: OnceLock<bool> = OnceLock::new();
            *BRIGHTNESS.get_or_init(|| probe("brightnessctl"))
        }
        _ => false,
    }
}

fn run(tool: &str, args: &[String]) {
    // Dispara sem esperar: o slider não deve bloquear a UI no `pactl`.
    let mut command = Command::new(tool);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let _ = rde_core::spawn_detached(command);
}

/// Lê volume/mudo reais do sink padrão, se houver um servidor de áudio.
pub fn audio_state() -> Option<(u8, bool)> {
    if has_tool("pactl") {
        let volume = Command::new("pactl")
            .args(["get-sink-volume", "@DEFAULT_SINK@"])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&volume.stdout);
        let percent = text
            .split('%')
            .next()?
            .rsplit(|ch: char| !ch.is_ascii_digit())
            .next()?
            .parse::<u8>()
            .ok()?;
        let muted = Command::new("pactl")
            .args(["get-sink-mute", "@DEFAULT_SINK@"])
            .output()
            .ok()
            .map(|output| String::from_utf8_lossy(&output.stdout).contains("yes"))
            .unwrap_or(false);
        return Some((percent.min(150), muted));
    }

    if has_tool("wpctl") {
        let output = Command::new("wpctl")
            .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout);
        let volume = text
            .split_whitespace()
            .find_map(|token| token.parse::<f32>().ok())?;
        return Some((
            (volume * 100.0).round().clamp(0.0, 150.0) as u8,
            text.contains("MUTED"),
        ));
    }

    None
}

pub fn apply_volume(percent: u8) {
    if has_tool("pactl") {
        run(
            "pactl",
            &[
                "set-sink-volume".to_string(),
                "@DEFAULT_SINK@".to_string(),
                format!("{percent}%"),
            ],
        );
    } else if has_tool("wpctl") {
        run(
            "wpctl",
            &[
                "set-volume".to_string(),
                "-l".to_string(),
                "1.5".to_string(),
                "@DEFAULT_AUDIO_SINK@".to_string(),
                format!("{:.2}", percent as f32 / 100.0),
            ],
        );
    }
}

pub fn apply_mute(muted: bool) {
    if has_tool("pactl") {
        run(
            "pactl",
            &[
                "set-sink-mute".to_string(),
                "@DEFAULT_SINK@".to_string(),
                if muted { "1" } else { "0" }.to_string(),
            ],
        );
    } else if has_tool("wpctl") {
        run(
            "wpctl",
            &[
                "set-mute".to_string(),
                "@DEFAULT_AUDIO_SINK@".to_string(),
                if muted { "1" } else { "0" }.to_string(),
            ],
        );
    }
}

/// Lê volume/mudo reais do microfone (source padrão), se houver servidor de áudio.
pub fn source_state() -> Option<(u8, bool)> {
    if has_tool("pactl") {
        let volume = Command::new("pactl")
            .args(["get-source-volume", "@DEFAULT_SOURCE@"])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&volume.stdout);
        let percent = text
            .split('%')
            .next()?
            .rsplit(|ch: char| !ch.is_ascii_digit())
            .next()?
            .parse::<u8>()
            .ok()?;
        let muted = Command::new("pactl")
            .args(["get-source-mute", "@DEFAULT_SOURCE@"])
            .output()
            .ok()
            .map(|output| String::from_utf8_lossy(&output.stdout).contains("yes"))
            .unwrap_or(false);
        return Some((percent.min(150), muted));
    }

    if has_tool("wpctl") {
        let output = Command::new("wpctl")
            .args(["get-volume", "@DEFAULT_AUDIO_SOURCE@"])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout);
        let volume = text
            .split_whitespace()
            .find_map(|token| token.parse::<f32>().ok())?;
        return Some((
            (volume * 100.0).round().clamp(0.0, 150.0) as u8,
            text.contains("MUTED"),
        ));
    }

    None
}

pub fn apply_mic_volume(percent: u8) {
    if has_tool("pactl") {
        run(
            "pactl",
            &[
                "set-source-volume".to_string(),
                "@DEFAULT_SOURCE@".to_string(),
                format!("{percent}%"),
            ],
        );
    } else if has_tool("wpctl") {
        run(
            "wpctl",
            &[
                "set-volume".to_string(),
                "-l".to_string(),
                "1.5".to_string(),
                "@DEFAULT_AUDIO_SOURCE@".to_string(),
                format!("{:.2}", percent as f32 / 100.0),
            ],
        );
    }
}

pub fn apply_mic_mute(muted: bool) {
    if has_tool("pactl") {
        run(
            "pactl",
            &[
                "set-source-mute".to_string(),
                "@DEFAULT_SOURCE@".to_string(),
                if muted { "1" } else { "0" }.to_string(),
            ],
        );
    } else if has_tool("wpctl") {
        run(
            "wpctl",
            &[
                "set-mute".to_string(),
                "@DEFAULT_AUDIO_SOURCE@".to_string(),
                if muted { "1" } else { "0" }.to_string(),
            ],
        );
    }
}

pub fn apply_brightness(percent: u8) {
    if has_tool("brightnessctl") {
        run("brightnessctl", &["set".to_string(), format!("{percent}%")]);
    }
}
