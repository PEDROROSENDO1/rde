//! Verificação, download e instalação de atualizações do RocketDesktop.
//!
//! A fonte padrão é o repositório oficial no GitHub (`PEDROROSENDO1/rde`,
//! configurável por `RDE_UPDATE_REPO`). A build atual embute o commit Git em
//! [`CURRENT_COMMIT`] (via `build.rs`) e compara com o último commit da
//! branch `main`.
//!
//! O download e a instalação acontecem numa thread própria. O progresso é
//! gravado atomicamente em `~/.cache/rocket/rde/update-progress.json` para que
//! o shell (que mostra a tela preta de atualização) e o app de Configurações
//! acompanhem o mesmo estado, mesmo quando a atualização é iniciada pelo
//! Settings.

use crate::archive;
use crate::cmd;
use rde_core::{cache_dir, write_atomic};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Versão da workspace compilada.
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Commit Git embutido na compilação (ou `unknown` quando indisponível).
pub const CURRENT_COMMIT: &str = env!("RDE_BUILD_COMMIT");
/// Marcador presente no binário para descobrir o commit de uma instalação
/// existente em disco (ex.: `/usr/local/bin/rde-shell`) mesmo quando o app
/// rodando é um build de desenvolvimento em `target/release`.
const BUILD_MARKER_PREFIX: &str = "rde-build-commit:";
const BUILD_COMMIT_MARKER: &str = concat!("rde-build-commit:", env!("RDE_BUILD_COMMIT"));

fn build_marker() -> &'static str {
    std::hint::black_box(BUILD_COMMIT_MARKER)
}

const DEFAULT_REPO: &str = "PEDROROSENDO1/rde";
const DEFAULT_RPILA_REPO: &str = "PEDROROSENDO1/rpila";
const PROGRESS_FILE: &str = "update-progress.json";
const LOCK_FILE: &str = "update.lock";

/// Estimativa inicial de cada etapa, usada para mostrar um tempo restante
/// plausível enquanto o progresso exato (download) ainda não está disponível.
const ESTIMATED_DOWNLOAD_SECS: u64 = 25;
const ESTIMATED_BUILD_SECS: u64 = 360;
const ESTIMATED_INSTALL_SECS: u64 = 15;

const RPILA_DOWNLOAD_SECS: u64 = 25;
const RPILA_BUILD_SECS: u64 = 300;
const RPILA_INSTALL_SECS: u64 = 8;

/// Resultado de uma verificação de atualização, cobrindo o RocketDesktop
/// (`rde`) e o compositor (`rpila`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateInfo {
    pub current_version: String,
    pub current_commit: String,
    pub latest_commit: String,
    pub summary: String,
    pub published_at: Option<String>,
    pub download_url: String,
    /// `true` quando `rde` ou `rpila` tem atualização disponível.
    pub available: bool,
    #[serde(default)]
    pub rpila_current_commit: Option<String>,
    #[serde(default)]
    pub rpila_latest_commit: Option<String>,
    #[serde(default)]
    pub rpila_summary: String,
    #[serde(default)]
    pub rpila_download_url: Option<String>,
    #[serde(default)]
    pub rpila_available: bool,
}

impl UpdateInfo {
    pub fn current_short(&self) -> &str {
        short_commit(&self.current_commit)
    }

    pub fn latest_short(&self) -> &str {
        short_commit(&self.latest_commit)
    }

    pub fn rde_available(&self) -> bool {
        !is_same_commit(&self.current_commit, &self.latest_commit)
    }

    pub fn rpila_current_short(&self) -> Option<&str> {
        self.rpila_current_commit
            .as_deref()
            .map(short_commit)
            .filter(|value| !value.is_empty())
    }

    pub fn rpila_latest_short(&self) -> Option<&str> {
        self.rpila_latest_commit
            .as_deref()
            .map(short_commit)
            .filter(|value| !value.is_empty())
    }

    /// Linhas descritivas dos componentes que têm atualização.
    pub fn summary_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if self.rde_available() {
            let detail = self.summary.trim();
            if detail.is_empty() {
                lines.push(format!(
                    "RocketDesktop: novo commit {} disponível.",
                    self.latest_short()
                ));
            } else {
                lines.push(format!(
                    "RocketDesktop: commit {} — {}",
                    self.latest_short(),
                    detail
                ));
            }
        }
        if self.rpila_available {
            let latest = self.rpila_latest_short().unwrap_or("?");
            let current = self.rpila_current_short().unwrap_or("?");
            let detail = self.rpila_summary.trim();
            if detail.is_empty() {
                lines.push(format!(
                    "rpila: novo commit {latest} disponível (instalado: {current})."
                ));
            } else {
                lines.push(format!(
                    "rpila: commit {latest} disponível (instalado: {current}) — {detail}"
                ));
            }
        }
        if lines.is_empty() {
            lines.push("Nenhuma atualização pendente.".to_string());
        }
        lines
    }

    /// Chave para lembrar que o usuário adiou esta atualização na sessão.
    pub fn dismiss_key(&self) -> String {
        format!(
            "{}:{}",
            self.latest_commit,
            self.rpila_latest_commit.as_deref().unwrap_or("")
        )
    }
}

fn short_commit(value: &str) -> &str {
    let value = value.trim();
    if value.len() > 9 { &value[..9] } else { value }
}

/// Etapas do processo de atualização.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateStage {
    Preparing,
    Downloading,
    Extracting,
    Building,
    Installing,
    Done,
    Failed,
}

impl UpdateStage {
    pub fn is_finished(self) -> bool {
        matches!(self, Self::Done | Self::Failed)
    }

    pub fn is_running(self) -> bool {
        !self.is_finished()
    }
}

/// Estado de progresso compartilhado entre o worker de atualização e as UIs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateProgress {
    pub stage: UpdateStage,
    pub percent: Option<u8>,
    pub eta_secs: Option<u64>,
    pub message: String,
    pub detail: Option<String>,
    pub shutdown_after: bool,
    pub error: Option<String>,
    pub updated_at: u64,
}

impl UpdateProgress {
    pub fn preparing(message: impl Into<String>, shutdown_after: bool) -> Self {
        Self::new(
            UpdateStage::Preparing,
            Some(0),
            Some(total_estimate()),
            message,
            shutdown_after,
        )
    }

    pub fn failed(error: impl Into<String>, shutdown_after: bool) -> Self {
        let error = error.into();
        Self {
            stage: UpdateStage::Failed,
            percent: None,
            eta_secs: None,
            message: error.clone(),
            detail: None,
            shutdown_after,
            error: Some(error),
            updated_at: now_unix(),
        }
    }

    pub fn done(message: impl Into<String>, shutdown_after: bool) -> Self {
        Self::new(
            UpdateStage::Done,
            Some(100),
            Some(0),
            message,
            shutdown_after,
        )
    }

    fn new(
        stage: UpdateStage,
        percent: Option<u8>,
        eta_secs: Option<u64>,
        message: impl Into<String>,
        shutdown_after: bool,
    ) -> Self {
        Self {
            stage,
            percent,
            eta_secs,
            message: message.into(),
            detail: None,
            shutdown_after,
            error: None,
            updated_at: now_unix(),
        }
    }

    /// Texto exibido na tela preta de atualização (só texto, sem controles).
    pub fn screen_text(&self) -> String {
        match self.stage {
            UpdateStage::Failed => format!(
                "Falha ao atualizar o RocketDesktop\n{}\nPressione Esc para fechar.",
                self.error
                    .as_deref()
                    .filter(|value| !value.trim().is_empty())
                    .unwrap_or(&self.message)
            ),
            UpdateStage::Done => {
                let mut text = format!("Atualização concluída\n{}", self.message);
                if self.shutdown_after {
                    text.push_str("\nDesligando o computador…");
                }
                text
            }
            _ => {
                let mut text = format!("Atualizando o RocketDesktop\n{}", self.message);
                if let Some(percent) = self.percent {
                    text.push_str(&format!("\nProgresso: {percent}%"));
                }
                if let Some(eta) = self.eta_secs {
                    text.push_str(&format!("\nTempo estimado: {}", format_eta(eta)));
                }
                text
            }
        }
    }
}

/// Formata uma estimativa em segundos para um texto curto em português.
pub fn format_eta(secs: u64) -> String {
    if secs <= 3 {
        "quase concluído".to_string()
    } else if secs < 60 {
        format!("cerca de {secs} segundos")
    } else if secs < 120 {
        "cerca de 1 minuto".to_string()
    } else {
        let minutes = (secs + 30) / 60;
        format!("cerca de {minutes} minutos")
    }
}

fn total_estimate() -> u64 {
    ESTIMATED_DOWNLOAD_SECS + ESTIMATED_BUILD_SECS + ESTIMATED_INSTALL_SECS
}

fn rpila_estimate() -> u64 {
    RPILA_DOWNLOAD_SECS + RPILA_BUILD_SECS + RPILA_INSTALL_SECS
}

fn estimate_for(info: &UpdateInfo) -> u64 {
    let rde = if info.rde_available() { total_estimate() } else { 0 };
    let rpila = if info.rpila_available { rpila_estimate() } else { 0 };
    (rde + rpila).max(1)
}

fn scaled_percent(base: u8, width: u8, local: u8) -> u8 {
    (f32::from(base) + f32::from(width) * f32::from(local) / 100.0)
        .round()
        .clamp(0.0, 100.0) as u8
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

/// Rótulo curto da versão/commit atual, usado na aba Sobre.
pub fn current_label() -> String {
    let commit = build_marker()
        .strip_prefix(BUILD_MARKER_PREFIX)
        .unwrap_or(CURRENT_COMMIT);
    if commit.is_empty() || commit == "unknown" {
        format!("v{CURRENT_VERSION}")
    } else {
        format!("v{CURRENT_VERSION} ({})", short_commit(commit))
    }
}

/// Lê o commit embutido num binário já instalado procurando o marcador
/// `rde-build-commit:<sha>`. Retorna `None` se o binário antigo não tiver o
/// marcador.
fn read_build_stamp(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let prefix = std::hint::black_box(BUILD_MARKER_PREFIX).as_bytes();
    let mut cursor = 0;
    while let Some(relative) = bytes[cursor..]
        .windows(prefix.len())
        .position(|window| window == prefix)
    {
        let start = cursor + relative + prefix.len();
        let commit: String = bytes[start..]
            .iter()
            .take_while(|byte| byte.is_ascii_hexdigit())
            .take(64)
            .map(|byte| *byte as char)
            .collect();
        if commit.len() >= 7 {
            return Some(commit);
        }
        cursor = start.max(cursor + 1);
    }
    None
}

/// Commit da instalação de `rde` em disco no prefixo resolvido. Binário
/// existente sem marcador é tratado como `unknown` para forçar atualização.
fn installed_rde_commit() -> Option<String> {
    let bin_dir = current_bin_dir();
    let mut found_binary = false;
    for name in ["rde-shell", "rde"] {
        let path = bin_dir.join(name);
        if !path.is_file() {
            continue;
        }
        found_binary = true;
        if let Some(commit) = read_build_stamp(&path) {
            return Some(commit);
        }
    }
    found_binary.then(|| "unknown".to_string())
}

fn repo_slug() -> String {
    repo_slug_for("RDE_UPDATE_REPO", DEFAULT_REPO)
}

fn rpila_repo_slug() -> String {
    repo_slug_for("RDE_RPILA_REPO", DEFAULT_RPILA_REPO)
}

fn repo_slug_for(var: &str, default: &str) -> String {
    std::env::var(var)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| default.to_string())
}

/// Caminho do arquivo de progresso compartilhado.
pub fn progress_path() -> Option<PathBuf> {
    cache_dir().map(|dir| dir.join(PROGRESS_FILE))
}

/// Lê o progresso atual (se houver).
pub fn read_progress() -> Option<UpdateProgress> {
    let path = progress_path()?;
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_progress(progress: &UpdateProgress) {
    let Some(path) = progress_path() else {
        return;
    };
    let Ok(json) = serde_json::to_string(progress) else {
        return;
    };
    if let Err(err) = write_atomic(&path, &json) {
        tracing::debug!(%err, "não foi possível gravar o progresso da atualização");
    }
}

/// Compara o commit embutido com o commit remoto (prefixos são aceitos).
pub fn is_same_commit(current: &str, latest: &str) -> bool {
    let current = current.trim();
    let latest = latest.trim();
    if current.is_empty() || latest.is_empty() || current == "unknown" || current == "local" {
        return false;
    }
    latest.starts_with(current) || current.starts_with(latest)
}

fn parse_latest_commit(json: &str) -> Result<(String, String, Option<String>), String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|err| format!("resposta inválida do GitHub: {err}"))?;
    let first = value
        .as_array()
        .and_then(|entries| entries.first())
        .or_else(|| value.get("commit").map(|_| &value))
        .ok_or_else(|| "nenhum commit encontrado no repositório remoto".to_string())?;
    let sha = first
        .get("sha")
        .and_then(|sha| sha.as_str())
        .map(str::trim)
        .filter(|sha| !sha.is_empty())
        .ok_or_else(|| "resposta do GitHub sem SHA do commit".to_string())?;
    let commit = first.get("commit");
    let summary = commit
        .and_then(|commit| commit.get("message"))
        .and_then(|message| message.as_str())
        .unwrap_or("")
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    let published_at = commit
        .and_then(|commit| commit.get("author"))
        .and_then(|author| author.get("date"))
        .and_then(|date| date.as_str())
        .map(str::to_string);
    Ok((sha.to_string(), summary, published_at))
}

fn curl_program() -> Result<&'static str, String> {
    if cmd::has_tool("curl") {
        Ok("curl")
    } else if Path::new("/usr/bin/curl").is_file() {
        Ok("/usr/bin/curl")
    } else {
        Err("'curl' não está instalado; não é possível verificar atualizações.".to_string())
    }
}

fn fetch_latest_commit(
    label: &str,
    repo: &str,
    api_override: Option<String>,
) -> Result<(String, String, Option<String>), String> {
    let curl = curl_program()?;
    let url = api_override
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| format!("https://api.github.com/repos/{repo}/commits?per_page=1"));
    let output = cmd::run(
        curl,
        &[
            "-fsSL",
            "--connect-timeout",
            "10",
            "--max-time",
            "25",
            "-H",
            "User-Agent: rde-updater",
            "-H",
            "Accept: application/vnd.github+json",
            &url,
        ],
        None,
        Duration::from_secs(30),
    )?;
    if !output.success {
        return Err(format!(
            "não foi possível consultar o servidor de atualizações do {label}: {}",
            output.message()
        ));
    }
    parse_latest_commit(&output.stdout)
}

/// Consulta os repositórios remotos do `rde` e do `rpila` e retorna se há
/// atualização disponível para um ou para os dois.
pub fn check_for_update() -> Result<UpdateInfo, String> {
    let repo = repo_slug();
    let rde_api = std::env::var("RDE_UPDATE_API_URL").ok();
    let (latest_commit, summary, published_at) =
        fetch_latest_commit("RocketDesktop", &repo, rde_api)?;
    let current_rde_commit =
        installed_rde_commit().unwrap_or_else(|| CURRENT_COMMIT.to_string());
    let rde_changed = !is_same_commit(&current_rde_commit, &latest_commit);
    let download_url = format!("https://github.com/{repo}/archive/{latest_commit}.tar.gz");

    let rpila_repo = rpila_repo_slug();
    let rpila_api = std::env::var("RDE_RPILA_API_URL").ok();
    let (rpila_latest, rpila_summary, _) =
        fetch_latest_commit("rpila", &rpila_repo, rpila_api)?;
    let pila_path = installed_pila_path();
    let rpila_current = pila_path
        .as_deref()
        .and_then(installed_pila_commit);
    let rpila_available = match (&rpila_current, &pila_path) {
        (Some(current), _) => !is_same_commit(current, &rpila_latest),
        (None, Some(_)) => true,
        (None, None) => false,
    };
    let rpila_download_url = format!(
        "https://github.com/{rpila_repo}/archive/{rpila_latest}.tar.gz"
    );
    let available = rde_changed || rpila_available;

    Ok(UpdateInfo {
        current_version: CURRENT_VERSION.to_string(),
        current_commit: current_rde_commit,
        latest_commit,
        summary,
        published_at,
        download_url,
        available,
        rpila_current_commit: rpila_current,
        rpila_latest_commit: Some(rpila_latest),
        rpila_summary,
        rpila_download_url: Some(rpila_download_url),
        rpila_available,
    })
}

/// Caminho do binário `pila` instalado, procurado primeiro no `PATH`.
fn installed_pila_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join("pila");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let candidate = current_bin_dir().join("pila");
    candidate.is_file().then_some(candidate)
}

fn installed_pila_commit(path: &Path) -> Option<String> {
    let program = path.to_string_lossy();
    let output = cmd::run(&program, &["--version"], None, Duration::from_secs(3)).ok()?;
    if !output.success {
        return None;
    }
    parse_pila_version_commit(&output.stdout)
}

/// Extrai o commit de `pila 0.15.0 (v0.15.0-294-gcf69aef2)` ou
/// `pila 0.15.0 (cf69aef2f885)`.
fn parse_pila_version_commit(output: &str) -> Option<String> {
    let line = output.lines().next()?.trim();
    let inside = line.rsplit_once('(')?.1.split(')').next()?.trim();
    let cleaned = inside.trim_end_matches("-dirty");
    let token = if let Some(pos) = cleaned.rfind("-g") {
        &cleaned[pos + 2..]
    } else {
        cleaned.rsplit('-').next().unwrap_or(cleaned)
    };
    let token = token.trim_start_matches('g');
    (token.len() >= 7 && token.chars().all(|ch| ch.is_ascii_hexdigit()))
        .then(|| token.to_string())
}

/// Bloqueio simples para evitar duas instalações simultâneas (shell + Settings).
struct UpdateLock {
    path: PathBuf,
}

impl UpdateLock {
    fn acquire() -> Result<Self, String> {
        let dir = cache_dir().ok_or_else(|| {
            "não foi possível localizar o diretório de cache do usuário".to_string()
        })?;
        fs::create_dir_all(&dir)
            .map_err(|err| format!("não foi possível criar {}: {err}", dir.display()))?;
        let path = dir.join(LOCK_FILE);

        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                let _ = write!(file, "{}", std::process::id());
                Ok(Self { path })
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                let stale = fs::read_to_string(&path)
                    .ok()
                    .and_then(|text| text.trim().parse::<u32>().ok())
                    .map(|pid| !Path::new(&format!("/proc/{pid}")).exists())
                    .unwrap_or_else(|| {
                        fs::metadata(&path)
                            .and_then(|meta| meta.modified())
                            .ok()
                            .and_then(|modified| modified.elapsed().ok())
                            .is_some_and(|age| age > Duration::from_secs(2 * 60 * 60))
                    });
                if stale {
                    let _ = fs::remove_file(&path);
                    let mut file = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&path)
                        .map_err(|err| {
                            format!("não foi possível reservar o bloqueio de atualização: {err}")
                        })?;
                    let _ = write!(file, "{}", std::process::id());
                    return Ok(Self { path });
                }
                Err("uma atualização já está em andamento.".to_string())
            }
            Err(err) => Err(format!(
                "não foi possível reservar o bloqueio de atualização: {err}"
            )),
        }
    }
}

impl Drop for UpdateLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

struct ProgressEmitter {
    last_emit: Instant,
    last_stage: Option<UpdateStage>,
    last_percent: Option<u8>,
}

impl ProgressEmitter {
    fn new() -> Self {
        Self {
            last_emit: Instant::now() - Duration::from_secs(10),
            last_stage: None,
            last_percent: None,
        }
    }

    fn emit(&mut self, mut progress: UpdateProgress) {
        progress.updated_at = now_unix();
        let now = Instant::now();
        let force = progress.stage.is_finished()
            || self.last_stage != Some(progress.stage)
            || self.last_percent != progress.percent;
        if !force && now.saturating_duration_since(self.last_emit) < Duration::from_millis(350) {
            return;
        }
        self.last_emit = now;
        self.last_stage = Some(progress.stage);
        self.last_percent = progress.percent;
        write_progress(&progress);
    }
}

/// Inicia o download e a instalação da atualização em background.
///
/// Quando `shutdown_after` é `true`, o computador é desligado ao final da
/// instalação (usado por “Atualizar e desligar”).
pub fn start_update_install(info: UpdateInfo, shutdown_after: bool) -> Result<(), String> {
    let lock = UpdateLock::acquire()?;
    let message = if shutdown_after {
        "Preparando atualização antes de desligar…"
    } else {
        "Preparando atualização…"
    };
    let initial = UpdateProgress::stage(
        UpdateStage::Preparing,
        Some(0),
        Some(estimate_for(&info)),
        message,
        shutdown_after,
    );
    write_progress(&initial);

    let spawn = std::thread::Builder::new()
        .name("rde-updater".to_string())
        .spawn(move || {
            let _lock = lock;
            let mut emitter = ProgressEmitter::new();
            let result = run_install(&info, shutdown_after, &mut emitter);
            match result {
                Ok(message) => {
                    if shutdown_after {
                        emitter.emit(UpdateProgress::done(message, true));
                        if let Err(err) = trigger_poweroff() {
                            emitter.emit(UpdateProgress::failed(
                                format!("atualização concluída, mas não foi possível desligar: {err}"),
                                true,
                            ));
                        }
                    } else {
                        emitter.emit(UpdateProgress::done(message, false));
                    }
                }
                Err(err) => {
                    tracing::warn!(%err, "falha ao atualizar o RocketDesktop");
                    emitter.emit(UpdateProgress::failed(err, shutdown_after));
                }
            }
        });
    spawn.map_err(|err| format!("não foi possível iniciar a atualização: {err}"))?;
    Ok(())
}

fn run_install(
    info: &UpdateInfo,
    shutdown_after: bool,
    emitter: &mut ProgressEmitter,
) -> Result<String, String> {
    cleanup_legacy_update_targets();
    let work = tempfile::Builder::new()
        .prefix("rde-update-")
        .tempdir_in("/tmp")
        .or_else(|_| tempfile::Builder::new().prefix("rde-update-").tempdir())
        .map_err(|err| format!("não foi possível criar a pasta temporária em /tmp: {err}"))?;
    let work_dir = work.path();
    let rde_needed = info.rde_available();
    let rpila_needed = info.rpila_available;
    let mut updated = Vec::new();

    if rpila_needed {
        install_rpila_component(info, work_dir, shutdown_after, emitter)?;
        updated.push(format!(
            "rpila ({})",
            info.rpila_latest_short().unwrap_or("?")
        ));
    }
    if rde_needed {
        let (base, width) = if rpila_needed { (45, 55) } else { (0, 100) };
        install_rde_component(info, work_dir, shutdown_after, base, width, emitter)?;
        updated.push(format!(
            "RocketDesktop {} ({})",
            info.current_version,
            info.latest_short()
        ));
    }

    if updated.is_empty() {
        Ok("Sistema já está atualizado.".to_string())
    } else {
        Ok(format!("Atualizado: {}.", updated.join(" e ")))
    }
}

fn install_rde_component(
    info: &UpdateInfo,
    work_dir: &Path,
    shutdown_after: bool,
    base: u8,
    width: u8,
    emitter: &mut ProgressEmitter,
) -> Result<(), String> {
    let archive_path = work_dir.join("rde-update.tar.gz");
    download_update(
        &info.download_url,
        &archive_path,
        "Baixando atualização do RocketDesktop…",
        shutdown_after,
        base,
        width,
        ESTIMATED_BUILD_SECS + ESTIMATED_INSTALL_SECS,
        emitter,
    )?;

    let extract_dir = work_dir.join("rde-src");
    fs::create_dir_all(&extract_dir)
        .map_err(|err| format!("não foi possível criar {}: {err}", extract_dir.display()))?;
    emitter.emit(UpdateProgress::new(
        UpdateStage::Extracting,
        Some(scaled_percent(base, width, 32)),
        Some(ESTIMATED_BUILD_SECS + ESTIMATED_INSTALL_SECS),
        "Extraindo atualização do RocketDesktop…",
        shutdown_after,
    ));
    archive::extract_archive(&archive_path, &extract_dir)?;
    let repo_dir = find_extracted_project(&extract_dir).ok_or_else(|| {
        "o pacote do RocketDesktop baixado não contém a raiz do projeto".to_string()
    })?;

    // `target/` fica dentro da pasta temporária em `/tmp` e é removido ao
    // final da atualização, evitando encher o cache/`target` do usuário.
    let target_dir = work_dir.join("target-rde");
    fs::create_dir_all(&target_dir)
        .map_err(|err| format!("não foi possível criar {}: {err}", target_dir.display()))?;
    build_project(
        &repo_dir,
        &target_dir,
        &["build", "--release", "--workspace"],
        "RDE_BUILD_COMMIT",
        &info.latest_commit,
        "Compilando atualização do RocketDesktop…",
        ESTIMATED_BUILD_SECS,
        ESTIMATED_INSTALL_SECS,
        base,
        width,
        shutdown_after,
        emitter,
    )?;
    install_built(&repo_dir, &target_dir, shutdown_after, base, width, emitter)
}

/// Remove diretórios de build de versões anteriores do atualizador, que
/// ficavam em `~/.cache/rocket/rde/update-target*` em vez de `/tmp`.
fn cleanup_legacy_update_targets() {
    let Some(cache) = cache_dir() else {
        return;
    };
    for name in ["update-target", "update-target-rpila"] {
        let path = cache.join(name);
        if path.is_dir() {
            let _ = fs::remove_dir_all(&path);
        }
    }
}

fn install_rpila_component(
    info: &UpdateInfo,
    work_dir: &Path,
    shutdown_after: bool,
    emitter: &mut ProgressEmitter,
) -> Result<(), String> {
    let url = info
        .rpila_download_url
        .as_deref()
        .ok_or_else(|| "a verificação não retornou o pacote de atualização do rpila".to_string())?;
    let commit = info
        .rpila_latest_commit
        .as_deref()
        .ok_or_else(|| "a verificação não retornou o commit do rpila".to_string())?;
    let rde_needed = info.rde_available();
    let after_rpila = if rde_needed {
        ESTIMATED_DOWNLOAD_SECS + ESTIMATED_BUILD_SECS + ESTIMATED_INSTALL_SECS
    } else {
        0
    };
    let base = 0u8;
    let width = if rde_needed { 45 } else { 100 };
    let archive_path = work_dir.join("rpila-update.tar.gz");
    download_update(
        url,
        &archive_path,
        "Baixando atualização do rpila…",
        shutdown_after,
        base,
        width,
        RPILA_BUILD_SECS + RPILA_INSTALL_SECS + after_rpila,
        emitter,
    )?;

    let extract_dir = work_dir.join("rpila-src");
    fs::create_dir_all(&extract_dir)
        .map_err(|err| format!("não foi possível criar {}: {err}", extract_dir.display()))?;
    emitter.emit(UpdateProgress::new(
        UpdateStage::Extracting,
        Some(scaled_percent(base, width, 32)),
        Some(RPILA_BUILD_SECS + RPILA_INSTALL_SECS + after_rpila),
        "Extraindo atualização do rpila…",
        shutdown_after,
    ));
    archive::extract_archive(&archive_path, &extract_dir)?;
    let repo_dir = find_extracted_project(&extract_dir).ok_or_else(|| {
        "o pacote do rpila baixado não contém a raiz do projeto".to_string()
    })?;

    // Também compila em `/tmp`; o `target/` é descartado junto com o temporário.
    let target_dir = work_dir.join("target-rpila");
    fs::create_dir_all(&target_dir)
        .map_err(|err| format!("não foi possível criar {}: {err}", target_dir.display()))?;
    build_project(
        &repo_dir,
        &target_dir,
        &["build", "--release"],
        "PILA_BUILD_COMMIT",
        commit,
        "Compilando atualização do rpila…",
        RPILA_BUILD_SECS,
        RPILA_INSTALL_SECS + after_rpila,
        base,
        width,
        shutdown_after,
        emitter,
    )?;
    install_rpila_binary(
        &repo_dir,
        &target_dir,
        shutdown_after,
        base,
        width,
        after_rpila,
        emitter,
    )
}

fn download_update(
    url: &str,
    dest: &Path,
    message: &str,
    shutdown_after: bool,
    base: u8,
    width: u8,
    eta_after_download: u64,
    emitter: &mut ProgressEmitter,
) -> Result<(), String> {
    let total = remote_content_length(url);
    let started = Instant::now();
    emitter.emit(UpdateProgress::new(
        UpdateStage::Downloading,
        Some(scaled_percent(base, width, 0)),
        Some(ESTIMATED_DOWNLOAD_SECS + eta_after_download),
        message,
        shutdown_after,
    ));

    let mut child = Command::new("curl")
        .args([
            "-fsSL",
            "--connect-timeout",
            "15",
            "--retry",
            "2",
            "--max-time",
            "1200",
            url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| match err.kind() {
            std::io::ErrorKind::NotFound => {
                "'curl' não está instalado; não é possível baixar atualizações.".to_string()
            }
            _ => format!("falha ao executar curl: {err}"),
        })?;

    let stderr_thread = child.stderr.take().map(|mut stderr| {
        std::thread::spawn(move || {
            let mut buf = String::new();
            let _ = stderr.read_to_string(&mut buf);
            buf
        })
    });

    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| "curl não abriu a saída do download".to_string())?;
    let mut file = File::create(dest)
        .map_err(|err| format!("não foi possível criar {}: {err}", dest.display()))?;
    let mut buffer = [0u8; 64 * 1024];
    let mut downloaded = 0u64;
    let mut last_emit = Instant::now() - Duration::from_secs(1);

    loop {
        let read = stdout
            .read(&mut buffer)
            .map_err(|err| format!("falha ao baixar atualização: {err}"))?;
        if read == 0 {
            break;
        }
        file.write_all(&buffer[..read])
            .map_err(|err| format!("falha ao gravar o download: {err}"))?;
        downloaded += read as u64;

        if last_emit.elapsed() >= Duration::from_millis(150) {
            last_emit = Instant::now();
            let elapsed = started.elapsed().as_secs_f64().max(0.001);
            let (percent, download_remaining) = match total {
                Some(total) if total > 0 => {
                    let progress = (downloaded.min(total) as f64 / total as f64).clamp(0.0, 1.0);
                    let local = (progress * 30.0).round() as u8;
                    let remaining = ((total.saturating_sub(downloaded)) as f64 / downloaded.max(1) as f64 * elapsed).ceil() as u64;
                    (Some(scaled_percent(base, width, local)), remaining)
                }
                _ => (None, ESTIMATED_DOWNLOAD_SECS),
            };
            emitter.emit(UpdateProgress::new(
                UpdateStage::Downloading,
                percent,
                Some(download_remaining + eta_after_download),
                message,
                shutdown_after,
            ));
        }
    }
    drop(file);

    let status = child
        .wait()
        .map_err(|err| format!("falha ao aguardar o curl: {err}"))?;
    let stderr = stderr_thread
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    if !status.success() {
        let detail = stderr.trim();
        return Err(if detail.is_empty() {
            format!("curl terminou com {status}")
        } else {
            format!("falha no download: {detail}")
        });
    }
    if downloaded == 0 {
        return Err("o download da atualização retornou um arquivo vazio".to_string());
    }
    emitter.emit(UpdateProgress::new(
        UpdateStage::Downloading,
        Some(scaled_percent(base, width, 30)),
        Some(eta_after_download),
        "Download concluído.",
        shutdown_after,
    ));
    Ok(())
}

fn remote_content_length(url: &str) -> Option<u64> {
    let output = cmd::run(
        "curl",
        &[
            "-fsSLI",
            "--connect-timeout",
            "8",
            "--max-time",
            "15",
            url,
        ],
        None,
        Duration::from_secs(20),
    )
    .ok()?;
    if !output.success {
        return None;
    }
    output.stdout.lines().rev().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        if key.trim().eq_ignore_ascii_case("content-length") {
            value.trim().parse::<u64>().ok().filter(|value| *value > 0)
        } else {
            None
        }
    })
}

fn find_extracted_project(root: &Path) -> Option<PathBuf> {
    if root.join("Cargo.toml").is_file() {
        return Some(root.to_path_buf());
    }
    let entries = fs::read_dir(root).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && path.join("Cargo.toml").is_file() {
            return Some(path);
        }
    }
    None
}

fn find_cargo() -> OsString {
    if let Ok(cargo) = std::env::var("CARGO") {
        let path = PathBuf::from(&cargo);
        if path.is_file() {
            return path.into_os_string();
        }
    }
    if cmd::has_tool("cargo") {
        return OsString::from("cargo");
    }
    if let Some(home) = std::env::var_os("HOME") {
        let candidate = PathBuf::from(home).join(".cargo/bin/cargo");
        if candidate.is_file() {
            return candidate.into_os_string();
        }
    }
    OsString::from("cargo")
}

#[allow(clippy::too_many_arguments)]
fn build_project(
    repo_dir: &Path,
    target_dir: &Path,
    args: &[&str],
    commit_env: &str,
    commit: &str,
    message: &str,
    estimate_secs: u64,
    eta_after_build: u64,
    base: u8,
    width: u8,
    shutdown_after: bool,
    emitter: &mut ProgressEmitter,
) -> Result<(), String> {
    emitter.emit(UpdateProgress::new(
        UpdateStage::Building,
        Some(scaled_percent(base, width, 35)),
        Some(estimate_secs + eta_after_build),
        message,
        shutdown_after,
    ));

    let started = Instant::now();
    let mut command = Command::new(find_cargo());
    command
        .args(args)
        .current_dir(repo_dir)
        .env("CARGO_TARGET_DIR", target_dir)
        .env(commit_env, commit)
        .env("CARGO_TERM_COLOR", "never");

    run_streaming(command, |line| {
        let elapsed = started.elapsed().as_secs();
        let fraction = (elapsed as f64 / estimate_secs as f64).clamp(0.0, 1.0);
        let local = (35.0 + fraction * 55.0).round().min(90.0) as u8;
        let remaining = estimate_secs
            .saturating_sub(elapsed)
            .max(10)
            + eta_after_build;
        let mut progress = UpdateProgress::new(
            UpdateStage::Building,
            Some(scaled_percent(base, width, local)),
            Some(remaining),
            message,
            shutdown_after,
        );
        progress.detail = Some(line.trim().to_string());
        emitter.emit(progress);
    })
    .map_err(|err| format!("falha ao compilar ({message}): {err}"))?;

    Ok(())
}

fn install_built(
    repo_dir: &Path,
    target_dir: &Path,
    shutdown_after: bool,
    base: u8,
    width: u8,
    emitter: &mut ProgressEmitter,
) -> Result<(), String> {
    let release_dir = target_dir.join("release");
    let installer = release_dir.join("install-rde");
    if !installer.is_file() {
        return Err(format!(
            "o instalador não foi encontrado em {}",
            installer.display()
        ));
    }

    let command = installer_command(&installer, repo_dir, &release_dir)?;
    let started = Instant::now();
    emitter.emit(UpdateProgress::new(
        UpdateStage::Installing,
        Some(scaled_percent(base, width, 92)),
        Some(ESTIMATED_INSTALL_SECS),
        "Instalando atualização do RocketDesktop…",
        shutdown_after,
    ));

    run_streaming(command, |line| {
        let elapsed = started.elapsed().as_secs();
        let fraction = (elapsed as f64 / ESTIMATED_INSTALL_SECS as f64).clamp(0.0, 1.0);
        let local = (92.0 + fraction * 7.0).round().min(99.0) as u8;
        let remaining = ESTIMATED_INSTALL_SECS.saturating_sub(elapsed).max(2);
        let mut progress = UpdateProgress::new(
            UpdateStage::Installing,
            Some(scaled_percent(base, width, local)),
            Some(remaining),
            "Instalando atualização do RocketDesktop…",
            shutdown_after,
        );
        progress.detail = Some(line.trim().to_string());
        emitter.emit(progress);
    })
    .map_err(|err| format!("falha ao instalar o RocketDesktop: {err}"))?;
    Ok(())
}

fn install_rpila_binary(
    repo_dir: &Path,
    target_dir: &Path,
    shutdown_after: bool,
    base: u8,
    width: u8,
    eta_after: u64,
    emitter: &mut ProgressEmitter,
) -> Result<(), String> {
    let source = target_dir.join("release").join("pila");
    if !source.is_file() {
        return Err(format!(
            "o binário do rpila não foi encontrado em {}",
            source.display()
        ));
    }
    let dest = installed_pila_path().unwrap_or_else(|| current_bin_dir().join("pila"));
    let bin_dir = dest
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(current_bin_dir);
    let prefix = bin_dir
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("/usr/local"));
    let script = repo_dir.join("scripts/install");

    let started = Instant::now();
    emitter.emit(UpdateProgress::new(
        UpdateStage::Installing,
        Some(scaled_percent(base, width, 92)),
        Some(RPILA_INSTALL_SECS + eta_after),
        "Instalando atualização do rpila…",
        shutdown_after,
    ));

    if script.is_file() {
        // O `scripts/install --no-build` do rpila instala todos os arquivos
        // dele (binário pila, pila-session, pila-check, pila-report, sessão
        // Wayland, portal, unidades systemd etc.), substituindo os antigos.
        let bundled = repo_dir.join("target/release/pila");
        if let Some(parent) = bundled.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("não foi possível criar {}: {err}", parent.display()))?;
        }
        fs::copy(&source, &bundled)
            .map_err(|err| format!("não foi possível preparar o binário do rpila: {err}"))?;
        fs::set_permissions(&bundled, fs::Permissions::from_mode(0o755))
            .map_err(|err| format!("não foi possível ajustar permissões do rpila: {err}"))?;

        let home = std::env::var_os("HOME").map(PathBuf::from);
        let user_mode = bin_dir.ends_with("target/release")
            || bin_dir.ends_with("target/debug")
            || home
                .as_ref()
                .is_some_and(|home| bin_dir.starts_with(home.join(".local")));
        let command = if user_mode {
            let mut command = Command::new("bash");
            command
                .arg(&script)
                .arg("--no-build")
                .env("PREFIX", &prefix)
                .env("BINDIR", &bin_dir)
                .env("SYSCONFDIR", prefix.join("etc"));
            command
        } else {
            // SAFETY: geteuid() não tem efeitos colaterais.
            let is_root = unsafe { libc::geteuid() == 0 };
            if is_root {
                let mut command = Command::new("bash");
                command
                    .arg(&script)
                    .arg("--no-build")
                    .env("PREFIX", &prefix)
                    .env("BINDIR", &bin_dir);
                command
            } else if cmd::has_tool("pkexec") {
                let mut command = Command::new("pkexec");
                command
                    .arg("/usr/bin/env")
                    .arg(format!("PREFIX={}", prefix.display()))
                    .arg(format!("BINDIR={}", bin_dir.display()))
                    .arg("bash")
                    .arg(&script)
                    .arg("--no-build");
                command
            } else if cmd::has_tool("sudo") {
                let mut command = Command::new("sudo");
                command
                    .arg("-n")
                    .arg("env")
                    .arg(format!("PREFIX={}", prefix.display()))
                    .arg(format!("BINDIR={}", bin_dir.display()))
                    .arg("bash")
                    .arg(&script)
                    .arg("--no-build");
                command
            } else {
                return Err(
                    "a atualização do rpila precisa de privilégios administrativos, mas pkexec/sudo não estão disponíveis."
                        .to_string(),
                );
            }
        };
        run_streaming(command, |line| {
            let elapsed = started.elapsed().as_secs();
            let fraction = (elapsed as f64 / RPILA_INSTALL_SECS as f64).clamp(0.0, 1.0);
            let local = (92.0 + fraction * 6.0).round().min(98.0) as u8;
            let mut progress = UpdateProgress::new(
                UpdateStage::Installing,
                Some(scaled_percent(base, width, local)),
                Some(RPILA_INSTALL_SECS.saturating_sub(elapsed).max(2) + eta_after),
                "Instalando atualização do rpila…",
                shutdown_after,
            );
            progress.detail = Some(line.trim().to_string());
            emitter.emit(progress);
        })
        .map_err(|err| format!("falha ao instalar o rpila: {err}"))?;
    } else {
        // Pacote sem o script de instalação: substitui ao menos o binário.
        install_binary_file(&source, &dest)
            .map_err(|err| format!("falha ao instalar o rpila em {}: {err}", dest.display()))?;
    }

    let elapsed = started.elapsed().as_secs();
    let remaining = RPILA_INSTALL_SECS.saturating_sub(elapsed).max(1) + eta_after;
    emitter.emit(UpdateProgress::new(
        UpdateStage::Installing,
        Some(scaled_percent(base, width, 99)),
        Some(remaining),
        "rpila instalado.",
        shutdown_after,
    ));
    Ok(())
}

fn install_binary_file(source: &Path, dest: &Path) -> Result<(), String> {
    let parent = dest
        .parent()
        .ok_or_else(|| "destino de instalação inválido".to_string())?;
    let file_name = dest
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("pila");
    let tmp = parent.join(format!(".rde-update-{}-{file_name}.tmp", std::process::id()));

    let writable = fs::create_dir_all(parent).is_ok()
        && OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .is_ok();
    if writable {
        let result = (|| {
            fs::copy(source, &tmp).map_err(|err| err.to_string())?;
            fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755))
                .map_err(|err| err.to_string())?;
            fs::rename(&tmp, dest).map_err(|err| err.to_string())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        return result;
    }
    let _ = fs::remove_file(&tmp);

    // SAFETY: geteuid() não tem efeitos colaterais.
    let is_root = unsafe { libc::geteuid() == 0 };
    let mut command = if is_root {
        Command::new("install")
    } else if cmd::has_tool("pkexec") {
        let mut command = Command::new("pkexec");
        command.arg("install");
        command
    } else if cmd::has_tool("sudo") {
        let mut command = Command::new("sudo");
        command.arg("-n").arg("install");
        command
    } else {
        return Err(
            "sem permissão para gravar no diretório e pkexec/sudo não estão disponíveis".to_string(),
        );
    };
    command
        .arg("-D")
        .arg("-m")
        .arg("755")
        .arg(source)
        .arg(dest);
    run_streaming(command, |_| {})
}

fn current_bin_dir() -> PathBuf {
    let current_exe = std::env::current_exe().ok();
    let bin_dir = current_exe
        .as_deref()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/bin"))
        })
        .unwrap_or_else(|| PathBuf::from("/usr/local/bin"));
    let bin_dir = bin_dir.canonicalize().unwrap_or(bin_dir);
    let dev_build = bin_dir.ends_with("target/release") || bin_dir.ends_with("target/debug");
    if !dev_build {
        return bin_dir;
    }

    // Rodando de `target/release` (build de desenvolvimento): o prefixo do
    // binário não é o local de instalação real. Procura uma instalação já
    // existente para não atualizar em `~/.local` por engano enquanto a sessão
    // usa `/usr/local`.
    let home = std::env::var_os("HOME").map(PathBuf::from);
    for candidate in [PathBuf::from("/usr/local/bin"), PathBuf::from("/usr/bin")] {
        if candidate.join("rde").is_file() || candidate.join("rde-shell").is_file() {
            return candidate;
        }
    }
    if let Some(home) = &home {
        let candidate = home.join(".local/bin");
        if candidate.join("rde").is_file() || candidate.join("rde-shell").is_file() {
            return candidate;
        }
    }
    home.map(|home| home.join(".local/bin"))
        .unwrap_or_else(|| PathBuf::from("/usr/local/bin"))
}

fn installer_command(
    installer: &Path,
    repo_dir: &Path,
    release_dir: &Path,
) -> Result<Command, String> {
    let bin_dir = current_bin_dir();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let user_mode = home
        .as_ref()
        .is_some_and(|home| bin_dir.starts_with(home.join(".local")));
    let prefix = bin_dir
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("/usr/local"));

    let mut args: Vec<OsString> = vec![
        "--source".into(),
        repo_dir.as_os_str().to_os_string(),
        "--bin-dir".into(),
        release_dir.as_os_str().to_os_string(),
        "--yes".into(),
        "--skip-deps".into(),
    ];
    if user_mode {
        args.push("--user".into());
    } else if prefix != Path::new("/usr/local") {
        args.push("--prefix".into());
        args.push(prefix.into_os_string());
    }

    // SAFETY: geteuid() não tem efeitos colaterais.
    let is_root = unsafe { libc::geteuid() == 0 };
    if !user_mode && !is_root {
        if cmd::has_tool("pkexec") {
            let mut command = Command::new("pkexec");
            command.arg(installer).args(args);
            return Ok(command);
        }
        if cmd::has_tool("sudo") {
            let mut command = Command::new("sudo");
            command.arg("-n").arg(installer).args(args);
            return Ok(command);
        }
        return Err(
            "a instalação do sistema precisa de privilégios administrativos, mas pkexec/sudo não estão disponíveis."
                .to_string(),
        );
    }

    let mut command = Command::new(installer);
    command.args(args);
    Ok(command)
}

fn run_streaming(
    mut command: Command,
    mut on_line: impl FnMut(&str),
) -> Result<(), String> {
    let program = command.get_program().to_string_lossy().to_string();
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|err| match err.kind() {
        std::io::ErrorKind::NotFound => format!("'{program}' não está instalado"),
        _ => format!("falha ao executar {program}: {err}"),
    })?;

    let (sender, receiver) = mpsc::channel::<String>();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stdout_thread = stdout.map(|pipe| {
        let sender = sender.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        })
    });
    let stderr_thread = stderr.map(|pipe| {
        let sender = sender.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        })
    });
    drop(sender);

    let mut tail: Vec<String> = Vec::new();
    for line in receiver {
        if !line.trim().is_empty() {
            tail.push(line.clone());
            if tail.len() > 12 {
                tail.remove(0);
            }
            on_line(&line);
        }
    }
    if let Some(thread) = stdout_thread {
        let _ = thread.join();
    }
    if let Some(thread) = stderr_thread {
        let _ = thread.join();
    }
    let status = child
        .wait()
        .map_err(|err| format!("falha ao aguardar {program}: {err}"))?;
    if status.success() {
        return Ok(());
    }
    let detail = tail.join("\n");
    Err(if detail.trim().is_empty() {
        format!("{program} terminou com {status}")
    } else {
        format!("{program} terminou com {status}:\n{detail}")
    })
}

/// Desliga o computador após a atualização.
pub fn trigger_poweroff() -> Result<(), String> {
    if !cmd::has_tool("systemctl") && !Path::new("/usr/bin/systemctl").is_file() {
        return Err("'systemctl' não está instalado (systemd)".to_string());
    }
    let systemctl = if cmd::has_tool("systemctl") {
        "systemctl"
    } else {
        "/usr/bin/systemctl"
    };
    cmd::run_ok(systemctl, &["--no-block", "poweroff"], None, Duration::from_secs(30))?;
    Ok(())
}

// Expõe o construtor interno para os módulos que precisam montar um estado
// intermediário (ex.: shell aguardando a verificação antes de desligar).
impl UpdateProgress {
    pub fn stage(
        stage: UpdateStage,
        percent: Option<u8>,
        eta_secs: Option<u64>,
        message: impl Into<String>,
        shutdown_after: bool,
    ) -> Self {
        Self::new(stage, percent, eta_secs, message, shutdown_after)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_github_commit_response() {
        let json = r#"[{"sha":"0123456789abcdef0123456789abcdef01234567","commit":{"message":"Add updater\n\nDetalhes","author":{"date":"2026-12-25T12:00:00Z"}}}]"#;
        let (sha, summary, date) = parse_latest_commit(json).unwrap();
        assert_eq!(sha, "0123456789abcdef0123456789abcdef01234567");
        assert_eq!(summary, "Add updater");
        assert_eq!(date.as_deref(), Some("2026-12-25T12:00:00Z"));
        assert!(parse_latest_commit("[]").is_err());
    }

    #[test]
    fn reads_build_stamp_from_binary_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rde-shell");
        fs::write(
            &path,
            b"ELF...rde-build-commit:0123456789abcdef0123456789abcdef01234567...rest",
        )
        .unwrap();
        assert_eq!(
            read_build_stamp(&path).as_deref(),
            Some("0123456789abcdef0123456789abcdef01234567")
        );
        fs::write(
            &path,
            b"ELF rde-build-commit:0.1.0 ... rde-build-commit:abcdef1234567890 rest",
        )
        .unwrap();
        assert_eq!(
            read_build_stamp(&path).as_deref(),
            Some("abcdef1234567890")
        );
        fs::write(&path, b"ELF sem marcador").unwrap();
        assert_eq!(read_build_stamp(&path), None);
    }

    #[test]
    fn parses_pila_version_commits() {
        assert_eq!(
            parse_pila_version_commit("pila 0.15.0 (v0.15.0-294-gcf69aef2)\n").as_deref(),
            Some("cf69aef2")
        );
        assert_eq!(
            parse_pila_version_commit("pila 0.15.0 (cf69aef2f885)\n").as_deref(),
            Some("cf69aef2f885")
        );
        assert_eq!(
            parse_pila_version_commit("pila 0.15.0 (cf69aef2-dirty)\n").as_deref(),
            Some("cf69aef2")
        );
        assert_eq!(parse_pila_version_commit("pila 0.15.0"), None);
    }

    #[test]
    fn compares_commit_prefixes() {
        assert!(is_same_commit("0123456789ab", "0123456789abcdef0123456789abcdef01234567"));
        assert!(!is_same_commit("0123456789ab", "fedcba9876543210fedcba9876543210fedcba98"));
        assert!(!is_same_commit("unknown", "0123456789abcdef0123456789abcdef01234567"));
    }

    #[test]
    fn formats_eta_and_screen_text() {
        assert_eq!(format_eta(2), "quase concluído");
        assert_eq!(format_eta(20), "cerca de 20 segundos");
        assert_eq!(format_eta(90), "cerca de 1 minuto");
        assert_eq!(format_eta(300), "cerca de 5 minutos");

        let progress = UpdateProgress::stage(
            UpdateStage::Building,
            Some(60),
            Some(180),
            "Compilando atualização…",
            false,
        );
        let text = progress.screen_text();
        assert!(text.contains("Compilando atualização…"));
        assert!(text.contains("Progresso: 60%"));
        assert!(text.contains("Tempo estimado: cerca de 3 minutos"));
    }

    #[test]
    fn failure_progress_has_error_text() {
        let progress = UpdateProgress::failed("sem rede", false);
        assert_eq!(progress.stage, UpdateStage::Failed);
        assert!(progress.screen_text().contains("sem rede"));
        assert!(progress.screen_text().contains("Esc"));
    }
}
