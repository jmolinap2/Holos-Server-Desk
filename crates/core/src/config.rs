use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Datos de conexión. Vive fuera del repositorio (ver `config.example.toml`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    /// Dirección en la red local (Wi-Fi de casa); opcional si se usa Tailscale.
    #[serde(default)]
    pub host: String,
    /// Dirección de Tailscale (VPN), igual que VPS Desk fuera de casa. Se usa si la local no responde.
    #[serde(default)]
    pub tailscale_host: Option<String>,
    #[serde(default = "default_port")]
    pub port: u16,
    pub user: String,
    /// Ruta de la clave privada (sin passphrase) autorizada en el servidor.
    pub key_path: PathBuf,
    /// Huella SHA256 del servidor (`SHA256:...`). Si falta, se rechaza la conexión y se muestra la huella
    /// para que el usuario la confirme: nunca se acepta una clave de servidor sin verificar.
    pub host_fingerprint: Option<String>,
    /// Carpeta de respaldos vista desde Debian.
    #[serde(default = "default_dir")]
    pub backups_dir: String,
}

fn default_port() -> u16 {
    2222 // sshd dentro de Debian (WSL)
}
fn default_dir() -> String {
    "/mnt/d/HOLOS-RESPALDOS".into()
}

impl ServerConfig {
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| anyhow::anyhow!("No se pudo leer {}: {e}", path.display()))?;
        Ok(toml::from_str(&text)?)
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, toml::to_string_pretty(self)?)?;
        Ok(())
    }
}
