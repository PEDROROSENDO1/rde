//! Energia: bateria, brilho, perfis de energia e ações de sessão/energia.
//!
//! - Bateria é lida de `/sys/class/power_supply` (via [`crate::battery`]).
//! - Brilho usa `/sys/class/backlight` quando gravável, com fallback para
//!   `brightnessctl` (que costuma ter regra udev para permitir ao usuário).
//! - Perfis usam `powerprofilesctl` (power-profiles-daemon); sem ele a seção
//!   informa que os perfis não estão disponíveis.
//! - Ações usam `systemctl --no-block` para suspender/hibernar/reiniciar/
//!   desligar (a autenticação é feita pelo Polkit/agente do RDE) e
//!   `loginctl lock-session` para bloquear.

use crate::battery::{self, BatteryStatus};
use crate::cmd;
use crate::status::PowerCapabilities;
use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

const QUERY_TIMEOUT: Duration = Duration::from_secs(2);
const ACTION_TIMEOUT: Duration = Duration::from_secs(45);

/// Perfis de energia conhecidos do power-profiles-daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PowerProfile {
    PowerSaver,
    Balanced,
    Performance,
}

impl PowerProfile {
    pub const ALL: [Self; 3] = [Self::PowerSaver, Self::Balanced, Self::Performance];

    pub fn id(self) -> &'static str {
        match self {
            Self::PowerSaver => "power-saver",
            Self::Balanced => "balanced",
            Self::Performance => "performance",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::PowerSaver => "Economia de energia",
            Self::Balanced => "Equilibrado",
            Self::Performance => "Desempenho",
        }
    }

    /// Rótulo curto para caber em botões de popup/segmentos.
    pub fn short_label(self) -> &'static str {
        match self {
            Self::PowerSaver => "Economia",
            Self::Balanced => "Equilibrado",
            Self::Performance => "Desempenho",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::PowerSaver => "Reduz o desempenho para economizar bateria.",
            Self::Balanced => "Equilibra desempenho e consumo de energia.",
            Self::Performance => "Prioriza o máximo desempenho.",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim() {
            "power-saver" => Some(Self::PowerSaver),
            "balanced" => Some(Self::Balanced),
            "performance" => Some(Self::Performance),
            _ => None,
        }
    }
}

impl fmt::Display for PowerProfile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Ações de energia/sessão oferecidas pela página.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PowerAction {
    Lock,
    Suspend,
    Hibernate,
    Reboot,
    PowerOff,
}

impl PowerAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Lock => "Bloquear sessão",
            Self::Suspend => "Suspender",
            Self::Hibernate => "Hibernar",
            Self::Reboot => "Reiniciar",
            Self::PowerOff => "Desligar",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Lock => "Bloqueia a sessão agora, sem encerrar os aplicativos.",
            Self::Suspend => "Salva o estado na memória e coloca o computador em repouso.",
            Self::Hibernate => "Salva o estado em disco e desliga o computador.",
            Self::Reboot => "Reinicia o computador.",
            Self::PowerOff => "Desliga o computador.",
        }
    }

    pub fn icon(self) -> crate::power::ActionIcon {
        match self {
            Self::Lock => ActionIcon::Lock,
            Self::Suspend => ActionIcon::Moon,
            Self::Hibernate => ActionIcon::Hibernate,
            Self::Reboot => ActionIcon::Rotate,
            Self::PowerOff => ActionIcon::Power,
        }
    }

    /// Ação destrutiva/interruptiva que pede confirmação explícita na UI.
    pub fn requires_confirmation(self) -> bool {
        !matches!(self, Self::Lock)
    }

    pub fn systemctl_arg(self) -> &'static str {
        match self {
            Self::Suspend => "suspend",
            Self::Hibernate => "hibernate",
            Self::Reboot => "reboot",
            Self::PowerOff => "poweroff",
            Self::Lock => "",
        }
    }

    pub fn confirm_label(self) -> &'static str {
        match self {
            Self::Lock => "Bloquear",
            Self::Suspend => "Suspender agora",
            Self::Hibernate => "Hibernar agora",
            Self::Reboot => "Reiniciar agora",
            Self::PowerOff => "Desligar agora",
        }
    }

    pub fn confirm_question(self) -> &'static str {
        match self {
            Self::Lock => "Bloquear a sessão agora?",
            Self::Suspend => "Suspender o computador agora?",
            Self::Hibernate => "Hibernar o computador agora?",
            Self::Reboot => "Reiniciar o computador agora?",
            Self::PowerOff => "Desligar o computador agora?",
        }
    }
}

/// A UI escolhe o ícone correspondente (o módulo de plataforma não depende
/// de `rde-ui`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionIcon {
    Lock,
    Moon,
    Hibernate,
    Rotate,
    Power,
}

/// Estado completo exibido pela página de Energia.
#[derive(Debug, Clone, PartialEq)]
pub struct PowerState {
    pub battery: Option<BatteryStatus>,
    /// Brilho atual em porcentagem, quando existe controle de brilho.
    pub brightness: Option<u8>,
    pub profiles_available: bool,
    pub active_profile: Option<PowerProfile>,
    pub profiles: Vec<PowerProfile>,
    pub capabilities: PowerCapabilities,
}

fn sysfs_backlight() -> Option<(PathBuf, u32, u32)> {
    let entries = fs::read_dir("/sys/class/backlight").ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(max_text) = fs::read_to_string(path.join("max_brightness")) else {
            continue;
        };
        let Ok(max) = max_text.trim().parse::<u32>() else {
            continue;
        };
        if max == 0 {
            continue;
        }
        let Ok(current_text) = fs::read_to_string(path.join("brightness")) else {
            continue;
        };
        let Ok(current) = current_text.trim().parse::<u32>() else {
            continue;
        };
        return Some((path, max, current));
    }
    None
}

fn percent_from_raw(raw: u32, max: u32) -> u8 {
    if max == 0 {
        return 0;
    }
    ((u64::from(raw.min(max)) * 100 + u64::from(max) / 2) / u64::from(max)).min(100) as u8
}

fn parse_brightnessctl(output: &str) -> Option<u8> {
    // Formato `-m`: `device,class,atual,50%` (às vezes com mais campos).
    let percent = output
        .trim()
        .rsplit(',')
        .next()?
        .trim()
        .trim_end_matches('%');
    percent.parse::<u8>().ok().map(|value| value.min(100))
}

/// Lê o brilho atual, se houver backlight acessível ou `brightnessctl`.
pub fn read_brightness() -> Option<u8> {
    if let Some((_, max, current)) = sysfs_backlight() {
        return Some(percent_from_raw(current, max));
    }
    if cmd::has_tool("brightnessctl") {
        let output = cmd::run("brightnessctl", &["-m"], None, QUERY_TIMEOUT).ok()?;
        if output.success {
            return parse_brightnessctl(&output.stdout);
        }
    }
    None
}

/// Ajusta o brilho (0–100%). Devolve erro legível se não houver controle.
pub fn set_brightness(percent: u8) -> Result<(), String> {
    let percent = percent.min(100);

    if let Some((path, max, _)) = sysfs_backlight() {
        let raw = ((u64::from(percent) * u64::from(max) + 50) / 100).min(u64::from(max)) as u32;
        if fs::write(path.join("brightness"), raw.to_string()).is_ok() {
            return Ok(());
        }
    }

    if cmd::has_tool("brightnessctl") {
        cmd::run_ok(
            "brightnessctl",
            &["set", &format!("{percent}%")],
            None,
            QUERY_TIMEOUT,
        )?;
        return Ok(());
    }

    Err("nenhum controle de brilho disponível (instale brightnessctl ou tenha um backlight gravável em /sys/class/backlight)".to_string())
}

/// Extrai os perfis suportados da saída de `powerprofilesctl list`.
fn parse_profiles_list(output: &str) -> Vec<PowerProfile> {
    let mut profiles = Vec::new();
    for line in output.lines() {
        let line = line.trim().trim_start_matches('*').trim();
        let Some(name) = line.strip_suffix(':') else {
            continue;
        };
        if let Some(profile) = PowerProfile::from_id(name.trim())
            && !profiles.contains(&profile)
        {
            profiles.push(profile);
        }
    }
    profiles
}

fn read_profile_state() -> (bool, Option<PowerProfile>, Vec<PowerProfile>) {
    if !cmd::has_tool("powerprofilesctl") {
        return (false, None, Vec::new());
    }
    let active = cmd::run("powerprofilesctl", &["get"], None, QUERY_TIMEOUT)
        .ok()
        .filter(|out| out.success)
        .and_then(|out| PowerProfile::from_id(&out.stdout));
    let listed = cmd::run("powerprofilesctl", &["list"], None, QUERY_TIMEOUT)
        .ok()
        .filter(|out| out.success)
        .map(|out| parse_profiles_list(&out.stdout))
        .unwrap_or_default();

    if active.is_none() && listed.is_empty() {
        return (false, None, Vec::new());
    }
    let profiles = if listed.is_empty() {
        PowerProfile::ALL.to_vec()
    } else {
        listed
    };
    (true, active, profiles)
}

/// Escolhe um perfil de energia via power-profiles-daemon.
pub fn set_profile(profile: PowerProfile) -> Result<(), String> {
    if !cmd::has_tool("powerprofilesctl") {
        return Err(
            "powerprofilesctl não está instalado (instale power-profiles-daemon)".to_string(),
        );
    }
    cmd::run_ok(
        "powerprofilesctl",
        &["set", profile.id()],
        None,
        QUERY_TIMEOUT,
    )?;
    Ok(())
}

/// Fotografia do estado de energia para a página de Configurações.
pub fn snapshot() -> PowerState {
    let (profiles_available, active_profile, profiles) = read_profile_state();
    PowerState {
        battery: battery::read(),
        brightness: read_brightness(),
        profiles_available,
        active_profile,
        profiles,
        capabilities: crate::status::power_capabilities(),
    }
}

/// Executa uma ação de energia/sessão. Para suspender/hibernar/reiniciar/
/// desligar usa `systemctl --no-block` (retorna depois de enfileirar o job e
/// reporta erros de Polkit/DBus).
pub fn perform_action(action: PowerAction) -> Result<String, String> {
    match action {
        PowerAction::Lock => {
            if let Err(err) = crate::lock::spawn_lock_detached() {
                // Fallback para sessões que registram um locker via logind
                // (ex.: swaylock/swayidle configurados manualmente).
                if cmd::has_tool("loginctl") {
                    cmd::run_ok("loginctl", &["lock-session"], None, ACTION_TIMEOUT)?;
                    return Ok("Sessão bloqueada.".to_string());
                }
                return Err(err);
            }
            Ok("Sessão bloqueada.".to_string())
        }
        other => {
            if !cmd::has_tool("systemctl") {
                return Err("'systemctl' não está instalado (systemd)".to_string());
            }
            cmd::run_ok(
                "systemctl",
                &["--no-block", other.systemctl_arg()],
                None,
                ACTION_TIMEOUT,
            )?;
            Ok(format!("{} solicitado.", other.label()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_ids_and_labels_roundtrip() {
        for profile in PowerProfile::ALL {
            assert_eq!(PowerProfile::from_id(profile.id()), Some(profile));
            assert!(!profile.label().is_empty());
        }
        assert_eq!(PowerProfile::from_id("desconhecido"), None);
    }

    #[test]
    fn parses_powerprofiles_list_output() {
        let output = "  performance:\n    Driver:     intel_pstate\n* balanced:\n    Driver:     intel_pstate\n  power-saver:\n    Driver:     intel_pstate\n";
        assert_eq!(
            parse_profiles_list(output),
            vec![
                PowerProfile::Performance,
                PowerProfile::Balanced,
                PowerProfile::PowerSaver,
            ]
        );
    }

    #[test]
    fn parses_brightness_percentages() {
        assert_eq!(percent_from_raw(0, 100), 0);
        assert_eq!(percent_from_raw(50, 100), 50);
        assert_eq!(percent_from_raw(49, 100), 49);
        assert_eq!(percent_from_raw(200, 100), 100);
        assert_eq!(percent_from_raw(1, 0), 0);
        assert_eq!(
            parse_brightnessctl("intel_backlight,backlight,120,75%\n"),
            Some(75)
        );
        assert_eq!(parse_brightnessctl("invalido"), None);
    }

    #[test]
    fn actions_have_systemctl_arguments() {
        assert_eq!(PowerAction::Suspend.systemctl_arg(), "suspend");
        assert_eq!(PowerAction::PowerOff.systemctl_arg(), "poweroff");
        assert!(PowerAction::Reboot.requires_confirmation());
        assert!(!PowerAction::Lock.requires_confirmation());
    }
}
