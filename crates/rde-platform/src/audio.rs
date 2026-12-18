//! Dispositivos de áudio (saídas e entradas) via `pactl` (PulseAudio ou
//! pipewire-pulse), com fallback básico para `wpctl`.
//!
//! A lista usa o JSON do `pactl` (`--format=json`), que o PipeWire 1.x e o
//! PulseAudio recentes suportam. Cada dispositivo traz volume e mudo; as
//! funções de escrita agem pelo nome estável do dispositivo.

use serde_json::Value;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDevice {
    pub name: String,
    pub description: String,
    pub is_default: bool,
    /// 0..=150 (o PipeWire permite passar de 100%).
    pub volume: u8,
    pub muted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AudioState {
    pub outputs: Vec<AudioDevice>,
    pub inputs: Vec<AudioDevice>,
    /// Dispositivo de saída/entrada selecionado (nome estável).
    pub default_output: Option<String>,
    pub default_input: Option<String>,
}

impl AudioState {
    pub fn output(&self, name: &str) -> Option<&AudioDevice> {
        self.outputs.iter().find(|device| device.name == name)
    }

    pub fn input(&self, name: &str) -> Option<&AudioDevice> {
        self.inputs.iter().find(|device| device.name == name)
    }

    pub fn selected_output(&self) -> Option<&AudioDevice> {
        self.default_output
            .as_deref()
            .and_then(|name| self.output(name))
            .or_else(|| self.outputs.first())
    }

    pub fn selected_input(&self) -> Option<&AudioDevice> {
        self.default_input
            .as_deref()
            .and_then(|name| self.input(name))
            .or_else(|| self.inputs.first())
    }
}

fn has_tool(tool: &str) -> bool {
    Command::new(tool)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn pactl(args: &[&str]) -> Option<String> {
    let output = Command::new("pactl")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Percentual de volume de um dispositivo no JSON do `pactl`: usa o maior
/// canal para o slider não esconder um canal mais alto.
fn parse_volume(device: &Value) -> u8 {
    let Some(channels) = device.get("volume").and_then(Value::as_object) else {
        return 100;
    };
    let max = channels
        .values()
        .filter_map(|channel| channel.get("value_percent").and_then(Value::as_str))
        .filter_map(|percent| percent.trim().trim_end_matches('%').parse::<f32>().ok())
        .fold(None, |acc: Option<f32>, value| {
            Some(acc.map_or(value, |current| current.max(value)))
        });
    max.unwrap_or(100.0).round().clamp(0.0, 150.0) as u8
}

fn is_monitor_source(device: &Value) -> bool {
    let name = device.get("name").and_then(Value::as_str).unwrap_or("");
    if name.ends_with(".monitor") {
        return true;
    }
    if device
        .get("monitor_of_sink")
        .and_then(Value::as_i64)
        .is_some_and(|index| index >= 0)
    {
        return true;
    }
    device
        .get("properties")
        .and_then(|props| props.get("device.class"))
        .and_then(Value::as_str)
        .is_some_and(|class| class == "monitor")
}

fn parse_devices(
    devices: &[Value],
    default_name: Option<&str>,
    monitor_sources: bool,
) -> Vec<AudioDevice> {
    let mut parsed: Vec<AudioDevice> = devices
        .iter()
        .filter(|device| !(monitor_sources && is_monitor_source(device)))
        .filter_map(|device| {
            let name = device.get("name").and_then(Value::as_str)?.to_string();
            let description = device
                .get("description")
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
                .unwrap_or(&name)
                .to_string();
            let is_default = default_name == Some(name.as_str());
            Some(AudioDevice {
                name,
                description,
                is_default,
                volume: parse_volume(device),
                muted: device.get("mute").and_then(Value::as_bool).unwrap_or(false),
            })
        })
        .collect();
    // O padrão primeiro; depois os demais na ordem do servidor.
    parsed.sort_by_key(|device| !device.is_default);
    parsed
}

fn default_name(kind: &str) -> Option<String> {
    let key = format!("Default {}", if kind == "sink" { "Sink" } else { "Source" });
    pactl(&["info"])?
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{key}: ")))
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
}

pub fn snapshot() -> Option<AudioState> {
    if !has_tool("pactl") {
        return None;
    }
    let sinks_json = pactl(&["--format=json", "list", "sinks"])?;
    let sources_json = pactl(&["--format=json", "list", "sources"])?;
    let sinks: Vec<Value> = serde_json::from_str(&sinks_json).ok()?;
    let sources: Vec<Value> = serde_json::from_str(&sources_json).ok()?;
    let default_output = default_name("sink");
    let default_input = default_name("source");
    Some(AudioState {
        outputs: parse_devices(&sinks, default_output.as_deref(), false),
        inputs: parse_devices(&sources, default_input.as_deref(), true),
        default_output,
        default_input,
    })
}

/// Níveis do sink e do source padrão, para a Central de Controle.
pub fn default_levels() -> Option<(u8, bool, u8, bool)> {
    let state = snapshot()?;
    let output = state.selected_output()?;
    let input = state.selected_input();
    Some((
        output.volume,
        output.muted,
        input.map(|device| device.volume).unwrap_or(80),
        input.map(|device| device.muted).unwrap_or(false),
    ))
}

fn run_pactl(args: &[&str]) -> Result<(), String> {
    let output = Command::new("pactl")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|err| format!("falha ao executar pactl: {err}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

pub fn set_default_output(name: &str) -> Result<(), String> {
    run_pactl(&["set-default-sink", name])
}

pub fn set_default_input(name: &str) -> Result<(), String> {
    run_pactl(&["set-default-source", name])
}

pub fn set_output_volume(name: &str, percent: u8) -> Result<(), String> {
    run_pactl(&["set-sink-volume", name, &format!("{percent}%")])
}

pub fn set_output_mute(name: &str, muted: bool) -> Result<(), String> {
    run_pactl(&["set-sink-mute", name, if muted { "1" } else { "0" }])
}

pub fn set_input_volume(name: &str, percent: u8) -> Result<(), String> {
    run_pactl(&["set-source-volume", name, &format!("{percent}%")])
}

pub fn set_input_mute(name: &str, muted: bool) -> Result<(), String> {
    run_pactl(&["set-source-mute", name, if muted { "1" } else { "0" }])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sinks_and_skips_monitor_sources() {
        let sinks: Vec<Value> = serde_json::from_str(
            r#"[
                {"index":1,"name":"alsa_output.hdmi","description":"HDMI","mute":true,
                 "volume":{"front-left":{"value_percent":"40%"},"front-right":{"value_percent":"65%"}}},
                {"index":2,"name":"bluez_output.headset","description":"Headset","mute":false,
                 "volume":{"mono":{"value_percent":"120%"}}}
            ]"#,
        )
        .unwrap();
        let outputs = parse_devices(&sinks, Some("alsa_output.hdmi"), false);
        assert_eq!(outputs.len(), 2);
        assert!(outputs[0].is_default);
        assert_eq!(outputs[0].volume, 65);
        assert!(outputs[0].muted);
        assert_eq!(outputs[1].volume, 120);

        let sources: Vec<Value> = serde_json::from_str(
            r#"[
                {"name":"alsa_input.mic","description":"Mic","mute":false,
                 "volume":{"mono":{"value_percent":"80%"}}},
                {"name":"alsa_output.hdmi.monitor","description":"Monitor","mute":false}
            ]"#,
        )
        .unwrap();
        let inputs = parse_devices(&sources, Some("alsa_input.mic"), true);
        assert_eq!(inputs.len(), 1);
        assert_eq!(inputs[0].name, "alsa_input.mic");
        assert_eq!(inputs[0].volume, 80);
    }
}
