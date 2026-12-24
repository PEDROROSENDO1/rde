pub mod autostart;
pub mod procfs;
pub mod systemd;

/// Runs a synchronous job on Tokio's blocking pool so Iced tasks never stall
/// the UI thread while scanning `/proc` or calling `systemctl`.
pub async fn run_blocking<T, F>(job: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tokio::task::spawn_blocking(job)
        .await
        .map_err(|err| format!("Tarefa em segundo plano falhou: {err}"))?
}

/// Human-readable byte size (IEC units, matching the Files app).
pub fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    const TIB: f64 = GIB * 1024.0;
    let value = bytes as f64;
    if value >= TIB {
        format!("{:.2} TiB", value / TIB)
    } else if value >= GIB {
        format!("{:.1} GiB", value / GIB)
    } else if value >= MIB {
        format!("{:.1} MiB", value / MIB)
    } else if value >= KIB {
        format!("{:.1} KiB", value / KIB)
    } else {
        format!("{bytes} B")
    }
}

pub fn format_kib(kib: u64) -> String {
    format_bytes(kib.saturating_mul(1024))
}

/// Uptime in compact Portuguese (`3d 4h 12min`, `2h 07min`, `45s`).
pub fn format_uptime(secs: u64) -> String {
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3_600;
    let minutes = (secs % 3_600) / 60;
    let seconds = secs % 60;
    if days > 0 {
        format!("{days}d {hours}h {minutes}min")
    } else if hours > 0 {
        format!("{hours}h {minutes:02}min")
    } else if minutes > 0 {
        format!("{minutes}min {seconds:02}s")
    } else {
        format!("{seconds}s")
    }
}

/// Elides a string to at most `max_chars` Unicode scalar values.
pub fn elide(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_string();
    }
    if max_chars == 0 {
        return String::new();
    }
    let mut out: String = value.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}
