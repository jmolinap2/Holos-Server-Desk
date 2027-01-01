//! Prueba en vivo (solo lectura): cargo run -p holos_server_core --example medicion -- <config.toml>
use holos_server_core::{config::ServerConfig, medicion::read_measurement, ssh::Ssh};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let path = std::env::args().nth(1).ok_or_else(|| anyhow::anyhow!("Uso: medicion <config.toml>"))?;
    let cfg = ServerConfig::load(std::path::Path::new(&path))?;
    let ssh = Ssh::connect(&cfg).await?;
    let measurement = read_measurement(&ssh).await?;
    println!("{:#?}", measurement.pairs());
    ssh.close().await
}
