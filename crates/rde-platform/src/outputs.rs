//! Monitores do compositor `pila` via IPC (`pila msg --json outputs`).
//!
//! O shell usa a geometria do output focado para saber onde a dock está e se
//! alguma janela cobre essa área (auto-hide).

use serde::Deserialize;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    pub name: String,
    pub make: String,
    pub model: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    /// Taxa de atualização em mHz, quando o compositor informa.
    pub refresh: Option<u32>,
    pub scale: f64,
    pub transform: String,
    pub focused: bool,
}

impl Output {
    /// Resolução física do buffer (pixels), considerando escala e rotação.
    pub fn physical_size(&self) -> (u32, u32) {
        let scale = if self.scale.is_finite() && self.scale > 0.0 {
            self.scale
        } else {
            1.0
        };
        let width = ((self.width as f64) * scale).round().max(1.0) as u32;
        let height = ((self.height as f64) * scale).round().max(1.0) as u32;
        if self.transform.starts_with("90") || self.transform.starts_with("270") {
            (height, width)
        } else {
            (width, height)
        }
    }
}

#[derive(Debug, Deserialize)]
struct Payload {
    #[serde(default)]
    outputs: Vec<RawOutput>,
}

#[derive(Debug, Deserialize)]
struct RawOutput {
    #[serde(default)]
    name: String,
    #[serde(default)]
    make: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    x: i32,
    #[serde(default)]
    y: i32,
    #[serde(default)]
    width: i32,
    #[serde(default)]
    height: i32,
    #[serde(default)]
    refresh: Option<u32>,
    #[serde(default)]
    scale: Option<f64>,
    #[serde(default)]
    transform: Option<String>,
    #[serde(default)]
    focused: bool,
}

/// Lista os monitores conhecidos pelo compositor.
pub fn list() -> Option<Vec<Output>> {
    let output = Command::new("pila")
        .args(["msg", "--json", "outputs"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }

    let payload: Payload = serde_json::from_slice(&output.stdout).ok()?;
    Some(
        payload
            .outputs
            .into_iter()
            .filter(|output| output.width > 0 && output.height > 0)
            .map(|output| Output {
                name: output.name,
                make: output.make,
                model: output.model,
                x: output.x,
                y: output.y,
                width: output.width,
                height: output.height,
                refresh: output.refresh,
                scale: output.scale.unwrap_or(1.0),
                transform: output.transform.unwrap_or_else(|| "normal".to_string()),
                focused: output.focused,
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::{Output, Payload};

    #[test]
    fn parses_output_payload() {
        let json = br#"{"ok":true,"protocol":2,"outputs":[
            {"focused":true,"height":1080,"name":"HDMI-A-1","width":1920,"x":0,"y":0,"refresh":60000,"scale":1.0,"transform":"normal","make":"Dell","model":"U2415"},
            {"focused":false,"height":0,"name":"off","width":0,"x":1920,"y":0}
        ]}"#;
        let payload: Payload = serde_json::from_slice(json).unwrap();
        assert_eq!(payload.outputs.len(), 2);
        assert!(payload.outputs[0].focused);
        let raw = &payload.outputs[0];
        let output = Output {
            name: raw.name.clone(),
            make: raw.make.clone(),
            model: raw.model.clone(),
            x: raw.x,
            y: raw.y,
            width: raw.width,
            height: raw.height,
            refresh: raw.refresh,
            scale: raw.scale.unwrap_or(1.0),
            transform: raw
                .transform
                .clone()
                .unwrap_or_else(|| "normal".to_string()),
            focused: raw.focused,
        };
        assert_eq!(output.x, 0);
        assert_eq!(output.physical_size(), (1920, 1080));
        assert_eq!(output.refresh, Some(60_000));
    }
}
