use crate::config::ServerConfig;
use crate::snapshots::{parse_listing, Snapshot};
use crate::ssh::Ssh;
use anyhow::Result;

#[derive(Debug, Clone)]
pub struct Schedule {
    pub snapshot: Option<String>,
    pub watchdog: Option<String>,
    /// Los respaldos automáticos están pausados (líneas del cron marcadas con `#PAUSA# `).
    pub paused: bool,
    /// Ruta del script de respaldo según el cron.
    pub script: Option<String>,
}

#[derive(Debug, Clone)]
pub struct BackupStatus {
    pub drive_available: bool,
    pub free_mb: Option<u64>,
    pub snapshots: Vec<Snapshot>,
    pub schedule: Schedule,
    pub log_tail: String,
}

/// `df -m` → megabytes libres de la columna «Available».
pub fn parse_df_free_mb(df: &str) -> Option<u64> {
    df.lines().nth(1)?.split_whitespace().nth(3)?.parse().ok()
}

/// Líneas de `/etc/cron.d/holos-respaldo`: devuelve la expresión de 5 campos de cada tarea.
pub fn parse_schedule(cron: &str) -> Schedule {
    let mut s = Schedule { snapshot: None, watchdog: None, paused: false, script: None };
    for raw in cron.lines().map(str::trim) {
        let line = match raw.strip_prefix(crate::control::PAUSE_MARK.trim_end()) {
            Some(rest) => {
                s.paused = true;
                rest.trim_start()
            }
            None => raw,
        };
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 7 || !f[5].eq("root") {
            continue;
        }
        let expr = f[..5].join(" ");
        if line.contains("--vigilar") {
            s.watchdog = Some(expr);
        } else if line.contains("holos-respaldo.sh") {
            s.script = f.iter().find(|t| t.ends_with("holos-respaldo.sh")).map(|t| t.to_string());
            s.snapshot = Some(expr);
        }
    }
    s
}

pub async fn read_status(ssh: &Ssh, cfg: &ServerConfig) -> Result<BackupStatus> {
    let dir = &cfg.backups_dir;
    let listing = ssh.run_sudo(&format!("ls -l --time-style=+%s {dir}")).await?;
    let snapshots = parse_listing(&listing.stdout);
    let drive_available = listing.exit_code == Some(0);
    let df = ssh.run_sudo(&format!("df -m {dir}")).await?;
    let cron = ssh.run_sudo("cat /etc/cron.d/holos-respaldo").await?;
    let log = ssh.run_sudo("tail -n 15 /var/log/holos-respaldo.log").await?;
    Ok(BackupStatus {
        drive_available,
        free_mb: parse_df_free_mb(&df.stdout),
        snapshots,
        schedule: parse_schedule(&cron.stdout),
        log_tail: log.stdout,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn df_free() {
        let df = "Filesystem 1M-blocks Used Available Use% Mounted on\nD:\\ 30000 12000 18000 40% /mnt/d\n";
        assert_eq!(parse_df_free_mb(df), Some(18000));
        assert_eq!(parse_df_free_mb("error"), None);
    }

    #[test]
    fn cron_schedule() {
        let cron = "# c\nSHELL=/bin/bash\n0 3 * * * root /home/usuario/holos-home/holos-respaldo.sh >> /var/log/x 2>&1\n0 9 * * * root /home/usuario/holos-home/holos-respaldo.sh --vigilar >> /var/log/x 2>&1\n";
        let s = parse_schedule(cron);
        assert_eq!(s.snapshot.as_deref(), Some("0 3 * * *"));
        assert_eq!(s.watchdog.as_deref(), Some("0 9 * * *"));
        assert!(!s.paused);
        assert_eq!(s.script.as_deref(), Some("/home/usuario/holos-home/holos-respaldo.sh"));
    }

    #[test]
    fn cron_pausado() {
        let cron = "SHELL=/bin/bash\n#PAUSA# 0 3 * * * root /a/holos-respaldo.sh >> /l 2>&1\n#PAUSA# 0 9 * * * root /a/holos-respaldo.sh --vigilar >> /l 2>&1\n";
        let s = parse_schedule(cron);
        assert!(s.paused);
        assert_eq!(s.snapshot.as_deref(), Some("0 3 * * *"));
        assert_eq!(s.watchdog.as_deref(), Some("0 9 * * *"));
    }
}
