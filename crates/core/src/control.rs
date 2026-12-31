//! Órdenes sobre los respaldos. Los argumentos se construyen aquí a partir de tipos y valores validados
//! (nunca de texto libre), y el script del servidor los vuelve a validar.
use crate::ssh::Ssh;
use crate::status::{script_path, Images, Settings};
use anyhow::{bail, ensure, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Respaldar ahora, con o sin imágenes de Docker.
    Backup { images: bool },
    Configure(Settings),
    SetPaused(bool),
    /// Comprobar la huella de un respaldo (en segundo plano).
    Verify(String),
    Delete(String),
}

/// Solo caracteres de una ruta normal: la ruta sale de un archivo del servidor y se pone en un comando.
pub fn safe_path(path: &str) -> bool {
    path.starts_with('/') && path.chars().all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c))
}

/// `AAAA-MM-DD_HHMM`.
fn check_name(name: &str) -> Result<&str> {
    let ok = name.len() == 15
        && name.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            10 => b == b'_',
            _ => b.is_ascii_digit(),
        });
    ensure!(ok, "Nombre de respaldo no válido.");
    Ok(name)
}

/// Orden que prueba un respaldo en el servidor sin tocar nada (se ejecuta allí, desde la carpeta de HolosCoreOps).
pub fn restore_test_command(name: &str) -> Result<String> {
    Ok(format!("sudo bash scripts/respaldos/holos-restaurar.sh --prueba /mnt/d/HOLOS-RESPALDOS/{}.holosbackup.tar", check_name(name)?))
}

impl Action {
    pub fn arguments(&self) -> Result<String> {
        Ok(match self {
            Action::Backup { images } => format!("--lanzar {}", if *images { "con-imagenes" } else { "sin-imagenes" }),
            Action::SetPaused(p) => format!("--configurar PAUSADO={}", if *p { "si" } else { "no" }),
            Action::Verify(name) => format!("--lanzar verificar {}", check_name(name)?),
            Action::Delete(name) => format!("--eliminar {}", check_name(name)?),
            Action::Configure(s) => {
                ensure!((1..=7).contains(&s.day), "Día no válido.");
                ensure!(s.hour < 24 && s.minute < 60, "Hora no válida.");
                ensure!((1..=99).contains(&s.keep_days) && s.keep_weeks <= 99, "Conservación no válida.");
                format!(
                    "--configurar FRECUENCIA={} DIA={} HORA={:02}:{:02} PAUSADO={} IMAGENES={} CONSERVAR_DIAS={} CONSERVAR_SEMANAS={}",
                    if s.weekly { "semanal" } else { "diario" },
                    s.day,
                    s.hour,
                    s.minute,
                    if s.paused { "si" } else { "no" },
                    match s.images {
                        Images::Weekly => "semanal",
                        Images::Always => "siempre",
                        Images::Never => "nunca",
                    },
                    s.keep_days,
                    s.keep_weeks
                )
            }
        })
    }
}

pub async fn execute(ssh: &Ssh, action: &Action) -> Result<()> {
    let args = action.arguments()?;
    let script = script_path(ssh).await?;
    let out = ssh.run_sudo(&format!("{script} {args}")).await?;
    if out.exit_code != Some(0) {
        let reason = out.stderr.lines().last().unwrap_or("").trim();
        bail!("{}", if reason.is_empty() { "El servidor no pudo ejecutar la acción." } else { reason });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argumentos() {
        let mut s = Settings { weekly: true, day: 7, hour: 3, minute: 5, paused: false, images: Images::Weekly, keep_days: 7, keep_weeks: 4 };
        assert_eq!(
            Action::Configure(s.clone()).arguments().unwrap(),
            "--configurar FRECUENCIA=semanal DIA=7 HORA=03:05 PAUSADO=no IMAGENES=semanal CONSERVAR_DIAS=7 CONSERVAR_SEMANAS=4"
        );
        s.hour = 24;
        assert!(Action::Configure(s).arguments().is_err());
        assert_eq!(Action::Backup { images: true }.arguments().unwrap(), "--lanzar con-imagenes");
        assert_eq!(Action::Delete("2026-12-27_0300".into()).arguments().unwrap(), "--eliminar 2026-12-27_0300");
    }

    #[test]
    fn rechaza_inyecciones() {
        for bad in ["2026-12-27_0300;id", "../../etc/passwd", "", "2026-12-27_03 0", "$(id)"] {
            assert!(Action::Delete(bad.into()).arguments().is_err());
            assert!(Action::Verify(bad.into()).arguments().is_err());
            assert!(restore_test_command(bad).is_err());
        }
        assert!(!safe_path("/tmp/x; rm"));
        assert!(!safe_path("relativa.sh"));
    }
}
