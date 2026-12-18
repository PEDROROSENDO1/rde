//! Bateria: leitura detalhada de `/sys/class/power_supply` e histórico.
//!
//! O histórico é amostrado devagar (1 min carregando, 5 min descarregando),
//! persistido em `~/.cache/rocket/rde/battery.history` e reiniciado quando a
//! bateria atinge 100% (fim de um ciclo de carga). Assim o gráfico mostra o uso
//! e o carregamento desde o último carregamento completo, inclusive após
//! reiniciar o shell.

use rde_core::cache_dir;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

const HISTORY_FILE: &str = "battery.history";
const HISTORY_MAX: usize = 720;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatteryState {
    Charging,
    Discharging,
    Full,
    NotCharging,
    Unknown,
}

impl BatteryState {
    fn from_sysfs(value: &str) -> Self {
        match value {
            "Charging" => Self::Charging,
            "Discharging" => Self::Discharging,
            "Full" => Self::Full,
            "Not charging" => Self::NotCharging,
            _ => Self::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Charging => "Carregando",
            Self::Discharging => "Descarregando",
            Self::Full => "Carregada",
            Self::NotCharging => "Na tomada, sem carga",
            Self::Unknown => "Desconhecido",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BatteryStatus {
    pub percent: u8,
    pub state: BatteryState,
    pub charging: bool,
    pub energy_now_wh: Option<f32>,
    pub energy_full_wh: Option<f32>,
    pub energy_full_design_wh: Option<f32>,
    pub power_w: Option<f32>,
    pub voltage_v: Option<f32>,
    /// Minutos restantes (descarga) ou para completar (carga).
    pub time_remaining_min: Option<u32>,
    pub cycle_count: Option<u32>,
    pub technology: Option<String>,
    pub model: Option<String>,
    pub manufacturer: Option<String>,
}

impl BatteryStatus {
    pub fn health_percent(&self) -> Option<u8> {
        let full = self.energy_full_wh?;
        let design = self.energy_full_design_wh?;
        if design <= 0.0 {
            return None;
        }
        Some(((full / design) * 100.0).round().clamp(0.0, 100.0) as u8)
    }

    pub fn capacity_label(&self) -> Option<String> {
        match (self.energy_now_wh, self.energy_full_wh) {
            (Some(now), Some(full)) => Some(format!("{now:.1} / {full:.1} Wh")),
            (Some(now), None) => Some(format!("{now:.1} Wh")),
            _ => None,
        }
    }

    pub fn power_label(&self) -> Option<String> {
        self.power_w.map(|power| format!("{power:.1} W"))
    }

    pub fn voltage_label(&self) -> Option<String> {
        self.voltage_v.map(|voltage| format!("{voltage:.2} V"))
    }

    pub fn time_label(&self) -> Option<String> {
        let minutes = self.time_remaining_min?;
        Some(format_minutes(minutes))
    }

    pub fn device_label(&self) -> Option<String> {
        let parts: Vec<&str> = [self.manufacturer.as_deref(), self.model.as_deref()]
            .into_iter()
            .flatten()
            .filter(|part| !part.trim().is_empty())
            .collect();
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(" "))
        }
    }
}

/// Lê a primeira bateria encontrada (normalmente `BAT0`).
pub fn read() -> Option<BatteryStatus> {
    let entries = fs::read_dir("/sys/class/power_supply").ok()?;

    for entry in entries.flatten() {
        let path = entry.path();
        if read_text(&path.join("type")).as_deref() != Some("Battery") {
            continue;
        }
        return Some(read_from(&path));
    }

    None
}

fn read_from(path: &Path) -> BatteryStatus {
    let percent = read_number(path, "capacity")
        .unwrap_or(0.0)
        .clamp(0.0, 100.0) as u8;
    let state =
        BatteryState::from_sysfs(read_text(&path.join("status")).unwrap_or_default().as_str());
    let charging = state == BatteryState::Charging;

    let voltage_v = read_number(path, "voltage_now").map(|value| value / 1_000_000.0);

    let energy_now_wh = read_number(path, "energy_now")
        .map(|value| value / 1_000_000.0)
        .or_else(|| {
            let charge = read_number(path, "charge_now")?;
            let voltage = voltage_v?;
            Some(charge * voltage / 1_000_000.0)
        });

    let energy_full_wh = read_number(path, "energy_full")
        .map(|value| value / 1_000_000.0)
        .or_else(|| {
            let charge = read_number(path, "charge_full")?;
            let voltage = voltage_v?;
            Some(charge * voltage / 1_000_000.0)
        });

    let energy_full_design_wh = read_number(path, "energy_full_design")
        .map(|value| value / 1_000_000.0)
        .or_else(|| {
            let charge = read_number(path, "charge_full_design")?;
            let voltage = voltage_v?;
            Some(charge * voltage / 1_000_000.0)
        });

    let power_w = read_number(path, "power_now")
        .map(|value| value / 1_000_000.0)
        .or_else(|| {
            let current = read_number(path, "current_now")?;
            let voltage = voltage_v?;
            Some(current * voltage / 1_000_000.0)
        });

    let time_remaining_min = if charging {
        read_number(path, "time_to_full_now")
    } else {
        read_number(path, "time_to_empty_now")
    }
    .map(|value| value.round().max(0.0) as u32)
    .or_else(|| {
        // Alguns drivers não expõem time_to_*; calcula pela potência.
        let power = power_w?;
        if power <= 0.05 {
            return None;
        }
        let hours = if charging {
            (energy_full_wh? - energy_now_wh?) / power
        } else {
            energy_now_wh? / power
        };
        (hours > 0.0).then_some((hours * 60.0).round() as u32)
    });

    BatteryStatus {
        percent,
        state,
        charging,
        energy_now_wh,
        energy_full_wh,
        energy_full_design_wh,
        power_w,
        voltage_v,
        time_remaining_min,
        cycle_count: read_number(path, "cycle_count").map(|value| value.round() as u32),
        technology: read_text(&path.join("technology")),
        model: read_text(&path.join("model_name")),
        manufacturer: read_text(&path.join("manufacturer")),
    }
}

fn read_text(path: &Path) -> Option<String> {
    let value = fs::read_to_string(path).ok()?;
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

fn read_number(path: &Path, name: &str) -> Option<f32> {
    read_text(&path.join(name))?.parse().ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatterySample {
    /// Segundos desde a epoch Unix.
    pub at: i64,
    pub percent: u8,
    pub charging: bool,
}

#[derive(Debug, Clone, Default)]
pub struct BatteryHistory {
    pub samples: Vec<BatterySample>,
    /// Incrementado a cada mudança em `samples`; permite cachear derivados
    /// (como os pontos do gráfico) sem comparar o vetor inteiro.
    revision: u64,
}

impl BatteryHistory {
    pub fn load() -> Self {
        let Some(path) = history_path() else {
            return Self::default();
        };
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };

        let mut samples: Vec<BatterySample> = text
            .lines()
            .filter_map(|line| {
                let mut parts = line.split(';');
                Some(BatterySample {
                    at: parts.next()?.parse().ok()?,
                    percent: parts.next()?.parse().ok()?,
                    charging: parts.next()? == "1",
                })
            })
            .collect();

        if samples.len() > HISTORY_MAX {
            let excess = samples.len() - HISTORY_MAX;
            samples.drain(..excess);
        }

        Self {
            samples,
            revision: 0,
        }
    }

    /// Versão monotônica do histórico. Muda sempre que `samples` muda.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Registra uma amostra se já passou tempo suficiente. `now` é a epoch Unix.
    ///
    /// Devolve `true` quando o histórico mudou e deve ser persistido. A escrita
    /// em si fica a cargo do chamador (o shell faz isso fora da thread da UI).
    pub fn record(&mut self, battery: Option<&BatteryStatus>, now: i64) -> bool {
        let Some(battery) = battery else {
            return false;
        };

        let full =
            battery.state == BatteryState::Full || (battery.percent >= 100 && battery.charging);

        if full {
            // Fim de um ciclo de carga: o gráfico recomeça em 100%.
            let already_full = self
                .samples
                .last()
                .is_some_and(|sample| sample.percent >= 100 && sample.charging);
            if !already_full {
                self.samples.clear();
                self.samples.push(BatterySample {
                    at: now,
                    percent: 100,
                    charging: true,
                });
                self.revision += 1;
                return true;
            }
            return false;
        }

        // Subiu de nível sem estar carregando: houve uma recarga enquanto o
        // shell estava fechado. O histórico antigo não pertence mais a este
        // ciclo, então recomeça do ponto atual.
        if !battery.charging
            && self
                .samples
                .last()
                .is_some_and(|last| battery.percent > last.percent + 2)
        {
            self.samples.clear();
        }

        let interval = if battery.charging { 60 } else { 300 };
        let should_push = match self.samples.last() {
            None => true,
            Some(last) => battery.percent != last.percent || now - last.at >= interval,
        };
        if !should_push {
            return false;
        }

        self.samples.push(BatterySample {
            at: now,
            percent: battery.percent,
            charging: battery.charging,
        });

        if self.samples.len() > HISTORY_MAX {
            let excess = self.samples.len() - HISTORY_MAX;
            self.samples.drain(..excess);
        }

        self.revision += 1;
        true
    }

    pub fn span_minutes(&self) -> Option<u32> {
        let first = self.samples.first()?;
        let last = self.samples.last()?;
        Some((last.at - first.at).max(0) as u32 / 60)
    }

    /// Amostras espaçadas para caber no gráfico sem parecer um borrão.
    pub fn graph(&self, max_points: usize) -> Vec<BatterySample> {
        if self.samples.len() <= max_points {
            return self.samples.clone();
        }
        let step = self.samples.len() as f32 / max_points as f32;
        (0..max_points)
            .map(|index| self.samples[(index as f32 * step) as usize])
            .collect()
    }

    pub fn save(&self) {
        Self::save_samples(&self.samples);
    }

    /// Persiste uma cópia das amostras; usado pelo shell dentro de uma `Task`
    /// para não escrever em disco na thread da UI.
    pub fn save_samples(samples: &[BatterySample]) {
        let started = Instant::now();
        let Some(path) = history_path() else {
            return;
        };

        use std::fmt::Write as _;

        let mut text = String::with_capacity(samples.len() * 20);
        for sample in samples {
            let _ = writeln!(
                text,
                "{};{};{}",
                sample.at,
                sample.percent,
                u8::from(sample.charging)
            );
        }
        if let Err(err) = rde_core::write_atomic(&path, &text) {
            tracing::debug!(%err, "não foi possível salvar o histórico da bateria");
        } else {
            tracing::debug!(
                samples = samples.len(),
                elapsed = ?started.elapsed(),
                "histórico da bateria salvo"
            );
        }
    }
}

pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

fn history_path() -> Option<PathBuf> {
    cache_dir().map(|dir| dir.join(HISTORY_FILE))
}

pub fn format_minutes(minutes: u32) -> String {
    let hours = minutes / 60;
    let minutes = minutes % 60;
    match (hours, minutes) {
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}
