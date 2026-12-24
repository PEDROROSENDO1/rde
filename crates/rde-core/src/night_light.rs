//! Modo luz laranja (filtro de luz azul) e sua programação horária.
//!
//! A configuração é passiva e testável sem compositor: o shell converte o
//! horário local em minutos desde a meia-noite e aplica a temperatura de cor
//! resultante no gamma dos monitores via `wlr-gamma-control`.

use serde::{Deserialize, Serialize};

/// Temperatura de cor mais quente aceita (luz bem laranja).
pub const MIN_TEMPERATURE_K: u16 = 2000;
/// Temperatura padrão: âmbar suave, sem deixar a tela ilegível.
pub const DEFAULT_TEMPERATURE_K: u16 = 3000;
/// Temperatura mais neutra aceita (praticamente sem filtro).
pub const MAX_TEMPERATURE_K: u16 = 6500;

pub const DEFAULT_START_TIME: &str = "19:00";
pub const DEFAULT_END_TIME: &str = "07:00";

const DEFAULT_START_MINUTES: u16 = 19 * 60;
const DEFAULT_END_MINUTES: u16 = 7 * 60;

/// Preferências do modo luz laranja (`config.ron`).
///
/// Quando `enabled` está ativo e `sync_clock` está desligado, o filtro fica
/// ligado o tempo todo. Com `sync_clock`, o shell compara o relógio local com
/// `start_time` e `end_time` a cada minuto e liga/desliga automaticamente.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct NightLightConfig {
    pub enabled: bool,
    /// Segue o relógio local dentro da janela `start_time`–`end_time`.
    pub sync_clock: bool,
    /// Horário local de início no formato `HH:MM`.
    pub start_time: String,
    /// Horário local de término no formato `HH:MM`.
    pub end_time: String,
    /// Temperatura de cor em Kelvin (`2000` mais laranja, `6500` neutra).
    pub temperature_k: u16,
}

impl Default for NightLightConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            sync_clock: false,
            start_time: DEFAULT_START_TIME.to_string(),
            end_time: DEFAULT_END_TIME.to_string(),
            temperature_k: DEFAULT_TEMPERATURE_K,
        }
    }
}

impl NightLightConfig {
    /// Corrige valores carregados de disco para faixas e formatos seguros.
    pub fn normalize(&mut self) {
        self.temperature_k = self
            .temperature_k
            .clamp(MIN_TEMPERATURE_K, MAX_TEMPERATURE_K);
        self.start_time = parse_hhmm(&self.start_time)
            .map(format_hhmm)
            .unwrap_or_else(|| DEFAULT_START_TIME.to_string());
        self.end_time = parse_hhmm(&self.end_time)
            .map(format_hhmm)
            .unwrap_or_else(|| DEFAULT_END_TIME.to_string());
    }

    pub fn start_minutes(&self) -> u16 {
        parse_hhmm(&self.start_time).unwrap_or(DEFAULT_START_MINUTES)
    }

    pub fn end_minutes(&self) -> u16 {
        parse_hhmm(&self.end_time).unwrap_or(DEFAULT_END_MINUTES)
    }

    /// A janela programada está ativa em `minutes` (minutos desde 00:00)?
    ///
    /// - `início < fim`: ativa em `[início, fim)` no mesmo dia;
    /// - `início > fim`: atravessa a meia-noite (`>= início` ou `< fim`);
    /// - `início == fim`: janela de 24 h (sempre ativa).
    pub fn is_schedule_active_at(&self, minutes: u16) -> bool {
        let now = minutes % (24 * 60);
        let start = self.start_minutes();
        let end = self.end_minutes();
        if start == end {
            true
        } else if start < end {
            now >= start && now < end
        } else {
            now >= start || now < end
        }
    }

    /// Temperatura efetiva em `minutes`, ou `None` se o filtro deve estar
    /// desligado naquele instante.
    pub fn active_temperature_at(&self, minutes: u16) -> Option<u16> {
        if !self.enabled {
            return None;
        }
        if self.sync_clock && !self.is_schedule_active_at(minutes) {
            return None;
        }
        Some(self.temperature_k)
    }
}

/// Converte `"HH:MM"` (aceita também `"H:MM"` / `"HH:M"`) em minutos desde
/// `00:00`, rejeitando horas/minutos fora da faixa.
pub fn parse_hhmm(input: &str) -> Option<u16> {
    let input = input.trim();
    let (hours, minutes) = input.split_once(':')?;
    if hours.is_empty()
        || hours.len() > 2
        || minutes.is_empty()
        || minutes.len() > 2
        || !hours.chars().all(|c| c.is_ascii_digit())
        || !minutes.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let hours = hours.parse::<u16>().ok()?;
    let minutes = minutes.parse::<u16>().ok()?;
    if hours >= 24 || minutes >= 60 {
        return None;
    }
    Some(hours * 60 + minutes)
}

/// Formata minutos desde `00:00` como `"HH:MM"` (24 h).
pub fn format_hhmm(minutes: u16) -> String {
    let minutes = minutes % (24 * 60);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// Converte a temperatura (Kelvin) na intensidade de 0 a 100 exibida na UI:
/// `0%` = `6500 K` (neutra), `100%` = `2000 K` (mais laranja).
pub fn intensity_from_temperature(kelvin: u16) -> u8 {
    let kelvin = kelvin.clamp(MIN_TEMPERATURE_K, MAX_TEMPERATURE_K);
    let span = f64::from(MAX_TEMPERATURE_K - MIN_TEMPERATURE_K);
    let ratio = f64::from(MAX_TEMPERATURE_K - kelvin) / span;
    (ratio * 100.0).round().clamp(0.0, 100.0) as u8
}

/// Converte a intensidade de 0 a 100 para a temperatura em Kelvin
/// correspondente (arredondada ao Kelvin mais próximo).
pub fn temperature_from_intensity(intensity: u8) -> u16 {
    let percent = u32::from(intensity.min(100));
    let span = u32::from(MAX_TEMPERATURE_K - MIN_TEMPERATURE_K);
    let offset = (span * percent + 50) / 100;
    (u32::from(MAX_TEMPERATURE_K) - offset) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_formats_hhmm() {
        assert_eq!(parse_hhmm("00:00"), Some(0));
        assert_eq!(parse_hhmm("7:05"), Some(7 * 60 + 5));
        assert_eq!(parse_hhmm(" 23:59 "), Some(23 * 60 + 59));
        assert_eq!(format_hhmm(7 * 60 + 5), "07:05");
        assert_eq!(format_hhmm(19 * 60), "19:00");

        for invalid in ["", "12", "24:00", "12:60", "abc", "1:2:3", "-1:00", "1:"] {
            assert_eq!(parse_hhmm(invalid), None, "{invalid}");
        }
    }

    #[test]
    fn schedule_during_day() {
        let cfg = NightLightConfig {
            enabled: true,
            sync_clock: true,
            start_time: "09:00".into(),
            end_time: "17:00".into(),
            temperature_k: 3200,
        };
        assert!(cfg.is_schedule_active_at(9 * 60));
        assert!(cfg.is_schedule_active_at(12 * 60));
        assert!(cfg.is_schedule_active_at(17 * 60 - 1));
        assert!(!cfg.is_schedule_active_at(17 * 60));
        assert!(!cfg.is_schedule_active_at(8 * 60 + 59));
        assert!(!cfg.is_schedule_active_at(23 * 60));
        assert_eq!(cfg.active_temperature_at(12 * 60), Some(3200));
        assert_eq!(cfg.active_temperature_at(18 * 60), None);
    }

    #[test]
    fn schedule_crossing_midnight() {
        let cfg = NightLightConfig {
            enabled: true,
            sync_clock: true,
            start_time: "19:00".into(),
            end_time: "07:00".into(),
            temperature_k: 3000,
        };
        assert!(!cfg.is_schedule_active_at(18 * 60 + 59));
        assert!(cfg.is_schedule_active_at(19 * 60));
        assert!(cfg.is_schedule_active_at(23 * 60 + 59));
        assert!(cfg.is_schedule_active_at(0));
        assert!(cfg.is_schedule_active_at(6 * 60 + 59));
        assert!(!cfg.is_schedule_active_at(7 * 60));
        assert!(!cfg.is_schedule_active_at(12 * 60));
    }

    #[test]
    fn equal_times_mean_all_day_and_always_mode_ignores_clock() {
        let mut cfg = NightLightConfig {
            enabled: true,
            sync_clock: true,
            start_time: "19:00".into(),
            end_time: "19:00".into(),
            temperature_k: 3000,
        };
        assert!(cfg.is_schedule_active_at(0));
        assert!(cfg.is_schedule_active_at(19 * 60));
        assert_eq!(cfg.active_temperature_at(3 * 60), Some(3000));

        cfg.sync_clock = false;
        cfg.start_time = "09:00".into();
        cfg.end_time = "10:00".into();
        assert_eq!(cfg.active_temperature_at(3 * 60), Some(3000));

        cfg.enabled = false;
        assert_eq!(cfg.active_temperature_at(9 * 60 + 30), None);
    }

    #[test]
    fn intensity_maps_between_limits() {
        assert_eq!(intensity_from_temperature(MAX_TEMPERATURE_K), 0);
        assert_eq!(intensity_from_temperature(MIN_TEMPERATURE_K), 100);
        assert_eq!(temperature_from_intensity(0), MAX_TEMPERATURE_K);
        assert_eq!(temperature_from_intensity(100), MIN_TEMPERATURE_K);
        assert!(intensity_from_temperature(3000) > 70);
        assert!(temperature_from_intensity(78) < 3200);

        // Arredondamento nunca sai da faixa e é monotônico.
        let mut previous = MAX_TEMPERATURE_K;
        for percent in 0..=100u8 {
            let kelvin = temperature_from_intensity(percent);
            assert!((MIN_TEMPERATURE_K..=MAX_TEMPERATURE_K).contains(&kelvin));
            assert!(kelvin <= previous);
            previous = kelvin;
        }
    }

    #[test]
    fn normalize_clamps_and_repairs_invalid_values() {
        let mut cfg = NightLightConfig {
            enabled: true,
            sync_clock: true,
            start_time: "7:5".into(),
            end_time: "bogus".into(),
            temperature_k: 9999,
        };
        cfg.normalize();
        assert_eq!(cfg.start_time, "07:05");
        assert_eq!(cfg.end_time, DEFAULT_END_TIME);
        assert_eq!(cfg.temperature_k, MAX_TEMPERATURE_K);

        cfg.temperature_k = 100;
        cfg.normalize();
        assert_eq!(cfg.temperature_k, MIN_TEMPERATURE_K);
    }
}
