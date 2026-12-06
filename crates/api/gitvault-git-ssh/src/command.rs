//! The commands an SSH client may run, parsed without a shell.
//!
//! git runs `git-upload-pack '<path>'` (or `git upload-pack '<path>'`)
//! through ssh; git-lfs runs `git-lfs-authenticate <path> <operation>`.
//! The path is optionally single-quoted, may start with `/`, and must be
//! `<owner>/<name>` with an optional `.git`. Anything else, including
//! other quoting, shell metacharacters or extra arguments, is refused.

use std::fmt;

/// What the client asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SshService {
    /// `git-upload-pack`: fetch and clone.
    UploadPack,
    /// `git-receive-pack`: push.
    ReceivePack,
    /// `git-lfs-authenticate` with `upload` (`true`) or `download`.
    LfsAuthenticate { upload: bool },
}

/// A parsed command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitCommand {
    /// The service.
    pub service: SshService,
    /// The owner login from the path.
    pub owner: String,
    /// The repository name from the path, without `.git`.
    pub name: String,
}

/// Why a command was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandError {
    /// Not one of the served commands, or malformed.
    Invalid,
    /// A path that is not `<owner>/<name>`.
    BadPath,
    /// `git-lfs-authenticate` with an operation other than upload/download.
    BadLfsOperation,
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            CommandError::Invalid => "Invalid command. Only git-upload-pack, git-receive-pack and git-lfs-authenticate are served.",
            CommandError::BadPath => "Invalid repository path.",
            CommandError::BadLfsOperation => "Invalid LFS operation.",
        })
    }
}

impl std::error::Error for CommandError {}

impl GitCommand {
    /// The longest command line accepted.
    pub const MAX_LEN: usize = 1024;

    /// Parses the command line of an `exec` request.
    ///
    /// # Parameters:
    /// - `line`: the raw command bytes.
    ///
    /// # Returns
    /// Ok() and the command.
    ///
    /// # Errors
    /// A [`CommandError`] for anything else.
    pub fn parse(line: &[u8]) -> Result<Self, CommandError> {
        if line.len() > Self::MAX_LEN {
            return Err(CommandError::Invalid);
        }
        let line = std::str::from_utf8(line).map_err(|_| CommandError::Invalid)?;
        if line.chars().any(|c| c.is_control()) {
            return Err(CommandError::Invalid);
        }
        let mut words = line.split(' ').filter(|w| !w.is_empty());
        let first = words.next().ok_or(CommandError::Invalid)?;
        let program = if first == "git" {
            match words.next() {
                Some("upload-pack") => "git-upload-pack",
                Some("receive-pack") => "git-receive-pack",
                _ => return Err(CommandError::Invalid),
            }
        } else {
            first
        };
        let path = words.next().ok_or(CommandError::Invalid)?;
        let service = match program {
            "git-upload-pack" => SshService::UploadPack,
            "git-receive-pack" => SshService::ReceivePack,
            "git-lfs-authenticate" => {
                let upload = match words.next() {
                    Some("upload") => true,
                    Some("download") => false,
                    _ => return Err(CommandError::BadLfsOperation),
                };
                // git-lfs may append an oid (older clients); it is not used.
                if words.next().is_some_and(|oid| !oid.bytes().all(|b| b.is_ascii_hexdigit())) {
                    return Err(CommandError::Invalid);
                }
                SshService::LfsAuthenticate { upload }
            }
            _ => return Err(CommandError::Invalid),
        };
        if words.next().is_some() {
            return Err(CommandError::Invalid);
        }
        let (owner, name) = Self::path(path)?;
        Ok(Self { service, owner, name })
    }

    /// `<owner>/<name>[.git]`, optionally single-quoted and with a leading `/`.
    fn path(raw: &str) -> Result<(String, String), CommandError> {
        let unquoted = match raw.strip_prefix('\'') {
            Some(rest) => rest.strip_suffix('\'').ok_or(CommandError::BadPath)?,
            None => raw,
        };
        let p = unquoted.strip_prefix('/').unwrap_or(unquoted);
        let (owner, name) = p.split_once('/').ok_or(CommandError::BadPath)?;
        let name = name.strip_suffix(".git").unwrap_or(name);
        if !Self::valid_owner(owner) || !Self::valid_name(name) {
            return Err(CommandError::BadPath);
        }
        Ok((owner.to_owned(), name.to_owned()))
    }

    /// Logins: letters, digits, `-` and `_`, at most 39 characters.
    fn valid_owner(s: &str) -> bool {
        (1..=39).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    }

    /// Repository names: letters, digits, `.`, `-` and `_`, at most 100
    /// characters, never `.` or `..`.
    fn valid_name(s: &str) -> bool {
        (1..=100).contains(&s.len())
            && s != "."
            && s != ".."
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(line: &str) -> GitCommand {
        GitCommand::parse(line.as_bytes()).unwrap_or_else(|e| panic!("{line}: {e}"))
    }

    #[test]
    fn git_and_lfs_commands() {
        let c = ok("git-upload-pack 'acme/widgets.git'");
        assert_eq!((c.service, c.owner.as_str(), c.name.as_str()), (SshService::UploadPack, "acme", "widgets"));
        assert_eq!(ok("git-receive-pack '/acme/widgets.git'").service, SshService::ReceivePack);
        assert_eq!(ok("git upload-pack 'acme/widgets'").name, "widgets");
        assert_eq!(ok("git-upload-pack acme/my.repo.git").name, "my.repo");
        assert_eq!(ok("git-lfs-authenticate acme/widgets.git download").service, SshService::LfsAuthenticate { upload: false });
        assert_eq!(
            ok("git-lfs-authenticate 'acme/widgets.git' upload").service,
            SshService::LfsAuthenticate { upload: true }
        );
        assert_eq!(ok("git-lfs-authenticate acme/w download abc123").name, "w");
    }

    #[test]
    fn everything_else_is_refused() {
        for line in [
            "",
            "sh -c id",
            "git-upload-archive 'acme/widgets.git'",
            "git-lfs-transfer acme/widgets.git upload",
            "git-upload-pack 'acme/widgets.git' extra",
            "git-upload-pack 'acme/widgets.git",
            "git-upload-pack 'acme/../../etc'",
            "git-upload-pack acme/..",
            "git-upload-pack 'acme/w;id'",
            "git-upload-pack $(id)/x",
            "git-upload-pack acme",
            "git-upload-pack acme/a/b",
            "git-upload-pack ~/x",
            "git-upload-pack 'acme/w'\n",
            "git-lfs-authenticate acme/w delete",
            "git-lfs-authenticate acme/w download ../x",
            "git status",
        ] {
            assert!(GitCommand::parse(line.as_bytes()).is_err(), "{line:?}");
        }
        assert!(GitCommand::parse(&[b'a'; 2000]).is_err());
        assert!(GitCommand::parse(b"git-upload-pack '\xff/x'").is_err());
    }
}
