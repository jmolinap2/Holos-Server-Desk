use crate::config::ServerConfig;
use anyhow::{bail, Context, Result};
use russh::keys::{load_secret_key, HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{client, ChannelMsg, Disconnect};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct Output {
    pub stdout: String,
    pub stderr: String,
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
    /// Ruta por la que se conectó ("Wi-Fi local" o "Tailscale").
    pub route: String,
}

impl Ssh {
    /// Conecta por la red local y, si no responde en pocos segundos, por Tailscale (VPN).
    pub async fn connect(cfg: &ServerConfig) -> Result<Self> {
        // Tailscale primero: funciona igual en casa y fuera (Wi-Fi o datos). El Wi-Fi local es el respaldo.
        let mut routes: Vec<(String, &str)> = Vec::new();
        if let Some(ts) = cfg.tailscale_host.as_deref().map(str::trim).filter(|h| !h.is_empty()) {
            routes.push((ts.to_string(), "Tailscale"));
        }
        let local = cfg.host.trim();
        if !local.is_empty() && !routes.iter().any(|(h, _)| h == local) {
            routes.push((local.to_string(), "Wi-Fi local"));
        }
        if routes.is_empty() {
            bail!("No se pudo conectar: falta la dirección del servidor.");
        }
        let last = routes.len() - 1;
        let mut errors = Vec::new();
        for (i, (host, label)) in routes.into_iter().enumerate() {
            let wait = if i == last { Duration::from_secs(15) } else { Duration::from_secs(6) };
            match tokio::time::timeout(wait, Self::connect_to(cfg, &host)).await {
                Ok(Ok(mut ssh)) => {
                    ssh.route = label.to_string();
                    return Ok(ssh);
                }
                // Una huella distinta o una clave rechazada no se arreglan probando otra ruta.
                Ok(Err(e)) if e.to_string().contains("Huella") || e.to_string().contains("rechazó") => return Err(e),
                Ok(Err(e)) => errors.push(format!("{label} ({host}): {e:#}")),
                Err(_) => errors.push(format!("{label} ({host}): sin respuesta")),
            }
        }
        bail!("No se pudo conectar al servidor. {}", errors.join(" · "))
    }

    async fn connect_to(cfg: &ServerConfig, host: &str) -> Result<Self> {
        let key = load_secret_key(&cfg.key_path, None)
            .with_context(|| format!("No se pudo leer la clave {}", cfg.key_path.display()))?;
        let seen = Arc::new(Mutex::new(None));
        let handler = Handler { expected: cfg.host_fingerprint.clone(), seen: seen.clone() };
        let config = Arc::new(client::Config {
            inactivity_timeout: Some(Duration::from_secs(30)),
            ..Default::default()
        });
        let mut handle = match client::connect(config, (host, cfg.port), handler).await {
            Ok(h) => h,
            Err(e) => {
                if let Some(fp) = seen.lock().unwrap().clone() {
                    bail!("Huella del servidor no confirmada ({fp}). Si es la tuya, guárdala en host_fingerprint. [{e}]");
                }
                return Err(e).context("No se pudo conectar");
            }
        };
        let hash = handle.best_supported_rsa_hash().await?.flatten();
        let auth = handle
            .authenticate_publickey(cfg.user.clone(), PrivateKeyWithHashAlg::new(Arc::new(key), hash))
            .await?;
        if !auth.success() {
            bail!("El servidor rechazó la clave SSH");
        }
        Ok(Self { handle, route: String::new() })
    }

    /// Ejecuta un comando en Debian (shell del usuario).
    pub async fn run(&self, command: &str) -> Result<Output> {
        let mut channel = self.handle.channel_open_session().await?;
        channel.exec(true, command).await?;
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut exit_code = None;
        while let Some(msg) = channel.wait().await {
            match msg {
                ChannelMsg::Data { data } => out.extend_from_slice(&data),
                ChannelMsg::ExtendedData { data, .. } => err.extend_from_slice(&data),
                ChannelMsg::ExitStatus { exit_status } => exit_code = Some(exit_status),
                _ => {}
            }
        }
        Ok(Output {
            stdout: String::from_utf8_lossy(&out).into_owned(),
            stderr: String::from_utf8_lossy(&err).into_owned(),
            exit_code,
        })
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
