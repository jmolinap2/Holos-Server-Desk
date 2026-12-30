//! Prueba en vivo (solo lectura): cargo run -p holos_server_core --example estado -- <config.toml>
use holos_server_core::{config::ServerConfig, ssh::Ssh, status::read_status};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let path = std::env::args().nth(1).ok_or_else(|| anyhow::anyhow!("Uso: estado <config.toml>"))?;
    let cfg = ServerConfig::load(std::path::Path::new(&path))?;
    let ssh = Ssh::connect(&cfg).await?;
    println!("{:#?}", read_status(&ssh).await?);
    ssh.close().await
}
