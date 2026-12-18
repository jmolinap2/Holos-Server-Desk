//! Prueba en vivo (solo lectura): cargo run -p holos_server_core --example estado -- <config.toml>
use holos_server_core::{config::ServerConfig, ssh::Ssh, status::read_status};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let path = std::env::args().nth(1).ok_or_else(|| anyhow::anyhow!("Uso: estado <config.toml>"))?;
    let cfg = ServerConfig::load(std::path::Path::new(&path))?;
    let ssh = Ssh::connect(&cfg).await?;
    let s = read_status(&ssh, &cfg).await?;
    println!("Pendrive accesible: {}", s.drive_available);
    println!("Libre: {:?} MB", s.free_mb);
    println!("Programación: snapshot={:?} vigilante={:?}", s.schedule.snapshot, s.schedule.watchdog);
    for x in s.snapshots.iter().take(8) {
        println!("  {} {:>6} MB  verificado={} imágenes={}", x.name, x.size_bytes / 1_048_576, x.verified, x.with_images);
    }
    println!("--- registro ---\n{}", s.log_tail);
    ssh.close().await
}
