//! Integração com o NetworkManager via `nmcli`.
//!
//! O shell não mantém um daemon próprio: para listar/trocar redes usamos o
//! `nmcli` já instalado na maioria das distribuições. As chamadas são feitas
//! fora da thread da UI (pelo executor do iced), então uma varredura lenta não
//! trava o desktop. Se o `nmcli` não existir, a interface degrada para o
//! status de rede lido de `/sys` (ver `HardwareStatus`).

use crate::cmd;
use std::collections::HashMap;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WifiNetwork {
    pub ssid: String,
    pub signal: u8,
    pub secured: bool,
    pub active: bool,
}

/// Dispositivo de rede conhecido pelo NetworkManager (Ethernet, Wi-Fi, etc.).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NetworkDevice {
    pub device: String,
    /// `ethernet`, `wifi`, `loopback`, `bridge`...
    pub kind: String,
    /// Estado bruto do NetworkManager (`connected`, `disconnected`, `unmanaged`...).
    pub state: String,
    /// Nome da conexão ativa neste dispositivo, quando houver.
    pub connection: Option<String>,
}

impl NetworkDevice {
    pub fn connected(&self) -> bool {
        self.state.starts_with("connected")
    }

    pub fn kind_label(&self) -> &str {
        match self.kind.as_str() {
            "ethernet" => "Cabo",
            "wifi" => "Wi-Fi",
            "loopback" => "Loopback",
            "bridge" => "Ponte",
            "bond" => "Bond",
            "vlan" => "VLAN",
            "tun" | "wireguard" => "VPN",
            other => other,
        }
    }
}

/// Conexão salva no NetworkManager.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NetworkConnection {
    pub name: String,
    pub kind: String,
    pub device: Option<String>,
    pub active: bool,
}

impl NetworkConnection {
    pub fn kind_label(&self) -> &str {
        match self.kind.as_str() {
            "802-11-wireless" | "wifi" => "Wi-Fi",
            "802-3-ethernet" | "ethernet" => "Cabo",
            "loopback" => "Loopback",
            _ => "Rede",
        }
    }
}

/// Estado completo para a página "Rede e Wi-Fi".
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NetworkOverview {
    pub available: bool,
    pub devices: Vec<NetworkDevice>,
    pub connections: Vec<NetworkConnection>,
    pub wifi: WifiState,
    pub has_wifi_hardware: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WifiState {
    /// `nmcli` disponível.
    pub available: bool,
    /// Rádio Wi-Fi ligado.
    pub enabled: bool,
    /// SSID atualmente conectado.
    pub connected: Option<String>,
    /// Interface Wi-Fi em uso (ex.: `wlan0`).
    pub interface: Option<String>,
    pub networks: Vec<WifiNetwork>,
    /// Uma operação (varredura/conexão) está em andamento.
    pub scanning: bool,
    pub error: Option<String>,
}

impl WifiState {
    pub fn status_label(&self) -> &str {
        if !self.available {
            "NetworkManager indisponível"
        } else if !self.enabled {
            "Desativado"
        } else if let Some(ssid) = &self.connected {
            ssid.as_str()
        } else {
            "Sem conexão"
        }
    }
}

/// O sistema possui hardware Wi-Fi? (interfaces com `wireless`/`phy80211` ou
/// o subsistema `ieee80211`). Evita mostrar Wi-Fi em PCs só com cabo.
pub fn wifi_supported() -> bool {
    static SUPPORTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SUPPORTED.get_or_init(probe_wifi_supported)
}

fn probe_wifi_supported() -> bool {
    use std::path::Path;

    if Path::new("/sys/class/ieee80211")
        .read_dir()
        .map(|mut entries| entries.next().is_some())
        .unwrap_or(false)
    {
        return true;
    }

    if let Ok(entries) = std::fs::read_dir("/sys/class/net") {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.join("wireless").exists() || path.join("phy80211").exists() {
                return true;
            }
        }
    }

    // Fallback para drivers que não expõem os links acima. Consulta o nmcli
    // uma única vez: a presença do hardware não muda a cada 60 s.
    use std::sync::OnceLock;
    static NMCLI_WIFI: OnceLock<bool> = OnceLock::new();
    *NMCLI_WIFI.get_or_init(|| {
        has_nmcli()
            && nmcli(&["-t", "-f", "TYPE", "device", "status"])
                .map(|output| {
                    output.lines().any(|line| {
                        split_terse(line)
                            .first()
                            .is_some_and(|kind| kind.trim() == "wifi")
                    })
                })
                .unwrap_or(false)
    })
}

/// Primeira leitura, sem forçar varredura.
pub fn probe() -> WifiState {
    refresh(false)
}

/// Relê o estado do NetworkManager. Com `rescan`, pede uma varredura nova antes
/// de listar (pode levar alguns segundos; rode fora da thread da UI).
pub fn refresh(rescan: bool) -> WifiState {
    let started = Instant::now();
    if !has_nmcli() {
        return WifiState::default();
    }

    let enabled = nmcli(&["radio", "wifi"])
        .map(|out| out.trim().eq_ignore_ascii_case("enabled"))
        .unwrap_or(false);

    if rescan && enabled {
        // Falha aqui é comum (varredura já em andamento); a lista ainda serve.
        let _ = nmcli_with(&["device", "wifi", "rescan"], false);
    }

    let interface = device_interface();
    let mut networks = if enabled { list_networks() } else { Vec::new() };
    let connected = if enabled {
        networks
            .iter()
            .find(|net| net.active)
            .map(|net| net.ssid.clone())
    } else {
        None
    };

    networks.sort_by_cached_key(|net| {
        (
            !net.active,
            std::cmp::Reverse(net.signal),
            net.ssid.to_lowercase(),
        )
    });

    tracing::debug!(
        elapsed = ?started.elapsed(),
        networks = networks.len(),
        enabled,
        "estado de rede atualizado"
    );

    WifiState {
        available: true,
        enabled,
        connected,
        interface,
        networks,
        scanning: false,
        error: None,
    }
}

/// Liga/desliga o rádio Wi-Fi. Retorna o estado atualizado.
pub fn set_enabled(enabled: bool) -> WifiState {
    let _ = nmcli_with(
        &["radio", "wifi", if enabled { "on" } else { "off" }],
        false,
    );
    refresh(false)
}

/// Conecta a uma rede. A senha é enviada pelo stdin do `nmcli --ask` para não
/// aparecer na linha de comando (visível em `ps`/`/proc`).
pub fn connect(ssid: &str, password: Option<&str>) -> Result<WifiState, String> {
    if ssid.trim().is_empty() {
        return Err("SSID vazio".to_string());
    }

    let password = password.filter(|password| !password.is_empty());
    let mut args = Vec::new();
    if password.is_some() {
        args.push("--ask");
    }
    args.extend(["device", "wifi", "connect", ssid]);
    let stdin = password.map(|password| format!("{password}\n"));
    cmd::run_ok("nmcli", &args, stdin.as_deref(), Duration::from_secs(45))?;
    Ok(refresh(false))
}

/// Desconecta a interface Wi-Fi atual.
pub fn disconnect(interface: &str) -> WifiState {
    let _ = nmcli_with(&["device", "disconnect", interface], false);
    refresh(false)
}

fn split_terse_owned(line: &str) -> Vec<String> {
    split_terse(line)
}

fn read_devices() -> Result<Vec<NetworkDevice>, String> {
    let output = cmd::run(
        "nmcli",
        &[
            "-t",
            "-f",
            "DEVICE,TYPE,STATE,CONNECTION",
            "device",
            "status",
        ],
        None,
        Duration::from_secs(4),
    )?;
    if !output.success {
        return Err(output.message());
    }
    let mut devices = Vec::new();
    for line in output.stdout.lines() {
        let fields = split_terse_owned(line);
        if fields.len() < 3 {
            continue;
        }
        let device = fields[0].trim().to_string();
        if device.is_empty() {
            continue;
        }
        let connection = fields
            .get(3)
            .map(|value| value.trim())
            .filter(|value| !value.is_empty() && *value != "--")
            .map(str::to_string);
        devices.push(NetworkDevice {
            device,
            kind: fields[1].trim().to_string(),
            state: fields[2].trim().to_string(),
            connection,
        });
    }
    devices.sort_by_cached_key(|d| (!d.connected(), d.kind.clone(), d.device.clone()));
    Ok(devices)
}

fn read_connections() -> Result<Vec<NetworkConnection>, String> {
    let output = cmd::run(
        "nmcli",
        &["-t", "-f", "NAME,TYPE,DEVICE", "connection", "show"],
        None,
        Duration::from_secs(4),
    )?;
    if !output.success {
        return Err(output.message());
    }
    let mut connections = Vec::new();
    for line in output.stdout.lines() {
        let fields = split_terse_owned(line);
        if fields.len() < 3 {
            continue;
        }
        let name = fields[0].trim().to_string();
        if name.is_empty() {
            continue;
        }
        let device = fields[2].trim();
        let active = !device.is_empty() && device != "--";
        connections.push(NetworkConnection {
            name,
            kind: fields[1].trim().to_string(),
            device: active.then(|| device.to_string()),
            active,
        });
    }
    connections.sort_by_cached_key(|c| (!c.active, c.name.to_lowercase()));
    Ok(connections)
}

/// Lê dispositivos, conexões salvas e o estado do Wi-Fi para a página de
/// Configurações. Nunca falha: se o `nmcli` não existir/responder, devolve
/// `available = false` com a mensagem em `wifi.error`.
pub fn overview() -> NetworkOverview {
    if !cmd::has_tool("nmcli") {
        return NetworkOverview::default();
    }
    let devices = read_devices().unwrap_or_default();
    let connections = read_connections().unwrap_or_default();
    let available = !devices.is_empty() || !connections.is_empty() || has_nmcli();
    NetworkOverview {
        available: available && has_nmcli(),
        devices,
        connections,
        wifi: refresh(false),
        has_wifi_hardware: wifi_supported(),
    }
}

/// Liga/desliga o rádio Wi-Fi com erro legível (para Configurações).
pub fn set_wifi_enabled(enabled: bool) -> Result<NetworkOverview, String> {
    cmd::run_ok(
        "nmcli",
        &["radio", "wifi", if enabled { "on" } else { "off" }],
        None,
        Duration::from_secs(8),
    )?;
    Ok(overview())
}

/// Atualiza a lista de redes Wi-Fi. Pede uma varredura ao NetworkManager e
/// espera um pouco antes de listar; rode fora da thread da UI.
pub fn scan_wifi() -> NetworkOverview {
    let wifi = refresh(true);
    let mut state = overview();
    state.wifi = wifi;
    state
}

/// Conecta-se a uma rede Wi-Fi a partir de Configurações. A senha é enviada
/// por stdin; nunca aparece em `/proc/<pid>/cmdline`.
pub fn connect_wifi(ssid: &str, password: Option<&str>) -> Result<NetworkOverview, String> {
    connect(ssid, password)?;
    Ok(overview())
}

/// Desconecta o dispositivo Wi-Fi (ou outro dispositivo) e devolve o estado.
pub fn disconnect_device(device: &str) -> Result<NetworkOverview, String> {
    if device.trim().is_empty() {
        return Err("dispositivo vazio".to_string());
    }
    cmd::run_ok(
        "nmcli",
        &["device", "disconnect", device],
        None,
        Duration::from_secs(12),
    )?;
    Ok(overview())
}

/// Desconecta a interface Wi-Fi atual, se houver.
pub fn disconnect_wifi() -> Result<NetworkOverview, String> {
    let wifi = refresh(false);
    let Some(interface) = wifi.interface else {
        return Err("nenhum dispositivo Wi-Fi encontrado".to_string());
    };
    disconnect_device(&interface)
}

/// Ativa uma conexão salva (cabo, Wi-Fi já configurado etc.).
pub fn activate_connection(name: &str) -> Result<NetworkOverview, String> {
    if name.trim().is_empty() {
        return Err("conexão vazia".to_string());
    }
    cmd::run_ok(
        "nmcli",
        &["connection", "up", name],
        None,
        Duration::from_secs(45),
    )?;
    Ok(overview())
}

/// Desativa uma conexão ativa sem apagá-la.
pub fn deactivate_connection(name: &str) -> Result<NetworkOverview, String> {
    if name.trim().is_empty() {
        return Err("conexão vazia".to_string());
    }
    cmd::run_ok(
        "nmcli",
        &["connection", "down", name],
        None,
        Duration::from_secs(20),
    )?;
    Ok(overview())
}

/// Remove uma conexão salva (ex.: "esquecer" uma rede Wi-Fi).
pub fn delete_connection(name: &str) -> Result<NetworkOverview, String> {
    if name.trim().is_empty() {
        return Err("conexão vazia".to_string());
    }
    cmd::run_ok(
        "nmcli",
        &["connection", "delete", name],
        None,
        Duration::from_secs(15),
    )?;
    Ok(overview())
}

fn list_networks() -> Vec<WifiNetwork> {
    let Ok(output) = nmcli(&[
        "-t",
        "-f",
        "IN-USE,SSID,SIGNAL,SECURITY",
        "device",
        "wifi",
        "list",
    ]) else {
        return Vec::new();
    };

    let mut networks: Vec<WifiNetwork> = Vec::with_capacity(16);
    let mut by_ssid: HashMap<String, usize> = HashMap::new();

    for line in output.lines() {
        let fields = split_terse(line);
        if fields.len() < 4 {
            continue;
        }

        let active = fields[0].trim() == "*";
        let ssid = fields[1].trim().to_string();
        if ssid.is_empty() {
            continue;
        }
        let signal = fields[2].trim().parse::<u8>().unwrap_or(0).min(100);
        let security = fields[3].trim();
        let secured = !security.is_empty() && security != "--";

        if let Some(&index) = by_ssid.get(&ssid) {
            let existing = &mut networks[index];
            if signal > existing.signal {
                existing.signal = signal;
            }
            existing.active |= active;
            existing.secured |= secured;
            continue;
        }

        by_ssid.insert(ssid.clone(), networks.len());
        networks.push(WifiNetwork {
            ssid,
            signal,
            secured,
            active,
        });
    }

    networks.truncate(12);
    networks
}

fn device_interface() -> Option<String> {
    let Ok(output) = nmcli(&["-t", "-f", "DEVICE,TYPE,STATE", "device", "status"]) else {
        return None;
    };

    let mut fallback = None;
    for line in output.lines() {
        let fields = split_terse(line);
        if fields.len() < 3 {
            continue;
        }
        if fields[1].trim() == "wifi" {
            let state = fields[2].trim();
            if state.eq_ignore_ascii_case("connected") || state.eq_ignore_ascii_case("connecting") {
                return Some(fields[0].trim().to_string());
            }
            fallback.get_or_insert_with(|| fields[0].trim().to_string());
        }
    }

    fallback
}

/// Separa campos do modo `-t` do nmcli respeitando escapes (`\:` e `\\`).
fn split_terse(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut escaped = false;

    for ch in line.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == ':' {
            fields.push(std::mem::take(&mut current));
        } else {
            current.push(ch);
        }
    }
    fields.push(current);
    fields
}

fn nmcli(args: &[&str]) -> Result<String, ()> {
    nmcli_with(args, true)
}

fn nmcli_with(args: &[&str], capture: bool) -> Result<String, ()> {
    let mut cmd = Command::new("nmcli");
    cmd.args(args).stdin(Stdio::null());
    if capture {
        let output = cmd.output().map_err(|_| ())?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).to_string())
        } else {
            Err(())
        }
    } else {
        cmd.stdout(Stdio::null()).stderr(Stdio::null());
        cmd.status().map_err(|_| ())?;
        Ok(String::new())
    }
}

fn has_nmcli() -> bool {
    use std::sync::OnceLock;
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        Command::new("nmcli")
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    })
}

#[cfg(test)]
mod tests {
    use super::split_terse;

    #[test]
    fn terse_parser_respects_escapes() {
        assert_eq!(
            split_terse(r"*:Minha\:Rede\\Casa:82:WPA2"),
            vec![
                "*".to_string(),
                "Minha:Rede\\Casa".to_string(),
                "82".to_string(),
                "WPA2".to_string()
            ]
        );
    }

    #[test]
    fn terse_parser_keeps_empty_fields() {
        assert_eq!(
            split_terse(":Rede Aberta:40:"),
            vec![
                String::new(),
                "Rede Aberta".to_string(),
                "40".to_string(),
                String::new()
            ]
        );
    }
}
