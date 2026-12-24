//! Discos virtuais: locais remotos SSH/SFTP montados com `sshfs`.
//!
//! Cada disco virtual é só uma definição persistente (nome, servidor, porta,
//! usuário e pasta remota). A montagem real acontece sob demanda, em um ponto
//! de montagem privado dentro de `$XDG_RUNTIME_DIR`, de modo que todo o
//! gerenciador de arquivos (listagem, cópia, miniaturas, arrastar/soltar)
//! funciona sem saber que o conteúdo está em um servidor remoto.
//!
//! Autenticação:
//! - chaves SSH e `ssh-agent` são tentadas primeiro em modo não interativo;
//! - se o servidor exigir senha (ou a chave tiver senha), o app chama de novo
//!   com uma senha fornecida pelo usuário via `SSH_ASKPASS`. A senha fica em um
//!   arquivo temporário `0600` no diretório de runtime do usuário e é apagada
//!   ao desmontar; nunca é gravada na configuração nem aparece em `argv`.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const DEFAULT_PORT: u16 = 22;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(25);
const UNMOUNT_TIMEOUT: Duration = Duration::from_secs(12);
const NETWORK_TIMEOUT_SECS: &str = "10";
const MOUNT_POLL: Duration = Duration::from_secs(4);

/// Definição persistente de um disco virtual SSH/SFTP.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VirtualDisk {
    pub id: u64,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub remote_path: String,
}

impl Default for VirtualDisk {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::new(),
            host: String::new(),
            port: DEFAULT_PORT,
            user: String::new(),
            remote_path: String::new(),
        }
    }
}

impl VirtualDisk {
    /// Nome exibido na interface: rótulo escolhido ou `usuário@servidor`.
    pub fn display_name(&self) -> String {
        let name = self.name.trim();
        if !name.is_empty() {
            return name.to_string();
        }
        self.user_host()
    }

    /// `usuário@servidor` (sem porta), usado em textos curtos.
    pub fn user_host(&self) -> String {
        let user = self.user.trim();
        let host = self.host.trim();
        if user.is_empty() {
            host.to_string()
        } else {
            format!("{user}@{host}")
        }
    }

    /// Destino no formato aceito pelo OpenSSH (`[-p porta] usuário@servidor`).
    pub fn ssh_destination(&self) -> String {
        let host = self.host.trim();
        let host = bracketed_host(host);
        let user = self.user.trim();
        if user.is_empty() {
            host
        } else {
            format!("{user}@{host}")
        }
    }

    /// Origem no formato do `sshfs`: `[usuário@]servidor:[pasta]`.
    ///
    /// Pasta remota vazia monta o diretório inicial do usuário no servidor.
    pub fn sshfs_source(&self) -> String {
        let mut source = self.ssh_destination();
        source.push(':');
        source.push_str(self.remote_path.trim());
        source
    }

    /// Descrição legível da conexão (`usuário@servidor:porta · /pasta`).
    pub fn connection_label(&self) -> String {
        let port = self.effective_port();
        let mut label = self.user_host();
        if port != DEFAULT_PORT {
            label.push_str(&format!(":{port}"));
        }
        let remote = self.remote_path.trim();
        if !remote.is_empty() {
            label.push_str(" · ");
            label.push_str(remote);
        }
        label
    }

    pub fn effective_port(&self) -> u16 {
        if self.port == 0 {
            DEFAULT_PORT
        } else {
            self.port
        }
    }

    /// Valida os campos antes de salvar ou conectar.
    ///
    /// A validação é defensiva: o `sshfs` é chamado sem shell, mas servidor,
    /// usuário e pasta são passados como argumentos e não podem começar com
    /// `-` (evita confundir opção) nem conter caracteres de controle.
    pub fn validate(&self) -> Result<(), String> {
        let host = self.host.trim();
        if host.is_empty() {
            return Err("Informe o servidor (host ou endereço IP).".to_string());
        }
        if host.starts_with('-')
            || host
                .chars()
                .any(|ch| ch.is_control() || ch.is_whitespace() || ch == '/' || ch == '@')
        {
            return Err("Servidor inválido: use apenas host ou endereço IP.".to_string());
        }
        if host.contains(':') && !host.starts_with('[') && host.matches(':').count() == 1 {
            return Err(
                "Informe a porta no campo Porta; no Servidor use apenas o host ou IP.".to_string(),
            );
        }
        if self.port == 0 {
            return Err("A porta deve estar entre 1 e 65535.".to_string());
        }
        let user = self.user.trim();
        if user.starts_with('-')
            || user
                .chars()
                .any(|ch| ch.is_control() || ch.is_whitespace() || ch == '@' || ch == ':')
        {
            return Err("Usuário inválido: não use espaços, “@” nem “:”.".to_string());
        }
        let remote = self.remote_path.trim();
        if remote.starts_with('-') || remote.chars().any(|ch| ch.is_control()) {
            return Err("Pasta remota inválida.".to_string());
        }
        if self.name.chars().any(|ch| ch.is_control()) {
            return Err("O nome não pode conter caracteres de controle.".to_string());
        }
        Ok(())
    }

    fn normalized(mut self) -> Self {
        self.name = self.name.trim().to_string();
        self.host = self.host.trim().to_string();
        self.user = self.user.trim().to_string();
        self.remote_path = self.remote_path.trim().to_string();
        if self.port == 0 {
            self.port = DEFAULT_PORT;
        }
        self
    }
}

fn bracketed_host(host: &str) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    }
}

/// Erro de operação de disco virtual, indicando quando o app deve pedir login.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualDiskError {
    pub message: String,
    pub needs_auth: bool,
}

impl VirtualDiskError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            needs_auth: false,
        }
    }

    pub fn auth(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            needs_auth: true,
        }
    }
}

impl std::fmt::Display for VirtualDiskError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

pub type VirtualDiskResult<T> = Result<T, VirtualDiskError>;

// ---------------------------------------------------------------------------
// Pontos de montagem e estado
// ---------------------------------------------------------------------------

fn mount_base() -> PathBuf {
    if let Some(runtime) = env::var_os("XDG_RUNTIME_DIR")
        && !runtime.is_empty()
    {
        return PathBuf::from(runtime)
            .join("rocket")
            .join("rde-files")
            .join("vdisks");
    }
    if let Some(cache) = dirs::cache_dir() {
        return cache.join("rocket").join("rde-files").join("vdisks");
    }
    env::temp_dir().join(format!("rde-vdisks-{}", effective_uid()))
}

fn prepare_base() -> Result<(), VirtualDiskError> {
    let base = mount_base();
    fs::create_dir_all(&base).map_err(|err| {
        VirtualDiskError::new(format!(
            "Não foi possível preparar a pasta de montagem {}: {err}",
            base.display()
        ))
    })?;
    let _ = fs::set_permissions(&base, fs::Permissions::from_mode(0o700));
    Ok(())
}

/// Caminho local determinístico onde o disco `id` é montado.
pub fn mountpoint_for(id: u64) -> PathBuf {
    mount_base().join(id.to_string())
}

fn askpass_dir_for(id: u64) -> PathBuf {
    mount_base().join(format!(".askpass-{id}"))
}

fn effective_uid() -> u32 {
    static UID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *UID.get_or_init(|| {
        let Ok(status) = fs::read_to_string("/proc/self/status") else {
            return u32::MAX;
        };
        status
            .lines()
            .find_map(|line| line.strip_prefix("Uid:"))
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|value| value.parse().ok())
            .unwrap_or(u32::MAX)
    })
}

/// Lê `/proc/self/mounts` e devolve os pontos de montagem ativos.
pub fn mounted_paths() -> HashSet<PathBuf> {
    fs::read_to_string("/proc/self/mounts")
        .map(|text| parse_mount_points(&text))
        .unwrap_or_default()
}

fn parse_mount_points(text: &str) -> HashSet<PathBuf> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let _device = fields.next()?;
            let raw_mount = fields.next()?;
            Some(PathBuf::from(unescape_mount(raw_mount)))
        })
        .collect()
}

fn unescape_mount(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\' && index + 3 < bytes.len() {
            let digits = [bytes[index + 1], bytes[index + 2], bytes[index + 3]];
            if digits.iter().all(|digit| (b'0'..=b'7').contains(digit)) {
                let value = (digits[0] - b'0') * 64 + (digits[1] - b'0') * 8 + (digits[2] - b'0');
                out.push(value);
                index += 4;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn is_mounted_at(path: &Path) -> bool {
    mounted_paths().contains(path)
}

/// Mapa `id -> ponto de montagem` para os discos atualmente montados.
///
/// Não faz I/O na montagem remota (só lê `/proc/self/mounts`), portanto é
/// seguro chamar da thread da UI.
pub fn mounted_map(disks: &[VirtualDisk]) -> HashMap<u64, PathBuf> {
    let mounted = mounted_paths();
    let mut map = HashMap::new();
    for disk in disks {
        let mountpoint = mountpoint_for(disk.id);
        if mounted.contains(&mountpoint) {
            map.insert(disk.id, mountpoint);
        }
    }
    map
}

// ---------------------------------------------------------------------------
// Ferramentas externas
// ---------------------------------------------------------------------------

fn find_program(name: &str) -> Option<PathBuf> {
    let mut seen = HashSet::new();
    if let Some(path) = env::var_os("PATH") {
        for dir in env::split_paths(&path) {
            let candidate = dir.join(name);
            if seen.insert(candidate.clone()) && candidate.is_file() {
                return Some(candidate);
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
        if seen.insert(candidate.clone()) && candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// `sshfs` está instalado neste sistema? (resultado cacheado por processo)
pub fn sshfs_available() -> bool {
    static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *AVAILABLE.get_or_init(|| find_program("sshfs").is_some())
}

/// Remove diretórios temporários de autenticação que ficaram para trás sem
/// uma montagem correspondente (ex.: o app foi encerrado durante um erro).
pub fn cleanup_stale_askpass() {
    let base = mount_base();
    let Ok(entries) = fs::read_dir(&base) else {
        return;
    };
    let mounted = mounted_paths();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(id) = name
            .strip_prefix(".askpass-")
            .and_then(|rest| rest.parse::<u64>().ok())
        else {
            continue;
        };
        if !mounted.contains(&base.join(id.to_string())) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn sshfs_program() -> VirtualDiskResult<PathBuf> {
    find_program("sshfs").ok_or_else(|| {
        VirtualDiskError::new(
            "O componente sshfs não está instalado. Instale o pacote sshfs (no Arch Linux: sudo pacman -S sshfs) para conectar discos virtuais via SSH/SFTP.",
        )
    })
}

fn fusermount_program() -> Option<PathBuf> {
    find_program("fusermount3").or_else(|| find_program("fusermount"))
}

// ---------------------------------------------------------------------------
// Montagem
// ---------------------------------------------------------------------------

struct CommandRun {
    success: bool,
    stderr: String,
    timed_out: bool,
}

fn run_command_with_timeout(mut command: Command, timeout: Duration) -> Result<CommandRun, String> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|err| format!("falha ao iniciar o comando: {err}"))?;
    let stderr_pipe = child.stderr.take();
    let reader = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = stderr_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });

    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                thread::sleep(Duration::from_millis(15));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let stderr = String::from_utf8_lossy(&reader.join().unwrap_or_default())
        .trim()
        .to_string();
    Ok(CommandRun {
        success: !timed_out && status.is_some_and(|status| status.success()),
        stderr,
        timed_out,
    })
}

fn prepare_askpass(id: u64, password: &str) -> Result<PathBuf, VirtualDiskError> {
    let dir = askpass_dir_for(id);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).map_err(|err| {
        VirtualDiskError::new(format!(
            "Não foi possível preparar a autenticação SSH: {err}"
        ))
    })?;
    let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));

    let secret = dir.join("password");
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true).mode(0o600);
    let mut file = options.open(&secret).map_err(|err| {
        let _ = fs::remove_dir_all(&dir);
        VirtualDiskError::new(format!(
            "Não foi possível preparar a autenticação SSH: {err}"
        ))
    })?;
    file.write_all(password.as_bytes())
        .and_then(|()| file.write_all(b"\n"))
        .map_err(|err| {
            let _ = fs::remove_dir_all(&dir);
            VirtualDiskError::new(format!(
                "Não foi possível preparar a autenticação SSH: {err}"
            ))
        })?;

    let script = dir.join("askpass.sh");
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true).mode(0o700);
    let mut file = options.open(&script).map_err(|err| {
        let _ = fs::remove_dir_all(&dir);
        VirtualDiskError::new(format!(
            "Não foi possível preparar a autenticação SSH: {err}"
        ))
    })?;
    // O caminho do segredo vem por variável de ambiente herdada pelo ssh, então
    // o script não precisa embutir caminhos (que poderiam exigir escape).
    file.write_all(b"#!/bin/sh\nif [ -n \"$RDE_FILES_ASKPASS_FILE\" ]; then cat \"$RDE_FILES_ASKPASS_FILE\"; fi\n")
        .map_err(|err| {
            let _ = fs::remove_dir_all(&dir);
            VirtualDiskError::new(format!("Não foi possível preparar a autenticação SSH: {err}"))
        })?;
    Ok(dir)
}

fn cleanup_askpass(id: u64) {
    let dir = askpass_dir_for(id);
    let _ = fs::remove_dir_all(dir);
}

fn cleanup_mountpoint(path: &Path) {
    if path.is_dir()
        && fs::read_dir(path)
            .map(|mut entries| entries.next().is_none())
            .unwrap_or(false)
    {
        let _ = fs::remove_dir(path);
    }
}

/// Conecta e monta o disco virtual. Devolve o ponto de montagem local.
///
/// Quando `password` é `None`, tenta apenas chaves/ssh-agent (sem bloquear
/// esperando um terminal). Se o servidor exigir autenticação, retorna um
/// [`VirtualDiskError`] com `needs_auth = true` para o app pedir a senha.
pub fn mount(disk: &VirtualDisk, password: Option<&str>) -> VirtualDiskResult<PathBuf> {
    disk.validate().map_err(VirtualDiskError::new)?;
    let disk = disk.clone().normalized();
    let mountpoint = mountpoint_for(disk.id);

    if is_mounted_at(&mountpoint) {
        if fs::read_dir(&mountpoint).is_ok() {
            return Ok(mountpoint);
        }
        // Montagem órfã/quebrada (ex.: sshfs encerrado sem desmontar): tenta
        // limpar antes de montar de novo.
        let _ = fusermount_unmount(&mountpoint, true);
    }

    let sshfs = sshfs_program()?;
    prepare_base()?;
    fs::create_dir_all(&mountpoint).map_err(|err| {
        VirtualDiskError::new(format!(
            "Não foi possível criar o ponto de montagem {}: {err}",
            mountpoint.display()
        ))
    })?;
    let _ = fs::set_permissions(&mountpoint, fs::Permissions::from_mode(0o700));
    if fs::read_dir(&mountpoint)
        .map(|mut entries| entries.next().is_some())
        .unwrap_or(false)
    {
        return Err(VirtualDiskError::new(format!(
            "O ponto de montagem {} está ocupado.",
            mountpoint.display()
        )));
    }

    let askpass = match password {
        Some(password) => Some(prepare_askpass(disk.id, password)?),
        None => None,
    };

    let mut options = vec![
        "reconnect".to_string(),
        "ServerAliveInterval=15".to_string(),
        "ServerAliveCountMax=3".to_string(),
        format!("ConnectTimeout={NETWORK_TIMEOUT_SECS}"),
        "StrictHostKeyChecking=accept-new".to_string(),
        "idmap=user".to_string(),
    ];
    if password.is_some() {
        options.push("BatchMode=no".to_string());
        options.push("NumberOfPasswordPrompts=1".to_string());
    } else {
        options.push("BatchMode=yes".to_string());
    }

    let mut command = Command::new(&sshfs);
    command
        .arg(disk.sshfs_source())
        .arg(&mountpoint)
        .arg("-o")
        .arg(options.join(","))
        .env("LC_ALL", "C")
        .env("LANG", "C");
    let port = disk.effective_port();
    if port != DEFAULT_PORT {
        command.arg("-p").arg(port.to_string());
    }
    if let Some(dir) = &askpass {
        let secret = dir.join("password");
        command
            .env("SSH_ASKPASS", dir.join("askpass.sh"))
            .env("SSH_ASKPASS_REQUIRE", "force")
            .env("RDE_FILES_ASKPASS_FILE", secret)
            .env(
                "DISPLAY",
                env::var_os("DISPLAY").unwrap_or_else(|| OsString::from(":0")),
            );
    } else {
        command
            .env_remove("SSH_ASKPASS")
            .env_remove("SSH_ASKPASS_REQUIRE");
    }

    let run = match run_command_with_timeout(command, CONNECT_TIMEOUT) {
        Ok(run) => run,
        Err(err) => {
            cleanup_askpass(disk.id);
            cleanup_mountpoint(&mountpoint);
            return Err(VirtualDiskError::new(format!(
                "Não foi possível executar sshfs: {err}"
            )));
        }
    };

    if !run.success {
        cleanup_askpass(disk.id);
        cleanup_mountpoint(&mountpoint);
        return Err(map_sshfs_failure(&disk, &run, password.is_some()));
    }

    // `sshfs` normalmente destaca o processo e retorna depois de montar; em
    // versões/configurações diferentes a montagem pode aparecer alguns ms
    // depois do processo pai terminar, então esperamos um pouco no /proc.
    if !wait_until_mounted(&mountpoint) {
        cleanup_askpass(disk.id);
        cleanup_mountpoint(&mountpoint);
        return Err(VirtualDiskError::new(
            "O sshfs terminou sem montar o disco virtual. Verifique se o FUSE está disponível (/dev/fuse).",
        ));
    }

    Ok(mountpoint)
}

fn wait_until_mounted(mountpoint: &Path) -> bool {
    let deadline = Instant::now() + MOUNT_POLL;
    loop {
        if is_mounted_at(mountpoint) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn map_sshfs_failure(
    disk: &VirtualDisk,
    run: &CommandRun,
    used_password: bool,
) -> VirtualDiskError {
    if run.timed_out {
        return VirtualDiskError::new(format!(
            "Tempo esgotado ao conectar em {}. Verifique o servidor e a rede.",
            disk.user_host()
        ));
    }
    let raw = run.stderr.trim();
    let lower = raw.to_lowercase();

    if lower.contains("remote host identification has changed")
        || lower.contains("host key verification failed")
    {
        return VirtualDiskError::new(format!(
            "A chave de segurança de {} mudou ou não pôde ser verificada. Por segurança a conexão foi bloqueada; confira ~/.ssh/known_hosts.",
            disk.host.trim()
        ));
    }
    if lower.contains("permission denied")
        || lower.contains("authentication failed")
        || lower.contains("no more authentication methods")
        || lower.contains("too many authentication failures")
    {
        let message = if used_password {
            "Usuário ou senha inválidos. Verifique as credenciais e tente novamente.".to_string()
        } else {
            format!(
                "{} exige autenticação. Entre com sua senha para conectar.",
                disk.user_host()
            )
        };
        return VirtualDiskError::auth(message);
    }
    if lower.contains("could not resolve hostname")
        || lower.contains("name or service not known")
        || lower.contains("nodename nor servname")
    {
        return VirtualDiskError::new(format!(
            "Servidor não encontrado: {}. Verifique o endereço.",
            disk.host.trim()
        ));
    }
    if lower.contains("connection refused") {
        return VirtualDiskError::new(format!(
            "Conexão recusada por {} na porta {}. Verifique se o SSH está ativo nessa porta.",
            disk.host.trim(),
            disk.effective_port()
        ));
    }
    if lower.contains("timed out") || lower.contains("operation timeout") {
        return VirtualDiskError::new(format!(
            "Tempo esgotado ao conectar em {}.",
            disk.user_host()
        ));
    }
    if lower.contains("no route to host") || lower.contains("network is unreachable") {
        return VirtualDiskError::new(format!(
            "Servidor inalcançável: {}. Verifique sua conexão de rede.",
            disk.host.trim()
        ));
    }
    if lower.contains("/dev/fuse") || lower.contains("fuse: device not found") {
        return VirtualDiskError::new(
            "O FUSE não está disponível (/dev/fuse). Instale fuse3 e verifique as permissões do dispositivo.",
        );
    }
    if lower.contains("fusermount") {
        return VirtualDiskError::new(
            "Não foi possível usar o fusermount. Instale fuse3 (ou fuse2) para montar discos virtuais.",
        );
    }

    let detail = raw
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("falha desconhecida do sshfs");
    VirtualDiskError::new(format!(
        "Não foi possível conectar em {}: {detail}",
        disk.user_host()
    ))
}

// ---------------------------------------------------------------------------
// Desmontagem
// ---------------------------------------------------------------------------

fn fusermount_unmount(mountpoint: &Path, lazy: bool) -> VirtualDiskResult<()> {
    let Some(program) = fusermount_program() else {
        return Err(VirtualDiskError::new(
            "fusermount não encontrado. Instale fuse3 (ou fuse2) para desmontar discos virtuais.",
        ));
    };
    let mut command = Command::new(program);
    if lazy {
        command.arg("-z");
    }
    command
        .arg("-u")
        .arg("--")
        .arg(mountpoint)
        .env("LC_ALL", "C")
        .env("LANG", "C");
    let run = run_command_with_timeout(command, UNMOUNT_TIMEOUT).map_err(|err| {
        VirtualDiskError::new(format!("Não foi possível executar fusermount: {err}"))
    })?;
    if run.success || run.timed_out {
        if run.timed_out {
            return Err(VirtualDiskError::new(format!(
                "Tempo esgotado ao desmontar {}.",
                mountpoint.display()
            )));
        }
        return Ok(());
    }
    let lower = run.stderr.to_lowercase();
    if lower.contains("not mounted") || lower.contains("not found in") {
        return Ok(());
    }
    if lower.contains("busy") {
        return Err(VirtualDiskError::new(format!(
            "Não foi possível desmontar {}: há arquivos ou programas usando o disco virtual.",
            mountpoint.display()
        )));
    }
    let detail = run
        .stderr
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("falha do fusermount");
    Err(VirtualDiskError::new(format!(
        "Não foi possível desmontar {}: {detail}",
        mountpoint.display()
    )))
}

/// Desmonta o disco virtual e limpa os arquivos temporários de autenticação.
///
/// É seguro chamar quando o disco já está desconectado.
pub fn unmount(id: u64) -> VirtualDiskResult<()> {
    let mountpoint = mountpoint_for(id);
    if is_mounted_at(&mountpoint) {
        if let Err(err) = fusermount_unmount(&mountpoint, false) {
            // Montagem quebrada (ponto inacessível) aceita desmontagem lazy.
            if fs::read_dir(&mountpoint).is_err() && is_mounted_at(&mountpoint) {
                fusermount_unmount(&mountpoint, true)?;
            } else {
                return Err(err);
            }
        }
    }
    cleanup_askpass(id);
    cleanup_mountpoint(&mountpoint);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk() -> VirtualDisk {
        VirtualDisk {
            id: 7,
            name: "Servidor".to_string(),
            host: "exemplo.org".to_string(),
            port: 2222,
            user: "ana".to_string(),
            remote_path: "/srv/dados".to_string(),
        }
    }

    #[test]
    fn builds_ssh_and_sshfs_targets() {
        let mut d = disk();
        assert_eq!(d.ssh_destination(), "ana@exemplo.org");
        assert_eq!(d.sshfs_source(), "ana@exemplo.org:/srv/dados");
        d.remote_path = String::new();
        assert_eq!(d.sshfs_source(), "ana@exemplo.org:");
        d.user = String::new();
        assert_eq!(d.ssh_destination(), "exemplo.org");
        assert_eq!(d.connection_label(), "exemplo.org:2222");
        d.port = 22;
        assert_eq!(d.connection_label(), "exemplo.org");
        d.host = "::1".to_string();
        assert_eq!(d.sshfs_source(), "[::1]:");
    }

    #[test]
    fn display_name_falls_back_to_user_host() {
        let mut d = disk();
        assert_eq!(d.display_name(), "Servidor");
        d.name = "   ".to_string();
        assert_eq!(d.display_name(), "ana@exemplo.org");
    }

    #[test]
    fn validates_fields_against_bad_input() {
        let mut d = disk();
        assert!(d.validate().is_ok());
        d.host = String::new();
        assert!(d.validate().is_err());
        d.host = "host com espaco".to_string();
        assert!(d.validate().is_err());
        d.host = "-oProxyCommand=x".to_string();
        assert!(d.validate().is_err());
        d.host = "exemplo.org:2222".to_string();
        assert!(d.validate().is_err());
        d = disk();
        d.user = "a@b".to_string();
        assert!(d.validate().is_err());
        d = disk();
        d.port = 0;
        assert!(d.validate().is_err());
        d = disk();
        d.remote_path = "/tmp\nwhoami".to_string();
        assert!(d.validate().is_err());
    }

    #[test]
    fn maps_auth_and_network_failures() {
        let d = disk();
        let run = |stderr: &str| CommandRun {
            success: false,
            stderr: stderr.to_string(),
            timed_out: false,
        };
        let auth = map_sshfs_failure(&d, &run("Permission denied (publickey)."), false);
        assert!(auth.needs_auth);
        let wrong = map_sshfs_failure(&d, &run("Permission denied (publickey,password)."), true);
        assert!(wrong.needs_auth);
        assert!(wrong.message.contains("senha"));
        let refused = map_sshfs_failure(
            &d,
            &run("ssh: connect to host exemplo.org: Connection refused"),
            false,
        );
        assert!(!refused.needs_auth);
        assert!(refused.message.contains("recusada"));
        let key = map_sshfs_failure(&d, &run("REMOTE HOST IDENTIFICATION HAS CHANGED!"), false);
        assert!(!key.needs_auth);
        assert!(key.message.contains("chave"));
        let timeout = map_sshfs_failure(
            &d,
            &CommandRun {
                success: false,
                stderr: String::new(),
                timed_out: true,
            },
            false,
        );
        assert!(timeout.message.contains("Tempo esgotado"));
    }

    #[test]
    fn parses_mount_points_with_escapes() {
        let text = "dev /run/user/1000/rocket/rde-files/vdisks/7 fuse.sshfs rw 0 0\n\
                    dev /media/ana/Disco\\040USB vfat rw 0 0\n";
        let mounts = parse_mount_points(text);
        assert!(mounts.contains(&PathBuf::from("/run/user/1000/rocket/rde-files/vdisks/7")));
        assert!(mounts.contains(&PathBuf::from("/media/ana/Disco USB")));
    }
}
