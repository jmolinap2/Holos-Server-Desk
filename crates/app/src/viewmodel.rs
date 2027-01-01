//! Traduce el estado del servidor a textos para la pantalla. Sin dependencias de Slint: se prueba aparte.
use holos_server_core::status::{BackupStatus, Images, Settings, Snapshot, OUTDATED_SERVER};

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
    /// 0 = ninguna, 1 = copiar la clave del dispositivo, 2 = abrir los ajustes de conexión.
    pub action: i32,
}

fn step(label: &str, state: i32, note: &str) -> Step {
    Step { label: label.into(), state, note: note.into() }
}

const FINGERPRINT_COMMAND: &str = "ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub";

fn seen_fingerprint(message: &str) -> Option<&str> {
    let start = message.find("(SHA256:")? + 1;
    message[start..].split(')').next()
}

/// Acepta la huella sola o la línea completa de `ssh-keygen -lf` («256 SHA256:… usuario (ED25519)»).
pub fn clean_fingerprint(text: &str) -> Option<String> {
    let token = text.split_whitespace().find(|t| t.starts_with("SHA256:"))?.trim_end_matches('=');
    let hash = &token["SHA256:".len()..];
    let ok = hash.len() == 43 && hash.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/');
    ok.then(|| token.to_string())
}

/// El fallo es de conexión (no una orden que el servidor rechazó).
pub fn is_connection_error(message: &str) -> bool {
    ["No se pudo conectar", "rechazó la clave", "Huella"].iter().any(|t| message.contains(t))
}

/// Explica en llano en qué paso está la conexión y qué hacer. `outcome`: Ok(ruta) o Err(mensaje).
pub fn diagnose(configured: bool, has_key: bool, outcome: &Result<String, String>) -> Diagnosis {
    const L: [&str; 5] = [
        "Servidor configurado",
        "Clave de este dispositivo",
        "Conexión con el servidor",
        "Dispositivo autorizado en el servidor",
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
            headline: "Falta la clave de este dispositivo".into(),
            help: "En Ajustes toca «Generar clave».".into(),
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
            steps: mk([1, 1, 1, 2, 0], ["", "", "El servidor respondió", "El servidor no conoce la clave de este dispositivo", ""]),
            headline: "Falta autorizar este dispositivo".into(),
            help: "El servidor responde, pero no conoce la clave de este dispositivo. Se autoriza una sola vez: copia la clave y agrégala a ~/.ssh/authorized_keys del usuario en el servidor. Después toca actualizar.".into(),
            action: 1,
        },
        Err(msg) if msg.contains("Huella") => Diagnosis {
            steps: mk([1, 1, 2, 0, 0], ["", "", "La huella del servidor no coincide", "", ""]),
            headline: "La huella del servidor no coincide".into(),
            help: format!(
                "{}Compárala con la que muestra el propio servidor: {FINGERPRINT_COMMAND}. Si coincide, escríbela en Ajustes; si no, no sigas: podría no ser tu servidor.",
                seen_fingerprint(msg).map(|f| format!("El servidor presentó {f}. ")).unwrap_or_default()
            ),
            action: 2,
        },
        Err(msg) if msg.contains("No se pudo conectar") || msg.contains("sin respuesta") => Diagnosis {
            steps: mk([1, 1, 2, 0, 0], ["", "", "No responde por Tailscale ni por el Wi-Fi de casa", "", ""]),
            headline: "No se alcanza el servidor".into(),
            help: "Comprueba que la laptop servidor esté encendida. Comprueba que Tailscale esté activo en este dispositivo y en la laptop, y que la IP 100.x.x.x de Ajustes sea la correcta.".into(),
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
    pub history: String,
    /// Tamaño previsto de un respaldo a mano, sin y con imágenes, y si cabe.
    pub estimate: [String; 2],
    pub fits: [bool; 2],
    pub log: String,
}

/// Espacio libre que exige el script del servidor (MB): sin imágenes y con ellas.
const MIN_FREE_MB: [u64; 2] = [2048, 8192];

/// Partes que el respaldo no pudo incluir («1518 MB en 395 s. Faltan: claves-api»), en palabras.
fn missing_parts(detail: &str) -> Option<String> {
    let parts: Vec<&str> = detail.split_once("Faltan:")?.1.split_whitespace().collect();
    let name = |p: &str| match p {
        "claves-api" => "las claves de cifrado del API".to_string(),
        "claves-worker" => "las claves de cifrado del worker".into(),
        "sistema-debian" => "la configuración de Debian".into(),
        "windows-wslconfig" => "la configuración de WSL".into(),
        "windows-tareas" => "las tareas programadas de Windows".into(),
        "windows-energia" => "el plan de energía de Windows".into(),
        "windows-powershell" => "la configuración de Windows".into(),
        other => other.into(),
    };
    (!parts.is_empty()).then(|| parts.into_iter().map(name).collect::<Vec<_>>().join(", "))
}

fn estimate(st: &BackupStatus, images: bool) -> (String, bool) {
    let need = MIN_FREE_MB[images as usize];
    if st.total_mb > 0 && st.free_mb < need {
        return (format!("No cabe: hacen falta {} libres y quedan {}.", human_size(need << 20), human_size(st.free_mb << 20)), false);
    }
    let like = st.snapshots.iter().find(|s| s.complete && (!images || s.images_size > 0));
    let size = like.map(|s| s.size + if images { s.images_size } else { 0 });
    (size.map(|b| format!("Ocupará unos {}.", human_size(b))).unwrap_or_default(), true)
}

fn history_summary(st: &BackupStatus) -> String {
    let total = st.snapshots.len();
    let bytes: u64 = st.snapshots.iter().map(|s| s.size + s.images_size).sum();
    let damaged = st.snapshots.iter().filter(|s| s.check.is_some_and(|c| !c.ok)).count();
    let partial = st.snapshots.iter().filter(|s| !s.complete).count();
    let count = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let mut parts = vec![count(total, "respaldo", "respaldos"), human_size(bytes)];
    if damaged > 0 {
        parts.push(count(damaged, "dañado", "dañados"));
    }
    if partial > 0 {
        parts.push(count(partial, "incompleto", "incompletos"));
    }
    parts.join(" · ")
}

/// Qué terminó entre dos lecturas del estado: (mensaje, es un error).
pub fn finished(before: &BackupStatus, after: &BackupStatus) -> Option<(String, bool)> {
    if let Some(l) = after.last.as_ref().filter(|l| before.last.as_ref().map(|b| b.finished) != Some(l.finished)) {
        return Some(if l.ok { (format!("Respaldo terminado: {}.", l.detail), false) } else { (format!("El respaldo no terminó. {}.", l.detail), true) });
    }
    after.snapshots.iter().find_map(|s| {
        let check = s.check?;
        let old = before.snapshots.iter().find(|b| b.name == s.name).and_then(|b| b.check);
        if old == Some(check) {
            return None;
        }
        let date = when(s.epoch, after.offset, after.now);
        Some(if check.ok { (format!("{date}: el archivo está íntegro."), false) } else { (format!("{date}: el archivo está dañado."), true) })
    })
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

pub(crate) fn span(seconds: i64) -> String {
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
    } else if latest_complete.is_some_and(|s| !is_good(s)) {
        (Tone::Danger, "Requiere atención", "El respaldo más reciente está dañado".into(), format!("Haz uno nuevo ahora. {last_text}"))
    } else if st.settings.paused {
        (Tone::Warning, "Pausado", "Respaldos en pausa".into(),
            format!("No se hará ninguno automático hasta que los reanudes. {last_text}"))
    } else if st.late {
        (Tone::Warning, "Atrasado", "Falta un respaldo programado".into(), last_text)
    } else if let Some(parts) = st.last.as_ref().and_then(|l| missing_parts(&l.detail)) {
        (Tone::Warning, "Con avisos", "El último respaldo no incluyó todo".into(), format!("Faltó: {parts}. {last_text}"))
    } else if st.total_mb > 0 && st.free_mb < MIN_FREE_MB[(st.settings.images != Images::Never) as usize] {
        (Tone::Warning, "Poco espacio", "El pendrive se está llenando".into(),
            format!("Quedan {} libres y el próximo respaldo podría no caber. Elimina alguno viejo o conserva menos.", human_size(st.free_mb << 20)))
    } else {
        let s = good.expect("comprobado arriba");
        (Tone::Ok, "Todo en orden", format!("Respaldado {}", ago(st.now - s.epoch)),
            format!("{} · {}", when(s.epoch, st.offset, st.now), human_size(s.size + s.images_size)))
    };
    let used = st.total_mb.saturating_sub(st.free_mb);
    let backups: u64 = st.snapshots.iter().map(|s| s.size + s.images_size).sum();
    let ((plain, plain_fits), (full, full_fits)) = (estimate(st, false), estimate(st, true));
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
        history: history_summary(st),
        estimate: [plain, full],
        fits: [plain_fits, full_fits],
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
    fn avisos_que_no_son_fallos() {
        let mut s = sample();
        s.last = Some(LastResult { ok: true, finished: 0, detail: "9 MB en 3 s. Faltan: claves-api otra".into() });
        let v = build_view(&s);
        assert_eq!((v.tone, v.badge.as_str()), (Tone::Warning, "Con avisos"));
        assert!(v.detail.starts_with("Faltó: las claves de cifrado del API, otra."));

        let mut s = sample();
        s.free_mb = 5000;
        let v = build_view(&s);
        assert_eq!((v.badge.as_str(), v.fits), ("Poco espacio", [true, false]));
        s.settings.images = Images::Never;
        assert_eq!(build_view(&s).tone, Tone::Ok);

        let mut s = sample();
        s.snapshots[0].check.as_mut().unwrap().ok = false;
        assert_eq!(build_view(&s).title, "El respaldo más reciente está dañado");
    }

    #[test]
    fn resumen_y_estimacion() {
        let v = build_view(&sample());
        assert_eq!(v.history, "4 respaldos · 3,4 GB · 1 dañado · 1 incompleto");
        assert_eq!(v.estimate, ["Ocupará unos 374 MB.", "Ocupará unos 1,5 GB."]);
    }

    #[test]
    fn avisa_al_terminar() {
        let before = sample();
        assert_eq!(finished(&before, &before), None);
        let mut after = sample();
        after.last = Some(LastResult { ok: false, finished: 9, detail: "Sin espacio".into() });
        assert_eq!(finished(&before, &after), Some(("El respaldo no terminó. Sin espacio.".into(), true)));
        let mut after = sample();
        after.snapshots[2].check = Some(holos_server_core::status::Check { ok: true, at: 9 });
        assert_eq!(finished(&before, &after), Some(("vie 25 dic · 03:00: el archivo está íntegro.".into(), false)));
    }

    #[test]
    fn huellas() {
        let fp = format!("SHA256:{}", "aB3+/".repeat(9)[..43].to_string());
        assert_eq!(clean_fingerprint(&format!(" 256 {fp} root@x (ED25519)\n")), Some(fp.clone()));
        assert_eq!(clean_fingerprint("SHA256:corta"), None);
        assert_eq!(clean_fingerprint(""), None);
        let d = diagnose(true, true, &Err(format!("Huella del servidor no confirmada ({fp}). Si es la tuya")));
        assert!(d.help.starts_with(&format!("El servidor presentó {fp}. ")));
        assert!(is_connection_error("El servidor rechazó la clave SSH") && !is_connection_error("Hay una operación en curso."));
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
