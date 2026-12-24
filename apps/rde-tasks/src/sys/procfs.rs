//! Lightweight `/proc` reader used by the Processes and Performance tabs.
//!
//! No external crates are required: process rows, CPU deltas, memory, load,
//! uptime and disk usage come straight from procfs/statvfs.

use std::collections::HashMap;
use std::ffi::CString;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::sync::Mutex;
use std::time::Instant;

#[derive(Debug, Clone)]
pub struct ProcessInfo {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub cmdline: String,
    pub user: String,
    pub uid: u32,
    pub state: char,
    pub cpu_pct: f32,
    pub mem_bytes: u64,
    pub mem_pct: f32,
    pub threads: u32,
    pub rss_kib: u64,
}

impl ProcessInfo {
    pub fn state_label(&self) -> &'static str {
        match self.state {
            'R' => "Executando",
            'S' => "Dormindo",
            'D' => "I/O bloqueado",
            'Z' => "Zumbi",
            'T' | 't' => "Parado",
            'I' => "Ocioso",
            'X' | 'x' => "Morto",
            'W' => "Paginação",
            'P' => "Estacionado",
            _ => "Desconhecido",
        }
    }

    pub fn state_color_kind(&self) -> StateKind {
        match self.state {
            'R' => StateKind::Active,
            'Z' | 'X' | 'x' => StateKind::Danger,
            'D' | 'T' | 't' => StateKind::Warning,
            _ => StateKind::Normal,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateKind {
    Active,
    Warning,
    Danger,
    Normal,
}

#[derive(Debug, Clone)]
pub struct DiskUsage {
    pub label: String,
    pub mount: String,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub avail_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct SystemStats {
    pub cpu_pct: f32,
    pub per_core_pct: Vec<f32>,
    pub mem_total_kib: u64,
    pub mem_used_kib: u64,
    pub swap_total_kib: u64,
    pub swap_used_kib: u64,
    pub load_avg: [f32; 3],
    pub uptime_secs: u64,
    pub hostname: String,
    pub kernel: String,
    pub cpu_model: String,
    pub cores: usize,
    pub disks: Vec<DiskUsage>,
}

impl Default for SystemStats {
    fn default() -> Self {
        Self {
            cpu_pct: 0.0,
            per_core_pct: Vec::new(),
            mem_total_kib: 0,
            mem_used_kib: 0,
            swap_total_kib: 0,
            swap_used_kib: 0,
            load_avg: [0.0; 3],
            uptime_secs: 0,
            hostname: String::new(),
            kernel: String::new(),
            cpu_model: String::new(),
            cores: 0,
            disks: Vec::new(),
        }
    }
}

impl SystemStats {
    pub fn mem_pct(&self) -> f32 {
        if self.mem_total_kib == 0 {
            0.0
        } else {
            self.mem_used_kib as f32 / self.mem_total_kib as f32 * 100.0
        }
    }

    pub fn swap_pct(&self) -> f32 {
        if self.swap_total_kib == 0 {
            0.0
        } else {
            self.swap_used_kib as f32 / self.swap_total_kib as f32 * 100.0
        }
    }

    pub fn cpu_cores(&self) -> usize {
        if self.cores == 0 {
            1
        } else {
            self.cores
        }
    }
}

#[derive(Debug, Clone)]
pub struct SampleResult {
    pub processes: Vec<ProcessInfo>,
    pub stats: SystemStats,
}

#[derive(Debug, Clone, Copy)]
struct CpuTimes {
    total: u64,
    idle: u64,
}

#[derive(Debug, Clone)]
struct ProcPrev {
    start_ticks: u64,
    ticks: u64,
}

struct SamplerInner {
    prev_at: Option<Instant>,
    prev_cpu: Option<CpuTimes>,
    prev_cores: Vec<CpuTimes>,
    prev_procs: HashMap<u32, ProcPrev>,
    uid_names: HashMap<u32, String>,
    page_size: u64,
    clk_tck: f64,
    hostname: String,
    kernel: String,
    cpu_model: String,
}

/// Shared sampler: one instance lives in the app and is moved into blocking
/// tasks; the mutex serialises snapshots so CPU deltas stay coherent.
pub struct Sampler {
    inner: Mutex<SamplerInner>,
}

impl Sampler {
    pub fn new() -> Self {
        let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        let clk_tck = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
        let uid_names = read_passwd();
        let hostname = fs::read_to_string("/proc/sys/kernel/hostname")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                fs::read_to_string("/etc/hostname")
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
            .or_else(|| {
                std::env::var("HOSTNAME")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            })
            .unwrap_or_else(|| "Linux".to_string());
        let kernel = fs::read_to_string("/proc/sys/kernel/osrelease")
            .ok()
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| "—".to_string());
        let cpu_model = read_cpu_model().unwrap_or_else(|| "Processador desconhecido".to_string());

        Self {
            inner: Mutex::new(SamplerInner {
                prev_at: None,
                prev_cpu: None,
                prev_cores: Vec::new(),
                prev_procs: HashMap::new(),
                uid_names,
                page_size: if page_size > 0 {
                    page_size as u64
                } else {
                    4096
                },
                clk_tck: if clk_tck > 0 { clk_tck as f64 } else { 100.0 },
                hostname,
                kernel,
                cpu_model,
            }),
        }
    }

    /// Reads one coherent snapshot. CPU percentages are deltas since the
    /// previous call (and fall back to lifetime averages on the first call).
    pub fn collect(&self) -> Result<SampleResult, String> {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let now = Instant::now();
        let dt = inner
            .prev_at
            .map(|t| now.duration_since(t).as_secs_f64())
            .filter(|d| *d > 0.05)
            .unwrap_or(0.0);
        let first_sample = inner.prev_at.is_none();
        let uptime_secs = read_uptime_secs();
        let hz = inner.clk_tck;
        let page_size = inner.page_size;

        // --- CPU ---------------------------------------------------------
        let cpu_now = read_cpu_times();
        let (cpu_pct, per_core_pct) = if let Some(cpu) = cpu_now {
            let overall = cpu_pct(inner.prev_cpu, cpu.total, cpu.idle);
            let cores: Vec<f32> = cpu
                .cores
                .iter()
                .enumerate()
                .map(|(i, &(total, idle))| {
                    let prev = inner.prev_cores.get(i).copied();
                    cpu_pct(prev, total, idle)
                })
                .collect();
            inner.prev_cpu = Some(CpuTimes {
                total: cpu.total,
                idle: cpu.idle,
            });
            inner.prev_cores = cpu.cores.into_iter().map(|(total, idle)| CpuTimes { total, idle }).collect();
            (overall, cores)
        } else {
            (0.0, Vec::new())
        };

        // --- Memory ------------------------------------------------------
        let (mem_total, mem_avail, swap_total, swap_free) = read_meminfo();
        let mem_used = mem_total.saturating_sub(mem_avail);
        let swap_used = swap_total.saturating_sub(swap_free);
        let total_mem_bytes = (mem_total as f64 * 1024.0).max(1.0);

        // --- Processes ---------------------------------------------------
        let mut processes = Vec::new();
        let mut new_prev: HashMap<u32, ProcPrev> = HashMap::new();
        if let Ok(entries) = fs::read_dir("/proc") {
            for entry in entries.flatten() {
                let Some(pid) = entry
                    .file_name()
                    .to_str()
                    .and_then(|name| name.parse::<u32>().ok())
                else {
                    continue;
                };
                let Some(raw) = read_proc_stat(pid) else {
                    continue;
                };
                let status = read_proc_status(pid);
                let uid = status.uid.unwrap_or(0);
                let user = inner
                    .uid_names
                    .get(&uid)
                    .cloned()
                    .unwrap_or_else(|| uid.to_string());
                let ticks = raw.utime.saturating_add(raw.stime);

                let cpu = if let Some(prev) = inner.prev_procs.get(&pid) {
                    if prev.start_ticks == raw.start_ticks && dt > 0.0 {
                        let delta = ticks.saturating_sub(prev.ticks) as f64;
                        (delta / (dt * hz) * 100.0).max(0.0) as f32
                    } else if first_sample && uptime_secs > 0 {
                        (ticks as f64 / (hz * uptime_secs as f64) * 100.0).max(0.0) as f32
                    } else {
                        0.0
                    }
                } else if first_sample && uptime_secs > 0 {
                    (ticks as f64 / (hz * uptime_secs as f64) * 100.0).max(0.0) as f32
                } else {
                    0.0
                };

                let rss_kib = raw
                    .rss_pages
                    .saturating_mul(page_size)
                    .saturating_div(1024)
                    .max(status.vm_rss_kib.unwrap_or(0));
                let mem_bytes = rss_kib.saturating_mul(1024);
                let mem_pct = (mem_bytes as f64 / total_mem_bytes * 100.0).max(0.0) as f32;

                let cmdline = read_cmdline(pid)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("[{}]", raw.comm));

                let name = if raw.comm.is_empty() {
                    cmdline
                        .split_whitespace()
                        .next()
                        .and_then(|arg| arg.rsplit('/').next())
                        .unwrap_or("processo")
                        .to_string()
                } else {
                    raw.comm
                };

                let cpu_pct = (cpu * 10.0).round() / 10.0;
                processes.push(ProcessInfo {
                    pid,
                    ppid: raw.ppid,
                    name,
                    cmdline,
                    user,
                    uid,
                    state: raw.state,
                    cpu_pct,
                    mem_bytes,
                    mem_pct: (mem_pct * 10.0).round() / 10.0,
                    threads: raw.threads,
                    rss_kib,
                });
                new_prev.insert(
                    pid,
                    ProcPrev {
                        start_ticks: raw.start_ticks,
                        ticks,
                    },
                );
            }
        } else {
            return Err("Não foi possível ler /proc.".to_string());
        }

        inner.prev_procs = new_prev;
        inner.prev_at = Some(now);

        let load_avg = read_loadavg();
        let disks = read_disks();
        let cores = if per_core_pct.is_empty() {
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1)
        } else {
            per_core_pct.len()
        };
        let stats = SystemStats {
            cpu_pct: (cpu_pct * 10.0).round() / 10.0,
            per_core_pct,
            mem_total_kib: mem_total,
            mem_used_kib: mem_used,
            swap_total_kib: swap_total,
            swap_used_kib: swap_used,
            load_avg,
            uptime_secs,
            hostname: inner.hostname.clone(),
            kernel: inner.kernel.clone(),
            cpu_model: inner.cpu_model.clone(),
            cores,
            disks,
        };

        Ok(SampleResult { processes, stats })
    }
}

fn cpu_pct(prev: Option<CpuTimes>, total: u64, idle: u64) -> f32 {
    match prev {
        Some(prev) if total > prev.total => {
            let dt = total - prev.total;
            let di = idle.saturating_sub(prev.idle);
            ((dt.saturating_sub(di) as f64 / dt as f64) * 100.0).clamp(0.0, 100.0) as f32
        }
        Some(_) => 0.0,
        None if total > 0 => (total.saturating_sub(idle) as f64 / total as f64 * 100.0) as f32,
        None => 0.0,
    }
}

struct RawCpuTimes {
    total: u64,
    idle: u64,
    cores: Vec<(u64, u64)>,
}

fn read_cpu_times() -> Option<RawCpuTimes> {
    let raw = fs::read_to_string("/proc/stat").ok()?;
    parse_cpu_times(&raw)
}

fn parse_cpu_times(raw: &str) -> Option<RawCpuTimes> {
    let mut total_all = None;
    let mut cores = Vec::new();
    for line in raw.lines() {
        let mut parts = line.split_whitespace();
        let Some(name) = parts.next() else { continue };
        if !name.starts_with("cpu") {
            break;
        }
        let vals: Vec<u64> = parts.filter_map(|value| value.parse::<u64>().ok()).collect();
        if vals.len() < 4 {
            continue;
        }
        let idle = vals.get(3).copied().unwrap_or(0) + vals.get(4).copied().unwrap_or(0);
        let total: u64 = vals.iter().take(8).sum();
        if name == "cpu" {
            total_all = Some((total, idle));
        } else {
            cores.push((total, idle));
        }
    }
    let (total, idle) = total_all?;
    Some(RawCpuTimes { total, idle, cores })
}

fn read_meminfo() -> (u64, u64, u64, u64) {
    let raw = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    parse_meminfo(&raw)
}

fn parse_meminfo(raw: &str) -> (u64, u64, u64, u64) {
    let mut total = 0;
    let mut available = None;
    let mut free = 0;
    let mut buffers = 0;
    let mut cached = 0;
    let mut swap_total = 0;
    let mut swap_free = 0;
    for line in raw.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let value = rest
            .split_whitespace()
            .next()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        match key {
            "MemTotal" => total = value,
            "MemAvailable" => available = Some(value),
            "MemFree" => free = value,
            "Buffers" => buffers = value,
            "Cached" => cached = value,
            "SwapTotal" => swap_total = value,
            "SwapFree" => swap_free = value,
            _ => {}
        }
    }
    let avail = available.unwrap_or_else(|| free.saturating_add(buffers).saturating_add(cached));
    (total, avail, swap_total, swap_free)
}

fn read_uptime_secs() -> u64 {
    fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|raw| raw.split_whitespace().next()?.parse::<f64>().ok())
        .map(|secs| secs.max(0.0) as u64)
        .unwrap_or(0)
}

fn read_loadavg() -> [f32; 3] {
    let Ok(raw) = fs::read_to_string("/proc/loadavg") else {
        return [0.0; 3];
    };
    let mut out = [0.0; 3];
    for (i, part) in raw.split_whitespace().take(3).enumerate() {
        out[i] = part.parse::<f32>().unwrap_or(0.0);
    }
    out
}

fn read_cpu_model() -> Option<String> {
    let raw = fs::read_to_string("/proc/cpuinfo").ok()?;
    for line in raw.lines() {
        if let Some((key, value)) = line.split_once(':')
            && key.trim().eq_ignore_ascii_case("model name")
        {
            let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
            if !value.is_empty() {
                return Some(value);
            }
        }
    }
    None
}

fn read_passwd() -> HashMap<u32, String> {
    let mut users = HashMap::new();
    let Ok(raw) = fs::read_to_string("/etc/passwd") else {
        return users;
    };
    for line in raw.lines() {
        let mut fields = line.split(':');
        let Some(name) = fields.next() else { continue };
        let _password = fields.next();
        let Some(uid) = fields.next().and_then(|v| v.parse::<u32>().ok()) else {
            continue;
        };
        users.entry(uid).or_insert_with(|| name.to_string());
    }
    users
}

struct RawStat {
    comm: String,
    state: char,
    ppid: u32,
    utime: u64,
    stime: u64,
    threads: u32,
    start_ticks: u64,
    rss_pages: u64,
}

fn read_proc_stat(pid: u32) -> Option<RawStat> {
    let raw = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    parse_proc_stat(&raw)
}

fn parse_proc_stat(raw: &str) -> Option<RawStat> {
    let open = raw.find('(')?;
    let close = raw.rfind(')')?;
    if close <= open {
        return None;
    }
    let comm = raw[open + 1..close].trim().to_string();
    let rest: Vec<&str> = raw[close + 1..].split_whitespace().collect();
    if rest.len() < 22 {
        return None;
    }
    let state = rest[0].chars().next().unwrap_or('?');
    let ppid = rest[1].parse::<u32>().unwrap_or(0);
    let utime = rest[11].parse::<u64>().unwrap_or(0);
    let stime = rest[12].parse::<u64>().unwrap_or(0);
    let threads = rest[17].parse::<u32>().unwrap_or(1);
    let start_ticks = rest[19].parse::<u64>().unwrap_or(0);
    let rss_pages = rest[21].parse::<i64>().unwrap_or(0).max(0) as u64;
    Some(RawStat {
        comm,
        state,
        ppid,
        utime,
        stime,
        threads,
        start_ticks,
        rss_pages,
    })
}

struct ProcStatus {
    uid: Option<u32>,
    vm_rss_kib: Option<u64>,
}

fn read_proc_status(pid: u32) -> ProcStatus {
    let raw = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    let mut status = ProcStatus {
        uid: None,
        vm_rss_kib: None,
    };
    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("Uid:") {
            status.uid = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<u32>().ok());
        } else if let Some(rest) = line.strip_prefix("VmRSS:") {
            status.vm_rss_kib = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<u64>().ok());
        }
    }
    status
}

fn read_cmdline(pid: u32) -> Option<String> {
    let raw = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    if raw.is_empty() {
        return None;
    }
    let joined = raw
        .split(|byte| *byte == 0)
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf8_lossy(part).into_owned())
        .collect::<Vec<_>>()
        .join(" ");
    let joined = one_line_limited(&joined, 600);
    if joined.is_empty() {
        None
    } else {
        Some(joined)
    }
}

fn one_line_limited(value: &str, max_chars: usize) -> String {
    let cleaned = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.chars().count() <= max_chars {
        cleaned
    } else {
        let mut out: String = cleaned.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn read_disks() -> Vec<DiskUsage> {
    let mut disks = Vec::new();
    if let Some(root) = disk_usage("Sistema", "/") {
        disks.push(root);
    }
    let different_home = match (fs::metadata("/"), fs::metadata("/home")) {
        (Ok(a), Ok(b)) => a.dev() != b.dev(),
        (_, Ok(_)) => true,
        _ => false,
    };
    if different_home && let Some(home) = disk_usage("/home", "/home") {
        disks.push(home);
    }
    disks
}

fn disk_usage(label: &str, mount: &str) -> Option<DiskUsage> {
    let c_path = CString::new(mount).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
    if rc != 0 {
        return None;
    }
    let frsize = if stat.f_frsize > 0 {
        stat.f_frsize as u64
    } else {
        stat.f_bsize as u64
    };
    let total_bytes = (stat.f_blocks as u64).saturating_mul(frsize);
    if total_bytes == 0 {
        return None;
    }
    let free_bytes = (stat.f_bfree as u64).saturating_mul(frsize);
    let avail_bytes = (stat.f_bavail as u64).saturating_mul(frsize);
    Some(DiskUsage {
        label: label.to_string(),
        mount: mount.to_string(),
        total_bytes,
        used_bytes: total_bytes.saturating_sub(free_bytes),
        avail_bytes,
    })
}

/// Sends SIGTERM or SIGKILL to a process owned by the current user.
pub fn kill_process(pid: u32, force: bool) -> Result<(), String> {
    if pid <= 1 {
        return Err("O PID 1 (init/systemd) não pode ser encerrado.".to_string());
    }
    let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
    let rc = unsafe { libc::kill(pid as libc::pid_t, signal) };
    if rc == 0 {
        return Ok(());
    }
    let err = std::io::Error::last_os_error();
    match err.raw_os_error() {
        Some(libc::EPERM) => Err(format!(
            "Permissão negada para encerrar o PID {pid} (pertence a outro usuário ou ao sistema)."
        )),
        Some(libc::ESRCH) => Err(format!("O processo {pid} já foi encerrado.")),
        _ => Err(format!("Falha ao encerrar o PID {pid}: {err}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cpu_stat_total_and_cores() {
        let raw = "\
cpu  100 0 50 800 50 0 0 0 0 0
cpu0 60 0 20 400 20 0 0 0 0 0
cpu1 40 0 30 400 30 0 0 0 0 0
intr 12345
";
        let parsed = parse_cpu_times(raw).unwrap();
        // user 100 + nice 0 + system 50 + idle 800 + iowait 50
        assert_eq!(parsed.total, 1000);
        assert_eq!(parsed.idle, 850);
        assert_eq!(parsed.cores.len(), 2);
        assert_eq!(parsed.cores[0], (500, 420));
        assert_eq!(parsed.cores[1], (500, 430));
    }

    #[test]
    fn cpu_pct_uses_delta_or_lifetime_average() {
        let prev = Some(CpuTimes {
            total: 1000,
            idle: 800,
        });
        // 200 total ticks elapsed, 100 idle -> 50% busy.
        assert!((cpu_pct(prev, 1200, 900) - 50.0).abs() < 0.01);
        // No elapsed time -> 0 instead of NaN.
        assert_eq!(cpu_pct(prev, 1000, 800), 0.0);
        // First sample falls back to lifetime average: 20% busy.
        assert!((cpu_pct(None, 1000, 800) - 20.0).abs() < 0.01);
        // Clamp to [0, 100] even on weird counters.
        assert_eq!(cpu_pct(prev, 1200, 1300), 0.0);
        assert_eq!(cpu_pct(None, 0, 0), 0.0);
    }

    #[test]
    fn parses_meminfo_with_and_without_available() {
        let raw = "\
MemTotal:       16384000 kB
MemFree:         2048000 kB
MemAvailable:    8192000 kB
Buffers:          100000 kB
Cached:          3000000 kB
SwapTotal:       4096000 kB
SwapFree:        3072000 kB
";
        assert_eq!(parse_meminfo(raw), (16_384_000, 8_192_000, 4_096_000, 3_072_000));

        let fallback = "\
MemTotal:       1000 kB
MemFree:         100 kB
Buffers:          50 kB
Cached:          250 kB
SwapTotal:         0 kB
SwapFree:          0 kB
";
        assert_eq!(parse_meminfo(fallback), (1000, 400, 0, 0));
        assert_eq!(parse_meminfo(""), (0, 0, 0, 0));
    }

    #[test]
    fn parses_proc_stat_with_spaces_and_parentheses_in_comm() {
        // fields after comm: state ppid pgrp session tty tpgid flags minflt
        // cminflt majflt cmajflt utime stime cutime cstime priority nice
        // num_threads itrealvalue starttime vsize rss
        let raw = "4242 (Web Content (x)) S 100 4242 4242 0 -1 4194304 10 0 0 0 \
                   12 8 0 0 20 0 3 0 987654 123456789 2048";
        let stat = parse_proc_stat(raw).unwrap();
        assert_eq!(stat.comm, "Web Content (x)");
        assert_eq!(stat.state, 'S');
        assert_eq!(stat.ppid, 100);
        assert_eq!(stat.utime, 12);
        assert_eq!(stat.stime, 8);
        assert_eq!(stat.threads, 3);
        assert_eq!(stat.start_ticks, 987_654);
        assert_eq!(stat.rss_pages, 2048);

        assert!(parse_proc_stat("123 (truncated) R 1").is_none());
        assert!(parse_proc_stat("garbage without parens").is_none());
    }

    #[test]
    fn rejects_killing_pid_one() {
        assert!(kill_process(1, false).is_err());
        assert!(kill_process(0, true).is_err());
    }

    #[test]
    fn formats_sizes_and_uptime() {
        assert_eq!(crate::sys::format_bytes(512), "512 B");
        assert_eq!(crate::sys::format_bytes(2048), "2.0 KiB");
        assert_eq!(crate::sys::format_bytes(3 * 1024 * 1024), "3.0 MiB");
        assert_eq!(crate::sys::format_bytes(2 * 1024 * 1024 * 1024), "2.0 GiB");
        assert_eq!(crate::sys::format_kib(1024), "1.0 MiB");
        assert_eq!(crate::sys::format_uptime(45), "45s");
        assert_eq!(crate::sys::format_uptime(125), "2min 05s");
        assert_eq!(crate::sys::format_uptime(3 * 3600 + 7 * 60), "3h 07min");
        assert_eq!(crate::sys::format_uptime(2 * 86400 + 5 * 3600 + 9 * 60), "2d 5h 9min");
        assert_eq!(crate::sys::elide("ProcessoLongo", 8), "Process…");
        assert_eq!(crate::sys::elide("curto", 8), "curto");
    }
}
