//! Outbox consumer: records audit entries for outbox envelopes (fundamental 08).
//!
//! Today only `RefUpdated` has an audit counterpart: it becomes a `git.push`
//! git event. Issue and comment envelopes have no catalogued audit action
//! and are acknowledged without effect.
//!
//! Idempotency comes from the entry id: the `_document_id` is derived from
//! the outbox event id, and the recorder replaces an entry with the same id,
//! so a redelivered envelope rewrites the same entry instead of adding one.
//! No processed-id table is needed (an [`gitvault_core::outbox::Idempotent`]
//! wrapper still works if the store prefers one).
//!
//! The envelope carries no request facts, so these entries have no
//! `actor_ip`, user agent or token fields (see the crate docs, gaps).

use std::future::Future;

use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;
use gitvault_core::outbox::{HandlerError, OutboxHandler, OutboxPayload, OutboxRecord};

use crate::entry::{prepare, Named, NoGeo, RepoRef, RequestContext};
use crate::events;
use crate::recorder::{AuditRecorder, RecordError};

/// What the consumer needs to describe a repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoFacts {
    pub repo: RepoRef,
    /// The owning organization, when there is one.
    pub org: Option<Named>,
    /// The organization's enterprise.
    pub business: Option<Named>,
}

/// Looks up names for ids at handling time (jobs carry ids, not state).
pub trait AuditDirectory: Send + Sync {
    fn repo(&self, id: RepoId) -> impl Future<Output = Result<Option<RepoFacts>, StorageError>> + Send + '_;
    fn user(&self, id: u64) -> impl Future<Output = Result<Option<Named>, StorageError>> + Send + '_;
}

/// The `_document_id` of the entry for an outbox event.
pub fn document_id_for(record: &OutboxRecord) -> String {
    format!("outbox-{}", record.id.0)
}

pub struct AuditOutboxHandler<D, R> {
    pub directory: D,
    pub recorder: R,
}

impl<D, R> AuditOutboxHandler<D, R> {
    pub fn new(directory: D, recorder: R) -> Self {
        Self { directory, recorder }
    }
}

fn retry(e: StorageError) -> HandlerError {
    HandlerError::Retryable(format!("{e:?}"))
}

#[allow(clippy::manual_async_fn)] // explicit `Send` future, as the trait requires
impl<D: AuditDirectory, R: AuditRecorder> OutboxHandler for AuditOutboxHandler<D, R> {
    fn name(&self) -> &'static str {
        "audit_log"
    }

    fn handle<'a>(&'a self, record: &'a OutboxRecord) -> impl Future<Output = Result<(), HandlerError>> + Send + 'a {
        async move {
            let env = &record.envelope;
            let OutboxPayload::RefUpdated { ref_name, before, after, .. } = &env.payload else {
                return Ok(());
            };
            // A repository deleted since the push cannot be described; the
            // `repo.destroy` entry records its end.
            let Some(facts) = self.directory.repo(env.repo).await.map_err(retry)? else {
                return Ok(());
            };
            let actor = match env.actor {
                Some(id) => self.directory.user(id).await.map_err(retry)?,
                None => None,
            };
            let mut ev = events::git_push(&facts.repo, facts.org.clone(), actor, ref_name.as_str(), before.as_str(), after.as_str())
                .business(facts.business.clone());
            ev.document_id = Some(document_id_for(record));
            ev.timestamp_override = Some(env.occurred_at.0 as i64);
            let entry = prepare(ev, &RequestContext::default(), env.occurred_at.0 as i64, &NoGeo);
            self.recorder.record(entry).await.map_err(|RecordError::Unavailable(m)| HandlerError::Retryable(m))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::MemAuditLog;
    use gitvault_core::outbox::{EventId, IssueAction, OutboxEnvelope, UnixMillis};
    use gitvault_core::refs::{Oid, RefName};
    use std::sync::Mutex;

    #[derive(Default)]
    struct Dir {
        down: Mutex<bool>,
    }

    impl AuditDirectory for Dir {
        fn repo(&self, id: RepoId) -> impl Future<Output = Result<Option<RepoFacts>, StorageError>> + Send + '_ {
            let r = if *self.down.lock().unwrap() {
                Err(StorageError::Unavailable)
            } else if id.get() == 42 {
                Ok(Some(RepoFacts {
                    repo: RepoRef::new("octo/hello", 42, false),
                    org: Some(Named::new("octo", 8)),
                    business: Some(Named::new("acme", 1)),
                }))
            } else {
                Ok(None)
            };
            std::future::ready(r)
        }
        fn user(&self, id: u64) -> impl Future<Output = Result<Option<Named>, StorageError>> + Send + '_ {
            std::future::ready(Ok((id == 7).then(|| Named::new("octocat", 7))))
        }
    }

    fn rec(id: u64, repo: u64, payload: OutboxPayload) -> OutboxRecord {
        OutboxRecord {
            id: EventId(id),
            envelope: OutboxEnvelope {
                repo: RepoId::new(repo).unwrap(),
                occurred_at: UnixMillis(1_700_000_000_000),
                actor: Some(7),
                payload,
            },
        }
    }

    fn push() -> OutboxPayload {
        OutboxPayload::RefUpdated {
            ref_name: RefName::new("refs/heads/main").unwrap(),
            before: Oid::new(&"0".repeat(40)).unwrap(),
            after: Oid::new(&"b".repeat(40)).unwrap(),
            forced: None,
        }
    }

    #[tokio::test]
    async fn ref_updates_become_git_push_entries_once() {
        let log = MemAuditLog::default();
        let h = AuditOutboxHandler::new(Dir::default(), &log);
        let r = rec(5, 42, push());
        h.handle(&r).await.unwrap();
        h.handle(&r).await.unwrap();
        let all = log.all();
        assert_eq!(all.len(), 1);
        let e = &all[0];
        assert_eq!(e.action, "git.push");
        assert_eq!(e.document_id, "outbox-5");
        assert_eq!(e.timestamp, 1_700_000_000_000);
        assert_eq!(e.actor, Some(Named::new("octocat", 7)));
        assert_eq!(e.business, Some(Named::new("acme", 1)));
        assert_eq!(e.data["repository"], serde_json::json!("octo/hello"));
        assert_eq!(e.data["ref"], serde_json::json!("refs/heads/main"));
    }

    #[tokio::test]
    async fn other_payloads_and_missing_repos_are_acknowledged() {
        let log = MemAuditLog::default();
        let h = AuditOutboxHandler::new(Dir::default(), &log);
        let issue = OutboxPayload::IssueEvent {
            issue_id: 1,
            pull_request: false,
            action: IssueAction::Opened,
            body: None,
            previous_body: None,
        };
        h.handle(&rec(1, 42, issue)).await.unwrap();
        h.handle(&rec(2, 43, push())).await.unwrap();
        assert!(log.all().is_empty());
    }

    #[tokio::test]
    async fn storage_outages_are_retryable() {
        let log = MemAuditLog::default();
        let dir = Dir::default();
        *dir.down.lock().unwrap() = true;
        let h = AuditOutboxHandler::new(dir, &log);
        assert!(matches!(h.handle(&rec(1, 42, push())).await, Err(HandlerError::Retryable(_))));
        assert_eq!(h.name(), "audit_log");
    }
}
