//! Gerenciamento de discos, pendrives e partições.
//!
//! A enumeração usa `lsblk -J` (util-linux), que fornece a árvore completa de
//! discos/partições mesmo para volumes desmontados. As operações de montagem,
//! desmontagem e formatação usam as ferramentas padrão (`mount`, `umount`,
//! `wipefs`, `mkfs.*`) executadas diretamente quando possível ou elevadas via
//! `pkexec`; se não houver agente Polkit, o app pode fornecer uma senha de
//! `sudo` (enviada apenas por stdin e nunca armazenada).

use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

/// Sistemas de arquivos suportados pelo diálogo de formatação.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Filesystem {
    Ext4,
    Exfat,
    Ntfs,
    Vfat,
    Btrfs,
}

impl Filesystem {
    pub const ALL: [Self; 5] = [Self::Ext4, Self::Exfat, Self::Ntfs, Self::Vfat, Self::Btrfs];

    pub fn id(self) -> &'static str {
        match self {
            Self::Ext4 => "ext4",
            Self::Exfat => "exfat",
            Self::Ntfs => "ntfs",
            Self::Vfat => "vfat",
            Self::Btrfs => "btrfs",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Ext4 => "Ext4",
            Self::Exfat => "exFAT",
            Self::Ntfs => "NTFS",
            Self::Vfat => "FAT32",
            Self::Btrfs => "Btrfs",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Ext4 => "Linux · confiável e simples",
            Self::Exfat => "Windows, macOS e Linux · arquivos grandes",
            Self::Ntfs => "Windows · compatível com arquivos grandes",
            Self::Vfat => "Compatível com quase tudo · limite de 4 GB por arquivo",
            Self::Btrfs => "Linux · snapshots e compressão",
        }
    }

    pub fn max_label_chars(self) -> usize {
        match self {
            Self::Vfat => 11,
            Self::Exfat => 11,
            Self::Ntfs => 32,
            Self::Ext4 => 16,
            Self::Btrfs => 64,
        }
    }

    /// Pacote que fornece a ferramenta `mkfs.*` correspondente.
    pub fn tool_package(self) -> &'static str {
        match self {
            Self::Ext4 => "e2fsprogs",
            Self::Exfat => "exfatprogs",
            Self::Ntfs => "ntfs-3g",
            Self::Vfat => "dosfstools",
            Self::Btrfs => "btrfs-progs",
        }
    }
}

/// Erro de operação de armazenamento, com indicação se o app deve pedir
/// autenticação administrativa (`sudo`) ao usuário.
#[derive(Debug, Clone)]
pub struct StorageError {
    pub message: String,
    pub needs_password: bool,
}

impl StorageError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            needs_password: false,
        }
    }

    pub fn password(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            needs_password: true,
        }
    }
}

impl std::fmt::Display for StorageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

pub type StorageResult<T> = Result<T, StorageError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskInfo {
    pub name: String,
    pub path: PathBuf,
    pub model: Option<String>,
    pub vendor: Option<String>,
    pub serial: Option<String>,
    pub transport: Option<String>,
    pub size: u64,
    pub removable: bool,
    pub read_only: bool,
    pub system: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeInfo {
    pub name: String,
    pub path: PathBuf,
    pub disk_name: String,
    pub disk_path: PathBuf,
    pub size: u64,
    pub fs_type: Option<String>,
    pub label: Option<String>,
    pub uuid: Option<String>,
    pub mount_points: Vec<PathBuf>,
    pub read_only: bool,
    pub removable: bool,
    pub system: bool,
    pub whole_disk: bool,
}

impl VolumeInfo {
    pub fn is_mounted(&self) -> bool {
        !self.mount_points.is_empty()
    }

    /// Nome amigável: rótulo do volume, ou o nome do dispositivo.
    pub fn title(&self) -> String {
        self.label
            .as_deref()
            .map(str::trim)
            .filter(|label| !label.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                if self.whole_disk {
                    format!("Disco {}", self.name)
                } else {
                    format!("Volume {}", self.name)
                }
            })
    }

    pub fn filesystem_label(&self) -> String {
        match self.fs_type.as_deref() {
            None | Some("") => "Sem sistema de arquivos".to_string(),
            Some("iso9660") => "ISO 9660".to_string(),
            Some("vfat") => "FAT".to_string(),
            Some("exfat") => "exFAT".to_string(),
            Some("ntfs") | Some("ntfs3") => "NTFS".to_string(),
            Some("ext4") => "Ext4".to_string(),
            Some("btrfs") => "Btrfs".to_string(),
            Some("xfs") => "XFS".to_string(),
            Some("f2fs") => "F2FS".to_string(),
            Some("udf") => "UDF".to_string(),
            Some("crypto_LUKS") => "LUKS".to_string(),
            Some(other) => other.to_uppercase(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskGroup {
    pub disk: DiskInfo,
    pub volumes: Vec<VolumeInfo>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiskSnapshot {
    pub groups: Vec<DiskGroup>,
}

impl DiskSnapshot {
    pub fn removable_groups(&self) -> impl Iterator<Item = &DiskGroup> {
        self.groups.iter().filter(|group| group.disk.removable)
    }

    pub fn internal_groups(&self) -> impl Iterator<Item = &DiskGroup> {
        self.groups.iter().filter(|group| !group.disk.removable)
    }

    pub fn volumes(&self) -> impl Iterator<Item = &VolumeInfo> {
        self.groups.iter().flat_map(|group| group.volumes.iter())
    }

    pub fn removable_volumes(&self) -> impl Iterator<Item = &VolumeInfo> {
        self.volumes().filter(|volume| volume.removable)
    }

    pub fn find_volume(&self, path: &Path) -> Option<&VolumeInfo> {
        self.volumes().find(|volume| volume.path == path)
    }

    pub fn find_group_for_volume(&self, path: &Path) -> Option<&DiskGroup> {
        self.groups
            .iter()
            .find(|group| group.volumes.iter().any(|volume| volume.path == path))
    }
}

// ---------------------------------------------------------------------------
// Enumeração via lsblk
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
struct RawLsblk {
    #[serde(default)]
    blockdevices: Vec<RawNode>,
}

#[derive(Debug, Default, Deserialize)]
struct RawNode {
    #[serde(default)]
    name: String,
    #[serde(default)]
    kname: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    ro: bool,
    #[serde(default)]
    rm: bool,
    #[serde(default)]
    hotplug: bool,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    vendor: Option<String>,
    #[serde(default)]
    serial: Option<String>,
    #[serde(default)]
    tran: Option<String>,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    uuid: Option<String>,
    #[serde(default)]
    fstype: Option<String>,
    #[serde(default)]
    mountpoints: Option<Vec<Option<String>>>,
    #[serde(default)]
    mountpoint: Option<String>,
    #[serde(default)]
    children: Option<Vec<RawNode>>,
}

impl RawNode {
    fn node_name(&self) -> String {
        if !self.kname.is_empty() {
            self.kname.clone()
        } else {
            self.name.clone()
        }
    }

    fn node_path(&self) -> PathBuf {
        self.path
            .as_deref()
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/dev").join(self.node_name()))
    }

    fn mounts(&self) -> Vec<PathBuf> {
        let mut mounts: Vec<PathBuf> = self
            .mountpoints
            .iter()
            .flatten()
            .flatten()
            .filter(|mount| !mount.is_empty())
            .map(PathBuf::from)
            .collect();
        if mounts.is_empty()
            && let Some(mount) = self.mountpoint.as_deref().filter(|m| !m.is_empty())
        {
            mounts.push(PathBuf::from(mount));
        }
        mounts.sort();
        mounts.dedup();
        mounts
    }

    fn clean_fstype(&self) -> Option<String> {
        clean_opt(self.fstype.as_deref())
    }

    fn clean_label(&self) -> Option<String> {
        clean_opt(self.label.as_deref())
    }

    fn clean_uuid(&self) -> Option<String> {
        clean_opt(self.uuid.as_deref())
    }

    fn children(&self) -> &[RawNode] {
        self.children.as_deref().unwrap_or(&[])
    }

    fn any_descendant(&self, predicate: fn(&RawNode) -> bool) -> bool {
        self.children()
            .iter()
            .any(|child| predicate(child) || child.any_descendant(predicate))
    }
}

fn clean_opt(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn is_critical_mountpoint(path: &Path) -> bool {
    let text = path.to_string_lossy();
    matches!(
        text.as_ref(),
        "/" | "/boot"
            | "/boot/efi"
            | "/home"
            | "/usr"
            | "/var"
            | "/etc"
            | "/opt"
            | "/srv"
            | "/root"
    ) || text.starts_with("/boot/")
        || text.starts_with("/usr/")
        || text.starts_with("/var/")
        || text.starts_with("/etc/")
}

fn visit_raw<'a>(nodes: &'a [RawNode], visit: &mut impl FnMut(&'a RawNode)) {
    for node in nodes {
        visit(node);
        visit_raw(node.children(), visit);
    }
}

fn node_is_system(node: &RawNode, critical_uuids: &HashSet<String>) -> bool {
    node.mounts()
        .iter()
        .any(|mount| is_critical_mountpoint(mount))
        || node
            .clean_uuid()
            .is_some_and(|uuid| critical_uuids.contains(&uuid))
}

fn node_removable(node: &RawNode) -> bool {
    node.rm
        || node.hotplug
        || node
            .tran
            .as_deref()
            .is_some_and(|tran| tran.eq_ignore_ascii_case("usb"))
}

fn is_ignored_top_level(node: &RawNode) -> bool {
    let name = node.node_name();
    let path = node.node_path();
    let kind = node.kind.as_str();
    kind == "loop"
        || kind == "ram"
        || name.starts_with("zram")
        || name.starts_with("loop")
        || path.starts_with("/dev/loop")
        || path.starts_with("/dev/zram")
        || node.size == 0
        || !matches!(kind, "disk" | "rom" | "crypt" | "lvm")
}

fn system_flags(raw: &RawLsblk) -> HashSet<String> {
    let mut critical_uuids = HashSet::new();
    visit_raw(&raw.blockdevices, &mut |node| {
        if node
            .mounts()
            .iter()
            .any(|mount| is_critical_mountpoint(mount))
            && let Some(uuid) = node.clean_uuid()
        {
            critical_uuids.insert(uuid);
        }
    });
    critical_uuids
}

fn collect_volumes(
    node: &RawNode,
    disk: &RawNode,
    disk_removable: bool,
    critical_uuids: &HashSet<String>,
    out: &mut Vec<VolumeInfo>,
) {
    let children = node.children();
    if children.is_empty() || node.clean_fstype().is_some() || !node.mounts().is_empty() {
        out.push(volume_from_node(
            node,
            disk,
            disk_removable,
            critical_uuids,
            false,
        ));
    }
    for child in children {
        collect_volumes(child, disk, disk_removable, critical_uuids, out);
    }
}

fn volume_from_node(
    node: &RawNode,
    disk: &RawNode,
    disk_removable: bool,
    critical_uuids: &HashSet<String>,
    whole_disk: bool,
) -> VolumeInfo {
    let mut removable = disk_removable || node_removable(node);
    removable |= node.any_descendant(node_removable);
    VolumeInfo {
        name: node.node_name(),
        path: node.node_path(),
        disk_name: disk.node_name(),
        disk_path: disk.node_path(),
        size: node.size,
        fs_type: node.clean_fstype(),
        label: node.clean_label(),
        uuid: node.clean_uuid(),
        mount_points: node.mounts(),
        read_only: node.ro,
        removable,
        system: node_is_system(node, critical_uuids),
        whole_disk,
    }
}

fn parse_lsblk_json(text: &str) -> Result<DiskSnapshot, String> {
    let raw: RawLsblk =
        serde_json::from_str(text).map_err(|err| format!("Resposta inválida do lsblk: {err}"))?;
    let critical_uuids = system_flags(&raw);
    let mut groups = Vec::new();

    for disk in &raw.blockdevices {
        if is_ignored_top_level(disk) {
            continue;
        }
        let disk_removable = node_removable(disk) || disk.any_descendant(node_removable);

        let mut volumes = Vec::new();
        if disk.children().is_empty() {
            // Disco sem tabela de partições (ou sem partições reconhecidas):
            // ainda precisa aparecer para permitir montar/formatar o disco todo.
            volumes.push(volume_from_node(
                disk,
                disk,
                disk_removable,
                &critical_uuids,
                true,
            ));
        } else {
            for child in disk.children() {
                collect_volumes(child, disk, disk_removable, &critical_uuids, &mut volumes);
            }
            if volumes.is_empty() {
                volumes.push(volume_from_node(
                    disk,
                    disk,
                    disk_removable,
                    &critical_uuids,
                    true,
                ));
            }
        }

        let system = volumes.iter().any(|volume| volume.system);
        groups.push(DiskGroup {
            disk: DiskInfo {
                name: disk.node_name(),
                path: disk.node_path(),
                model: clean_opt(disk.model.as_deref()),
                vendor: clean_opt(disk.vendor.as_deref()),
                serial: clean_opt(disk.serial.as_deref()),
                transport: clean_opt(disk.tran.as_deref()),
                size: disk.size,
                removable: disk_removable,
                read_only: disk.ro,
                system,
            },
            volumes,
        });
    }

    Ok(DiskSnapshot { groups })
}

/// Lê a árvore atual de discos e partições do sistema.
pub fn list_devices() -> Result<DiskSnapshot, String> {
    let output = match lsblk([
        "NAME",
        "KNAME",
        "PATH",
        "TYPE",
        "SIZE",
        "RO",
        "RM",
        "HOTPLUG",
        "MODEL",
        "VENDOR",
        "SERIAL",
        "TRAN",
        "LABEL",
        "UUID",
        "FSTYPE",
        "MOUNTPOINTS",
        "PARTLABEL",
        "PARTTYPE",
        "PKNAME",
    ]) {
        Ok(output) => output,
        // Só tenta a coluna legada `MOUNTPOINT` se o lsblk existe mas a
        // combinação de colunas falhou; evita executar de novo quando o
        // binário nem está instalado.
        Err(err) if !err.contains("não foi encontrado") => lsblk([
            "NAME",
            "KNAME",
            "PATH",
            "TYPE",
            "SIZE",
            "RO",
            "RM",
            "HOTPLUG",
            "MODEL",
            "VENDOR",
            "SERIAL",
            "TRAN",
            "LABEL",
            "UUID",
            "FSTYPE",
            "MOUNTPOINT",
            "PARTLABEL",
            "PARTTYPE",
            "PKNAME",
        ])?,
        Err(err) => return Err(err),
    };
    parse_lsblk_json(&output)
}

fn lsblk<const N: usize>(columns: [&str; N]) -> Result<String, String> {
    let output = Command::new("lsblk")
        .env("LC_ALL", "C")
        .arg("-J")
        .arg("-b")
        .arg("-o")
        .arg(columns.join(","))
        .output()
        .map_err(|err| match err.kind() {
            io::ErrorKind::NotFound => {
                "O comando lsblk não foi encontrado (instale util-linux).".to_string()
            }
            _ => format!("Não foi possível executar lsblk: {err}"),
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("lsblk falhou: {}", stderr.trim()));
    }
    String::from_utf8(output.stdout)
        .map_err(|_| "A saída do lsblk não está em UTF-8 válido.".to_string())
}

// ---------------------------------------------------------------------------
// Ferramentas e validação de formatação
// ---------------------------------------------------------------------------

fn program_candidates(name: &str) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut candidates = Vec::new();
    if let Some(path) = env::var_os("PATH") {
        for dir in env::split_paths(&path) {
            let candidate = dir.join(name);
            if seen.insert(candidate.clone()) {
                candidates.push(candidate);
            }
        }
    }
    for dir in [
        "/usr/local/sbin",
        "/usr/local/bin",
        "/usr/sbin",
        "/usr/bin",
        "/sbin",
        "/bin",
    ] {
        let candidate = PathBuf::from(dir).join(name);
        if seen.insert(candidate.clone()) {
            candidates.push(candidate);
        }
    }
    candidates
}

fn find_program(name: &str) -> Option<PathBuf> {
    program_candidates(name)
        .into_iter()
        .find(|candidate| candidate.is_file())
}

fn mkfs_program(filesystem: Filesystem) -> Option<PathBuf> {
    let names: &[&str] = match filesystem {
        Filesystem::Ext4 => &["mkfs.ext4"],
        Filesystem::Exfat => &["mkfs.exfat", "mkexfatfs"],
        Filesystem::Ntfs => &["mkfs.ntfs"],
        Filesystem::Vfat => &["mkfs.vfat", "mkfs.fat"],
        Filesystem::Btrfs => &["mkfs.btrfs"],
    };
    names.iter().find_map(|name| find_program(name))
}

/// Sistemas de arquivos cujas ferramentas `mkfs.*` estão instaladas.
///
/// O resultado é cacheado por processo: o app consultava essa varredura de
/// `PATH` em cada abertura/atualização da página de dispositivos.
pub fn available_filesystems() -> Vec<Filesystem> {
    static AVAILABLE: OnceLock<Vec<Filesystem>> = OnceLock::new();
    AVAILABLE
        .get_or_init(|| {
            Filesystem::ALL
                .into_iter()
                .filter(|filesystem| mkfs_program(*filesystem).is_some())
                .collect()
        })
        .clone()
}

pub fn is_filesystem_available(filesystem: Filesystem) -> bool {
    available_filesystems().contains(&filesystem)
}

pub fn validate_label(filesystem: Filesystem, label: &str) -> Result<(), String> {
    if label
        .chars()
        .any(|ch| ch == '/' || ch == '\0' || ch.is_control())
    {
        return Err("O rótulo não pode conter “/” nem caracteres de controle.".to_string());
    }
    let max = filesystem.max_label_chars();
    if label.chars().count() > max {
        return Err(format!(
            "O rótulo de {} deve ter no máximo {max} caractere(s).",
            filesystem.label()
        ));
    }
    Ok(())
}

fn mkfs_args(
    filesystem: Filesystem,
    label: &str,
    device: &Path,
    size: u64,
) -> Result<Vec<OsString>, String> {
    validate_label(filesystem, label)?;
    let mut args: Vec<OsString> = Vec::new();
    match filesystem {
        Filesystem::Ext4 => {
            args.push("-F".into());
            if !label.is_empty() {
                args.push("-L".into());
                args.push(label.into());
            }
        }
        Filesystem::Btrfs => {
            args.push("-f".into());
            if !label.is_empty() {
                args.push("-L".into());
                args.push(label.into());
            }
        }
        Filesystem::Exfat => {
            if !label.is_empty() {
                args.push("-L".into());
                args.push(label.into());
            }
        }
        Filesystem::Ntfs => {
            args.push("-F".into());
            if !label.is_empty() {
                args.push("-L".into());
                args.push(label.into());
            }
        }
        Filesystem::Vfat => {
            if size < 33_554_432 {
                return Err("O volume é pequeno demais para FAT32 (mínimo de 32 MiB).".to_string());
            }
            args.push("-F".into());
            args.push("32".into());
            if !label.is_empty() {
                args.push("-n".into());
                args.push(label.into());
            }
        }
    }
    args.push(device.as_os_str().to_os_string());
    Ok(args)
}

// ---------------------------------------------------------------------------
// Execução de comandos e elevação
// ---------------------------------------------------------------------------

fn effective_uid() -> u32 {
    static UID: OnceLock<u32> = OnceLock::new();
    *UID.get_or_init(|| read_proc_id("Uid:"))
}

fn effective_gid() -> u32 {
    static GID: OnceLock<u32> = OnceLock::new();
    *GID.get_or_init(|| read_proc_id("Gid:"))
}

fn read_proc_id(prefix: &str) -> u32 {
    let Ok(status) = fs::read_to_string("/proc/self/status") else {
        return u32::MAX;
    };
    status
        .lines()
        .find_map(|line| line.strip_prefix(prefix))
        .and_then(|rest| rest.split_whitespace().nth(1))
        .and_then(|value| value.parse().ok())
        .unwrap_or(u32::MAX)
}

fn command_output(program: &Path, args: &[OsString]) -> io::Result<Output> {
    Command::new(program)
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .args(args)
        .stdin(Stdio::null())
        .output()
}

fn output_error(output: &Output, fallback: &str) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stderr = stderr.trim();
    if stderr.is_empty() {
        fallback.to_string()
    } else {
        stderr.lines().last().unwrap_or(stderr).trim().to_string()
    }
}

fn is_permission_error(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.contains("must be superuser")
        || lower.contains("only root")
        || lower.contains("operation not permitted")
        || lower.contains("permission denied")
        || lower.contains("need to be root")
        || lower.contains("are not root")
}

fn is_no_agent_error(stderr: &str) -> bool {
    let lower = stderr.to_lowercase();
    lower.contains("authentication agent")
        || lower.contains("no authentication agent")
        || lower.contains("could not find a graphical")
        || lower.contains("textual authentication")
}

fn run_as_root(program: &Path, args: &[OsString], password: Option<&str>) -> StorageResult<Output> {
    if effective_uid() == 0 {
        let output = command_output(program, args).map_err(|err| {
            StorageError::new(format!("Não foi possível executar o comando: {err}"))
        })?;
        if output.status.success() {
            return Ok(output);
        }
        return Err(StorageError::new(output_error(&output, "Comando falhou.")));
    }

    if let Some(password) = password {
        return run_sudo(program, args, password);
    }

    let Some(pkexec) = find_program("pkexec") else {
        return Err(StorageError::password(
            "É necessária autenticação de administrador para esta operação.",
        ));
    };
    let mut pkexec_args: Vec<OsString> = vec![program.as_os_str().to_os_string()];
    pkexec_args.extend(args.iter().cloned());
    let output = command_output(&pkexec, &pkexec_args)
        .map_err(|err| StorageError::new(format!("Não foi possível executar pkexec: {err}")))?;
    if output.status.success() {
        return Ok(output);
    }
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    if is_no_agent_error(&stderr) {
        return Err(StorageError::password(
            "É necessária autenticação de administrador para esta operação.",
        ));
    }
    let lower = stderr.to_lowercase();
    if lower.contains("not authorized") || lower.contains("dismissed") || lower.contains("cancel") {
        return Err(StorageError::new("Autenticação administrativa cancelada."));
    }
    Err(StorageError::new(output_error(
        &output,
        "A autenticação administrativa foi cancelada ou negada.",
    )))
}

fn run_sudo(program: &Path, args: &[OsString], password: &str) -> StorageResult<Output> {
    let Some(sudo) = find_program("sudo") else {
        return Err(StorageError::new(
            "sudo não encontrado; instale um agente Polkit ou use pkexec.",
        ));
    };
    let mut command = Command::new(&sudo);
    command
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .arg("-S")
        .arg("-p")
        .arg("")
        .arg("--")
        .arg(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|err| StorageError::new(format!("Não foi possível executar sudo: {err}")))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(password.as_bytes());
        let _ = stdin.write_all(b"\n");
        let _ = stdin.flush();
    }
    let output = child
        .wait_with_output()
        .map_err(|err| StorageError::new(format!("Falha ao aguardar sudo: {err}")))?;
    if output.status.success() {
        return Ok(output);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let lower = stderr.to_lowercase();
    if lower.contains("sorry")
        || lower.contains("incorrect password")
        || lower.contains("authentication failure")
        || lower.contains("try again")
    {
        return Err(StorageError::password("Senha incorreta. Tente novamente."));
    }
    if lower.contains("not in the sudoers") || lower.contains("not allowed") {
        return Err(StorageError::new(
            "Seu usuário não tem permissão para usar sudo nesta operação.",
        ));
    }
    Err(StorageError::new(output_error(
        &output,
        "Não foi possível elevar privilégios com sudo.",
    )))
}

fn shell() -> PathBuf {
    find_program("sh").unwrap_or_else(|| PathBuf::from("/bin/sh"))
}

fn latest_volume(volume: &VolumeInfo) -> VolumeInfo {
    list_devices()
        .ok()
        .and_then(|snapshot| snapshot.find_volume(&volume.path).cloned())
        .unwrap_or_else(|| volume.clone())
}

// ---------------------------------------------------------------------------
// UDisks2 (D-Bus): montagem/desmontagem sem senha para dispositivos removíveis
// ---------------------------------------------------------------------------

const UDISKS_SERVICE: &str = "org.freedesktop.UDisks2";
const UDISKS_MANAGER_PATH: &str = "/org/freedesktop/UDisks2";
const UDISKS_MANAGER_IFACE: &str = "org.freedesktop.UDisks2.Manager";
const UDISKS_FILESYSTEM_IFACE: &str = "org.freedesktop.UDisks2.Filesystem";
const UDISKS_BLOCK_IFACE: &str = "org.freedesktop.UDisks2.Block";

/// Resultado de uma tentativa via UDisks2. Quando o daemon/Polkit não está
/// disponível ou nega a ação, o chamador cai para o método legado
/// (`mount`/`umount` com `pkexec`/`sudo`).
enum UdisksAttempt<T> {
    Done(T),
    Unavailable,
    Failed(String),
}

fn dbus_error_text(err: &zbus::Error) -> String {
    match err {
        zbus::Error::MethodError(name, detail, _) => detail
            .as_deref()
            .map(str::trim)
            .filter(|detail| !detail.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| name.to_string()),
        other => other.to_string(),
    }
}

fn dbus_error_searchable(err: &zbus::Error) -> String {
    match err {
        zbus::Error::MethodError(name, detail, _) => {
            format!("{name} {}", detail.as_deref().unwrap_or_default()).to_lowercase()
        }
        other => other.to_string().to_lowercase(),
    }
}

fn is_udisks_auth_error(err: &zbus::Error) -> bool {
    let text = dbus_error_searchable(err);
    text.contains("notauthorized")
        || text.contains("not authorized")
        || text.contains("authentication")
        || text.contains("not permitted")
        || text.contains("accessdenied")
        || text.contains("policykit")
}

fn is_udisks_unavailable(err: &zbus::Error) -> bool {
    let text = dbus_error_searchable(err);
    text.contains("serviceunknown")
        || text.contains("namehasnoowner")
        || text.contains("unknownobject")
        || text.contains("unknowninterface")
        || text.contains("unknownmethod")
        || text.contains("not supported")
        || text.contains("notsupported")
}

fn is_udisks_fallback_error(err: &zbus::Error) -> bool {
    is_udisks_auth_error(err) || is_udisks_unavailable(err)
}

fn udisks_device_path(bytes: &[u8]) -> PathBuf {
    let end = bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len());
    PathBuf::from(OsStr::from_bytes(&bytes[..end]))
}

fn udisks_block_device(
    connection: &zbus::blocking::Connection,
    object: &OwnedObjectPath,
) -> Result<PathBuf, zbus::Error> {
    let reply = connection.call_method(
        Some(UDISKS_SERVICE),
        object.as_str(),
        Some("org.freedesktop.DBus.Properties"),
        "Get",
        &(UDISKS_BLOCK_IFACE, "Device"),
    )?;
    let value: OwnedValue = reply.body().deserialize()?;
    let bytes = Vec::<u8>::try_from(value)
        .map_err(|err| zbus::Error::Failure(format!("propriedade Device inválida: {err}")))?;
    Ok(udisks_device_path(&bytes))
}

/// Encontra o objeto UDisks2 correspondente ao dispositivo de bloco.
fn udisks_find_object(
    connection: &zbus::blocking::Connection,
    volume: &VolumeInfo,
) -> UdisksAttempt<OwnedObjectPath> {
    let options: HashMap<String, Value<'_>> = HashMap::new();
    let reply = match connection.call_method(
        Some(UDISKS_SERVICE),
        UDISKS_MANAGER_PATH,
        Some(UDISKS_MANAGER_IFACE),
        "GetBlockDevices",
        &options,
    ) {
        Ok(reply) => reply,
        Err(err) => {
            tracing::debug!(%err, "UDisks2 indisponível ao listar dispositivos");
            return UdisksAttempt::Unavailable;
        }
    };
    let paths: Vec<OwnedObjectPath> = match reply.body().deserialize() {
        Ok(paths) => paths,
        Err(err) => {
            tracing::debug!(%err, "resposta inválida de UDisks2.GetBlockDevices");
            return UdisksAttempt::Unavailable;
        }
    };
    let wanted = volume.path.as_os_str().as_bytes();
    for object in paths {
        match udisks_block_device(connection, &object) {
            Ok(device) if device.as_os_str().as_bytes() == wanted => {
                return UdisksAttempt::Done(object);
            }
            Ok(_) => {}
            Err(err) => {
                tracing::debug!(%err, "não foi possível ler Block.Device de um objeto");
            }
        }
    }
    tracing::debug!(
        device = %volume.path.display(),
        "dispositivo não encontrado no UDisks2; usando fallback legado"
    );
    UdisksAttempt::Unavailable
}

fn try_udisks_mount(volume: &VolumeInfo) -> UdisksAttempt<PathBuf> {
    let connection = match zbus::blocking::Connection::system() {
        Ok(connection) => connection,
        Err(err) => {
            tracing::debug!(%err, "sem barramento D-Bus do sistema");
            return UdisksAttempt::Unavailable;
        }
    };
    let object = match udisks_find_object(&connection, volume) {
        UdisksAttempt::Done(object) => object,
        UdisksAttempt::Failed(message) => return UdisksAttempt::Failed(message),
        UdisksAttempt::Unavailable => return UdisksAttempt::Unavailable,
    };
    let options: HashMap<String, Value<'_>> = HashMap::new();
    let reply = match connection.call_method(
        Some(UDISKS_SERVICE),
        object.as_str(),
        Some(UDISKS_FILESYSTEM_IFACE),
        "Mount",
        &options,
    ) {
        Ok(reply) => reply,
        Err(err) => {
            if is_udisks_fallback_error(&err) {
                tracing::debug!(%err, "UDisks2.Mount indisponível/negado; usando fallback");
                return UdisksAttempt::Unavailable;
            }
            let message = dbus_error_text(&err);
            return UdisksAttempt::Failed(mount_error_text(&message, &volume.path));
        }
    };
    match reply.body().deserialize::<String>() {
        Ok(mountpoint) if !mountpoint.is_empty() => UdisksAttempt::Done(PathBuf::from(mountpoint)),
        Ok(_) => UdisksAttempt::Failed(format!(
            "O UDisks2 não retornou o ponto de montagem de {}.",
            volume.path.display()
        )),
        Err(err) => UdisksAttempt::Failed(format!(
            "Resposta inválida do UDisks2 ao montar {}: {err}",
            volume.path.display()
        )),
    }
}

fn try_udisks_unmount(volume: &VolumeInfo) -> UdisksAttempt<()> {
    let connection = match zbus::blocking::Connection::system() {
        Ok(connection) => connection,
        Err(err) => {
            tracing::debug!(%err, "sem barramento D-Bus do sistema");
            return UdisksAttempt::Unavailable;
        }
    };
    let object = match udisks_find_object(&connection, volume) {
        UdisksAttempt::Done(object) => object,
        UdisksAttempt::Failed(message) => return UdisksAttempt::Failed(message),
        UdisksAttempt::Unavailable => return UdisksAttempt::Unavailable,
    };
    let options: HashMap<String, Value<'_>> = HashMap::new();
    match connection.call_method(
        Some(UDISKS_SERVICE),
        object.as_str(),
        Some(UDISKS_FILESYSTEM_IFACE),
        "Unmount",
        &options,
    ) {
        Ok(_) => UdisksAttempt::Done(()),
        Err(err) => {
            if is_udisks_fallback_error(&err) {
                tracing::debug!(%err, "UDisks2.Unmount indisponível/negado; usando fallback");
                return UdisksAttempt::Unavailable;
            }
            let message = dbus_error_text(&err);
            let mount = volume.mount_points.first().cloned().unwrap_or_default();
            UdisksAttempt::Failed(umount_error_text(&message, &mount))
        }
    }
}

// ---------------------------------------------------------------------------
// Montagem / desmontagem / formatação
// ---------------------------------------------------------------------------

fn sanitize_mount_name(label: Option<&str>, fallback: &str) -> String {
    let raw = label
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .unwrap_or(fallback);
    let mut cleaned = String::new();
    for ch in raw.chars() {
        if ch == '/' || ch == '\0' || ch.is_control() {
            cleaned.push('_');
        } else {
            cleaned.push(ch);
        }
    }
    let cleaned = cleaned.trim().trim_start_matches('.').trim().to_string();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        return fallback.to_string();
    }
    cleaned.chars().take(64).collect()
}

fn mount_base() -> PathBuf {
    let user = sanitized_user_name();
    let standard = PathBuf::from("/run/media").join(&user);
    if standard.is_dir() && is_writable_dir(&standard) {
        return standard;
    }
    if let Some(runtime) = env::var_os("XDG_RUNTIME_DIR")
        && !runtime.is_empty()
    {
        return PathBuf::from(runtime).join("media");
    }
    // Fallback previsível em /tmp: usa o uid (não o USER do ambiente) e o
    // diretório é restringido a 0700 ao ser criado em `mount_volume`.
    env::temp_dir().join(format!("rde-media-{}", effective_uid()))
}

fn sanitized_user_name() -> String {
    let raw = env::var("USER").unwrap_or_default();
    let cleaned: String = raw
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
        .take(64)
        .collect();
    let cleaned = cleaned.trim_matches('.').to_string();
    if cleaned.is_empty() {
        effective_uid().to_string()
    } else {
        cleaned
    }
}

fn restrict_temp_mount_base(base: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if base.starts_with(env::temp_dir())
        && let Ok(meta) = fs::metadata(base)
    {
        let mut permissions = meta.permissions();
        permissions.set_mode(0o700);
        let _ = fs::set_permissions(base, permissions);
    }
}

fn is_writable_dir(path: &Path) -> bool {
    fs::metadata(path)
        .map(|meta| !meta.permissions().readonly())
        .unwrap_or(false)
        && fs::read_dir(path).is_ok()
}

fn dir_is_empty(path: &Path) -> bool {
    fs::read_dir(path)
        .map(|mut entries| entries.next().is_none())
        .unwrap_or(false)
}

fn unique_mountpoint(base: &Path, name: &str) -> PathBuf {
    let first = base.join(name);
    if !first.exists() {
        return first;
    }
    if first.is_dir() && dir_is_empty(&first) {
        return first;
    }
    for n in 2.. {
        let candidate = base.join(format!("{name} ({n})"));
        if !candidate.exists() {
            return candidate;
        }
    }
    unreachable!()
}

fn mount_options(volume: &VolumeInfo) -> (Vec<OsString>, bool) {
    let uid = effective_uid();
    let gid = effective_gid();
    let fs_type = volume.fs_type.as_deref().unwrap_or("").to_lowercase();
    let mut options: Vec<String> = Vec::new();
    let mut posix_owner = false;
    let read_only_fs = matches!(fs_type.as_str(), "iso9660" | "udf" | "squashfs" | "erofs");
    let read_only = volume.read_only || read_only_fs;

    if read_only {
        options.push("ro".to_string());
    }

    match fs_type.as_str() {
        "vfat" | "exfat" | "ntfs" | "ntfs3" => {
            if uid != u32::MAX && gid != u32::MAX {
                options.push(format!("uid={uid}"));
                options.push(format!("gid={gid}"));
            }
            options.push("umask=0022".to_string());
        }
        "ext4" | "btrfs" => {
            posix_owner = !read_only && uid != 0 && uid != u32::MAX;
        }
        _ => {}
    }

    let mut args = Vec::new();
    if !options.is_empty() {
        args.push(OsString::from("-o"));
        args.push(OsString::from(options.join(",")));
    }
    (args, posix_owner)
}

fn mount_error_text(raw: &str, device: &Path) -> String {
    let lower = raw.to_lowercase();
    if lower.contains("busy") {
        format!("O dispositivo {} está em uso.", device.display())
    } else if lower.contains("wrong fs type") || lower.contains("bad superblock") {
        format!(
            "Sistema de arquivos não reconhecido em {}.",
            device.display()
        )
    } else if lower.contains("read-only") || lower.contains("readonly") {
        "O dispositivo está protegido contra escrita ou já está em uso.".to_string()
    } else {
        format!("Não foi possível montar {}: {raw}", device.display())
    }
}

fn mount_error_message(output: &Output, device: &Path) -> String {
    let raw = output_error(output, "falha ao montar");
    mount_error_text(&raw, device)
}

/// Monta um volume e devolve o ponto de montagem criado.
pub fn mount_volume(volume: &VolumeInfo, password: Option<&str>) -> StorageResult<PathBuf> {
    let target = latest_volume(volume);
    if target.system {
        return Err(StorageError::new(
            "Este volume faz parte do sistema e não pode ser alterado por aqui.",
        ));
    }
    if let Some(mount) = target.mount_points.first() {
        return Ok(mount.clone());
    }
    if !target.path.exists() {
        return Err(StorageError::new(format!(
            "O dispositivo {} não existe mais.",
            target.path.display()
        )));
    }
    if target.fs_type.is_none() {
        return Err(StorageError::new(format!(
            "O volume {} não possui um sistema de arquivos reconhecido. Formate-o antes de montar.",
            target.path.display()
        )));
    }

    // Caminho preferido: UDisks2 via D-Bus. A política Polkit do UDisks2
    // permite montar dispositivos removíveis para o usuário local ativo sem
    // senha (é o que Nautilus/Dolphin usam).
    match try_udisks_mount(&target) {
        UdisksAttempt::Done(mountpoint) => return Ok(mountpoint),
        UdisksAttempt::Failed(message) => return Err(StorageError::new(message)),
        UdisksAttempt::Unavailable => {}
    }

    let base = mount_base();
    fs::create_dir_all(&base).map_err(|err| {
        StorageError::new(format!(
            "Não foi possível preparar a pasta de montagem {}: {err}",
            base.display()
        ))
    })?;
    restrict_temp_mount_base(&base);
    let name = sanitize_mount_name(target.label.as_deref(), &target.name);
    let mountpoint = unique_mountpoint(&base, &name);
    fs::create_dir_all(&mountpoint).map_err(|err| {
        StorageError::new(format!(
            "Não foi possível criar o ponto de montagem {}: {err}",
            mountpoint.display()
        ))
    })?;

    let mount_bin = find_program("mount")
        .ok_or_else(|| StorageError::new("O comando mount não foi encontrado."))?;
    let chown_bin = find_program("chown");
    let (options, posix_owner) = mount_options(&target);

    let mut base_args: Vec<OsString> = options;
    if let Some(fs_type) = target
        .fs_type
        .as_deref()
        .filter(|fs| !fs.is_empty() && !matches!(*fs, "ntfs" | "ntfs3"))
    {
        // NTFS fica sem `-t` para o mount escolher entre ntfs3 e o helper
        // ntfs-3g conforme o sistema; nos demais, -t explícito evita
        // ambiguidade quando há mais de um driver.
        base_args.push(OsString::from("-t"));
        base_args.push(OsString::from(fs_type));
    }
    base_args.push(target.path.as_os_str().to_os_string());

    let mut direct_args = base_args.clone();
    direct_args.push(mountpoint.as_os_str().to_os_string());

    // Sem privilégios, tenta primeiro direto (fstab `user`, ACLs etc.).
    if effective_uid() != 0 {
        match command_output(&mount_bin, &direct_args) {
            Ok(output) if output.status.success() => return Ok(mountpoint),
            Ok(output) => {
                let raw = String::from_utf8_lossy(&output.stderr).into_owned();
                if !is_permission_error(&raw) {
                    let _ = fs::remove_dir(&mountpoint);
                    return Err(StorageError::new(mount_error_message(
                        &output,
                        &target.path,
                    )));
                }
            }
            Err(err) => {
                let _ = fs::remove_dir(&mountpoint);
                return Err(StorageError::new(format!(
                    "Não foi possível executar mount: {err}"
                )));
            }
        }
    }

    let owner = if posix_owner && chown_bin.is_some() && effective_uid() != u32::MAX {
        Some(format!("{}:{}", effective_uid(), effective_gid()))
    } else {
        None
    };

    let result = if let Some(owner) = owner {
        let chown_bin = chown_bin.expect("verificado acima");
        let script = r#"set -e
mount_bin="$1"; chown_bin="$2"; owner="$3"; mountpoint="$4"; shift 4
"$mount_bin" "$@" "$mountpoint"
if [ -n "$owner" ]; then "$chown_bin" "$owner" "$mountpoint" || true; fi"#;
        let mut args: Vec<OsString> = vec![
            OsString::from("-c"),
            OsString::from(script),
            OsString::from("rde-files-mount"),
            mount_bin.into_os_string(),
            chown_bin.into_os_string(),
            OsString::from(owner),
            mountpoint.as_os_str().to_os_string(),
        ];
        args.extend(base_args);
        run_as_root(&shell(), &args, password)
    } else {
        run_as_root(&mount_bin, &direct_args, password)
    };
    let result = result.map_err(|err| {
        if err.needs_password {
            err
        } else {
            StorageError::new(mount_error_text(&err.message, &target.path))
        }
    });

    if result.is_err() {
        let _ = fs::remove_dir(&mountpoint);
    }
    result.map(|_| mountpoint)
}

/// Desmonta um volume (todos os pontos de montagem conhecidos).
pub fn unmount_volume(volume: &VolumeInfo, password: Option<&str>) -> StorageResult<()> {
    let target = latest_volume(volume);
    if target.system {
        return Err(StorageError::new(
            "Este volume faz parte do sistema e não pode ser desmontado por aqui.",
        ));
    }
    if target.mount_points.is_empty() {
        return Ok(());
    }

    match try_udisks_unmount(&target) {
        UdisksAttempt::Done(()) => {
            cleanup_mountpoints(&target.mount_points);
            return Ok(());
        }
        UdisksAttempt::Failed(message) => return Err(StorageError::new(message)),
        UdisksAttempt::Unavailable => {}
    }

    let Some(umount_bin) = find_program("umount") else {
        return Err(StorageError::new("O comando umount não foi encontrado."));
    };

    let mut remaining = target.mount_points.clone();
    if effective_uid() != 0 {
        let mut index = 0;
        while index < target.mount_points.len() {
            let mount = &target.mount_points[index];
            let args = vec![OsString::from("--"), mount.as_os_str().to_os_string()];
            match command_output(&umount_bin, &args) {
                Ok(output) if output.status.success() => {
                    index += 1;
                }
                Ok(output) => {
                    let raw = String::from_utf8_lossy(&output.stderr).into_owned();
                    if is_permission_error(&raw) {
                        remaining = target.mount_points[index..].to_vec();
                        break;
                    }
                    return Err(StorageError::new(umount_error_message(&output, mount)));
                }
                Err(err) => {
                    return Err(StorageError::new(format!(
                        "Não foi possível executar umount: {err}"
                    )));
                }
            }
        }
        if remaining.is_empty() {
            cleanup_mountpoints(&target.mount_points);
            return Ok(());
        }
    }

    let script = r#"set -e
umount_bin="$1"; shift
for mount in "$@"; do "$umount_bin" -- "$mount"; done"#;
    let mut args = vec![
        OsString::from("-c"),
        OsString::from(script),
        OsString::from("rde-files-umount"),
        umount_bin.into_os_string(),
    ];
    for mount in &remaining {
        args.push(mount.as_os_str().to_os_string());
    }
    run_as_root(&shell(), &args, password).map_err(|err| {
        if err.needs_password {
            err
        } else {
            let mount = remaining.first().cloned().unwrap_or_default();
            StorageError::new(umount_error_text(&err.message, &mount))
        }
    })?;
    cleanup_mountpoints(&target.mount_points);
    Ok(())
}

fn umount_error_text(raw: &str, mount: &Path) -> String {
    let lower = raw.to_lowercase();
    if lower.contains("busy") {
        format!(
            "Não foi possível desmontar {}: há arquivos ou programas usando o volume.",
            mount.display()
        )
    } else if lower.contains("not mounted") {
        format!("{} não está montado.", mount.display())
    } else {
        format!("Não foi possível desmontar {}: {raw}", mount.display())
    }
}

fn umount_error_message(output: &Output, mount: &Path) -> String {
    let raw = output_error(output, "falha ao desmontar");
    umount_error_text(&raw, mount)
}

fn cleanup_mountpoints(mounts: &[PathBuf]) {
    let base = mount_base();
    for mount in mounts {
        if mount.starts_with(&base) && dir_is_empty(mount) {
            let _ = fs::remove_dir(mount);
        }
    }
}

/// Formata um volume, desmontando-o antes se necessário, removendo assinaturas
/// antigas (`wipefs`) e criando o novo sistema de arquivos em uma única
/// chamada privilegiada (um único pedido de autenticação).
pub fn format_volume(
    volume: &VolumeInfo,
    filesystem: Filesystem,
    label: &str,
    password: Option<&str>,
) -> StorageResult<()> {
    let target = latest_volume(volume);
    if target.system {
        return Err(StorageError::new(
            "Este volume faz parte do sistema e não pode ser formatado por aqui.",
        ));
    }
    if target.read_only {
        return Err(StorageError::new(
            "O dispositivo está marcado como somente leitura e não pode ser formatado.",
        ));
    }
    if !target.path.exists() {
        return Err(StorageError::new(format!(
            "O dispositivo {} não existe mais.",
            target.path.display()
        )));
    }
    let label = label.trim();
    validate_label(filesystem, label).map_err(StorageError::new)?;
    let mkfs_bin = mkfs_program(filesystem).ok_or_else(|| {
        StorageError::new(format!(
            "A ferramenta para formatar em {} não está instalada.",
            filesystem.label()
        ))
    })?;
    let mkfs_args =
        mkfs_args(filesystem, label, &target.path, target.size).map_err(StorageError::new)?;
    let wipefs_bin = find_program("wipefs");
    let umount_bin = find_program("umount").unwrap_or_else(|| PathBuf::from("umount"));
    let shell_bin = shell();

    let script = r#"set -e
umount_bin="$1"; wipefs_bin="$2"; count="$3"; shift 3
i=0
while [ "$i" -lt "$count" ]; do
  "$umount_bin" -- "$1" || exit 1
  shift
  i=$((i + 1))
done
mkfs_bin="$1"; shift
if [ -n "$wipefs_bin" ]; then
  dev=""
  for arg in "$@"; do dev="$arg"; done
  "$wipefs_bin" -a -- "$dev" >/dev/null 2>&1 || true
fi
exec "$mkfs_bin" "$@""#;

    let mut args: Vec<OsString> = vec![
        OsString::from("-c"),
        OsString::from(script),
        OsString::from("rde-files-format"),
        umount_bin.into_os_string(),
        wipefs_bin
            .map(PathBuf::into_os_string)
            .unwrap_or_else(|| OsString::from("")),
        OsString::from(target.mount_points.len().to_string()),
    ];
    for mount in &target.mount_points {
        args.push(mount.as_os_str().to_os_string());
    }
    args.push(mkfs_bin.into_os_string());
    args.extend(mkfs_args);

    run_as_root(&shell_bin, &args, password).map_err(|err| {
        if err.needs_password {
            err
        } else {
            let lower = err.message.to_lowercase();
            if lower.contains("busy") {
                StorageError::new(
                    "Não foi possível desmontar o volume antes de formatar: ele está em uso.",
                )
            } else {
                StorageError::new(format!(
                    "Não foi possível formatar {}: {}",
                    target.path.display(),
                    err.message
                ))
            }
        }
    })?;
    cleanup_mountpoints(&target.mount_points);
    Ok(())
}

/// Nome de pasta seguro derivado de um rótulo (exposto para testes).
#[doc(hidden)]
pub fn sanitize_mount_name_for_test(label: Option<&str>, fallback: &str) -> String {
    sanitize_mount_name(label, fallback)
}

/// Utilitário exposto para testes de montagem/labels.
#[doc(hidden)]
pub fn mkfs_args_for_test(
    filesystem: Filesystem,
    label: &str,
    device: &Path,
    size: u64,
) -> Result<Vec<OsString>, String> {
    mkfs_args(filesystem, label, device, size)
}

/// Informa se um caminho de montagem é crítico para o sistema.
pub fn critical_mountpoint(path: &Path) -> bool {
    is_critical_mountpoint(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
      "blockdevices": [
        {"name":"sda","kname":"sda","path":"/dev/sda","type":"disk","size":240057409536,"ro":false,"rm":false,"hotplug":false,"model":"P4-240 ","vendor":"ATA     ","serial":"SER1","tran":"sata","label":null,"uuid":null,"fstype":null,"mountpoints":[null],
         "children":[
           {"name":"sda1","kname":"sda1","path":"/dev/sda1","type":"part","size":500170752,"ro":false,"rm":false,"hotplug":false,"model":null,"vendor":null,"serial":null,"tran":null,"label":null,"uuid":"B143-57E7","fstype":"vfat","mountpoints":["/boot"],"children":[]},
           {"name":"sda2","kname":"sda2","path":"/dev/sda2","type":"part","size":80000057344,"ro":false,"rm":false,"hotplug":false,"model":null,"vendor":null,"serial":null,"tran":null,"label":null,"uuid":"ROOT-UUID","fstype":"btrfs","mountpoints":["/"],"children":[]},
           {"name":"sda3","kname":"sda3","path":"/dev/sda3","type":"part","size":159555518464,"ro":false,"rm":false,"hotplug":false,"model":null,"vendor":null,"serial":null,"tran":null,"label":"home_btrfs","uuid":"HOME-UUID","fstype":"btrfs","mountpoints":["/home"],"children":[]}
         ]},
        {"name":"sdb","kname":"sdb","path":"/dev/sdb","type":"disk","size":256060514304,"ro":false,"rm":false,"hotplug":false,"model":"SSD","vendor":null,"serial":"SER2","tran":"sata","label":"home_btrfs","uuid":"HOME-UUID","fstype":"btrfs","mountpoints":[null],"children":[]},
        {"name":"sdc","kname":"sdc","path":"/dev/sdc","type":"disk","size":31457280000,"ro":false,"rm":true,"hotplug":true,"model":"ProductCode","vendor":"USB","serial":"SER3","tran":"usb","label":"ARCH_202612","uuid":"ISO-UUID","fstype":"iso9660","mountpoints":[null],
         "children":[
           {"name":"sdc1","kname":"sdc1","path":"/dev/sdc1","type":"part","size":1218723840,"ro":false,"rm":true,"hotplug":true,"model":null,"vendor":null,"serial":null,"tran":null,"label":"ARCH_202612","uuid":"ISO-UUID","fstype":"iso9660","mountpoints":[null],"children":[]},
           {"name":"sdc2","kname":"sdc2","path":"/dev/sdc2","type":"part","size":114294784,"ro":false,"rm":true,"hotplug":true,"model":null,"vendor":null,"serial":null,"tran":null,"label":"ARCHISO_EFI","uuid":"6B0E-F170","fstype":"vfat","mountpoints":[null],"children":[]}
         ]},
        {"name":"sdd","kname":"sdd","path":"/dev/sdd","type":"disk","size":8000000000,"ro":false,"rm":true,"hotplug":true,"model":"Pen Drive","vendor":null,"serial":null,"tran":"usb","label":null,"uuid":null,"fstype":null,"mountpoints":[null],"children":[]}
      ]
    }"#;

    #[test]
    fn parses_snapshot_and_separates_removable_internal() {
        let snapshot = parse_lsblk_json(SAMPLE).unwrap();
        assert_eq!(snapshot.groups.len(), 4);
        assert_eq!(snapshot.removable_groups().count(), 2);
        assert_eq!(snapshot.internal_groups().count(), 2);

        let sda = snapshot
            .groups
            .iter()
            .find(|g| g.disk.name == "sda")
            .unwrap();
        assert!(!sda.disk.removable);
        assert!(sda.disk.system);
        assert_eq!(sda.volumes.len(), 3);
        assert!(sda.volumes.iter().all(|v| v.system));
        assert_eq!(sda.disk.model.as_deref(), Some("P4-240"));
        assert_eq!(sda.disk.vendor.as_deref(), Some("ATA"));
        assert!(sda.volumes[0].mount_points == vec![PathBuf::from("/boot")]);

        // sdb compartilha o UUID da partição /home: é parte do sistema.
        let sdb = snapshot
            .groups
            .iter()
            .find(|g| g.disk.name == "sdb")
            .unwrap();
        assert!(sdb.disk.system);
        assert!(sdb.volumes[0].whole_disk);
        assert!(sdb.volumes[0].system);

        let sdc = snapshot
            .groups
            .iter()
            .find(|g| g.disk.name == "sdc")
            .unwrap();
        assert!(sdc.disk.removable);
        assert!(!sdc.disk.system);
        assert_eq!(sdc.disk.transport.as_deref(), Some("usb"));
        assert_eq!(sdc.volumes.len(), 2);
        assert_eq!(sdc.volumes[0].name, "sdc1");
        assert_eq!(sdc.volumes[0].filesystem_label(), "ISO 9660");
        assert_eq!(sdc.volumes[1].filesystem_label(), "FAT");
        assert!(!sdc.volumes[0].is_mounted());

        // Disco removível sem partições aparece como volume de disco inteiro.
        let sdd = snapshot
            .groups
            .iter()
            .find(|g| g.disk.name == "sdd")
            .unwrap();
        assert_eq!(sdd.volumes.len(), 1);
        assert!(sdd.volumes[0].whole_disk);
        assert_eq!(sdd.volumes[0].path, PathBuf::from("/dev/sdd"));
        assert_eq!(sdd.volumes[0].filesystem_label(), "Sem sistema de arquivos");
    }

    #[test]
    fn marks_critical_mountpoints() {
        assert!(critical_mountpoint(Path::new("/")));
        assert!(critical_mountpoint(Path::new("/boot/efi")));
        assert!(critical_mountpoint(Path::new("/home")));
        assert!(!critical_mountpoint(Path::new("/run/media/user/USB")));
        assert!(!critical_mountpoint(Path::new("/mnt/dados")));
    }

    #[test]
    fn validates_labels_and_mkfs_args() {
        assert!(validate_label(Filesystem::Vfat, "PENDRIVE").is_ok());
        assert!(validate_label(Filesystem::Vfat, "MUITO_LONGO_DEMAIS").is_err());
        assert!(validate_label(Filesystem::Ext4, "pasta/ruim").is_err());
        assert!(validate_label(Filesystem::Ext4, "linha\nruim").is_err());
        assert!(validate_label(Filesystem::Btrfs, "").is_ok());

        let args =
            mkfs_args_for_test(Filesystem::Ext4, "Dados", Path::new("/dev/sdb1"), 1024).unwrap();
        assert_eq!(args.last().unwrap(), "/dev/sdb1");
        assert!(args.iter().any(|arg| arg == "-L"));

        let small_vfat = mkfs_args_for_test(Filesystem::Vfat, "X", Path::new("/dev/sdb1"), 1024);
        assert!(small_vfat.is_err());
        let vfat = mkfs_args_for_test(
            Filesystem::Vfat,
            "USB",
            Path::new("/dev/sdb1"),
            64 * 1024 * 1024,
        )
        .unwrap();
        assert!(vfat.iter().any(|arg| arg == "32"));
        assert!(vfat.iter().any(|arg| arg == "USB"));
    }

    fn sample_volume(path: &str) -> VolumeInfo {
        VolumeInfo {
            name: "sdb1".to_string(),
            path: PathBuf::from(path),
            disk_name: "sdb".to_string(),
            disk_path: PathBuf::from("/dev/sdb"),
            size: 8_000_000_000,
            fs_type: Some("vfat".to_string()),
            label: Some("USB".to_string()),
            uuid: Some("ABCD-1234".to_string()),
            mount_points: Vec::new(),
            read_only: false,
            removable: true,
            system: false,
            whole_disk: false,
        }
    }

    #[test]
    fn rejects_unsafe_or_missing_targets_before_privileged_calls() {
        let mut system = sample_volume("/dev/sda2");
        system.system = true;
        let err = mount_volume(&system, None).unwrap_err();
        assert!(!err.needs_password);
        assert!(err.message.contains("sistema"));
        let err = unmount_volume(&system, None).unwrap_err();
        assert!(err.message.contains("sistema"));
        let err = format_volume(&system, Filesystem::Ext4, "X", None).unwrap_err();
        assert!(err.message.contains("sistema"));

        let mut readonly = sample_volume("/dev/sdb1");
        readonly.read_only = true;
        let err = format_volume(&readonly, Filesystem::Ext4, "X", None).unwrap_err();
        assert!(err.message.contains("somente leitura"));

        let missing = sample_volume("/dev/rde-nao-existe-12345");
        let err = mount_volume(&missing, None).unwrap_err();
        assert!(!err.needs_password);
        let err = format_volume(&missing, Filesystem::Ext4, "X", None).unwrap_err();
        assert!(!err.needs_password);
    }

    #[test]
    fn builds_mount_options_for_filesystems() {
        let mut vfat = sample_volume("/dev/sdb1");
        let (args, posix_owner) = mount_options(&vfat);
        assert!(!posix_owner);
        let joined = args
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(joined.contains("uid="));
        assert!(joined.contains("umask=0022"));

        vfat.fs_type = Some("iso9660".to_string());
        vfat.read_only = false;
        let (args, posix_owner) = mount_options(&vfat);
        assert!(!posix_owner);
        assert!(args.iter().any(|arg| arg == "ro"));

        vfat.fs_type = Some("ext4".to_string());
        let (_args, posix_owner) = mount_options(&vfat);
        if effective_uid() != 0 && effective_uid() != u32::MAX {
            assert!(posix_owner);
        }
    }

    #[test]
    fn decodes_udisks_block_device_bytes() {
        assert_eq!(
            udisks_device_path(b"/dev/sdc1\0"),
            PathBuf::from("/dev/sdc1")
        );
        assert_eq!(
            udisks_device_path(b"/dev/nvme0n1p2"),
            PathBuf::from("/dev/nvme0n1p2")
        );
    }

    #[test]
    fn sanitizes_mount_names() {
        assert_eq!(
            sanitize_mount_name_for_test(Some("MEU USB"), "sdb1"),
            "MEU USB"
        );
        assert_eq!(sanitize_mount_name_for_test(Some("a/b"), "sdb1"), "a_b");
        assert_eq!(sanitize_mount_name_for_test(Some(".."), "sdb1"), "sdb1");
        assert_eq!(sanitize_mount_name_for_test(None, "sdb1"), "sdb1");
    }
}
