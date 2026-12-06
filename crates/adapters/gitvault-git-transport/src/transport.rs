//! [`GitTransport`]: the smart-HTTP git services over [`GitRunner`].

use std::path::PathBuf;

use gitvault_core::error::GitError;
use gitvault_core::ids::RepoId;
use gitvault_git::runner::{Cancel, GitRunner};
use gitvault_git::RepoLocator;

use crate::pkt;
use crate::quarantine::Quarantine;

/// The two smart services.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    UploadPack,
    ReceivePack,
}

impl Service {
    /// `git-upload-pack` / `git-receive-pack`, as in `?service=` and the URL.
    pub fn name(self) -> &'static str {
        match self {
            Service::UploadPack => "git-upload-pack",
            Service::ReceivePack => "git-receive-pack",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "git-upload-pack" => Some(Service::UploadPack),
            "git-receive-pack" => Some(Service::ReceivePack),
            _ => None,
        }
    }

    fn subcommand(self) -> &'static str {
        match self {
            Service::UploadPack => "upload-pack",
            Service::ReceivePack => "receive-pack",
        }
    }
}

/// Config passed to every receive-pack advertisement. Push options are not
/// advertised: nothing consumes them yet. Atomic pushes are advertised and
/// honoured by the caller.
const RECEIVE_CONFIG: &[&str] = &["-c", "receive.advertisePushOptions=false", "-c", "receive.advertiseAtomic=true"];

/// Whether a `Git-Protocol` header value is safe to hand to git as
/// `GIT_PROTOCOL` (git's own http-backend accepts the same alphabet:
/// colon-separated `key[=value]` items).
pub fn valid_protocol_header(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && value.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'=' | b':' | b'.' | b'-' | b'_'))
}

/// Whether the client asked for protocol v2.
pub fn wants_v2(protocol: Option<&str>) -> bool {
    protocol.is_some_and(|p| p.split(':').any(|item| item == "version=2"))
}

/// The smart services for the repositories a locator knows.
pub struct GitTransport<L> {
    runner: GitRunner,
    locator: L,
}

impl<L: RepoLocator> GitTransport<L> {
    pub fn new(runner: GitRunner, locator: L) -> Self {
        Self { runner, locator }
    }

    pub fn git_dir(&self, repo: RepoId) -> Result<PathBuf, GitError> {
        self.locator.locate(repo).ok_or(GitError::RepoNotFound)
    }

    /// The `info/refs?service=` body: the `# service=` preamble (omitted for
    /// upload-pack with protocol v2, as git's http-backend does) and the
    /// advertisement.
    pub async fn advertise(&self, repo: RepoId, service: Service, protocol: Option<&str>) -> Result<Vec<u8>, GitError> {
        let git_dir = self.git_dir(repo)?;
        let mut cmd = self.runner.cmd(&git_dir);
        if service == Service::ReceivePack {
            cmd = cmd.args(RECEIVE_CONFIG);
        }
        let out = cmd
            .arg(service.subcommand())
            .args(["--stateless-rpc", "--advertise-refs"])
            .arg(&git_dir)
            .env("GIT_PROTOCOL", protocol.filter(|p| valid_protocol_header(p)).unwrap_or(""))
            .run()
            .await?
            .ok()?;
        let mut body = Vec::new();
        if !(service == Service::UploadPack && wants_v2(protocol)) {
            pkt::write(&mut body, format!("# service={}\n", service.name()).as_bytes());
            pkt::flush(&mut body);
        }
        body.extend_from_slice(&out.stdout);
        Ok(body)
    }

    /// One stateless upload-pack round (v0 negotiation, or a v2 `ls-refs` /
    /// `fetch` command). Fetches only read, so dropping the request stops git.
    pub async fn upload_pack(&self, repo: RepoId, request: Vec<u8>, protocol: Option<&str>) -> Result<Vec<u8>, GitError> {
        let git_dir = self.git_dir(repo)?;
        let out = self
            .runner
            .cmd(&git_dir)
            .args(["upload-pack", "--stateless-rpc"])
            .arg(&git_dir)
            .env("GIT_PROTOCOL", protocol.filter(|p| valid_protocol_header(p)).unwrap_or(""))
            .stdin(request)
            .cancel(Cancel::Kill)
            .run()
            .await?;
        if !out.success() {
            return Err(GitError::Protocol(out.stderr));
        }
        Ok(out.stdout)
    }

    /// A fresh, empty object quarantine inside the repository's object
    /// directory. Nothing in it is visible to the repository until
    /// [`Quarantine::migrate`]; dropping it deletes it.
    pub async fn quarantine(&self, repo: RepoId) -> Result<Quarantine, GitError> {
        let git_dir = self.git_dir(repo)?;
        Quarantine::create(self.runner.clone(), repo, git_dir).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_header_validation() {
        assert!(valid_protocol_header("version=2"));
        assert!(valid_protocol_header("version=2:object-format=sha1"));
        assert!(!valid_protocol_header(""));
        assert!(!valid_protocol_header("version=2\nX"));
        assert!(!valid_protocol_header("a b"));
        assert!(wants_v2(Some("foo:version=2")));
        assert!(!wants_v2(Some("version=1")));
        assert!(!wants_v2(None));
    }

    #[test]
    fn service_names() {
        assert_eq!(Service::parse("git-upload-pack"), Some(Service::UploadPack));
        assert_eq!(Service::parse("git-receive-pack").map(Service::name), Some("git-receive-pack"));
        assert_eq!(Service::parse("git-upload-archive"), None);
    }
}
