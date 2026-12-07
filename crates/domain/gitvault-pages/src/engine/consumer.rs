//! What queues builds: pushes (an outbox consumer) and build requests (the
//! [`PagesBuilder`] port of the API).


use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;
use gitvault_core::outbox::{HandlerError, OutboxHandler, OutboxPayload, OutboxRecord, UnixMillis};

use super::queue::{BuildQueue, BuildRequest, Enqueued};
use crate::ports::{PagesBuilder, PagesRepoFacts, PagesStore};

/// The outbox consumer for pushes (legacy `HydroPagesOnPushJob` and
/// `Repository#rebuild_pages`): a `RefUpdated` event that moves a site's
/// source branch queues a build of the pushed commit, recorded for the
/// pusher (`None` for deploy keys).
///
/// Builds are queued only for sites that exist and are not deleted, use
/// the `legacy` build type (workflow sites are built by Actions), and whose
/// plan supports Pages and owner is not spammy. Unlike legacy, a push never
/// creates a site: Pages must have been enabled through the API.
/// Deleting the branch builds nothing.
///
/// Idempotent: the queue drops a request whose key (`pages-push:<event
/// id>`) it has seen, so a redelivered event queues nothing new.
pub struct PushTrigger<P, F, Q> {
    pub pages: P,
    pub facts: F,
    pub queue: Q,
    /// [`crate::settings::PagesSettings::build_types_enabled`].
    pub build_types_enabled: bool,
}

impl<P: PagesStore, F: PagesRepoFacts, Q: BuildQueue> PushTrigger<P, F, Q> {
    /// Handles one outbox record.
    ///
    /// # Parameters:
    /// - `record`: the record.
    ///
    /// # Returns
    /// The queue id when a build was queued.
    ///
    /// # Errors
    /// On storage failures (the relay retries the record).
    pub async fn trigger(&self, record: &OutboxRecord) -> Result<Option<u64>, StorageError> {
        let env = &record.envelope;
        let OutboxPayload::RefUpdated { ref_name, after, .. } = &env.payload else { return Ok(None) };
        let Some(branch) = ref_name.as_str().strip_prefix("refs/heads/") else { return Ok(None) };
        if after.is_zero() {
            return Ok(None);
        }
        let Some(page) = self.pages.page_for_repo(env.repo).await? else { return Ok(None) };
        if page.deleted_at.is_some() || page.workflow_build_enabled(self.build_types_enabled) {
            return Ok(None);
        }
        let Some(f) = self.facts.facts(env.repo).await? else { return Ok(None) };
        if !f.plan_supports_pages || f.owner_spammy || page.source_branch(f.primary, &f.default_branch) != branch {
            return Ok(None);
        }
        let request = BuildRequest {
            page_id: page.id,
            repo: env.repo,
            ref_name: Some(branch.to_owned()),
            commit: Some(after.as_str().to_owned()),
            pusher_id: env.actor,
            dedupe_key: Some(format!("pages-push:{}", record.id.0)),
        };
        match self.queue.enqueue(request, UnixMillis::now()).await? {
            Enqueued::Queued(id) => Ok(Some(id)),
            Enqueued::Duplicate => Ok(None),
        }
    }
}

impl<P, F, Q> OutboxHandler for PushTrigger<P, F, Q>
where
    P: PagesStore,
    F: PagesRepoFacts,
    Q: BuildQueue,
{
    fn name(&self) -> &'static str {
        "pages"
    }

    async fn handle<'a>(&'a self, record: &'a OutboxRecord) -> Result<(), HandlerError> {
        self.trigger(record).await.map(|_| ()).map_err(|e| HandlerError::Retryable(format!("{e:?}")))
    }
}

/// The [`PagesBuilder`] port over the build queue (`rebuild_pages` queues
/// a `PageBuildJob`): a build of the site's source branch as configured
/// when the job runs, recorded for the actor. The build row appears when
/// the worker starts it, as in legacy.
pub struct QueueingBuilder<Q> {
    pub queue: Q,
}

impl<Q: BuildQueue> QueueingBuilder<Q> {
    async fn queue_build(&self, repo: RepoId, page_id: u64, actor_id: Option<u64>) -> Result<(), StorageError> {
        let request = BuildRequest { page_id, repo, ref_name: None, commit: None, pusher_id: actor_id, dedupe_key: None };
        self.queue.enqueue(request, UnixMillis::now()).await.map(|_| ())
    }
}

impl<Q: BuildQueue> PagesBuilder for QueueingBuilder<Q> {
    async fn rebuild(&self, repo: RepoId, page_id: u64, actor_id: Option<u64>, skip_build: bool) -> Result<(), StorageError> {
        if skip_build {
            return Ok(());
        }
        self.queue_build(repo, page_id, actor_id).await
    }
}
