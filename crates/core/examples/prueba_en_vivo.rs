//! Prueba las órdenes contra el servidor real: cambia la hora y la restaura, pausa y reanuda, intenta borrar el
//! último respaldo (debe rechazarse), comprueba el más reciente y hace un respaldo sin imágenes.
//!   cargo run -p holos_server_core --example prueba_en_vivo -- <config.toml>
use holos_server_core::{config::ServerConfig, control::{execute, Action}, ssh::Ssh, status::{read_status, BackupStatus}};
use std::time::Duration;

async fn wait_idle(ssh: &Ssh) -> anyhow::Result<BackupStatus> {
    let mut last = String::new();
    loop {
        tokio::time::sleep(Duration::from_secs(3)).await;
        let s = read_status(ssh).await?;
        let Some(r) = &s.running else { return Ok(s) };
        if r.text != last {
            println!("   paso {}/{}: {}", r.step, r.steps, r.text);
            last = r.text.clone();
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let path = std::env::args().nth(1).ok_or_else(|| anyhow::anyhow!("Uso: prueba_en_vivo <config.toml>"))?;
    let ssh = Ssh::connect(&ServerConfig::load(std::path::Path::new(&path))?).await?;
    let original = read_status(&ssh).await?;
    anyhow::ensure!(original.running.is_none(), "Hay una operación en curso.");
    println!("Conectado por {}. {} respaldos.", ssh.route, original.snapshots.len());

    let mut changed = original.settings.clone();
    changed.minute = (changed.minute + 30) % 60;
    execute(&ssh, &Action::Configure(changed.clone())).await?;
    let seen = read_status(&ssh).await?.settings;
    execute(&ssh, &Action::Configure(original.settings.clone())).await?;
    anyhow::ensure!(seen == changed && read_status(&ssh).await?.settings == original.settings);
    println!("Horario: cambiado y restaurado");

    execute(&ssh, &Action::SetPaused(true)).await?;
    let paused = read_status(&ssh).await?.settings.paused;
    execute(&ssh, &Action::SetPaused(original.settings.paused)).await?;
    anyhow::ensure!(paused && read_status(&ssh).await?.settings == original.settings);
    println!("Pausa: aplicada y restaurada");

    let newest = original.snapshots.iter().find(|s| s.complete).expect("algún respaldo").name.clone();
    let refused = execute(&ssh, &Action::Delete(newest.clone())).await.expect_err("debía rechazarse");
    println!("Borrar el último: rechazado ({refused})");

    execute(&ssh, &Action::Verify(newest.clone())).await?;
    let s = wait_idle(&ssh).await?;
    let check = s.snapshots.iter().find(|x| x.name == newest).and_then(|x| x.check);
    println!("Comprobar {newest}: {check:?}");
    anyhow::ensure!(check.is_some_and(|c| c.ok));

    execute(&ssh, &Action::Backup { images: false }).await?;
    let s = wait_idle(&ssh).await?;
    println!("Respaldo: {:?}\nMás reciente: {:?}", s.last, s.snapshots.first());
    println!("Quedan: {:?}", s.snapshots.iter().map(|x| x.name.as_str()).collect::<Vec<_>>());
    anyhow::ensure!(s.last.is_some_and(|l| l.ok) && s.snapshots[0].name > newest);
    ssh.close().await
}
