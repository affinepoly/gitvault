//! Outbox consumer: `RefUpdated` envelopes to webhook deliveries.
//!
//! Legacy fan-out: a push queues `Hook::Event::PushEvent`
//! (`webhooks/domain.rb:20-27`), and `HydroRepositoryHooksOnPushJob`
//! (`packages/repository_hooks/app/jobs/hydro_repository_hooks_on_push_job.rb:8-26`)
//! queues a `create` event for a created ref and a `delete` event for a
//! deleted one. Each event gets its own GUID and goes to every active hook
//! that `call?`s it (`hook/event.rb:415-440`, `823-842`).
//!
//! Fundamental 08: the consumer is idempotent by outbox event id. It does
//! not send: it puts one job per (envelope, hook) on the
//! [`DeliveryQueue`], and the [`crate::worker::DeliveryWorker`] sends,
//! records and retries. GUIDs derive from the event id and the envelope's
//! position, so a consumer that runs twice (a crash before the processed
//! marker) queues nothing new (the queue deduplicates first deliveries by
//! hook and guid), and any re-send carries the same `X-GitVault-Delivery`
//! for receivers to deduplicate. (Legacy uses a fresh time-based UUID per
//! delivery, `event.rb:337`.)
//!
//! The envelope carries `before`, `after`, the actor and `forced`, so the
//! consumer no longer reads `ref_history` to rebuild the update.

use std::future::Future;

use gitvault_core::outbox::{EventId, HandlerError, OutboxHandler, OutboxPayload, OutboxRecord};
use gitvault_core::RepoId;

use crate::delivery::DeliveryRecord;
use crate::hook::Hook;
use crate::payload::{self, Envelope, Pusher, RefUpdate, RepoInfo};
use crate::queue::{DeliveryQueue, NewDelivery};

/// The outbox kind written by `UpdateRefService` (`gitvault-core/src/service.rs`).
pub const REF_UPDATED: &str = gitvault_core::outbox::kind::REF_UPDATED;

/// Hooks that may receive events for a repository: its own `web`/`cli` hooks,
/// its owner organization's and business's hooks, and installed apps' hooks.
/// The consumer filters them with `Hook::call`.
pub trait HookStore {
    fn hooks_for_repo<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Vec<Hook>, String>> + Send + 'a;
}

/// Current state the consumer loads when it runs (fundamental 08, decision 5).
pub trait RepoContext {
    /// `None` if the repository is gone (legacy: `deliverable?` is false).
    fn repo_info<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Option<RepoInfo>, String>> + Send + 'a;
    /// The pusher for an actor id. `None` for a deploy key or unknown actor.
    fn pusher<'a>(&'a self, actor: u64) -> impl Future<Output = Result<Option<Pusher>, String>> + Send + 'a;
}

/// Delivery GUIDs, stable per (event, envelope index) so a redelivered event
/// reuses them.
pub trait GuidSource {
    fn guid(&self, event: EventId, index: u32) -> String;
}

/// UUID-shaped GUIDs derived from the event id and index.
#[derive(Clone, Copy, Debug, Default)]
pub struct DerivedGuids;

impl GuidSource for DerivedGuids {
    fn guid(&self, event: EventId, index: u32) -> String {
        let id = event.0;
        format!("{:08x}-{:04x}-{:04x}-8000-{:012x}", (id >> 32) as u32, (id >> 16) & 0xffff, id & 0xffff, index)
    }
}

/// Stores delivery records with their envelope, for listing and redelivery.
pub trait DeliveryLog {
    fn record<'a>(&'a self, envelope: &'a Envelope, record: &'a DeliveryRecord) -> impl Future<Output = Result<(), String>> + Send + 'a;
}

/// Processed outbox ids (fundamental 08, decision 4).
pub trait ProcessedEvents {
    fn is_processed<'a>(&'a self, event_id: u64) -> impl Future<Output = Result<bool, String>> + Send + 'a;
    fn mark_processed<'a>(&'a self, event_id: u64) -> impl Future<Output = Result<(), String>> + Send + 'a;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    AlreadyProcessed,
    /// Not a kind this consumer handles, or the repository is gone.
    Skipped,
    /// `(hook id, guid, event)` of each queued delivery.
    Queued(Vec<(u64, String, String)>),
}

/// Errors are `Retryable` in the sense of fundamental 04: the row stays
/// unprocessed and the relay retries it. Failed HTTP deliveries are not errors;
/// they are recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConsumerError {
    Port(String),
}

pub struct OutboxConsumer<H, C, G, Q, P> {
    pub hooks: H,
    pub context: C,
    pub guids: G,
    /// Where deliveries go; the delivery worker sends them.
    pub queue: Q,
    pub processed: P,
}

impl<H, C, G, Q, P> OutboxConsumer<H, C, G, Q, P>
where
    H: HookStore,
    C: RepoContext,
    G: GuidSource,
    Q: DeliveryQueue,
    P: ProcessedEvents,
{
    /// Builds the envelopes for one ref update: `push`, then `create` or `delete`.
    pub fn envelopes(&self, event: EventId, repo: &RepoInfo, update: &RefUpdate) -> Vec<Envelope> {
        let mut out = vec![Envelope {
            event: "push".into(),
            action: None,
            guid: self.guids.guid(event, 0),
            payload: payload::push_payload(repo, update),
        }];
        if update.created() {
            out.push(Envelope { event: "create".into(), action: None, guid: self.guids.guid(event, 1), payload: payload::create_payload(repo, update) });
        }
        if update.deleted() {
            out.push(Envelope { event: "delete".into(), action: None, guid: self.guids.guid(event, 1), payload: payload::delete_payload(repo, update) });
        }
        out
    }

    pub async fn handle(&self, record: &OutboxRecord) -> Result<Outcome, ConsumerError> {
        let port = ConsumerError::Port;
        let event_id = record.id.0;
        if self.processed.is_processed(event_id).await.map_err(port)? {
            return Ok(Outcome::AlreadyProcessed);
        }
        let env = &record.envelope;
        let OutboxPayload::RefUpdated { ref_name, before, after, forced } = &env.payload else {
            self.processed.mark_processed(event_id).await.map_err(port)?;
            return Ok(Outcome::Skipped);
        };
        let Some(repo) = self.context.repo_info(env.repo).await.map_err(port)? else {
            self.processed.mark_processed(event_id).await.map_err(port)?;
            return Ok(Outcome::Skipped);
        };
        let pusher = match env.actor {
            Some(actor) => self.context.pusher(actor).await.map_err(port)?,
            None => None,
        };
        let update = RefUpdate {
            ref_name: ref_name.as_str().to_owned(),
            before: before.clone(),
            after: after.clone(),
            pusher,
            fast_forward: forced.map(|f| !f),
        };
        let hooks = self.hooks.hooks_for_repo(env.repo).await.map_err(port)?;

        let mut queued = Vec::new();
        let now = gitvault_core::outbox::UnixMillis::now();
        for envelope in self.envelopes(record.id, &repo, &update) {
            for hook in hooks.iter().filter(|h| h.call(&envelope.event)) {
                let Some(hook_id) = hook.id else { continue };
                let job = NewDelivery { hook_id, envelope: envelope.clone(), redelivery: false };
                self.queue.enqueue(job, now).await.map_err(|e| ConsumerError::Port(format!("{e:?}")))?;
                queued.push((hook_id, envelope.guid.clone(), envelope.event.clone()));
            }
        }
        self.processed.mark_processed(event_id).await.map_err(port)?;
        Ok(Outcome::Queued(queued))
    }
}

/// Plugs the consumer into the core relay. Port errors are retryable.
#[allow(clippy::manual_async_fn)] // explicit `Send` future, as the trait requires
impl<H, C, G, Q, P> OutboxHandler for OutboxConsumer<H, C, G, Q, P>
where
    H: HookStore + Sync,
    C: RepoContext + Sync,
    G: GuidSource + Sync,
    Q: DeliveryQueue,
    P: ProcessedEvents + Sync,
{
    fn name(&self) -> &'static str {
        "webhooks"
    }

    fn handle<'a>(&'a self, record: &'a OutboxRecord) -> impl Future<Output = Result<(), HandlerError>> + Send + 'a {
        async move {
            match OutboxConsumer::handle(self, record).await {
                Ok(_) => Ok(()),
                Err(ConsumerError::Port(e)) => Err(HandlerError::Retryable(e)),
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::manual_async_fn)] // trait impls mirror the port signatures
mod tests {
    use super::*;
    use crate::queue::MemDeliveryQueue;
    use crate::events::TargetKind;
    use crate::hook::HookTarget;
    use crate::payload::NULL_OID;
    use gitvault_core::outbox::{IssueAction, OutboxEnvelope, UnixMillis};
    use gitvault_core::{Oid, RefName};
    use std::collections::HashSet;
    use std::sync::Mutex;

    struct Hooks(Vec<Hook>);
    impl HookStore for Hooks {
        fn hooks_for_repo<'a>(&'a self, _repo: RepoId) -> impl Future<Output = Result<Vec<Hook>, String>> + Send + 'a {
            async move { Ok(self.0.clone()) }
        }
    }

    struct Ctx {
        repo_exists: bool,
    }
    impl RepoContext for Ctx {
        fn repo_info<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Option<RepoInfo>, String>> + Send + 'a {
            async move {
                Ok(self.repo_exists.then(|| RepoInfo {
                    id: repo.get(),
                    name: "app".into(),
                    owner_login: "acme".into(),
                    private: false,
                    default_branch: "main".into(),
                    description: None,
                    base_url: "https://gv.test".into(),
                }))
            }
        }
        fn pusher<'a>(&'a self, actor: u64) -> impl Future<Output = Result<Option<Pusher>, String>> + Send + 'a {
            async move { Ok((actor == 7).then(|| Pusher { login: "octo".into(), email: None })) }
        }
    }

    struct Guids;
    impl GuidSource for Guids {
        fn guid(&self, event: EventId, index: u32) -> String {
            format!("guid-{}-{index}", event.0)
        }
    }

    #[derive(Default)]
    struct Processed(Mutex<HashSet<u64>>);
    impl ProcessedEvents for Processed {
        fn is_processed<'a>(&'a self, id: u64) -> impl Future<Output = Result<bool, String>> + Send + 'a {
            let r = self.0.lock().unwrap().contains(&id);
            async move { Ok(r) }
        }
        fn mark_processed<'a>(&'a self, id: u64) -> impl Future<Output = Result<(), String>> + Send + 'a {
            self.0.lock().unwrap().insert(id);
            async { Ok(()) }
        }
    }

    const REPO: HookTarget = HookTarget { kind: TargetKind::Repository, id: 42 };

    fn hook(id: u64, events: &[&str]) -> Hook {
        let mut h = Hook::new_web(REPO, &format!("https://h{id}.example/"), events);
        h.id = Some(id);
        h.set_config("content_type", "json");
        h
    }

    fn consumer(hooks: Vec<Hook>) -> OutboxConsumer<Hooks, Ctx, Guids, MemDeliveryQueue, Processed> {
        OutboxConsumer {
            hooks: Hooks(hooks),
            context: Ctx { repo_exists: true },
            guids: Guids,
            queue: MemDeliveryQueue::default(),
            processed: Processed::default(),
        }
    }

    async fn queued(c: &OutboxConsumer<Hooks, Ctx, Guids, MemDeliveryQueue, Processed>) -> Vec<crate::queue::DeliveryJob> {
        c.queue.claim("t", UnixMillis(u64::MAX / 2), std::time::Duration::from_secs(1), 100).await.unwrap()
    }

    fn push(id: u64, before: &str, actor: Option<u64>) -> OutboxRecord {
        OutboxRecord {
            id: EventId(id),
            envelope: OutboxEnvelope {
                repo: RepoId::new(42).unwrap(),
                occurred_at: UnixMillis(0),
                actor,
                payload: OutboxPayload::RefUpdated {
                    ref_name: RefName::new("refs/heads/main").unwrap(),
                    before: Oid::new(before).unwrap(),
                    after: Oid::new(&"b".repeat(40)).unwrap(),
                    forced: Some(false),
                },
            },
        }
    }

    #[tokio::test]
    async fn push_fans_out_to_subscribed_active_hooks_once() {
        let before = "a".repeat(40);
        let mut inactive = hook(3, &["push"]);
        inactive.active = false;
        let c = consumer(vec![hook(1, &["push"]), hook(2, &["issues"]), inactive, hook(4, &["*"])]);
        let rec = push(10, &before, Some(7));
        let Outcome::Queued(q) = c.handle(&rec).await.unwrap() else { panic!() };
        assert_eq!(q.iter().map(|(h, _, _)| *h).collect::<Vec<_>>(), [1, 4]);
        assert!(q.iter().all(|(_, g, e)| g == "guid-10-0" && e == "push"));
        let jobs = queued(&c).await;
        assert_eq!(jobs[0].envelope.payload["before"], before);
        assert_eq!(jobs[0].envelope.payload["after"], "b".repeat(40));
        assert_eq!(jobs[0].envelope.payload["pusher"]["name"], "octo");
        assert_eq!(c.handle(&rec).await.unwrap(), Outcome::AlreadyProcessed);
        assert_eq!(queued(&c).await.len(), 0, "nothing new queued");
    }

    #[tokio::test]
    async fn created_ref_also_sends_create() {
        let c = consumer(vec![hook(1, &["push", "create", "delete"])]);
        let Outcome::Queued(q) = c.handle(&push(1, NULL_OID, None)).await.unwrap() else { panic!() };
        let events: Vec<_> = q.iter().map(|(_, g, e)| (e.as_str(), g.as_str())).collect();
        assert_eq!(events, [("push", "guid-1-0"), ("create", "guid-1-1")]);
    }

    #[tokio::test]
    async fn rerun_after_crash_queues_nothing_new() {
        let c = consumer(vec![hook(1, &["push"])]);
        let rec = push(5, &"a".repeat(40), Some(7));
        c.handle(&rec).await.unwrap();
        // Crash before the processed marker: forget it and run again.
        c.processed.0.lock().unwrap().clear();
        c.handle(&rec).await.unwrap();
        assert_eq!(c.queue.len(), 1);
    }

    #[tokio::test]
    async fn skips_other_kinds_and_missing_repos() {
        let c = consumer(vec![hook(1, &["push"])]);
        let mut other = push(1, NULL_OID, None);
        other.envelope.payload = OutboxPayload::IssueEvent {
            issue_id: 1,
            pull_request: false,
            action: IssueAction::Opened,
            body: None,
            previous_body: None,
        };
        assert_eq!(c.handle(&other).await.unwrap(), Outcome::Skipped);
        let mut c = consumer(vec![hook(1, &["push"])]);
        c.context.repo_exists = false;
        assert_eq!(c.handle(&push(2, NULL_OID, None)).await.unwrap(), Outcome::Skipped);
        assert!(c.queue.is_empty());
    }

    #[test]
    fn derived_guids_are_uuid_shaped_and_distinct() {
        let a = DerivedGuids.guid(EventId(0x1_0002_0003), 0);
        assert_eq!(a, "00000001-0002-0003-8000-000000000000");
        assert_ne!(a, DerivedGuids.guid(EventId(0x1_0002_0003), 1));
    }
}
