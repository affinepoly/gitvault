//! The server's host key.

use std::path::Path;

use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::keys::ssh_key::LineEnding;
use russh::keys::PrivateKey;

/// Loads (or, in development, creates) the host key.
pub struct HostKey;

impl HostKey {
    /// The host key in `path`, an unencrypted OpenSSH private key.
    ///
    /// # Parameters:
    /// - `path`: the key file.
    /// - `generate`: when the file does not exist, create a new Ed25519 key
    ///   there (mode 0600). For development only: production keys are
    ///   provisioned, so clients can pin them.
    ///
    /// # Returns
    /// Ok() and the key.
    ///
    /// # Errors
    /// A message when the file is missing (and `generate` is off), cannot be
    /// read or parsed, is readable by others, or cannot be written.
    pub fn load(path: &Path, generate: bool) -> Result<PrivateKey, String> {
        if !path.exists() {
            if !generate {
                return Err(format!("{} does not exist", path.display()));
            }
            return Self::generate(path);
        }
        Self::check_mode(path)?;
        russh::keys::load_secret_key(path, None).map_err(|e| format!("{}: {e}", path.display()))
    }

    fn check_mode(path: &Path) -> Result<(), String> {
        use std::os::unix::fs::PermissionsExt;
        let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(format!("{} must not be readable by group or others (chmod 600)", path.display()));
        }
        Ok(())
    }

    fn generate(path: &Path) -> Result<PrivateKey, String> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut seed = [0u8; 32];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut seed)
            .map_err(|_| "generating a host key: no system randomness".to_owned())?;
        let key = PrivateKey::from(Ed25519Keypair::from_seed(&seed));
        let pem = key.to_openssh(LineEnding::LF).map_err(|e| format!("encoding the host key: {e}"))?;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        f.write_all(pem.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_keys_are_private_and_reload() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("host_ed25519");
        assert!(HostKey::load(&path, false).is_err());
        let key = HostKey::load(&path, true).unwrap();
        let again = HostKey::load(&path, false).unwrap();
        assert_eq!(key.public_key(), again.public_key());
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(HostKey::load(&path, false).unwrap_err().contains("chmod 600"));
    }
}
