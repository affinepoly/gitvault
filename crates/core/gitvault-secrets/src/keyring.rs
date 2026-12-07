//! The keyring: numbered 256-bit master keys.
//!
//! # Key files
//!
//! The keyring is read from one path, either:
//! - a directory holding one file per key, named `<id>.key`, each holding
//!   the key as standard Base64 (44 characters, one line); or
//! - a single file with one key per line, `<id>:<Base64>`; blank lines and
//!   lines starting with `#` are ignored.
//!
//! Ids are positive integers (`u32`). The highest id is the primary key,
//! used for every new write; the others are kept to read values written
//! before a rotation. On Unix, the path and every key file must not be
//! readable, writable or executable by group or others (files `0600` or
//! `0400`, directory `0700` or `0500`), or loading fails.
//!
//! Rotation: add a key with a higher id ([`Keyring::write_new_key`] does
//! this for a directory), restart the processes, run the re-encrypt
//! command, then remove the old key once the command reports nothing left
//! under it.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use ring::rand::{SecureRandom, SystemRandom};

/// A key id, stored with every ciphertext.
pub type KeyId = u32;

/// One 256-bit master key.
#[derive(Clone)]
pub(crate) struct MasterKey(pub(crate) [u8; 32]);

impl fmt::Debug for MasterKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MasterKey([REDACTED])")
    }
}

/// Why a keyring could not be loaded. Messages name paths and ids, never
/// key material.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyringError {
    /// The path could not be read.
    Io {
        /// The path.
        path: PathBuf,
        /// The I/O error kind.
        kind: std::io::ErrorKind,
    },
    /// Group or others have access to the path.
    Permissions {
        /// The path.
        path: PathBuf,
        /// Its mode bits.
        mode: u32,
    },
    /// A line or file name is malformed, or a key is not 32 bytes of Base64.
    Malformed {
        /// The path.
        path: PathBuf,
        /// What is wrong.
        reason: String,
    },
    /// The same id appears twice.
    Duplicate(KeyId),
    /// No key was found.
    Empty(PathBuf),
    /// A configured required key id is not in the keyring.
    Missing(KeyId),
}

impl fmt::Display for KeyringError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, kind } => write!(f, "cannot read {}: {kind}", path.display()),
            Self::Permissions { path, mode } => {
                write!(f, "{} has mode {:o}; only its owner may have access (0600 for files, 0700 for directories)", path.display(), mode & 0o777)
            }
            Self::Malformed { path, reason } => write!(f, "{}: {reason}", path.display()),
            Self::Duplicate(id) => write!(f, "key id {id} appears twice"),
            Self::Empty(path) => write!(f, "{} holds no key", path.display()),
            Self::Missing(id) => write!(f, "required key id {id} is not in the keyring"),
        }
    }
}

impl std::error::Error for KeyringError {}

/// Numbered master keys; the highest id is the primary.
#[derive(Clone)]
pub struct Keyring {
    keys: BTreeMap<KeyId, MasterKey>,
}

impl fmt::Debug for Keyring {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Keyring").field("ids", &self.ids()).finish()
    }
}

impl Keyring {
    /// Bytes in a key.
    pub const KEY_BYTES: usize = 32;

    /// Loads the keyring from a key directory or key file (see the module
    /// docs for the formats).
    ///
    /// # Parameters:
    /// - `path`: the directory or file.
    ///
    /// # Returns
    /// The keyring, with at least one key.
    ///
    /// # Errors
    /// When the path cannot be read, is accessible to group or others, is
    /// malformed, repeats an id or holds no key.
    pub fn load(path: &Path) -> Result<Self, KeyringError> {
        let meta = std::fs::metadata(path).map_err(|e| KeyringError::Io { path: path.into(), kind: e.kind() })?;
        Self::check_mode(path, &meta)?;
        let mut keys = BTreeMap::new();
        if meta.is_dir() {
            let entries = std::fs::read_dir(path).map_err(|e| KeyringError::Io { path: path.into(), kind: e.kind() })?;
            for entry in entries {
                let entry = entry.map_err(|e| KeyringError::Io { path: path.into(), kind: e.kind() })?;
                let file = entry.path();
                let Some(name) = file.file_name().and_then(|n| n.to_str()) else { continue };
                let Some(id) = name.strip_suffix(".key") else { continue };
                let id = Self::parse_id(&file, id)?;
                let fmeta = std::fs::metadata(&file).map_err(|e| KeyringError::Io { path: file.clone(), kind: e.kind() })?;
                Self::check_mode(&file, &fmeta)?;
                let text = std::fs::read_to_string(&file).map_err(|e| KeyringError::Io { path: file.clone(), kind: e.kind() })?;
                let key = Self::parse_key(&file, text.trim())?;
                if keys.insert(id, key).is_some() {
                    return Err(KeyringError::Duplicate(id));
                }
            }
        } else {
            let text = std::fs::read_to_string(path).map_err(|e| KeyringError::Io { path: path.into(), kind: e.kind() })?;
            for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
                let (id, key) = line.split_once(':').ok_or_else(|| KeyringError::Malformed {
                    path: path.into(),
                    reason: "expected `<id>:<base64 key>` lines".into(),
                })?;
                let id = Self::parse_id(path, id.trim())?;
                if keys.insert(id, Self::parse_key(path, key.trim())?).is_some() {
                    return Err(KeyringError::Duplicate(id));
                }
            }
        }
        if keys.is_empty() {
            return Err(KeyringError::Empty(path.into()));
        }
        Ok(Self { keys })
    }

    /// A keyring of one random key that lives only in this process.
    ///
    /// # Note
    /// For in-memory deployments (development, tests): nothing it encrypts
    /// survives a restart, and neither does the data it would protect.
    ///
    /// # Returns
    /// The keyring, with key id 1.
    pub fn ephemeral() -> Self {
        Self { keys: BTreeMap::from([(1, MasterKey(Self::random_key()))]) }
    }

    /// A keyring from raw keys, for tests and tools.
    ///
    /// # Parameters:
    /// - `keys`: `(id, key)` pairs.
    ///
    /// # Returns
    /// The keyring.
    ///
    /// # Errors
    /// [`KeyringError::Empty`] for no keys, [`KeyringError::Duplicate`] for a
    /// repeated id.
    pub fn from_keys(keys: impl IntoIterator<Item = (KeyId, [u8; 32])>) -> Result<Self, KeyringError> {
        let mut map = BTreeMap::new();
        for (id, k) in keys {
            if map.insert(id, MasterKey(k)).is_some() {
                return Err(KeyringError::Duplicate(id));
            }
        }
        if map.is_empty() {
            return Err(KeyringError::Empty(PathBuf::new()));
        }
        Ok(Self { keys: map })
    }

    /// The primary key id: the highest, used for new writes.
    ///
    /// # Returns
    /// The id.
    pub fn primary(&self) -> KeyId {
        *self.keys.keys().next_back().expect("a keyring is never empty")
    }

    /// Every key id, ascending.
    ///
    /// # Returns
    /// The ids.
    pub fn ids(&self) -> Vec<KeyId> {
        self.keys.keys().copied().collect()
    }

    /// Checks that required key ids are present.
    ///
    /// # Parameters:
    /// - `ids`: the ids a deployment requires (for example the ids still in
    ///   use by stored values).
    ///
    /// # Errors
    /// [`KeyringError::Missing`] for the first absent id.
    pub fn require(&self, ids: &[KeyId]) -> Result<(), KeyringError> {
        match ids.iter().find(|id| !self.keys.contains_key(id)) {
            Some(id) => Err(KeyringError::Missing(*id)),
            None => Ok(()),
        }
    }

    pub(crate) fn key(&self, id: KeyId) -> Option<&MasterKey> {
        self.keys.get(&id)
    }

    /// Writes a new random key into a key directory, with the next id and
    /// mode `0600`, creating the directory (mode `0700`) if needed.
    ///
    /// # Parameters:
    /// - `dir`: the key directory.
    ///
    /// # Returns
    /// The new key's id.
    ///
    /// # Errors
    /// When the directory is unreadable or malformed, or the file cannot be
    /// created (it is never overwritten).
    pub fn write_new_key(dir: &Path) -> Result<KeyId, KeyringError> {
        let io = |p: &Path, e: std::io::Error| KeyringError::Io { path: p.into(), kind: e.kind() };
        if !dir.exists() {
            std::fs::create_dir_all(dir).map_err(|e| io(dir, e))?;
            Self::set_mode(dir, 0o700).map_err(|e| io(dir, e))?;
        }
        let next = match Self::load(dir) {
            Ok(k) => k.primary().checked_add(1).ok_or_else(|| KeyringError::Malformed {
                path: dir.into(),
                reason: "no key id left".into(),
            })?,
            Err(KeyringError::Empty(_)) => 1,
            Err(e) => return Err(e),
        };
        let file = dir.join(format!("{next}.key"));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&file).map_err(|e| io(&file, e))?;
        let text = format!("{}\n", STANDARD.encode(Self::random_key()));
        std::io::Write::write_all(&mut f, text.as_bytes()).map_err(|e| io(&file, e))?;
        Ok(next)
    }

    fn random_key() -> [u8; 32] {
        let mut k = [0u8; 32];
        SystemRandom::new().fill(&mut k).expect("OS random source");
        k
    }

    fn parse_id(path: &Path, s: &str) -> Result<KeyId, KeyringError> {
        match s.parse::<KeyId>() {
            Ok(id) if id > 0 && !s.starts_with('+') => Ok(id),
            _ => Err(KeyringError::Malformed { path: path.into(), reason: format!("key id {s:?} is not a positive integer") }),
        }
    }

    fn parse_key(path: &Path, s: &str) -> Result<MasterKey, KeyringError> {
        let bad = || KeyringError::Malformed { path: path.into(), reason: "a key must be 32 bytes in standard Base64".into() };
        let raw = STANDARD.decode(s).map_err(|_| bad())?;
        let key: [u8; 32] = raw.try_into().map_err(|_| bad())?;
        Ok(MasterKey(key))
    }

    #[cfg(unix)]
    fn check_mode(path: &Path, meta: &std::fs::Metadata) -> Result<(), KeyringError> {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode();
        if mode & 0o077 != 0 {
            return Err(KeyringError::Permissions { path: path.into(), mode });
        }
        Ok(())
    }

    #[cfg(not(unix))]
    fn check_mode(_path: &Path, _meta: &std::fs::Metadata) -> Result<(), KeyringError> {
        Ok(())
    }

    #[cfg(unix)]
    fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
    }

    #[cfg(not(unix))]
    fn set_mode(_path: &Path, _mode: u32) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn scratch(name: &str) -> PathBuf {
        let base = std::env::var_os("CARGO_TARGET_TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../target/tmp"));
        let p = base.join(format!("keyring-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        let _ = std::fs::remove_file(&p);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        p
    }

    #[test]
    fn directory_rotation_and_modes() {
        let dir = scratch("dir");
        assert_eq!(Keyring::write_new_key(&dir).unwrap(), 1);
        assert_eq!(Keyring::write_new_key(&dir).unwrap(), 2);
        let k = Keyring::load(&dir).unwrap();
        assert_eq!((k.ids(), k.primary()), (vec![1, 2], 2));
        assert!(!format!("{k:?}").contains('='));
        assert_eq!(std::fs::metadata(dir.join("2.key")).unwrap().permissions().mode() & 0o777, 0o600);
        k.require(&[1, 2]).unwrap();
        assert_eq!(k.require(&[3]), Err(KeyringError::Missing(3)));

        std::fs::set_permissions(dir.join("1.key"), std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(Keyring::load(&dir), Err(KeyringError::Permissions { .. })));
        std::fs::set_permissions(dir.join("1.key"), std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(Keyring::load(&dir), Err(KeyringError::Permissions { .. })));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn single_file_format() {
        let file = scratch("file");
        let key = STANDARD.encode([9u8; 32]);
        std::fs::write(&file, format!("# keys\n3:{key}\n\n7:{key}\n")).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        let k = Keyring::load(&file).unwrap();
        assert_eq!(k.ids(), vec![3, 7]);
        std::fs::write(&file, format!("3:{key}\n3:{key}\n")).unwrap();
        assert_eq!(Keyring::load(&file).unwrap_err(), KeyringError::Duplicate(3));
        std::fs::write(&file, "3:c2hvcnQ=\n").unwrap();
        let err = Keyring::load(&file).unwrap_err();
        assert!(matches!(err, KeyringError::Malformed { .. }));
        assert!(!err.to_string().contains("c2hvcnQ"));
        std::fs::write(&file, "# nothing\n").unwrap();
        assert!(matches!(Keyring::load(&file), Err(KeyringError::Empty(_))));
        std::fs::remove_file(&file).unwrap();
        assert!(matches!(Keyring::load(&file), Err(KeyringError::Io { .. })));
    }
}
