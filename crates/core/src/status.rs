//! Lee `holos-respaldo.sh --estado`: líneas `CLAVE=valor`. Las claves desconocidas se ignoran, para que un
//! servidor más nuevo no rompa la app.
use crate::control::safe_path;
use crate::ssh::Ssh;
use anyhow::{bail, Context, Result};
use std::collections::HashMap;

/// Texto que identifica el error «el servidor tiene un script anterior a esta app».
pub const OUTDATED_SERVER: &str = "El script de respaldos del servidor es anterior a esta versión de la app";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Images {
    Weekly,
    Always,
    Never,
}

/// Lo que se puede cambiar desde la app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub weekly: bool,
    /// 1 = lunes … 7 = domingo (solo cuenta si es semanal).
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub paused: bool,
    pub images: Images,
    pub keep_days: u8,
    pub keep_weeks: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    pub step: u32,
    pub steps: u32,
    pub text: String,
    pub started: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastResult {
    pub ok: bool,
    pub finished: i64,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Check {
    pub ok: bool,
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// `AAAA-MM-DD_HHMM`: identifica el respaldo en las órdenes.
    pub name: String,
    pub epoch: i64,
    pub size: u64,
    pub images_size: u64,
    /// Terminó de escribirse (existe su huella).
    pub complete: bool,
    /// Última comprobación de la huella, si se hizo.
    pub check: Option<Check>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupStatus {
    pub now: i64,
    /// Diferencia del servidor con UTC, en segundos.
    pub offset: i64,
    pub settings: Settings,
    pub next: i64,
    /// Cron está llamando al script.
    pub clock_ok: bool,
    pub running: Option<Running>,
    pub last: Option<LastResult>,
    pub drive: bool,
    pub total_mb: u64,
    pub free_mb: u64,
    pub late: bool,
    /// Del más nuevo al más viejo.
    pub snapshots: Vec<Snapshot>,
    pub log: Vec<String>,
}

pub(crate) fn parse_offset(z: &str) -> Option<i64> {
    let (sign, digits) = if let Some(d) = z.strip_prefix('-') { (-1, d) } else { (1, z.strip_prefix('+')?) };
    let n: i64 = digits.parse().ok()?;
    Some(sign * (n / 100 * 3600 + n % 100 * 60))
}

fn parse_snapshot(v: &str) -> Option<Snapshot> {
    let f: Vec<&str> = v.split('|').collect();
    let [name, epoch, size, images, complete, check] = f.as_slice() else { return None };
    Some(Snapshot {
        name: name.to_string(),
        epoch: epoch.parse().ok()?,
        size: size.parse().ok()?,
        images_size: images.parse().ok()?,
        complete: *complete == "si",
        check: check.split_once(':').and_then(|(r, at)| Some(Check { ok: r == "ok", at: at.parse().ok()? })),
    })
}

pub fn parse_status(text: &str) -> Result<BackupStatus> {
    let mut map: HashMap<&str, &str> = HashMap::new();
    let (mut snapshots, mut log) = (Vec::new(), Vec::new());
    for line in text.lines() {
        match line.split_once('=') {
            Some(("SNAPSHOT", v)) => snapshots.extend(parse_snapshot(v)),
            Some(("LOG", v)) => log.push(v.to_string()),
            Some((k, v)) => {
                map.insert(k, v);
            }
            None => {}
        }
    }
    if !map.contains_key("PROTOCOLO") {
        bail!(OUTDATED_SERVER);
    }
    let get = |k: &str| map.get(k).copied().with_context(|| format!("El servidor no informó {k}"));
    let yes = |k: &str| map.get(k) == Some(&"si");
    let num = |k: &str| map.get(k).and_then(|v| v.parse::<i64>().ok());
    let (hour, minute) = get("HORA")?.split_once(':').context("Hora no válida en el servidor")?;
    snapshots.sort_by(|a, b| b.name.cmp(&a.name));
    Ok(BackupStatus {
        now: get("AHORA")?.parse()?,
        offset: map.get("ZONA").and_then(|z| parse_offset(z)).unwrap_or(0),
        settings: Settings {
            weekly: get("FRECUENCIA")? == "semanal",
            day: get("DIA")?.parse()?,
            hour: hour.parse()?,
            minute: minute.parse()?,
            paused: yes("PAUSADO"),
            images: match get("IMAGENES")? {
                "siempre" => Images::Always,
                "nunca" => Images::Never,
                _ => Images::Weekly,
            },
            keep_days: get("CONSERVAR_DIAS")?.parse()?,
            keep_weeks: get("CONSERVAR_SEMANAS")?.parse()?,
        },
        next: get("PROXIMO")?.parse()?,
        clock_ok: yes("RELOJ"),
        running: yes("EN_CURSO").then(|| Running {
            step: num("PASO").unwrap_or(0) as u32,
            steps: num("PASOS").unwrap_or(0) as u32,
            text: map.get("PASO_TEXTO").unwrap_or(&"Preparando").to_string(),
            started: num("INICIO"),
        }),
        last: map.get("RESULTADO").map(|r| LastResult {
            ok: *r == "ok",
            finished: num("FIN").unwrap_or(0),
            detail: map.get("DETALLE").unwrap_or(&"").to_string(),
        }),
        drive: yes("PENDRIVE"),
        total_mb: num("TOTAL_MB").unwrap_or(0) as u64,
        free_mb: num("LIBRE_MB").unwrap_or(0) as u64,
        late: yes("ATRASADO"),
        snapshots,
        log,
    })
}

/// Ruta del script según las tareas de cron.
pub fn find_script(cron: &str) -> Option<String> {
    cron.split_whitespace().find(|t| t.ends_with("/holos-respaldo.sh") && safe_path(t)).map(str::to_string)
}

pub async fn script_path(ssh: &Ssh) -> Result<String> {
    let cron = ssh.run_sudo("cat /etc/cron.d/holos-respaldo").await?;
    find_script(&cron.stdout).context("El servidor no tiene instalados los respaldos de Holos")
}

pub async fn read_status(ssh: &Ssh) -> Result<BackupStatus> {
    let script = script_path(ssh).await?;
    parse_status(&ssh.run_sudo(&format!("{script} --estado")).await?.stdout)
}

/// Salida real de `--estado`, para las pruebas y las capturas de la app.
pub const SAMPLE: &str = "PROTOCOLO=1\nAHORA=1798644070\nFRECUENCIA=semanal\nDIA=7\nHORA=03:00\nPAUSADO=no\nIMAGENES=semanal\n\
CONSERVAR_DIAS=7\nCONSERVAR_SEMANAS=4\nPROXIMO=1798963200\nZONA=-0500\nRELOJ=si\nEN_CURSO=no\nRESULTADO=ok\nFIN=1798358796\n\
DETALLE=1518 MB en 395 s\nTOTAL_MB=240000\nLIBRE_MB=235408\n\
SNAPSHOT=2026-12-25_0300|1798185600|392167424|0|si|\n\
SNAPSHOT=2026-12-26_0300|1798272000|392167424|0|no|\n\
SNAPSHOT=2026-12-20_0300|1797753600|383778816|874512384|si|mal:1798400000\n\
SNAPSHOT=2026-12-27_0300|1798358400|392167424|1199570944|si|ok:1798400000\n\
PENDRIVE=si\nATRASADO=no\nLOG=2026-12-27 03:06:36 Listo: 2026-12-27_0300, 1518 MB, 395 s, 235408 MB libres.\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_el_estado() {
        let s = parse_status(SAMPLE).unwrap();
        assert_eq!(s.offset, -5 * 3600);
        assert!(s.settings.weekly && s.settings.day == 7 && s.settings.hour == 3 && !s.settings.paused);
        assert!(s.running.is_none() && s.clock_ok && s.drive && !s.late);
        assert_eq!(s.snapshots[0].name, "2026-12-27_0300");
        assert_eq!(s.snapshots[0].check, Some(Check { ok: true, at: 1_798_400_000 }));
        assert!(!s.snapshots[1].complete);
        assert!(!s.snapshots[3].check.unwrap().ok);
        assert_eq!(s.log.len(), 1);
    }

    #[test]
    fn respaldo_en_curso() {
        let s = parse_status(&SAMPLE.replace("EN_CURSO=no", "EN_CURSO=si\nPASO=2\nPASOS=6\nPASO_TEXTO=Redis\nINICIO=5")).unwrap();
        assert_eq!(s.running, Some(Running { step: 2, steps: 6, text: "Redis".into(), started: Some(5) }));
    }

    #[test]
    fn servidor_anterior_o_incompleto() {
        assert!(parse_status("Opción desconocida").unwrap_err().to_string().contains(OUTDATED_SERVER));
        assert!(parse_status("PROTOCOLO=1\nAHORA=1\n").is_err());
    }

    #[test]
    fn ruta_del_script() {
        let cron = "SHELL=/bin/bash\n*/5 * * * * root /home/u/h/holos-respaldo.sh --programado >> /l 2>&1\n";
        assert_eq!(find_script(cron).as_deref(), Some("/home/u/h/holos-respaldo.sh"));
        assert_eq!(find_script("* * * * * root /a;b/holos-respaldo.sh"), None);
    }
}
