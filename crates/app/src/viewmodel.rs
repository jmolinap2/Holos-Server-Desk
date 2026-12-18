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

/// Un paso de la conexión: `state` 0 = pendiente, 1 = listo, 2 = falla.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub label: String,
    pub state: i32,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Diagnosis {
    pub steps: Vec<Step>,
    pub headline: String,
    pub help: String,
    /// 0 = ninguna, 1 = copiar la clave del teléfono, 2 = abrir los ajustes de conexión.
    pub action: i32,
}

fn step(label: &str, state: i32, note: &str) -> Step {
    Step { label: label.into(), state, note: note.into() }
}

/// Explica en llano en qué paso está la conexión y qué hacer. `outcome`: Ok(ruta) o Err(mensaje).
pub fn diagnose(configured: bool, has_key: bool, outcome: &Result<String, String>) -> Diagnosis {
    const L: [&str; 5] = [
        "Servidor configurado",
        "Clave de este teléfono",
        "Conexión con el servidor",
        "Teléfono autorizado en el servidor",
        "Respaldos leídos",
    ];
    let mk = |states: [i32; 5], notes: [&str; 5]| -> Vec<Step> {
        (0..5).map(|i| step(L[i], states[i], notes[i])).collect()
    };
    if !configured {
        return Diagnosis {
            steps: mk([2, 0, 0, 0, 0], ["Faltan los datos del servidor", "", "", "", ""]),
            headline: "Falta configurar la conexión".into(),
            help: "Abre Ajustes y escribe la IP de Tailscale, el usuario y la huella del servidor.".into(),
            action: 2,
        };
    }
    if !has_key {
        return Diagnosis {
            steps: mk([1, 2, 0, 0, 0], ["", "Todavía no se generó", "", "", ""]),
            headline: "Falta la clave de este teléfono".into(),
            help: "En la pestaña Conexión toca «Generar clave del dispositivo».".into(),
            action: 2,
        };
    }
    match outcome {
        Ok(route) => Diagnosis {
            steps: mk([1, 1, 1, 1, 1], ["", "", &format!("Por {route}"), "", ""]),
            headline: "Conectado".into(),
            help: String::new(),
            action: 0,
        },
        Err(msg) if msg.contains("rechazó la clave") => Diagnosis {
            steps: mk([1, 1, 1, 2, 0], ["", "", "El servidor respondió", "El servidor no conoce la clave de este teléfono", ""]),
            headline: "Falta autorizar este teléfono".into(),
            help: "El servidor responde, pero no conoce la clave de este teléfono. Se autoriza una sola vez: copia la clave y agrégala a ~/.ssh/authorized_keys del usuario en el servidor. Después toca actualizar.".into(),
            action: 1,
        },
        Err(msg) if msg.contains("Huella") => Diagnosis {
            steps: mk([1, 1, 2, 0, 0], ["", "", "La huella del servidor no coincide", "", ""]),
            headline: "La huella del servidor no coincide".into(),
            help: "Revisa la huella en Ajustes. Si cambiaste el servidor, escribe la nueva; si no, no sigas: podría no ser tu servidor.".into(),
            action: 2,
        },
        Err(msg) if msg.contains("No se pudo conectar") || msg.contains("sin respuesta") => Diagnosis {
            steps: mk([1, 1, 2, 0, 0], ["", "", "No responde por Tailscale ni por el Wi-Fi de casa", "", ""]),
            headline: "No se alcanza el servidor".into(),
            help: "Comprueba que la laptop servidor esté encendida. Comprueba que Tailscale esté activo en el teléfono y en la laptop, y que la IP 100.x.x.x de Ajustes sea la correcta.".into(),
            action: 2,
        },
        Err(msg) => Diagnosis {
            steps: mk([1, 1, 1, 1, 2], ["", "", "", "", "No se pudieron leer los respaldos"]),
            headline: "El servidor respondió, pero falló la lectura".into(),
            help: msg.chars().take(300).collect(),
            action: 0,
        },
    }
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
    pub steps: Vec<Step>,
    /// Insignia de estado: «Todo en orden» o «Requiere atención».
    pub badge: String,
    pub action: i32,
    pub schedule_note: String,
    pub paused: bool,
    /// Hora del respaldo diario como «HH:MM» (para editarla), si se conoce.
    pub time: String,
    pub script: String,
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
            if stale {
                (false, "Respaldo atrasado".to_string(),
                    format!("Último snapshot verificado {} ({}).", age_text(age), human_size(s.size_bytes)))
            } else {
                (true, format!("Último respaldo {}", age_text(age)),
                    format!("{} · {} · verificado", display_name(&s.name), human_size(s.size_bytes)))
            }
        }
    };
    let paused = status.schedule.paused;
    let (ok, title, detail) = if paused {
        (false, "Respaldos pausados".to_string(),
            "No se harán respaldos automáticos hasta que los reanudes. El aviso del vigilante también está en pausa.".to_string())
    } else {
        (ok, title, detail)
    };
    let time = status.schedule.snapshot.as_deref().map(describe_cron)
        .and_then(|d| d.strip_prefix("diario ").map(str::to_string)).unwrap_or_default();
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
        schedule: if paused { "Pausado".into() } else { status.schedule.snapshot.as_deref().map_or("—".into(), describe_cron) },
        rows,
        log: status.log_tail.clone(),
        steps: Vec::new(),
        badge: if paused { "Pausado" } else if ok { "Todo en orden" } else { "Requiere atención" }.into(),
        action: 0,
        paused,
        time,
        script: status.schedule.script.clone().unwrap_or_default(),
        schedule_note: status.schedule.watchdog.as_deref()
            .map(|w| format!("vigilante {}", describe_cron(w).trim_start_matches("diario ")))
            .unwrap_or_default(),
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
            schedule: Schedule { snapshot: Some("0 3 * * *".into()), watchdog: None, paused: false, script: None },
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
    fn diagnostico_de_clave_rechazada() {
        let d = diagnose(true, true, &Err("El servidor rechazó la clave SSH".into()));
        assert_eq!(d.steps[3].state, 2);
        assert_eq!(d.steps[2].state, 1);
        assert!(d.headline.contains("autorizar"));
    }

    #[test]
    fn diagnostico_sin_configuracion_ni_clave_ni_red() {
        assert_eq!(diagnose(false, false, &Err("x".into())).steps[0].state, 2);
        assert_eq!(diagnose(true, false, &Err("x".into())).steps[1].state, 2);
        let d = diagnose(true, true, &Err("No se pudo conectar al servidor. Wi-Fi local (a): sin respuesta".into()));
        assert_eq!(d.steps[2].state, 2);
        assert!(diagnose(true, true, &Ok("Tailscale".into())).steps.iter().all(|s| s.state == 1));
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
        assert_eq!(v.badge, "Todo en orden");
        assert!(v.title.contains("hace 5 h"));
        assert!(v.detail.contains("verificado"));
    }

    #[test]
    fn stale_or_unverified_or_no_drive_is_not_ok() {
        let old = status(vec![snap("a_0300.holosbackup.tar", 0, true)], true);
        assert_eq!(build_view(&old, 30 * 3600).title, "Respaldo atrasado");
        assert_eq!(build_view(&old, 30 * 3600).badge, "Requiere atención");
        let unverified = status(vec![snap("a_0300.holosbackup.tar", 0, false)], true);
        assert_eq!(build_view(&unverified, 100).title, "Sin respaldos verificados");
        assert_eq!(build_view(&status(vec![], false), 100).title, "Pendrive no disponible");
    }
}
