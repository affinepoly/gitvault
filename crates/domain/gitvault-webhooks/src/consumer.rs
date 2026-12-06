//! Outbox consumer: `OutboxEvent` rows to webhook deliveries.
//!
//! Legacy fan-out: a push queues `Hook::Event::PushEvent`
//! (`webhooks/domain.rb:20-27`), and `HydroRepositoryHooksOnPushJob`
//! (`packages/repository_hooks/app/jobs/hydro_repository_hooks_on_push_job.rb:8-26`)
//! queues a `create` event for a created ref and a `delete` event for a
//! deleted one. Each event gets its own GUID and goes to every active hook
//! that `call?`s it (`hook/event.rb:415-440`, `823-842`).
//!
//! Fundamental 08: the consumer is idempotent by outbox row id. Deliveries
//! are external effects and cannot share a transaction with the processed-id
//! record, so a crash between the two re-sends the delivery with the same
//! GUID (at-least-once, as legacy).

use std::future::Future;

use gitvault_core::ports::OutboxEvent;
use gitvault_core::RepoId;

use crate::delivery::{self, DeliveryPolicy, DeliveryRecord, HttpSender, Resolver};
use crate::hook::Hook;
use crate::payload::{self, Envelope, RefUpdate, RepoInfo};

/// The outbox kind written by `UpdateRefService` (`gitvault-core/src/service.rs`).
pub const REF_UPDATED: &str = "ref.updated";

/// Hooks that may receive events for a repository: its own `web`/`cli` hooks,
/// its owner organization's and business's hooks, and installed apps' hooks.
/// The consumer filters them with `Hook::call`.
pub trait HookStore {
    fn hooks_for_repo<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Vec<Hook>, String>> + Send + 'a;
}

/// Data the outbox row does not carry.
pub trait PushContext {
    /// The full ref update for an outbox row: `before` (from `ref_history`,
    /// written in the same transaction), the pusher, and fast-forward status.
    /// `None` if it cannot be found.
    fn ref_update<'a>(&'a self, event_id: u64, event: &'a OutboxEvent) -> impl Future<Output = Result<Option<RefUpdate>, String>> + Send + 'a;
    /// `None` if the repository is gone (legacy: `deliverable?` is false).
    fn repo_info<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Option<RepoInfo>, String>> + Send + 'a;
}

/// Delivery GUIDs. Legacy uses a time-based UUID (`event.rb:337`).
pub trait GuidSource {
    fn next_guid(&self) -> String;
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
    Delivered(Vec<DeliveryRecord>),
}

/// Errors are `Retryable` in the sense of fundamental 04: the row stays
/// unprocessed and the relay retries it. Failed HTTP deliveries are not errors;
/// they are recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConsumerError {
    Port(String),
    MissingRefUpdate { event_id: u64 },
}

pub struct OutboxConsumer<H, C, G, L, P, S, R> {
    pub hooks: H,
    pub context: C,
    pub guids: G,
    pub log: L,
    pub processed: P,
    pub sender: S,
    pub resolver: R,
    pub policy: DeliveryPolicy,
}

impl<H, C, G, L, P, S, R> OutboxConsumer<H, C, G, L, P, S, R>
where
    H: HookStore,
    C: PushContext,
    G: GuidSource,
    L: DeliveryLog,
    P: ProcessedEvents,
    S: HttpSender,
    R: Resolver,
{
    /// Builds the envelopes for one ref update: `push`, then `create` or `delete`.
    pub fn envelopes(&self, repo: &RepoInfo, update: &RefUpdate) -> Vec<Envelope> {
        let mut out = vec![Envelope {
            event: "push".into(),
            action: None,
            guid: self.guids.next_guid(),
            payload: payload::push_payload(repo, update),
        }];
        if update.created() {
            out.push(Envelope { event: "create".into(), action: None, guid: self.guids.next_guid(), payload: payload::create_payload(repo, update) });
        }
        if update.deleted() {
            out.push(Envelope { event: "delete".into(), action: None, guid: self.guids.next_guid(), payload: payload::delete_payload(repo, update) });
        }
        out
    }

    pub async fn handle(&self, event_id: u64, event: &OutboxEvent) -> Result<Outcome, ConsumerError> {
        let port = ConsumerError::Port;
        if self.processed.is_processed(event_id).await.map_err(port)? {
            return Ok(Outcome::AlreadyProcessed);
        }
        if event.kind != REF_UPDATED {
            self.processed.mark_processed(event_id).await.map_err(port)?;
            return Ok(Outcome::Skipped);
        }
        let Some(repo) = self.context.repo_info(event.repo).await.map_err(port)? else {
            self.processed.mark_processed(event_id).await.map_err(port)?;
            return Ok(Outcome::Skipped);
        };
        let update = self
            .context
            .ref_update(event_id, event)
            .await
            .map_err(port)?
            .ok_or(ConsumerError::MissingRefUpdate { event_id })?;
        let hooks = self.hooks.hooks_for_repo(event.repo).await.map_err(port)?;

        let mut records = Vec::new();
        for envelope in self.envelopes(&repo, &update) {
            for hook in hooks.iter().filter(|h| h.call(&envelope.event)) {
                let record = delivery::deliver(hook, &envelope, false, &self.sender, &self.resolver, &self.policy).await;
                self.log.record(&envelope, &record).await.map_err(port)?;
                records.push(record);
            }
        }
        self.processed.mark_processed(event_id).await.map_err(port)?;
        Ok(Outcome::Delivered(records))
    }
}

#[cfg(test)]
#[allow(clippy::manual_async_fn)] // trait impls mirror the port signatures
mod tests {
    use super::*;
    use crate::delivery::testing::{public, FakeSender, FakeResolver};
    use crate::events::TargetKind;
    use crate::hook::HookTarget;
    use crate::payload::{Pusher, NULL_OID};
    use gitvault_core::{Oid, RefName};
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Mutex;

    struct Hooks(Vec<Hook>);
    impl HookStore for Hooks {
        fn hooks_for_repo<'a>(&'a self, _repo: RepoId) -> impl Future<Output = Result<Vec<Hook>, String>> + Send + 'a {
            async move { Ok(self.0.clone()) }
        }
    }

    struct Ctx {
        before: &'static str,
        repo_exists: bool,
    }
    impl PushContext for Ctx {
        fn ref_update<'a>(&'a self, _id: u64, e: &'a OutboxEvent) -> impl Future<Output = Result<Option<RefUpdate>, String>> + Send + 'a {
            async move {
                Ok(Some(RefUpdate {
                    ref_name: e.ref_name.as_str().to_string(),
                    before: Oid::new(self.before).unwrap(),
                    after: e.new_oid.clone(),
                    pusher: Some(Pusher { login: "octo".into(), email: None }),
                    fast_forward: Some(true),
                }))
            }
        }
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
    }

    #[derive(Default)]
    struct Guids(AtomicU32);
    impl GuidSource for Guids {
        fn next_guid(&self) -> String {
            format!("guid-{}", self.0.fetch_add(1, Ordering::SeqCst))
        }
    }

    #[derive(Default)]
    struct Log(Mutex<Vec<(String, u64)>>);
    impl DeliveryLog for Log {
        fn record<'a>(&'a self, e: &'a Envelope, r: &'a DeliveryRecord) -> impl Future<Output = Result<(), String>> + Send + 'a {
            self.0.lock().unwrap().push((e.event.clone(), r.hook_id));
            async { Ok(()) }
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

    fn consumer(before: &'static str, hooks: Vec<Hook>) -> OutboxConsumer<Hooks, Ctx, Guids, Log, Processed, FakeSender, FakeResolver> {
        OutboxConsumer {
            hooks: Hooks(hooks),
            context: Ctx { before, repo_exists: true },
            guids: Guids::default(),
            log: Log::default(),
            processed: Processed::default(),
            sender: FakeSender::default(),
            resolver: public(),
            policy: DeliveryPolicy::default(),
        }
    }

    fn event(kind: &'static str) -> OutboxEvent {
        OutboxEvent {
            kind,
            repo: RepoId::new(42).unwrap(),
            ref_name: RefName::new("refs/heads/main").unwrap(),
            new_oid: Oid::new(&"b".repeat(40)).unwrap(),
        }
    }

    fn header<'a>(h: &'a [(String, String)], n: &str) -> &'a str {
        h.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str()).unwrap()
    }

    #[tokio::test]
    async fn push_fans_out_to_subscribed_active_hooks_once() {
        let a = "a".repeat(40);
        let before: &'static str = Box::leak(a.into_boxed_str());
        let mut inactive = hook(3, &["push"]);
        inactive.active = false;
        let c = consumer(before, vec![hook(1, &["push"]), hook(2, &["issues"]), inactive, hook(4, &["*"])]);
        let Outcome::Delivered(records) = c.handle(10, &event(REF_UPDATED)).await.unwrap() else { panic!() };
        assert_eq!(records.iter().map(|r| r.hook_id).collect::<Vec<_>>(), [1, 4]);
        assert!(records.iter().all(|r| r.guid == "guid-0" && r.event == "push"));
        let sent = c.sender.sent.lock().unwrap().clone();
        let body: serde_json::Value = serde_json::from_slice(&sent[0].body).unwrap();
        assert_eq!(body["before"], before);
        assert_eq!(body["after"], "b".repeat(40));
        assert_eq!(header(&sent[0].headers, "X-GitVault-Event"), "push");
        assert_eq!(header(&sent[0].headers, "X-GitVault-Hook-ID"), "1");
        assert_eq!(c.handle(10, &event(REF_UPDATED)).await.unwrap(), Outcome::AlreadyProcessed);
        assert_eq!(c.sender.sent.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn created_ref_also_sends_create() {
        let c = consumer(NULL_OID, vec![hook(1, &["push", "create", "delete"])]);
        let Outcome::Delivered(records) = c.handle(1, &event(REF_UPDATED)).await.unwrap() else { panic!() };
        let events: Vec<_> = records.iter().map(|r| (r.event.as_str(), r.guid.as_str())).collect();
        assert_eq!(events, [("push", "guid-0"), ("create", "guid-1")]);
        assert_eq!(c.log.0.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn skips_other_kinds_and_missing_repos() {
        let c = consumer(NULL_OID, vec![hook(1, &["push"])]);
        assert_eq!(c.handle(1, &event("other")).await.unwrap(), Outcome::Skipped);
        let mut c = consumer(NULL_OID, vec![hook(1, &["push"])]);
        c.context.repo_exists = false;
        assert_eq!(c.handle(2, &event(REF_UPDATED)).await.unwrap(), Outcome::Skipped);
        assert!(c.sender.sent.lock().unwrap().is_empty());
    }
}
