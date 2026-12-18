//! Traduce el estado del servidor a textos para la pantalla. Sin dependencias de Slint: se prueba aparte.
use holos_server_core::{snapshots::Snapshot, status::BackupStatus};

/// Horas sin un snapshot verificado a partir de las cuales se avisa (igual que el vigilante del servidor).
pub const STALE_HOURS: i64 = 26;

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub title: String,
    pub detail: String,
    pub ok: bool,
    pub images: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub ok: bool,
    pub title: String,
    pub detail: String,
    pub free: String,
    pub schedule: String,
    pub rows: Vec<Row>,
    pub log: String,
}

pub fn human_size(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let mb = bytes as f64 / MB;
    if mb >= 1024.0 { format!("{:.1} GB", mb / 1024.0) } else { format!("{mb:.0} MB") }
}

/// `2026-12-17_0300.holosbackup.tar` → `17 dic 2026 · 03:00`.
pub fn display_name(name: &str) -> String {
    const MONTHS: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
    let stem = name.split('.').next().unwrap_or(name);
    let (date, time) = stem.split_once('_').unwrap_or((stem, ""));
    let time = time.split('-').next().unwrap_or("");
    let d: Vec<&str> = date.split('-').collect();
    if let ([y, m, day], true) = (d.as_slice(), time.len() == 4) {
        if let Ok(mi) = m.parse::<usize>() {
            if (1..=12).contains(&mi) {
                return format!("{} {} {} · {}:{}", day.trim_start_matches('0'), MONTHS[mi - 1], y, &time[..2], &time[2..]);
            }
        }
    }
    name.to_string()
}

pub fn age_text(seconds: i64) -> String {
    match seconds {
        s if s < 90 => "hace un momento".into(),
        s if s < 5400 => format!("hace {} min", s / 60),
        s if s < 172_800 => format!("hace {} h", s / 3600),
        s => format!("hace {} días", s / 86_400),
    }
}

/// Programación cron de 5 campos en lenguaje llano para los casos que usa Holos; si no, la expresión tal cual.
pub fn describe_cron(expr: &str) -> String {
    let f: Vec<&str> = expr.split_whitespace().collect();
    if let [m, h, "*", "*", "*"] = f.as_slice() {
        if let (Ok(m), Ok(h)) = (m.parse::<u32>(), h.parse::<u32>()) {
            return format!("diario {h:02}:{m:02}");
        }
    }
    expr.to_string()
}

pub fn build_view(status: &BackupStatus, now_epoch: i64) -> View {
    let main: Vec<&Snapshot> = status.snapshots.iter().filter(|s| !s.with_images).collect();
    let last_ok = main.iter().filter(|s| s.verified).max_by_key(|s| s.epoch);
    let (ok, title, detail) = match (status.drive_available, last_ok) {
        (false, _) => (false, "Pendrive no disponible".to_string(),
            "No se puede leer la carpeta de respaldos. Revisa que el pendrive esté conectado y WSL encendido.".to_string()),
        (true, None) => (false, "Sin respaldos verificados".to_string(),
            "El pendrive responde, pero no hay ningún snapshot terminado.".to_string()),
        (true, Some(s)) => {
            let age = (now_epoch - s.epoch).max(0);
            let stale = age > STALE_HOURS * 3600;
            let title = if stale { "Respaldo atrasado" } else { "Todo en orden" };
            (!stale, title.to_string(),
                format!("Último snapshot verificado {} ({}).", age_text(age), human_size(s.size_bytes)))
        }
    };
    let rows = status.snapshots.iter().map(|s| Row {
        title: display_name(&s.name),
        detail: human_size(s.size_bytes),
        ok: s.verified,
        images: s.with_images,
    }).collect();
    View {
        ok,
        title,
        detail,
        free: status.free_mb.map_or("—".into(), |mb| human_size(mb * 1024 * 1024)),
        schedule: status.schedule.snapshot.as_deref().map_or("—".into(), describe_cron),
        rows,
        log: status.log_tail.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use holos_server_core::status::Schedule;

    fn snap(name: &str, epoch: i64, verified: bool) -> Snapshot {
        Snapshot { name: name.into(), size_bytes: 380_000_000, epoch, with_images: name.contains("-imagenes"), verified }
    }

    fn status(snaps: Vec<Snapshot>, drive: bool) -> BackupStatus {
        BackupStatus {
            drive_available: drive,
            free_mb: Some(236_280),
            snapshots: snaps,
            schedule: Schedule { snapshot: Some("0 3 * * *".into()), watchdog: None },
            log_tail: String::new(),
        }
    }

    #[test]
    fn formats_names_and_sizes() {
        assert_eq!(display_name("2026-12-17_0300.holosbackup.tar"), "17 dic 2026 · 03:00");
        assert_eq!(display_name("2026-12-14_0744-imagenes.holosbackup.tar"), "14 dic 2026 · 07:44");
        assert_eq!(display_name("raro"), "raro");
        assert_eq!(human_size(383_000_000), "365 MB");
        assert_eq!(human_size(1_207_959_552), "1.1 GB");
    }

    #[test]
    fn describes_schedule() {
        assert_eq!(describe_cron("0 3 * * *"), "diario 03:00");
        assert_eq!(describe_cron("0 3,15 * * *"), "0 3,15 * * *");
    }

    #[test]
    fn healthy_when_recent_verified() {
        let v = build_view(&status(vec![snap("2026-12-17_0300.holosbackup.tar", 1000, true)], true), 1000 + 5 * 3600);
        assert!(v.ok);
        assert_eq!(v.title, "Todo en orden");
        assert!(v.detail.contains("hace 5 h"));
    }

    #[test]
    fn stale_or_unverified_or_no_drive_is_not_ok() {
        let old = status(vec![snap("a_0300.holosbackup.tar", 0, true)], true);
        assert_eq!(build_view(&old, 30 * 3600).title, "Respaldo atrasado");
        let unverified = status(vec![snap("a_0300.holosbackup.tar", 0, false)], true);
        assert_eq!(build_view(&unverified, 100).title, "Sin respaldos verificados");
        assert_eq!(build_view(&status(vec![], false), 100).title, "Pendrive no disponible");
    }
}
