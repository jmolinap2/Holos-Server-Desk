//! Acciones sobre los respaldos del servidor: respaldar ahora, pausar/reanudar y cambiar la hora.
//! Los comandos se construyen aquí, con valores validados, para poder probarlos sin red.
use crate::ssh::Ssh;
use anyhow::{bail, Result};

pub const CRON_FILE: &str = "/etc/cron.d/holos-respaldo";
pub const LOG_FILE: &str = "/var/log/holos-respaldo.log";
/// Marca que se antepone a las líneas del cron mientras los respaldos están pausados.
pub const PAUSE_MARK: &str = "#PAUSA# ";

/// Solo caracteres de una ruta normal: la ruta sale de un archivo del servidor y se pone en un comando.
pub fn safe_path(path: &str) -> bool {
    !path.is_empty() && path.starts_with('/') && path.chars().all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c))
}

/// Comando que lanza un respaldo en segundo plano (el script ya trae su propio candado contra duplicados).
pub fn run_now_command(script: &str) -> Result<String> {
    if !safe_path(script) {
        bail!("La ruta del script del servidor no es válida.");
    }
    Ok(format!("sh -c 'setsid nohup {script} >> {LOG_FILE} 2>&1 < /dev/null &'"))
}

/// Pausa: antepone la marca a las líneas de tarea (las que empiezan por número o `*`).
pub fn pause_command() -> String {
    format!("sed -i -E 's/^([0-9*])/{PAUSE_MARK}\\1/' {CRON_FILE}")
}

pub fn resume_command() -> String {
    format!("sed -i 's/^{PAUSE_MARK}//' {CRON_FILE}")
}

/// Cambia la hora del respaldo diario (no toca al vigilante ni el estado de pausa).
pub fn set_time_command(hour: u32, minute: u32) -> Result<String> {
    if hour > 23 || minute > 59 {
        bail!("Hora no válida (00:00 a 23:59).");
    }
    Ok(format!(
        "sed -i -E '/holos-respaldo\\.sh >>/ s/^(({PAUSE_MARK})?)[0-9]+ [0-9]+ /\\1{minute} {hour} /' {CRON_FILE}"
    ))
}

/// «3:05», «03:05» → (3, 5).
pub fn parse_time(text: &str) -> Result<(u32, u32)> {
    let bad = || anyhow::anyhow!("Escribe la hora como HH:MM, por ejemplo 03:00.");
    let (h, m) = text.trim().split_once(':').ok_or_else(bad)?;
    let (h, m): (u32, u32) = (h.trim().parse().map_err(|_| bad())?, m.trim().parse().map_err(|_| bad())?);
    if h > 23 || m > 59 {
        return Err(bad());
    }
    Ok((h, m))
}

async fn sudo_ok(ssh: &Ssh, cmd: &str) -> Result<()> {
    let out = ssh.run_sudo(cmd).await?;
    if out.exit_code != Some(0) {
        bail!("El servidor no pudo ejecutar la acción (código {:?}).", out.exit_code);
    }
    Ok(())
}

pub async fn run_now(ssh: &Ssh, script: &str) -> Result<()> {
    sudo_ok(ssh, &run_now_command(script)?).await
}

pub async fn set_paused(ssh: &Ssh, paused: bool) -> Result<()> {
    // Se quita primero la marca para no duplicarla si se pausa dos veces.
    sudo_ok(ssh, &resume_command()).await?;
    if paused {
        sudo_ok(ssh, &pause_command()).await?;
    }
    Ok(())
}

pub async fn set_time(ssh: &Ssh, hour: u32, minute: u32) -> Result<()> {
    sudo_ok(ssh, &set_time_command(hour, minute)?).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hora_valida_e_invalida() {
        assert_eq!(parse_time("3:05").unwrap(), (3, 5));
        assert_eq!(parse_time(" 23:59 ").unwrap(), (23, 59));
        assert!(parse_time("24:00").is_err());
        assert!(parse_time("03:60").is_err());
        assert!(parse_time("0300").is_err());
        assert!(parse_time("a:b").is_err());
    }

    #[test]
    fn comandos_de_cron() {
        assert!(set_time_command(2, 30).unwrap().contains("30 2 "));
        assert!(set_time_command(24, 0).is_err());
        assert!(pause_command().contains("#PAUSA# "));
        assert!(resume_command().contains("s/^#PAUSA# //"));
    }

    #[test]
    fn rutas_seguras() {
        assert!(run_now_command("/home/usuario/holos-home/holos-respaldo.sh").is_ok());
        assert!(run_now_command("/tmp/x; rm -rf /").is_err());
        assert!(run_now_command("relativa.sh").is_err());
    }
}
