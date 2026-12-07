//! Production adapters the consumers need that no other crate provides yet:
//! the webhooks `RepoContext` and the outbox handler that runs the
//! notifications consumer. HTTP, DNS and mail are in `gitvault-outbound`.

use std::future::Future;

use gitvault_core::outbox::{HandlerError, OutboxHandler, OutboxRecord};
use gitvault_core::RepoId;
use gitvault_notify::ports::{Directory, Outgoing};
use gitvault_notify::UnixTime;
use gitvault_repos::model::Visibility;
use gitvault_store_mysql::accounts::MysqlUserStore;
use gitvault_store_mysql::notify::MysqlNotifyConsumer;
use gitvault_store_mysql::repos::MysqlRepoStore;
use gitvault_users::{UserId, UserStore};
use gitvault_webhooks::consumer::RepoContext;
use gitvault_webhooks::payload::{Pusher, RepoInfo};

/// Current repository and pusher state for webhook payloads (fundamental
/// 08, decision 5), from the repositories and users stores.
pub struct MysqlRepoContext {
    pub repos: MysqlRepoStore,
    pub users: MysqlUserStore,
    /// `GITVAULT_WEB_BASE`.
    pub base_url: String,
}

impl MysqlRepoContext {
    async fn info(&self, repo: RepoId) -> Result<Option<RepoInfo>, String> {
        let Some(r) = self.repos.get_async(repo).await.map_err(|e| format!("{e:?}"))? else { return Ok(None) };
        if !r.active {
            return Ok(None);
        }
        Ok(Some(RepoInfo {
            id: r.id.get(),
            name: r.name,
            owner_login: r.owner_login,
            private: r.visibility != Visibility::Public,
            default_branch: r.default_branch,
            description: r.description,
            base_url: self.base_url.clone(),
        }))
    }

    async fn find_pusher(&self, actor: u64) -> Result<Option<Pusher>, String> {
        let user = self.users.get(UserId(actor)).await.map_err(|e| format!("{e:?}"))?;
        // The users adapter does not expose the primary email here; legacy
        // push payloads carry it (`push_payload.rb`). See the crate report.
        Ok(user.map(|u| Pusher { login: u.login, email: None }))
    }
}

impl RepoContext for MysqlRepoContext {
    fn repo_info<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Option<RepoInfo>, String>> + Send + 'a {
        self.info(repo)
    }

    fn pusher<'a>(&'a self, actor: u64) -> impl Future<Output = Result<Option<Pusher>, String>> + Send + 'a {
        self.find_pusher(actor)
    }
}

/// Runs the notifications consumer for each relayed record. Records that do
/// not notify (ref updates) are accepted untouched. Storage errors are
/// retryable; the runtime's attempt cap dead-letters a row that keeps
/// failing.
pub struct NotifyHandler<D, O> {
    pub consumer: MysqlNotifyConsumer,
    pub directory: D,
    pub outgoing: O,
}

impl<D: Directory + Sync, O: Outgoing + Sync> OutboxHandler for NotifyHandler<D, O> {
    fn name(&self) -> &'static str {
        "notifications"
    }

    async fn handle<'a>(&'a self, record: &'a OutboxRecord) -> Result<(), HandlerError> {
        let Some(ev) = gitvault_notify::consumer::decode(record) else { return Ok(()) };
        let now = UnixTime((gitvault_core::outbox::UnixMillis::now().0 / 1000) as i64);
        match self.consumer.handle(&ev, now, &self.directory, &self.outgoing).await {
            Ok(_) => Ok(()),
            Err(e) => Err(HandlerError::Retryable(format!("{e:?}"))),
        }
    }
}
