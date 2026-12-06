//! [`GitTransport`]: the smart-HTTP git services over [`GitRunner`].

use std::path::PathBuf;

use gitvault_core::error::GitError;
use gitvault_core::ids::RepoId;
use gitvault_git::runner::{Cancel, GitChild, GitRunner};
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
/// honoured by the caller. Refs that pushes may not touch (pull request and
/// internal refs, see the push policy) are not advertised to pushers.
const RECEIVE_CONFIG: &[&str] = &[
    "-c",
    "receive.advertisePushOptions=false",
    "-c",
    "receive.advertiseAtomic=true",
    "-c",
    "receive.hideRefs=refs/pull/",
    "-c",
    "receive.hideRefs=refs/__gh__/",
];

/// Config passed to every upload-pack (advertisement and fetch), on the
/// command line so that it wins over anything in the repository's config:
///
/// - partial clone is allowed with the legacy filter set only: `blob:none`,
///   `blob:limit=<n>` and `tree:0`;
/// - a client may only want objects that the served refs advertise (git's
///   defaults, spelled out): no fetching of arbitrary or unreachable objects
///   by id over protocol v0. Every repository has its own object store, so
///   no other repository's objects are ever reachable from it.
const UPLOAD_CONFIG: &[&str] = &[
    "-c",
    "uploadpack.allowFilter=true",
    "-c",
    "uploadpackfilter.allow=false",
    "-c",
    "uploadpackfilter.blob:none.allow=true",
    "-c",
    "uploadpackfilter.blob:limit.allow=true",
    "-c",
    "uploadpackfilter.tree.allow=true",
    "-c",
    "uploadpackfilter.tree.maxDepth=0",
    "-c",
    "uploadpack.allowAnySHA1InWant=false",
    "-c",
    "uploadpack.allowTipSHA1InWant=false",
    "-c",
    "uploadpack.allowReachableSHA1InWant=false",
];

/// How an upload-pack process talks to the client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadMode {
    /// One HTTP request: `--stateless-rpc`, reads the whole request, answers,
    /// exits.
    StatelessRpc,
    /// A full-duplex session over SSH: advertises, then negotiates.
    Session,
}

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
        let refs = self.ref_advertisement(repo, service, protocol).await?;
        let mut body = Vec::new();
        if !(service == Service::UploadPack && wants_v2(protocol)) {
            pkt::write(&mut body, format!("# service={}\n", service.name()).as_bytes());
            pkt::flush(&mut body);
        }
        body.extend_from_slice(&refs);
        Ok(body)
    }

    /// The bare ref advertisement, as git sends it first on an SSH session
    /// (no `# service=` preamble).
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `service`: the service whose advertisement is wanted.
    /// - `protocol`: the client's `GIT_PROTOCOL` value.
    ///
    /// # Returns
    /// Ok() and the advertisement bytes.
    ///
    /// # Errors
    /// `GitError::RepoNotFound` without a repository on disk, or git's error.
    pub async fn ref_advertisement(&self, repo: RepoId, service: Service, protocol: Option<&str>) -> Result<Vec<u8>, GitError> {
        let git_dir = self.git_dir(repo)?;
        let mut cmd = self.runner.cmd(&git_dir).clean_env();
        cmd = match service {
            Service::ReceivePack => cmd.args(RECEIVE_CONFIG),
            Service::UploadPack => cmd.args(UPLOAD_CONFIG),
        };
        let out = cmd
            .arg(service.subcommand())
            .args(["--stateless-rpc", "--advertise-refs"])
            .arg(&git_dir)
            .env("GIT_PROTOCOL", protocol.filter(|p| valid_protocol_header(p)).unwrap_or(""))
            .run()
            .await?
            .ok()?;
        Ok(out.stdout)
    }

    /// Starts upload-pack for streaming: the caller writes the client's
    /// request to its stdin and streams its stdout back.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `protocol`: the client's `Git-Protocol` / `GIT_PROTOCOL` value
    ///   (dropped unless [`valid_protocol_header`]).
    /// - `mode`: one stateless HTTP round, or an SSH session.
    ///
    /// # Note
    /// Fetches only read, so dropping the child (a client that went away, a
    /// timeout) kills git. git runs with an empty environment and
    /// [`UPLOAD_CONFIG`].
    ///
    /// # Returns
    /// Ok() and the running process.
    ///
    /// # Errors
    /// `GitError::RepoNotFound` without a repository on disk, or when git
    /// cannot start.
    pub async fn upload_pack(&self, repo: RepoId, protocol: Option<&str>, mode: UploadMode) -> Result<GitChild, GitError> {
        let git_dir = self.git_dir(repo)?;
        let mut cmd = self.runner.cmd(&git_dir).clean_env().args(UPLOAD_CONFIG).arg("upload-pack");
        if mode == UploadMode::StatelessRpc {
            cmd = cmd.arg("--stateless-rpc");
        }
        cmd.arg(&git_dir)
            .env("GIT_PROTOCOL", protocol.filter(|p| valid_protocol_header(p)).unwrap_or(""))
            .cancel(Cancel::Kill)
            .spawn()
            .await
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
