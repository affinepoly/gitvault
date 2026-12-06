//! Running one command on a channel: the access check, then upload-pack,
//! a push through the write path, or the LFS authentication answer.

use std::pin::Pin;
use std::sync::Arc;

use russh::server::Msg;
use russh::{ChannelReadHalf, ChannelWriteHalf};
use tokio::io::{AsyncRead, AsyncWriteExt};
use tokio::time::Instant;

use gitvault_core::auth::Principal;
use gitvault_git_http::access::{DeployKeyGrant, Failure, GitAction};
use gitvault_git_http::{GitRepo, PushReceiver, RepoGate};
use gitvault_git_transport::{ReceiveRequest, Service, UploadMode};

use crate::command::{GitCommand, SshService};
use crate::{KeyOwner, RegisteredKey, SshBackend};

/// The write side of a channel: stdout, stderr and the exit status.
pub(crate) struct Output {
    w: ChannelWriteHalf<Msg>,
}

impl Output {
    pub(crate) fn new(w: ChannelWriteHalf<Msg>) -> Self {
        Self { w }
    }

    async fn stdout(&self, data: &[u8]) -> bool {
        self.w.data(data).await.is_ok()
    }

    /// Reports `message` on stderr and ends with exit status 1.
    async fn fail(self, message: &str) {
        let mut text = format!("ERROR: {}", message.trim_end());
        text.push('\n');
        let _ = self.w.extended_data(1, text.as_bytes()).await;
        self.finish(1).await;
    }

    async fn finish(self, code: u32) {
        let _ = self.w.exit_status(code).await;
        let _ = self.w.eof().await;
        let _ = self.w.close().await;
    }
}

/// One command of an authenticated client.
pub(crate) struct Exec<B> {
    pub(crate) backend: Arc<B>,
    pub(crate) key: RegisteredKey,
    pub(crate) command: GitCommand,
    pub(crate) protocol: Option<String>,
}

type Reader<'a> = Pin<Box<dyn AsyncRead + Send + 'a>>;

impl<B: SshBackend> Exec<B> {
    /// The principal the key acts as.
    fn principal(&self) -> Principal {
        match self.key.owner {
            KeyOwner::User(id) => Principal::actor(id),
            KeyOwner::Deploy { repo, read_only } => DeployKeyGrant { repo, read_only }.principal(),
        }
    }

    fn action(&self) -> GitAction {
        match self.command.service {
            SshService::UploadPack | SshService::LfsAuthenticate { upload: false } => GitAction::Read,
            SshService::ReceivePack | SshService::LfsAuthenticate { upload: true } => GitAction::Write,
        }
    }

    /// Runs the command to completion. Spawned per channel, so a client
    /// that disconnects never interrupts a push that is writing refs.
    pub(crate) async fn run(self, mut read: ChannelReadHalf, out: Output) {
        let principal = self.principal();
        let action = self.action();
        // Legacy checks a read-only key before anything else.
        if action == GitAction::Write && matches!(self.key.owner, KeyOwner::Deploy { read_only: true, .. }) {
            return out.fail(&Failure::ReadOnlyKey.message()).await;
        }
        let gate = RepoGate::new(&*self.backend);
        let repo = match gate.admit(&principal, &self.command.owner, &self.command.name, action).await {
            Ok(r) => r,
            Err(f) => return out.fail(&f.message()).await,
        };
        let reader: Reader<'_> = Box::pin(read.make_reader());
        match self.command.service {
            SshService::UploadPack => self.upload(&repo, reader, out).await,
            SshService::ReceivePack => self.receive(&repo, &principal, reader, out).await,
            SshService::LfsAuthenticate { upload } => match self.backend.lfs_authenticate(&repo, &self.key, upload).await {
                Some(json) => {
                    out.stdout(format!("{json}\n").as_bytes()).await;
                    out.finish(0).await
                }
                None => out.fail("Git LFS is not available for this repository.").await,
            },
        }
    }

    /// `git-upload-pack`: git talks to the client directly.
    async fn upload(&self, repo: &GitRepo, mut input: Reader<'_>, out: Output) {
        let b = &*self.backend;
        let Some(_slot) = b.guards().slot() else { return out.fail(gitvault_git_http::access::BUSY).await };
        let deadline = Instant::now() + b.settings().timeout;
        let mut child = match b.transport().upload_pack(repo.info.id, self.protocol.as_deref(), UploadMode::Session).await {
            Ok(c) => c,
            Err(_) => return out.fail("Internal server error.").await,
        };
        let (Some(mut stdin), Some(mut stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return out.fail("Internal server error.").await;
        };
        let feed = async move {
            let _ = tokio::io::copy(&mut input, &mut stdin).await;
            let _ = stdin.shutdown().await;
        };
        let mut writer = out.w.make_writer();
        let relay = async {
            let r = tokio::io::copy(&mut stdout, &mut writer).await;
            let _ = writer.flush().await;
            r
        };
        // Done when git's output ends; the client's input may stay open.
        let finished = tokio::time::timeout_at(deadline, async {
            tokio::select! {
                r = relay => r.is_ok(),
                _ = async { feed.await; std::future::pending::<()>().await } => false,
            }
        })
        .await;
        let code = match finished {
            Ok(true) => match child.wait().await {
                Ok(exit) if exit.success() => 0,
                _ => 1,
            },
            _ => {
                child.kill().await;
                1
            }
        };
        out.finish(code).await;
    }

    /// `git-receive-pack`: the advertisement, then the push through
    /// [`PushReceiver`] and the report-status.
    async fn receive(&self, repo: &GitRepo, principal: &Principal, input: Reader<'_>, out: Output) {
        let b = &*self.backend;
        let Some(_slot) = b.guards().slot() else { return out.fail(gitvault_git_http::access::BUSY).await };
        let settings = b.settings();
        let deadline = Instant::now() + settings.timeout;
        let advertisement = match b.transport().ref_advertisement(repo.info.id, Service::ReceivePack, None).await {
            Ok(a) => a,
            Err(_) => return out.fail("Internal server error.").await,
        };
        if !out.stdout(&advertisement).await {
            return;
        }
        let head = ReceiveRequest::read_head(input, settings.max_command_bytes);
        let (req, pack) = match tokio::time::timeout_at(deadline, head).await {
            Ok(Ok(x)) => x,
            Ok(Err(e)) => return out.fail(&e.to_string()).await,
            Err(_) => return out.fail("The git operation timed out.").await,
        };
        if req.commands.is_empty() {
            return out.finish(0).await;
        }
        let (report_status, sideband) = (req.report_status(), req.sideband());
        let lock = b.guards().push_lock(repo.info.id);
        let report = {
            let _guard = lock.lock().await;
            PushReceiver::new(b, repo, principal).receive(req, pack, deadline).await
        };
        out.stdout(&report.encode(report_status, sideband)).await;
        out.finish(0).await;
    }
}
