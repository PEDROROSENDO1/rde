//! Bluetooth via `bluetoothctl` (BlueZ).
//!
//! As operações rodam em `Task`s do iced para não bloquear a UI. O agente de
//! pareamento usado é `NoInputNoOutput` (adequado a fones, controles e
//! teclados sem PIN); dispositivos que exigem confirmar um código na tela
//! podem falhar e são reportados com a mensagem do BlueZ.

use crate::cmd;
use std::time::Duration;

const QUERY_TIMEOUT: Duration = Duration::from_secs(3);
const ACTION_TIMEOUT: Duration = Duration::from_secs(20);
const PAIR_TIMEOUT: Duration = Duration::from_secs(35);
const SCAN_SECONDS: u8 = 6;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BluetoothDevice {
    pub address: String,
    pub name: String,
    pub paired: bool,
    pub trusted: bool,
    pub connected: bool,
    pub blocked: bool,
    /// Nome do ícone sugerido pelo BlueZ (ex.: `audio-headset`, `input-gaming`).
    pub icon: Option<String>,
}

impl BluetoothDevice {
    pub fn display_name(&self) -> &str {
        let name = self.name.trim();
        if name.is_empty() { &self.address } else { name }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BluetoothState {
    /// `bluetoothctl` existe e há um controlador padrão.
    pub available: bool,
    pub powered: bool,
    pub discoverable: bool,
    pub pairable: bool,
    pub discovering: bool,
    pub controller_name: Option<String>,
    pub controller_address: Option<String>,
    pub devices: Vec<BluetoothDevice>,
}

impl BluetoothState {
    pub fn status_label(&self) -> &str {
        if !self.available {
            "Bluetooth indisponível"
        } else if !self.powered {
            "Desligado"
        } else {
            "Ligado"
        }
    }
}

fn field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let prefix = format!("{key}:");
    text.lines()
        .find_map(|line| line.trim().strip_prefix(&prefix).map(|value| value.trim()))
}

fn yes_no(value: Option<&str>) -> bool {
    value.is_some_and(|value| value.eq_ignore_ascii_case("yes"))
}

/// Lê o estado do controlador e dos dispositivos conhecidos.
pub fn snapshot() -> BluetoothState {
    if !cmd::has_tool("bluetoothctl") {
        return BluetoothState::default();
    }
    let Ok(show) = cmd::run("bluetoothctl", &["show"], None, QUERY_TIMEOUT) else {
        return BluetoothState::default();
    };
    if !show.success || !show.stdout.contains("Controller ") {
        return BluetoothState::default();
    }

    let devices_output = cmd::run("bluetoothctl", &["devices"], None, QUERY_TIMEOUT)
        .ok()
        .filter(|out| out.success)
        .map(|out| out.stdout)
        .unwrap_or_default();

    let mut devices = Vec::new();
    for line in devices_output.lines() {
        let Some(address) = parse_device_line(line) else {
            continue;
        };
        devices.push(read_device(&address, line));
    }

    devices.sort_by_cached_key(|device| {
        (
            !device.connected,
            !device.paired,
            device.display_name().to_lowercase(),
        )
    });

    BluetoothState {
        available: true,
        powered: yes_no(field(&show.stdout, "Powered")),
        discoverable: yes_no(field(&show.stdout, "Discoverable")),
        pairable: yes_no(field(&show.stdout, "Pairable")),
        discovering: yes_no(field(&show.stdout, "Discovering")),
        controller_name: field(&show.stdout, "Alias")
            .or_else(|| field(&show.stdout, "Name"))
            .map(str::to_string),
        controller_address: field(&show.stdout, "Address").map(str::to_string),
        devices,
    }
}

fn parse_device_line(line: &str) -> Option<String> {
    let mut parts = line.trim().splitn(3, ' ');
    if parts.next()? != "Device" {
        return None;
    }
    let address = parts.next()?.trim();
    is_mac(address).then(|| address.to_string())
}

fn is_mac(address: &str) -> bool {
    address.len() == 17
        && address.split(':').count() == 6
        && address
            .split(':')
            .all(|part| part.len() == 2 && part.chars().all(|c| c.is_ascii_hexdigit()))
}

fn read_device(address: &str, device_line: &str) -> BluetoothDevice {
    let fallback_name = device_line
        .trim()
        .strip_prefix("Device ")
        .and_then(|rest| rest.get(address.len() + 1..))
        .unwrap_or("")
        .trim()
        .to_string();

    let info = cmd::run("bluetoothctl", &["info", address], None, QUERY_TIMEOUT)
        .ok()
        .filter(|out| out.success)
        .map(|out| out.stdout)
        .unwrap_or_default();

    let name = field(&info, "Alias")
        .or_else(|| field(&info, "Name"))
        .map(str::to_string)
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(fallback_name);

    BluetoothDevice {
        address: address.to_string(),
        name,
        paired: yes_no(field(&info, "Paired")),
        trusted: yes_no(field(&info, "Trusted")),
        connected: yes_no(field(&info, "Connected")),
        blocked: yes_no(field(&info, "Blocked")),
        icon: field(&info, "Icon").map(str::to_string),
    }
}

fn ensure_available() -> Result<(), String> {
    if !cmd::has_tool("bluetoothctl") {
        return Err("bluetoothctl não está instalado (instale bluez e bluez-utils)".to_string());
    }
    Ok(())
}

/// Executa um comando do bluetoothctl e transforma saídas de erro em `Err`.
fn action(args: &[&str], timeout: Duration) -> Result<String, String> {
    ensure_available()?;
    let output = cmd::run("bluetoothctl", args, None, timeout)?;
    let combined = format!("{}\n{}", output.stdout, output.stderr);
    let lower = combined.to_lowercase();
    let failed = !output.success
        || lower.contains("failed")
        || lower.contains("not available")
        || lower.contains("no default controller")
        || lower.contains("invalid");
    if failed {
        let detail = output.message();
        return Err(if detail.is_empty() {
            "operação Bluetooth falhou".to_string()
        } else {
            detail
        });
    }
    Ok(combined)
}

pub fn set_powered(powered: bool) -> Result<BluetoothState, String> {
    action(
        &["power", if powered { "on" } else { "off" }],
        ACTION_TIMEOUT,
    )?;
    Ok(snapshot())
}

pub fn set_discoverable(enabled: bool) -> Result<BluetoothState, String> {
    action(
        &["discoverable", if enabled { "on" } else { "off" }],
        ACTION_TIMEOUT,
    )?;
    Ok(snapshot())
}

pub fn set_pairable(enabled: bool) -> Result<BluetoothState, String> {
    action(
        &["pairable", if enabled { "on" } else { "off" }],
        ACTION_TIMEOUT,
    )?;
    Ok(snapshot())
}

/// Faz uma varredura curta (bloqueante por alguns segundos; chame em `Task`).
pub fn scan() -> Result<BluetoothState, String> {
    ensure_available()?;
    let timeout = format!("{}", SCAN_SECONDS + 4);
    let output = cmd::run(
        "bluetoothctl",
        &["--timeout", &timeout, "scan", "on"],
        None,
        Duration::from_secs(u64::from(SCAN_SECONDS) + 8),
    )?;
    if !output.success {
        let detail = output.message();
        if !detail.is_empty() {
            return Err(detail);
        }
    }
    Ok(snapshot())
}

/// Pareia e marca como confiável um dispositivo usando um agente sem
/// interação. A saída do BlueZ é inspecionada para detectar falhas mesmo
/// quando o `bluetoothctl` retorna código 0.
pub fn pair(address: &str) -> Result<BluetoothState, String> {
    ensure_available()?;
    if !is_mac(address) {
        return Err("endereço Bluetooth inválido".to_string());
    }
    let script =
        format!("agent NoInputNoOutput\ndefault-agent\npair {address}\ntrust {address}\nquit\n");
    let output = cmd::run("bluetoothctl", &[], Some(&script), PAIR_TIMEOUT)?;
    let combined = format!("{}\n{}", output.stdout, output.stderr);
    let lower = combined.to_lowercase();
    let paired = lower.contains("pairing successful") || lower.contains("alreadyexists");
    let failed = lower.contains("failed to pair")
        || lower.contains("not available")
        || lower.contains("no default controller")
        || lower.contains("authenticationfailed")
        || (!paired && !output.success);
    if failed || !paired {
        let detail = output.message();
        return Err(if detail.is_empty() {
            "não foi possível parear o dispositivo".to_string()
        } else {
            detail
        });
    }
    Ok(snapshot())
}

pub fn connect(address: &str) -> Result<BluetoothState, String> {
    if !is_mac(address) {
        return Err("endereço Bluetooth inválido".to_string());
    }
    action(&["connect", address], ACTION_TIMEOUT)?;
    Ok(snapshot())
}

pub fn disconnect(address: &str) -> Result<BluetoothState, String> {
    if !is_mac(address) {
        return Err("endereço Bluetooth inválido".to_string());
    }
    action(&["disconnect", address], ACTION_TIMEOUT)?;
    Ok(snapshot())
}

pub fn set_trusted(address: &str, trusted: bool) -> Result<BluetoothState, String> {
    if !is_mac(address) {
        return Err("endereço Bluetooth inválido".to_string());
    }
    action(
        &[if trusted { "trust" } else { "untrust" }, address],
        ACTION_TIMEOUT,
    )?;
    Ok(snapshot())
}

pub fn remove(address: &str) -> Result<BluetoothState, String> {
    if !is_mac(address) {
        return Err("endereço Bluetooth inválido".to_string());
    }
    action(&["remove", address], ACTION_TIMEOUT)?;
    Ok(snapshot())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_controller_show_fields() {
        let output = "Controller 00:1A:7D:DA:71:13 (public)\n\tName: archlinux\n\tAlias: archlinux\n\tPowered: yes\n\tDiscoverable: no\n\tPairable: yes\n\tDiscovering: no\n\tAddress: 00:1A:7D:DA:71:13\n";
        assert_eq!(field(output, "Powered"), Some("yes"));
        assert_eq!(field(output, "Alias"), Some("archlinux"));
        assert!(yes_no(field(output, "Pairable")));
        assert!(!yes_no(field(output, "Discoverable")));
        assert_eq!(field(output, "Missing"), None);
    }

    #[test]
    fn parses_device_lines_and_validates_mac() {
        let line = "Device DC:0C:2D:4E:A3:BB Wireless Controller";
        assert_eq!(
            parse_device_line(line).as_deref(),
            Some("DC:0C:2D:4E:A3:BB")
        );
        assert_eq!(parse_device_line("Device AA:BB nome"), None);
        assert!(is_mac("00:1A:7D:DA:71:13"));
        assert!(!is_mac("00:1A:7D:DA:71"));
        assert!(!is_mac("não-é-mac"));
    }
}
