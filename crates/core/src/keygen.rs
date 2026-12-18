//! Clave SSH propia de cada dispositivo: así se puede revocar uno sin afectar a los demás.
use anyhow::{anyhow, Result};
use russh::keys::ssh_key::{private::Ed25519Keypair, LineEnding};
use russh::keys::PrivateKey;

pub struct DeviceKey {
    /// Clave privada en formato OpenSSH. Debe quedarse en el dispositivo.
    pub private_openssh: String,
    /// Línea para `authorized_keys` del servidor.
    pub public_openssh: String,
}

pub fn generate(comment: &str) -> Result<DeviceKey> {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| anyhow!("Sin fuente de aleatoriedad: {e}"))?;
    let mut key = PrivateKey::from(Ed25519Keypair::from_seed(&seed));
    key.set_comment(comment);
    let private_openssh = key.to_openssh(LineEnding::LF).map_err(|e| anyhow!("{e}"))?.to_string();
    let public_openssh = key.public_key().to_openssh().map_err(|e| anyhow!("{e}"))?;
    Ok(DeviceKey { private_openssh, public_openssh })
}

/// Línea pública (`ssh-ed25519 AAAA… comentario`) de una clave privada guardada.
pub fn public_line(private_openssh: &str) -> Result<String> {
    let key = PrivateKey::from_openssh(private_openssh).map_err(|e| anyhow!("Clave ilegible: {e}"))?;
    key.public_key().to_openssh().map_err(|e| anyhow!("{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_distinct_usable_keys() {
        let a = generate("test").unwrap();
        let b = generate("test").unwrap();
        assert!(a.public_openssh.starts_with("ssh-ed25519 "));
        assert!(a.public_openssh.ends_with(" test"));
        assert_ne!(a.public_openssh, b.public_openssh);
        assert_eq!(public_line(&a.private_openssh).unwrap(), a.public_openssh);
        assert!(a.private_openssh.contains("BEGIN OPENSSH PRIVATE KEY"));
    }
}
