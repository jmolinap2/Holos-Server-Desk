//! Traduce el estado del servidor a textos para la pantalla. Sin dependencias de Slint: se prueba aparte.
use holos_server_core::status::{BackupStatus, Settings, Snapshot, OUTDATED_SERVER};

/// Tono de un mensaje: colores semánticos de la interfaz.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Ok = 0,
    Warning = 1,
    Danger = 2,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub name: String,
    pub title: String,
    pub age: String,
    pub size: String,
    pub parts: String,
    pub badge: String,
    pub tone: Tone,
    pub check: String,
    /// El último correcto no se puede eliminar.
    pub protected: bool,
    pub complete: bool,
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
            help: "En Ajustes toca «Generar clave del dispositivo».".into(),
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
        Err(msg) if msg.contains(OUTDATED_SERVER) => Diagnosis {
            steps: mk([1, 1, 1, 1, 2], ["", "", "", "", "Falta actualizar el script del servidor"]),
            headline: "Falta actualizar el servidor".into(),
            help: "La conexión funciona, pero el servidor tiene un script de respaldos anterior a esta versión de la app. En el servidor, desde la carpeta de HolosCoreOps: sudo bash scripts/respaldos/instalar.sh".into(),
            action: 0,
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
    pub tone: Tone,
    pub badge: String,
    pub title: String,
    pub detail: String,
    pub running: bool,
    pub progress: f32,
    pub progress_text: String,
    pub next: String,
    pub next_in: String,
    pub storage: String,
    pub storage_note: String,
    pub storage_used: f32,
    pub rows: Vec<Row>,
    pub log: String,
}

pub fn human_size(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let mb = bytes as f64 / MB;
    if mb >= 1024.0 { format!("{:.1} GB", mb / 1024.0).replace('.', ",") } else { format!("{mb:.0} MB") }
}

const MONTHS: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
const DAYS: [&str; 7] = ["lun", "mar", "mié", "jue", "vie", "sáb", "dom"];

/// Días desde 1970 → (año, mes, día), calendario gregoriano.
fn civil(days: i64) -> (i64, usize, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month as usize, doy - (153 * mp + 2) / 5 + 1)
}

/// Fecha en la hora del servidor: «hoy 03:00», «dom 27 dic · 03:00».
pub fn when(epoch: i64, offset: i64, now: i64) -> String {
    let (local, today) = (epoch + offset, (now + offset).div_euclid(86_400));
    let (day, secs) = (local.div_euclid(86_400), local.rem_euclid(86_400));
    let time = format!("{:02}:{:02}", secs / 3600, secs % 3600 / 60);
    match day - today {
        0 => format!("Hoy · {time}"),
        1 => format!("Mañana · {time}"),
        -1 => format!("Ayer · {time}"),
        _ => {
            let (y, m, d) = civil(day);
            let year = if y == civil(today).0 { String::new() } else { format!(" {y}") };
            format!("{} {d} {}{year} · {time}", DAYS[(day + 3).rem_euclid(7) as usize], MONTHS[m - 1])
        }
    }
}

fn span(seconds: i64) -> String {
    let plural = |n: i64, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    match seconds {
        s if s < 3600 => format!("{} min", (s / 60).max(1)),
        s if s < 172_800 => format!("{} h", s / 3600),
        s => plural(s / 86_400, "día", "días"),
    }
}

pub fn ago(seconds: i64) -> String {
    if seconds < 90 { "hace un momento".into() } else { format!("hace {}", span(seconds)) }
}

fn is_good(s: &Snapshot) -> bool {
    s.complete && s.check.is_none_or(|c| c.ok)
}

fn row(s: &Snapshot, st: &BackupStatus, protected: bool) -> Row {
    let (badge, tone) = match (s.complete, s.check) {
        (false, _) => ("Incompleto", Tone::Warning),
        (_, Some(c)) if !c.ok => ("Dañado", Tone::Danger),
        (_, Some(_)) => ("Comprobado", Tone::Ok),
        _ => ("Completo", Tone::Ok),
    };
    Row {
        name: s.name.clone(),
        title: when(s.epoch, st.offset, st.now),
        age: ago(st.now - s.epoch),
        size: human_size(s.size + s.images_size),
        parts: if s.images_size > 0 {
            format!("Datos {} + imágenes de Docker {}", human_size(s.size), human_size(s.images_size))
        } else {
            "Datos y configuración, sin imágenes de Docker".into()
        },
        badge: badge.into(),
        tone,
        check: match s.check {
            Some(c) => format!("{} {}", if c.ok { "Archivo íntegro, comprobado" } else { "La huella no coincide, comprobado" }, ago(st.now - c.at)),
            None if s.complete => "Todavía no se ha vuelto a leer el archivo para comprobarlo.".into(),
            None => "El respaldo no llegó a terminar.".into(),
        },
        protected,
        complete: s.complete,
    }
}

pub fn build_view(st: &BackupStatus) -> View {
    let good = st.snapshots.iter().find(|s| is_good(s));
    let latest_complete = st.snapshots.iter().find(|s| s.complete);
    let last_text = good.map(|s| format!("Último correcto: {}.", ago(st.now - s.epoch))).unwrap_or_default();
    let failed = st.last.as_ref().filter(|l| !l.ok);
    let (tone, badge, title, detail) = if !st.drive {
        (Tone::Danger, "Requiere atención", "Pendrive no disponible".to_string(),
            "No se están guardando respaldos. Revisa que el pendrive esté conectado a la laptop servidor.".to_string())
    } else if !st.clock_ok {
        (Tone::Danger, "Requiere atención", "Los respaldos automáticos no están activos".into(),
            "El servidor no tiene la tarea que los lanza. Vuelve a ejecutar scripts/respaldos/instalar.sh en el servidor.".into())
    } else if good.is_none() {
        (Tone::Danger, "Requiere atención", "No hay ningún respaldo correcto".into(), "Haz uno ahora.".into())
    } else if let Some(l) = failed {
        (Tone::Danger, "Requiere atención", "El último respaldo falló".into(),
            format!("{} ({}). {last_text}", l.detail, ago(st.now - l.finished)))
    } else if st.settings.paused {
        (Tone::Warning, "Pausado", "Respaldos en pausa".into(),
            format!("No se hará ninguno automático hasta que los reanudes. {last_text}"))
    } else if st.late {
        (Tone::Warning, "Atrasado", "Falta un respaldo programado".into(), last_text)
    } else {
        let s = good.expect("comprobado arriba");
        (Tone::Ok, "Todo en orden", format!("Respaldado {}", ago(st.now - s.epoch)),
            format!("{} · {}", when(s.epoch, st.offset, st.now), human_size(s.size + s.images_size)))
    };
    let used = st.total_mb.saturating_sub(st.free_mb);
    let backups: u64 = st.snapshots.iter().map(|s| s.size + s.images_size).sum();
    let protected = latest_complete.map(|s| s.name.as_str());
    View {
        tone,
        badge: badge.into(),
        title,
        detail,
        running: st.running.is_some(),
        progress: st.running.as_ref().map_or(0.0, |r| {
            if r.steps == 0 { 0.0 } else { (r.step as f32 - 0.5).max(0.0) / r.steps as f32 }
        }),
        progress_text: st.running.as_ref().map(|r| {
            let step = if r.steps > 1 { format!("Paso {} de {} · ", r.step, r.steps) } else { String::new() };
            let time = r.started.map(|s| format!(" · {}", span(st.now - s))).unwrap_or_default();
            format!("{step}{}{time}", r.text)
        }).unwrap_or_default(),
        next: if st.settings.paused { "En pausa".into() } else { when(st.next, st.offset, st.now) },
        next_in: if st.settings.paused { "Sin próximo respaldo".into() } else { format!("En {}", span(st.next - st.now)) },
        storage: if st.drive { format!("{} libres", human_size(st.free_mb * 1024 * 1024)) } else { "—".into() },
        storage_note: format!("Los respaldos ocupan {}", human_size(backups)),
        storage_used: if st.total_mb == 0 { 0.0 } else { used as f32 / st.total_mb as f32 },
        rows: st.snapshots.iter().map(|s| row(s, st, protected == Some(s.name.as_str()))).collect(),
        log: st.log.iter().rev().take(40).cloned().collect::<Vec<_>>().join("\n"),
    }
}

/// Resumen en una frase de lo que se va a guardar.
pub fn describe(s: &Settings) -> String {
    const FULL: [&str; 7] = ["lunes", "martes", "miércoles", "jueves", "viernes", "sábados", "domingos"];
    let time = format!("{:02}:{:02}", s.hour, s.minute);
    if s.paused {
        return "No se hará ningún respaldo automático. Podrás seguir haciéndolos a mano.".into();
    }
    let days = if s.keep_days == 1 { "del último día".to_string() } else { format!("de los últimos {} días", s.keep_days) };
    let keep = match s.keep_weeks {
        0 => format!("Se conservan los {days}."),
        1 => format!("Se conservan los {days} y uno de la última semana."),
        n => format!("Se conservan los {days} y uno por semana durante {n} semanas."),
    };
    if s.weekly {
        format!("Un respaldo todos los {} a las {time}. {keep}", FULL[(s.day.clamp(1, 7) - 1) as usize])
    } else {
        format!("Un respaldo cada día a las {time}. {keep}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use holos_server_core::status::{parse_status, LastResult, SAMPLE};

    fn sample() -> BackupStatus {
        parse_status(SAMPLE).unwrap()
    }

    #[test]
    fn diagnostico_de_conexion() {
        let d = diagnose(true, true, &Err("El servidor rechazó la clave SSH".into()));
        assert_eq!((d.steps[2].state, d.steps[3].state), (1, 2));
        assert_eq!(diagnose(false, false, &Err("x".into())).steps[0].state, 2);
        assert_eq!(diagnose(true, false, &Err("x".into())).steps[1].state, 2);
        assert_eq!(diagnose(true, true, &Err("No se pudo conectar al servidor.".into())).steps[2].state, 2);
        assert!(diagnose(true, true, &Err(OUTDATED_SERVER.into())).headline.contains("actualizar"));
        assert!(diagnose(true, true, &Ok("Tailscale".into())).steps.iter().all(|s| s.state == 1));
    }

    #[test]
    fn fechas() {
        // 2026-12-30 10:21 en Ecuador
        let (now, off) = (1_798_644_070, -5 * 3600);
        assert_eq!(when(1_798_358_400, off, now), "dom 27 dic · 03:00");
        assert_eq!(when(1_798_963_200, off, now), "dom 3 ene 2027 · 03:00");
        assert_eq!(when(now, off, now), "Hoy · 10:21");
        assert_eq!(when(now + 86_400, off, now), "Mañana · 10:21");
        assert_eq!(civil(11_016), (2000, 2, 29));
        assert_eq!(ago(10), "hace un momento");
        assert_eq!(ago(3 * 86_400), "hace 3 días");
    }

    #[test]
    fn al_dia_en_semanal() {
        let v = build_view(&sample());
        assert_eq!((v.tone, v.badge.as_str()), (Tone::Ok, "Todo en orden"));
        assert_eq!(v.title, "Respaldado hace 3 días");
        assert_eq!(v.next, "dom 3 ene 2027 · 03:00");
        assert_eq!(v.next_in, "En 3 días");
        assert!(v.rows[0].protected && v.rows.iter().filter(|r| r.protected).count() == 1);
        assert_eq!(v.rows[1].badge, "Incompleto");
        assert_eq!(v.rows[3].badge, "Dañado");
    }

    #[test]
    fn problemas_por_prioridad() {
        let title = |f: &dyn Fn(&mut BackupStatus)| {
            let mut s = sample();
            f(&mut s);
            build_view(&s).title
        };
        assert_eq!(title(&|s| { s.drive = false; s.settings.paused = true }), "Pendrive no disponible");
        assert_eq!(title(&|s| s.clock_ok = false), "Los respaldos automáticos no están activos");
        assert_eq!(title(&|s| s.snapshots.clear()), "No hay ningún respaldo correcto");
        assert_eq!(title(&|s| s.last = Some(LastResult { ok: false, finished: 0, detail: "x".into() })), "El último respaldo falló");
        assert_eq!(title(&|s| s.settings.paused = true), "Respaldos en pausa");
        assert_eq!(title(&|s| s.late = true), "Falta un respaldo programado");
    }

    #[test]
    fn frases_del_horario() {
        let mut s = sample().settings;
        assert_eq!(describe(&s), "Un respaldo todos los domingos a las 03:00. Se conservan los de los últimos 7 días y uno por semana durante 4 semanas.");
        s.weekly = false;
        s.keep_weeks = 0;
        assert_eq!(describe(&s), "Un respaldo cada día a las 03:00. Se conservan los de los últimos 7 días.");
        s.paused = true;
        assert!(describe(&s).contains("ningún respaldo"));
    }
}
