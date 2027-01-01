//! Lee `holos-medir.sh --informe` (líneas `CLAVE=valor`) y empareja, por servicio, la versión de partida con la
//! que está en marcha. Las claves desconocidas se ignoran, para que un servidor más nuevo no rompa la app.
use crate::control::safe_path;
use crate::ssh::Ssh;
use crate::status::parse_offset;
use anyhow::{bail, ensure, Context, Result};
use std::collections::HashMap;

pub const NOT_INSTALLED: &str = "El servidor no tiene instalada la medición";
pub const OUTDATED: &str = "El script de medición del servidor es anterior a esta versión de la app";
/// Compose deja en cada contenedor la carpeta desde la que se levantó: ahí está el instalador.
const PROJECT_DIR: &str = r#"docker inspect --format '{{index .Config.Labels "com.docker.compose.project.working_dir"}}' holos-api"#;
/// Muestras en reposo para tomar una versión como referencia. El servidor mide media hora al día (seis muestras,
/// una cada 5 minutos) y tras un arranque las primeras no cuentan.
pub const MIN_REST_SAMPLES: u32 = 4;

/// Cada cuánto mide el servidor: `Lite`, media hora al día; `Normal`, cada 5 minutos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Lite,
    Normal,
}

impl Mode {
    /// Como lo escribe el script.
    pub fn word(self) -> &'static str {
        match self {
            Mode::Lite => "lite",
            Mode::Normal => "normal",
        }
    }
}

/// Lo que se puede cambiar en el servidor desde la pestaña Mejoras.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Mode(Mode),
    Install,
    Uninstall,
}

/// Lo medido de una versión (una imagen) de un servicio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub service: String,
    pub id: String,
    /// Commit corto de la etiqueta, o el de la imagen si se compiló en el servidor.
    pub version: String,
    pub first: i64,
    pub last: i64,
    pub samples: u32,
    pub rest_samples: u32,
    /// Mediana de la memoria con el contenedor en reposo, en bytes.
    pub rest_memory: Option<u64>,
    pub peak_memory: u64,
    pub size: u64,
    pub compressed: Option<u64>,
    /// Lo que hubo que descargar al pasar de la versión anterior a esta.
    pub download: Option<u64>,
    pub restarts: u32,
    pub errors: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measurement {
    pub now: i64,
    /// Diferencia del servidor con UTC, en segundos.
    pub offset: i64,
    /// Cron está tomando muestras.
    pub clock_ok: bool,
    /// `None` si el script del servidor es anterior a los modos (medía como `Normal`).
    pub mode: Option<Mode>,
    /// Primera y última muestra; 0 si todavía no hay ninguna.
    pub since: i64,
    pub last: i64,
    pub images: Vec<Image>,
}

/// Las dos versiones que se comparan de un servicio; son la misma si no hubo pase desde que se mide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pair<'a> {
    pub base: &'a Image,
    pub current: &'a Image,
}

impl Pair<'_> {
    pub fn changed(&self) -> bool {
        self.base.id != self.current.id
    }
}

fn rank(service: &str) -> usize {
    ["api", "worker", "front", "postgres", "redis"].iter().position(|s| *s == service).unwrap_or(5)
}

impl Measurement {
    /// Un par por servicio. La referencia es la primera versión con reposo suficiente medido (o la primera,
    /// si ninguna la tiene); la actual, la que se vio más tarde.
    pub fn pairs(&self) -> Vec<Pair<'_>> {
        let mut names: Vec<&str> = self.images.iter().map(|i| i.service.as_str()).collect();
        names.sort_by_key(|n| (rank(n), *n));
        names.dedup();
        names
            .into_iter()
            .filter_map(|name| {
                let of = || self.images.iter().filter(move |i| i.service == name);
                let current = of().max_by_key(|i| i.last)?;
                let base = of()
                    .filter(|i| i.rest_samples >= MIN_REST_SAMPLES)
                    .min_by_key(|i| i.first)
                    .or_else(|| of().min_by_key(|i| i.first))?;
                Some(Pair { base, current })
            })
            .collect()
    }
}

fn parse_image(v: &str) -> Option<Image> {
    let f: Vec<&str> = v.split('|').collect();
    let [service, id, version, first, last, samples, rest, rest_memory, peak, size, compressed, download, restarts, errors] =
        f.as_slice()
    else {
        return None;
    };
    Some(Image {
        service: service.to_string(),
        id: id.to_string(),
        version: version.to_string(),
        first: first.parse().ok()?,
        last: last.parse().ok()?,
        samples: samples.parse().ok()?,
        rest_samples: rest.parse().ok()?,
        rest_memory: rest_memory.parse().ok(),
        peak_memory: peak.parse().ok()?,
        size: size.parse().ok()?,
        compressed: compressed.parse().ok(),
        download: download.parse().ok(),
        restarts: restarts.parse().ok()?,
        errors: errors.parse().ok()?,
    })
}

pub fn parse_report(text: &str) -> Result<Measurement> {
    let mut map: HashMap<&str, &str> = HashMap::new();
    let mut images = Vec::new();
    for line in text.lines() {
        match line.split_once('=') {
            Some(("IMAGEN", v)) => images.extend(parse_image(v)),
            Some((k, v)) => {
                map.insert(k, v);
            }
            None => {}
        }
    }
    if !map.contains_key("PROTOCOLO") {
        bail!(OUTDATED);
    }
    let num = |k: &str| {
        map.get(k).and_then(|v| v.parse::<i64>().ok()).with_context(|| format!("El servidor no informó {k}"))
    };
    Ok(Measurement {
        now: num("AHORA")?,
        offset: map.get("ZONA").and_then(|z| parse_offset(z)).unwrap_or(0),
        clock_ok: map.get("RELOJ") == Some(&"si"),
        mode: map.get("MODO").and_then(|v| [Mode::Lite, Mode::Normal].into_iter().find(|m| m.word() == *v)),
        since: num("DESDE")?,
        last: num("ULTIMA")?,
        images,
    })
}

/// Ruta del script según la tarea de cron.
pub fn find_script(cron: &str) -> Option<String> {
    cron.split_whitespace().find(|t| t.ends_with("/holos-medir.sh") && safe_path(t)).map(str::to_string)
}

async fn installed_script(ssh: &Ssh) -> Result<String> {
    let cron = ssh.run_sudo("cat /etc/cron.d/holos-medicion").await?;
    let Some(script) = find_script(&cron.stdout) else { bail!(NOT_INSTALLED) };
    Ok(script)
}

fn install_command(project_dir: &str) -> Result<String> {
    let dir = project_dir.trim();
    ensure!(safe_path(dir), "No se encontró la carpeta de HolosCoreOps en el servidor. ¿Está en marcha la API?");
    Ok(format!("bash {dir}/scripts/medicion/instalar.sh"))
}

/// Quita la tarea y el script; lo ya medido (`/var/lib/holos-medicion`) se conserva.
fn uninstall_command(script: &str) -> String {
    format!("rm -f /etc/cron.d/holos-medicion /etc/logrotate.d/holos-medicion {script}")
}

pub async fn apply(ssh: &Ssh, change: Change) -> Result<()> {
    let (command, what) = match change {
        Change::Mode(mode) => (format!("{} --modo {}", installed_script(ssh).await?, mode.word()), "cambiar el modo"),
        Change::Install => (install_command(&ssh.run_sudo(PROJECT_DIR).await?.stdout)?, "instalar la medición"),
        Change::Uninstall => (uninstall_command(&installed_script(ssh).await?), "quitar la medición"),
    };
    let out = ssh.run_sudo(&command).await?;
    if out.exit_code != Some(0) {
        bail!("El servidor no pudo {what}: {}", out.stderr.lines().last().unwrap_or("").trim());
    }
    Ok(())
}

pub async fn read_measurement(ssh: &Ssh) -> Result<Measurement> {
    let script = installed_script(ssh).await?;
    parse_report(&ssh.run_sudo(&format!("{script} --informe")).await?.stdout)
}

/// Ejemplo con el formato de `--informe` (cifras inventadas), para las pruebas y las capturas de la app:
/// la API y el Worker cambiaron de versión hace dos días; PostgreSQL no.
pub const SAMPLE: &str = "PROTOCOLO=1\nMODO=lite\nAHORA=1798644070\nZONA=-0500\nDESDE=1798212070\nULTIMA=1798643900\nRELOJ=si\n\
IMAGEN=api|aaaaaaaaaaaa|3ba22fa|1798212070|1798470000|860|790|311427072|556793856|731000000|262000000||0|3\n\
IMAGEN=api|bbbbbbbbbbbb|b59b110|1798470300|1798643900|578|540|251658240|503316480|459000000|171000000|12700000|0|0\n\
IMAGEN=worker|cccccccccccc|3ba22fa|1798212070|1798470000|860|845|146800640|209715200|587000000|205000000||1|2\n\
IMAGEN=worker|dddddddddddd|b59b110|1798470300|1798643900|578|570|132120576|188743680|396000000|139000000|9400000|0|0\n\
IMAGEN=postgres|eeeeeeeeeeee|15-alpine|1798212070|1798643900|1438|1300|94371840|157286400|392000000|108000000||0|0\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_el_informe_y_empareja() {
        let m = parse_report(SAMPLE).unwrap();
        assert_eq!((m.offset, m.clock_ok, m.images.len()), (-5 * 3600, true, 5));
        assert_eq!(m.mode, Some(Mode::Lite));
        let pairs = m.pairs();
        let seen: Vec<(&str, &str, &str, bool)> =
            pairs.iter().map(|p| (p.current.service.as_str(), p.base.version.as_str(), p.current.version.as_str(), p.changed())).collect();
        assert_eq!(seen, [("api", "3ba22fa", "b59b110", true), ("worker", "3ba22fa", "b59b110", true), ("postgres", "15-alpine", "15-alpine", false)]);
        assert_eq!(pairs[0].base.download, None);
        assert_eq!(pairs[0].current.download, Some(12_700_000));
    }

    #[test]
    fn la_referencia_necesita_una_hora_de_reposo() {
        // Una versión que estuvo diez minutos no sirve para comparar: se usa la siguiente.
        let text = "PROTOCOLO=1\nAHORA=100\nDESDE=1\nULTIMA=90\n\
IMAGEN=api|a|corta|1|10|2|0||5|1|||0|0\n\
IMAGEN=api|b|partida|11|50|40|30|100|200|1|||0|0\n\
IMAGEN=api|c|nueva|51|90|40|30|80|200|1|||0|0\n";
        let m = parse_report(text).unwrap();
        assert_eq!(m.images[0].rest_memory, None);
        assert_eq!((m.pairs()[0].base.version.as_str(), m.pairs()[0].current.version.as_str()), ("partida", "nueva"));
        // Sin ninguna con reposo suficiente, la primera.
        let short = text.replace("|30|", "|3|");
        assert_eq!(parse_report(&short).unwrap().pairs()[0].base.version, "corta");
    }

    #[test]
    fn sin_muestras_y_servidor_anterior() {
        let m = parse_report("PROTOCOLO=1\nAHORA=100\nDESDE=0\nULTIMA=0\nRELOJ=no\n").unwrap();
        assert!(m.images.is_empty() && !m.clock_ok && m.pairs().is_empty() && m.mode.is_none());
        assert!(parse_report("Uso: holos-medir.sh").unwrap_err().to_string().contains(OUTDATED));
    }

    #[test]
    fn instalar_y_quitar() {
        assert_eq!(install_command("/home/u/HolosCoreOps\n").unwrap(), "bash /home/u/HolosCoreOps/scripts/medicion/instalar.sh");
        // Sin contenedor, Docker no responde nada; una ruta rara no se ejecuta.
        assert!(install_command("").is_err());
        assert!(install_command("/home/u;reboot").is_err());
        let remove = uninstall_command("/home/u/h/holos-medir.sh");
        assert!(remove.ends_with(" /home/u/h/holos-medir.sh") && !remove.contains("/var/lib"));
    }

    #[test]
    fn ruta_del_script() {
        let cron = "SHELL=/bin/bash\n*/5 * * * * root flock -n /run/holos-medicion.lock /home/u/h/holos-medir.sh --muestrear >> /l 2>&1\n";
        assert_eq!(find_script(cron).as_deref(), Some("/home/u/h/holos-medir.sh"));
        assert_eq!(find_script("* * * * * root /a;b/holos-medir.sh"), None);
        assert_eq!(find_script(""), None);
    }
}
