use crate::config::ServerConfig;
use anyhow::{bail, Context, Result};
use russh::keys::{load_secret_key, HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{client, ChannelMsg, Disconnect};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct Output {
    pub stdout: String,
    pub exit_code: Option<u32>,
}

struct Handler {
    expected: Option<String>,
    seen: Arc<Mutex<Option<String>>>,
}

impl client::Handler for Handler {
    type Error = russh::Error;

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = key else {
            return Ok(false);
        };
        let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
        *self.seen.lock().unwrap() = Some(fingerprint.clone());
        Ok(self.expected.as_deref() == Some(fingerprint.as_str()))
    }
}

pub struct Ssh {
    handle: client::Handle<Handler>,
}

impl Ssh {
    pub async fn connect(cfg: &ServerConfig) -> Result<Self> {
        let key = load_secret_key(&cfg.key_path, None)
            .with_context(|| format!("No se pudo leer la clave {}", cfg.key_path.display()))?;
        let seen = Arc::new(Mutex::new(None));
        let handler = Handler { expected: cfg.host_fingerprint.clone(), seen: seen.clone() };
        let config = Arc::new(client::Config {
            inactivity_timeout: Some(Duration::from_secs(30)),
            ..Default::default()
        });
        let mut handle = match client::connect(config, (cfg.host.as_str(), cfg.port), handler).await {
            Ok(h) => h,
            Err(e) => {
                if let Some(fp) = seen.lock().unwrap().clone() {
                    bail!("Huella del servidor no confirmada ({fp}). Si es la tuya, guárdala en host_fingerprint. [{e}]");
                }
                return Err(e).context("No se pudo conectar al servidor");
            }
        };
        let hash = handle.best_supported_rsa_hash().await?.flatten();
        let auth = handle
            .authenticate_publickey(cfg.user.clone(), PrivateKeyWithHashAlg::new(Arc::new(key), hash))
            .await?;
        if !auth.success() {
            bail!("El servidor rechazó la clave SSH");
        }
        Ok(Self { handle })
    }

    /// Ejecuta un comando en Debian (shell del usuario).
    pub async fn run(&self, command: &str) -> Result<Output> {
        let mut channel = self.handle.channel_open_session().await?;
        channel.exec(true, command).await?;
        let mut out = Vec::new();
        let mut exit_code = None;
        while let Some(msg) = channel.wait().await {
            match msg {
                ChannelMsg::Data { data } => out.extend_from_slice(&data),
                ChannelMsg::ExitStatus { exit_status } => exit_code = Some(exit_status),
                _ => {}
            }
        }
        Ok(Output { stdout: String::from_utf8_lossy(&out).into_owned(), exit_code })
    }

    /// Ejecuta como root con `sudo -n` (el usuario tiene sudo sin contraseña; nunca pide una).
    pub async fn run_sudo(&self, command: &str) -> Result<Output> {
        self.run(&format!("sudo -n {command}")).await
    }

    pub async fn close(&self) -> Result<()> {
        self.handle.disconnect(Disconnect::ByApplication, "", "es").await?;
        Ok(())
    }
}
