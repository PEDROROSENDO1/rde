//! Read and control systemd `.service` units (user manager by default, the
//! system manager read-only unless `pkexec` authorises the action).

use std::collections::BTreeMap;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    User,
    System,
}

impl Scope {
    pub fn label(self) -> &'static str {
        match self {
            Self::User => "Usuário",
            Self::System => "Sistema",
        }
    }

}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceAction {
    Start,
    Stop,
    Restart,
    Enable,
    Disable,
}

impl ServiceAction {
    pub fn verb(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
            Self::Enable => "enable",
            Self::Disable => "disable",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Start => "Iniciar",
            Self::Stop => "Parar",
            Self::Restart => "Reiniciar",
            Self::Enable => "Habilitar",
            Self::Disable => "Desabilitar",
        }
    }

}

#[derive(Debug, Clone)]
pub struct ServiceInfo {
    pub unit: String,
    pub description: String,
    pub load_state: String,
    pub active_state: String,
    pub sub_state: String,
    pub unit_file_state: String,
}

impl ServiceInfo {
    fn new(unit: &str) -> Self {
        Self {
            unit: unit.to_string(),
            description: String::new(),
            load_state: String::new(),
            active_state: String::new(),
            sub_state: String::new(),
            unit_file_state: String::new(),
        }
    }

    pub fn is_active(&self) -> bool {
        matches!(
            self.active_state.as_str(),
            "active" | "activating" | "reloading" | "deactivating"
        )
    }

    pub fn is_running(&self) -> bool {
        self.active_state == "active"
    }

    pub fn is_failed(&self) -> bool {
        self.active_state == "failed"
    }

    /// Color category for the row's status dot.
    pub fn state_kind(&self) -> crate::sys::procfs::StateKind {
        use crate::sys::procfs::StateKind;
        if self.is_failed() {
            StateKind::Danger
        } else if self.is_running() {
            StateKind::Active
        } else if matches!(self.active_state.as_str(), "activating" | "deactivating" | "reloading") {
            StateKind::Warning
        } else {
            StateKind::Normal
        }
    }

    pub fn status_label(&self) -> &'static str {
        match self.active_state.as_str() {
            "active" => match self.sub_state.as_str() {
                "running" | "listening" => "Em execução",
                "exited" => "Concluído",
                "waiting" => "Aguardando",
                _ => "Ativo",
            },
            "inactive" => "Parado",
            "failed" => "Falhou",
            "activating" => "Iniciando",
            "deactivating" => "Parando",
            "reloading" => "Recarregando",
            "maintenance" => "Manutenção",
            "refreshing" => "Atualizando",
            _ => "Desconhecido",
        }
    }

    pub fn unit_file_label(&self) -> &'static str {
        match self.unit_file_state.as_str() {
            "enabled" => "Habilitado",
            "enabled-runtime" => "Habilitado (runtime)",
            "disabled" => "Desabilitado",
            "indirect" => "Indireto",
            "static" => "Estático",
            "generated" => "Gerado",
            "transient" => "Temporário",
            "masked" => "Mascarado",
            "masked-runtime" => "Mascarado (runtime)",
            "alias" => "Alias",
            "linked" => "Vinculado",
            "linked-runtime" => "Vinculado (runtime)",
            "bad" => "Inválido",
            "" => "Sem arquivo",
            _ => "Desconhecido",
        }
    }

    pub fn is_enabled(&self) -> bool {
        matches!(
            self.unit_file_state.as_str(),
            "enabled" | "enabled-runtime" | "indirect" | "linked" | "linked-runtime"
        )
    }

    pub fn can_toggle_enabled(&self) -> bool {
        matches!(
            self.unit_file_state.as_str(),
            "enabled" | "enabled-runtime" | "disabled" | "indirect" | "linked" | "linked-runtime"
        )
    }

    pub fn enable_action(&self) -> Option<ServiceAction> {
        if !self.can_toggle_enabled() {
            return None;
        }
        if matches!(
            self.unit_file_state.as_str(),
            "enabled" | "enabled-runtime" | "indirect" | "linked" | "linked-runtime"
        ) {
            Some(ServiceAction::Disable)
        } else {
            Some(ServiceAction::Enable)
        }
    }

}

fn base_command(scope: Scope) -> Command {
    let mut cmd = Command::new("systemctl");
    if scope == Scope::User {
        cmd.arg("--user");
    }
    cmd.args(["--no-pager", "--no-ask-password"])
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .stdin(Stdio::null());
    cmd
}

fn run_list(scope: Scope, args: &[&str]) -> Result<String, String> {
    let mut cmd = base_command(scope);
    cmd.args(args);
    let output = cmd.output().map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            "systemctl não foi encontrado neste sistema.".to_string()
        } else {
            format!("Não foi possível executar systemctl: {err}")
        }
    })?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let message = if !stderr.is_empty() { stderr } else { stdout };
        if message.is_empty() {
            Err(format!(
                "systemctl terminou com código {}.",
                output.status.code().unwrap_or(-1)
            ))
        } else {
            Err(message)
        }
    }
}

/// Lists `.service` units visible in the selected scope, merging unit-file
/// states (enabled/disabled/static/generated) with runtime states.
pub fn list_services(scope: Scope) -> Result<Vec<ServiceInfo>, String> {
    let unit_files = run_list(
        scope,
        &[
            "list-unit-files",
            "--type=service",
            "--all",
            "--no-legend",
            "--no-pager",
            "--plain",
        ],
    )?;
    let units = run_list(
        scope,
        &[
            "list-units",
            "--type=service",
            "--all",
            "--no-legend",
            "--no-pager",
            "--plain",
        ],
    )?;

    let mut list = parse_services(&unit_files, &units);
    list.shrink_to_fit();
    Ok(list)
}

/// Merges `list-unit-files --type=service --all --plain` and
/// `list-units --type=service --all --plain` outputs into one sorted list.
pub fn parse_services(unit_files: &str, units: &str) -> Vec<ServiceInfo> {
    let mut map: BTreeMap<String, ServiceInfo> = BTreeMap::new();

    for line in unit_files.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 2 {
            continue;
        }
        let unit = parts[0];
        // Template units (`foo@.service`) cannot be started without an
        // instance, so they are noise in a service manager list.
        if !unit.ends_with(".service") || unit.ends_with("@.service") {
            continue;
        }
        let entry = map
            .entry(unit.to_string())
            .or_insert_with(|| ServiceInfo::new(unit));
        entry.unit_file_state = parts[1].to_string();
    }

    for line in units.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 4 {
            continue;
        }
        let unit = parts[0];
        if !unit.ends_with(".service") || unit.ends_with("@.service") {
            continue;
        }
        let entry = map
            .entry(unit.to_string())
            .or_insert_with(|| ServiceInfo::new(unit));
        entry.load_state = parts[1].to_string();
        entry.active_state = parts[2].to_string();
        entry.sub_state = parts[3].to_string();
        entry.description = parts[4..].join(" ");
    }

    let mut list: Vec<ServiceInfo> = map
        .into_values()
        .filter(|svc| !(svc.load_state == "not-found" && svc.unit_file_state.is_empty()))
        .collect();

    list.sort_by(|a, b| {
        let rank = |svc: &ServiceInfo| -> u8 {
            if svc.is_failed() {
                0
            } else if svc.is_running() {
                1
            } else if svc.is_active() {
                2
            } else {
                3
            }
        };
        rank(a)
            .cmp(&rank(b))
            .then_with(|| a.unit.to_lowercase().cmp(&b.unit.to_lowercase()))
    });
    list
}

fn current_uid() -> u32 {
    unsafe { libc::geteuid() as u32 }
}

/// Executes start/stop/restart/enable/disable. User units run directly;
/// system units go through `pkexec` (polkit prompts for authentication).
pub fn service_action(
    scope: Scope,
    action: ServiceAction,
    unit: &str,
) -> Result<String, String> {
    if !unit.ends_with(".service")
        || unit.contains(char::is_whitespace)
        || unit.contains('/')
        || unit.starts_with('-')
    {
        return Err(format!("Unidade systemd inválida: {unit}"));
    }

    let output = match scope {
        Scope::User => base_command(scope)
            .arg(action.verb())
            .arg(unit)
            .output(),
        Scope::System if current_uid() == 0 => base_command(scope)
            .arg(action.verb())
            .arg(unit)
            .output(),
        Scope::System => {
            let program = if std::path::Path::new("/usr/bin/systemctl").exists() {
                "/usr/bin/systemctl"
            } else {
                "systemctl"
            };
            Command::new("pkexec")
                .args([program, "--no-pager", "--no-ask-password", action.verb(), unit])
                .env("LC_ALL", "C")
                .stdin(Stdio::null())
                .output()
        }
    };

    let output = match output {
        Ok(output) => output,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(if scope == Scope::System && current_uid() != 0 {
                "pkexec não foi encontrado; instale o polkit para gerenciar serviços do sistema.".to_string()
            } else {
                "systemctl não foi encontrado neste sistema.".to_string()
            });
        }
        Err(err) => return Err(format!("Não foi possível executar a ação: {err}")),
    };

    if output.status.success() {
        return Ok(format!("{}: {}", action.label(), unit));
    }

    let code = output.status.code().unwrap_or(-1);
    if scope == Scope::System && current_uid() != 0 && matches!(code, 126 | 127) {
        return Err("Autenticação administrativa cancelada ou não autorizada.".to_string());
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let message = if !stderr.is_empty() {
        stderr
    } else if !stdout.is_empty() {
        stdout
    } else {
        format!("systemctl terminou com código {code}.")
    };
    Err(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNIT_FILES: &str = "\
app-xapp@autostart.service  generated  -
dbus-broker.service         disabled   enabled
dbus.service                alias      -
foo@.service                disabled   enabled
gpg-agent.service           enabled    enabled
ssh-agent.service           static     -
broken.service              bad        -
";

    const UNITS: &str = "\
dbus-broker.service loaded active running D-Bus User Message Bus
gpg-agent.service   loaded failed failed  GnuPG cryptographic agent
broken.service      not-found inactive dead broken.service
other.service       loaded inactive dead   Other Service
";

    #[test]
    fn parses_and_merges_unit_files_with_runtime_units() {
        let list = parse_services(UNIT_FILES, UNITS);
        assert!(list.iter().all(|svc| svc.unit.ends_with(".service")));
        assert!(list.iter().all(|svc| svc.unit != "foo@.service"));

        let dbus = list.iter().find(|svc| svc.unit == "dbus-broker.service").unwrap();
        assert_eq!(dbus.unit_file_state, "disabled");
        assert_eq!(dbus.active_state, "active");
        assert_eq!(dbus.sub_state, "running");
        assert_eq!(dbus.description, "D-Bus User Message Bus");
        assert!(dbus.is_running());
        assert_eq!(dbus.status_label(), "Em execução");
        assert_eq!(dbus.unit_file_label(), "Desabilitado");
        assert_eq!(dbus.enable_action(), Some(ServiceAction::Enable));

        // Runtime-only unit keeps its state but has no unit-file state.
        let other = list.iter().find(|svc| svc.unit == "other.service").unwrap();
        assert_eq!(other.unit_file_state, "");
        assert_eq!(other.status_label(), "Parado");
        assert_eq!(other.enable_action(), None);

        // not-found without unit file is dropped.
        assert!(list.iter().all(|svc| svc.unit != "broken.service" || !svc.unit_file_state.is_empty()));

        // Failed units sort first, then running, then inactive.
        assert_eq!(list[0].unit, "gpg-agent.service");
        assert!(list[0].is_failed());
        assert_eq!(list[0].state_kind(), crate::sys::procfs::StateKind::Danger);
        assert_eq!(list[1].unit, "dbus-broker.service");
    }

    #[test]
    fn unit_file_states_and_actions() {
        let list = parse_services(UNIT_FILES, "");
        let gpg = list.iter().find(|svc| svc.unit == "gpg-agent.service").unwrap();
        assert!(gpg.is_enabled());
        assert_eq!(gpg.enable_action(), Some(ServiceAction::Disable));
        let ssh = list.iter().find(|svc| svc.unit == "ssh-agent.service").unwrap();
        assert_eq!(ssh.unit_file_label(), "Estático");
        assert_eq!(ssh.enable_action(), None);
        let app = list.iter().find(|svc| svc.unit == "app-xapp@autostart.service").unwrap();
        assert_eq!(app.unit_file_label(), "Gerado");
        assert_eq!(app.enable_action(), None);
    }

    #[test]
    fn invalid_unit_names_rejected_by_action() {
        assert!(service_action(Scope::User, ServiceAction::Stop, "bad name").is_err());
        assert!(service_action(Scope::User, ServiceAction::Stop, "--all").is_err());
        assert!(service_action(Scope::User, ServiceAction::Stop, "foo.socket").is_err());
    }
}
