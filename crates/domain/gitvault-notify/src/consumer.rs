//! Outbox consumer skeleton: turns domain events into notifications.
//!
//! Follows fundamental 08: at-least-once delivery, idempotent by event id,
//! jobs load current state (participants, subscriptions, settings) when they
//! run instead of trusting a payload.
//!
//! `decode` maps the core outbox envelope (`gitvault_core::outbox`) to a
//! `NotifyEvent`: `IssueEvent` and `CommentCreated` decode, ref updates do
//! not. The issues and timeline crates do not write these envelopes yet.
//!
//! The processed marker is written after the effects, so a failure part-way
//! re-runs the event. Thread subscriptions and inbox entries are upserts and
//! converge; an email hand-off may repeat (see `ports::ProcessedEvents`).
//!
//! Pipeline per event, mirroring legacy `SubscribeAndNotifyJob` ->
//! notifyd -> `HydroNotifydDeliverWebJob`:
//! 1. subscribe new mentionees to the thread (`Mentionable#subscribe_mentioned`,
//!    mentionable.rb:39-50; team members with `team_mention`),
//! 2. explicit recipients (`recipients::recipients_to_reasons`),
//! 3. subscribers (`subscription::subscribers`),
//! 4. one reason per user (`recipients::compute_recipients`),
//! 5. per-user handlers (`delivery::handlers`): web writes the inbox entry,
//!    email is handed to `Outgoing`.

use gitvault_core::outbox::{IssueAction, OutboxPayload, OutboxRecord};
use gitvault_core::StorageError;

use crate::delivery::{handlers, CommentKind, DeliveryContext, Handler};
use crate::mention::mention_diff;
use crate::ports::{Directory, EntryStore, Outgoing, ProcessedEvents, SettingsStore, SubscriptionStore};
use crate::reason::Reason;
use crate::recipients::{compute_recipients, recipients_to_reasons, Exclusions, ExplicitInput, Recipient, ResolvedTeam, Trigger};
use crate::subscription::{apply_subscribe, subscribe_options, subscribers};
use crate::thread::{apply_delivery, Delivery};
use crate::{IssueId, ThreadRef, ThreadType, UnixTime, UserId};

/// A notification-relevant domain event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotifyEvent {
    /// Unique outbox row id; the idempotency key.
    pub id: u64,
    pub thread: ThreadRef,
    pub trigger: Trigger,
    /// Legacy subject class name for reason precedence ("Issue", "PullRequest",
    /// "IssueComment", ...).
    pub subject_type: String,
    pub comment: CommentKind,
    pub actor: Option<UserId>,
    pub previous_body: Option<String>,
    pub current_body: Option<String>,
    pub occurred_at: UnixTime,
}

/// Maps a relayed outbox record to a notification event. `None` for kinds
/// that do not notify (ref updates).
pub fn decode(record: &OutboxRecord) -> Option<NotifyEvent> {
    let env = &record.envelope;
    let (issue_id, trigger, subject_type, comment, previous_body, current_body) = match &env.payload {
        OutboxPayload::RefUpdated { .. } | OutboxPayload::IssueChanged { .. } | OutboxPayload::RepositoryChanged => {
            return None
        }
        OutboxPayload::IssueEvent { issue_id, pull_request, action, body, previous_body } => {
            let trigger = match action {
                IssueAction::Opened => Trigger::Create,
                IssueAction::Edited => Trigger::Update,
                IssueAction::Closed => Trigger::Closed,
                IssueAction::Reopened => Trigger::Reopened,
            };
            let subject = if *pull_request { "PullRequest" } else { "Issue" };
            (*issue_id, trigger, subject, CommentKind::Other, previous_body.clone(), body.clone())
        }
        OutboxPayload::CommentCreated { issue_id, body, .. } => {
            (*issue_id, Trigger::Create, "IssueComment", CommentKind::IssueComment, None, Some(body.clone()))
        }
    };
    Some(NotifyEvent {
        id: record.id.0,
        // Pull requests notify on their backing issue's thread.
        thread: ThreadRef::issue(env.repo, IssueId(issue_id)),
        trigger,
        subject_type: subject_type.to_owned(),
        comment,
        actor: env.actor.map(UserId),
        previous_body,
        current_body,
        occurred_at: UnixTime((env.occurred_at.0 / 1000) as i64),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Duplicate,
    Delivered(Vec<Recipient>),
}

pub struct Consumer<'a, S, E, T, D, P, O> {
    pub subs: &'a S,
    pub entries: &'a E,
    pub settings: &'a T,
    pub directory: &'a D,
    pub processed: &'a P,
    pub outgoing: &'a O,
    /// See `DeliveryContext::enterprise`. The rewrite has one pipeline, so
    /// web delivery is never assumed to happen elsewhere.
    pub enterprise: bool,
}

impl<S, E, T, D, P, O> Consumer<'_, S, E, T, D, P, O>
where
    S: SubscriptionStore + Sync,
    E: EntryStore + Sync,
    T: SettingsStore + Sync,
    D: Directory + Sync,
    P: ProcessedEvents + Sync,
    O: Outgoing + Sync,
{
    /// Handles one event. The processed marker is written last, after every
    /// effect, so an error part-way leaves the event to be retried.
    pub async fn handle(&self, ev: &NotifyEvent, now: UnixTime) -> Result<Outcome, StorageError> {
        if self.processed.is_processed(ev.id).await? {
            return Ok(Outcome::Duplicate);
        }
        let thread = &ev.thread;

        // Resolve mentions up front so the pure functions get sync lookups.
        let diff = mention_diff(ev.previous_body.as_deref().unwrap_or(""), ev.current_body.as_deref().unwrap_or(""));
        let mut users = Vec::new();
        for login in &diff.added_users {
            if let Some(u) = self.directory.user_by_login(login).await? {
                users.push((login.to_ascii_lowercase(), u));
            }
        }
        let mut teams: Vec<((String, String), ResolvedTeam)> = Vec::new();
        for t in &diff.added_teams {
            if let Some(team) = self.directory.team(&t.org, &t.team, thread).await? {
                teams.push(((t.org.to_ascii_lowercase(), t.team.to_ascii_lowercase()), team));
            }
        }
        let participants = self.directory.participants(thread).await?;
        let resolve_user = |l: &str| users.iter().find(|(k, _)| *k == l.to_ascii_lowercase()).map(|(_, u)| *u);
        let resolve_team = |o: &str, t: &str| {
            let key = (o.to_ascii_lowercase(), t.to_ascii_lowercase());
            teams.iter().find(|(k, _)| *k == key).map(|(_, t)| t.clone())
        };
        let explicit = recipients_to_reasons(&ExplicitInput {
            trigger: Some(ev.trigger),
            thread_type: &thread.thread_type,
            previous_body: ev.previous_body.as_deref(),
            current_body: ev.current_body.as_deref(),
            participants: &participants,
            resolve_user: &resolve_user,
            resolve_team: &resolve_team,
        });

        // Subscribe mentionees (skips users who muted the repository,
        // service.rb:156-160).
        for (user, reasons) in &explicit {
            for r in [Reason::Mention, Reason::TeamMention] {
                if !reasons.contains(&r) {
                    continue;
                }
                if self.subs.repository_subscription(*user, thread.repo).await?.muted {
                    continue;
                }
                let (reason, force) = subscribe_options(r.as_str(), None);
                let existing = self.subs.thread_subscription(*user, thread).await?;
                let s = apply_subscribe(existing, *user, thread.clone(), &reason, force, &[], now);
                self.subs.put_thread_subscription(s).await?;
            }
        }

        let thread_subs = self.subs.thread_subscriptions(thread).await?;
        let subscription_type = match &thread.thread_type {
            ThreadType::Issue if ev.subject_type == "PullRequest" => ThreadType::PullRequest,
            t => t.clone(),
        };
        let watchers = self.subs.thread_type_watchers(thread.repo, &subscription_type).await?;
        let lists = self.subs.list_subscribers(thread.repo).await?;
        let subscriber_list = subscribers(&thread_subs, &watchers, &lists);
        let excl = Exclusions {
            thread_ignored: thread_subs.iter().filter(|s| s.ignored).map(|s| s.user).collect(),
            repo_muted: lists.iter().filter(|l| l.ignored).map(|l| l.user).collect(),
            comment_author: ev.actor,
            actions_notification: false,
        };
        let recipients = compute_recipients(&ev.subject_type, &explicit, &subscriber_list, &excl);

        let summary = self.directory.summary_for(thread).await?;
        for r in &recipients {
            let settings = self.settings.settings(r.user).await?;
            let ctx = DeliveryContext {
                thread_is_issue: matches!(thread.thread_type, ThreadType::Issue | ThreadType::PullRequest),
                thread_is_gist: thread.thread_type == ThreadType::Gist,
                comment: ev.comment,
                subscribed_to_list: lists.iter().any(|l| l.user == r.user && !l.ignored),
                enterprise: self.enterprise,
                web_handled_elsewhere: false,
                ci_result_deliverable: true,
            };
            for h in handlers(Some(r.reason), &settings, &ctx) {
                match h {
                    Handler::Web => {
                        let existing = self.entries.entry(r.user, summary).await?;
                        let d = Delivery {
                            user: r.user,
                            summary,
                            thread: thread.clone(),
                            owner: None,
                            author: participants.author,
                            reason: Some(r.reason),
                            event_time: ev.occurred_at,
                        };
                        self.entries.put_entry(apply_delivery(existing, &d, now)).await?;
                    }
                    Handler::Email => self.outgoing.send(h, r.user, summary, r.reason).await?,
                }
            }
        }
        self.processed.mark(ev.id).await?;
        Ok(Outcome::Delivered(recipients))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delivery::{Channels, DeliverySettings};
    use crate::memory::*;
    use crate::recipients::ThreadParticipants;
    use crate::subscription::{RepositorySubscription, WatchLevel};
    use crate::thread::{EntryState, ListFilter};
    use crate::{IssueId, RepoId, TeamId};

    #[tokio::test]
    async fn comment_event_end_to_end() {
        let repo = RepoId::new(1).unwrap();
        let thread = ThreadRef::issue(repo, IssueId(10));
        let subs = MemSubscriptions::default();
        let entries = MemEntries::default();
        let settings = MemSettings::default();
        let dir = MemDirectory::default();
        let processed = MemProcessed::default();
        let outgoing = MemOutgoing::default();

        dir.users.lock().unwrap().insert("alice".into(), UserId(1));
        dir.teams.lock().unwrap().insert(
            ("acme".into(), "core".into()),
            ResolvedTeam { id: TeamId(1), notifications_disabled: false, subscribable_members: vec![UserId(5)] },
        );
        dir.participants.lock().unwrap().insert(
            thread.clone(),
            ThreadParticipants { author: Some(UserId(2)), commenters: vec![UserId(3)], ..Default::default() },
        );
        // user 4 watches, user 6 ignores the repository, user 5 has web only
        subs.put_repository_subscription(UserId(4), repo, RepositorySubscription::from_level(&WatchLevel::Watching, UnixTime(0)))
            .await
            .unwrap();
        subs.put_repository_subscription(UserId(6), repo, RepositorySubscription::from_level(&WatchLevel::Ignoring, UnixTime(0)))
            .await
            .unwrap();
        let web_only = DeliverySettings {
            participant: Some(Channels { email: false, web: true }),
            watcher: Some(Channels { email: false, web: true }),
            ..Default::default()
        };
        for u in 1..=6 {
            settings.by_user.lock().unwrap().insert(UserId(u), web_only.clone());
        }
        dir.users.lock().unwrap().insert("muted".into(), UserId(6));

        let consumer = Consumer {
            subs: &subs,
            entries: &entries,
            settings: &settings,
            directory: &dir,
            processed: &processed,
            outgoing: &outgoing,
            enterprise: true,
        };
        let ev = NotifyEvent {
            id: 99,
            thread: thread.clone(),
            trigger: Trigger::Create,
            subject_type: "IssueComment".into(),
            comment: CommentKind::IssueComment,
            actor: Some(UserId(3)),
            previous_body: None,
            current_body: Some("cc @alice @acme/core @muted".into()),
            occurred_at: UnixTime(100),
        };
        let Outcome::Delivered(rs) = consumer.handle(&ev, UnixTime(100)).await.unwrap() else { panic!() };
        let pairs: Vec<(u64, Reason)> = rs.iter().map(|r| (r.user.0, r.reason)).collect();
        assert_eq!(
            pairs,
            vec![(1, Reason::Mention), (2, Reason::Author), (4, Reason::Subscribed), (5, Reason::TeamMention)]
        );
        // mentionee got a thread subscription; muted user did not
        assert_eq!(subs.thread_subscription(UserId(1), &thread).await.unwrap().unwrap().reason.as_deref(), Some("mention"));
        assert!(subs.thread_subscription(UserId(6), &thread).await.unwrap().is_none());
        let inbox = entries.list(UserId(1), &ListFilter::default()).await.unwrap();
        assert_eq!(inbox.len(), 1);
        assert_eq!(inbox[0].state, EntryState::Unread);
        assert!(outgoing.sent.lock().unwrap().is_empty());

        assert_eq!(consumer.handle(&ev, UnixTime(101)).await.unwrap(), Outcome::Duplicate);
    }

    fn record(payload: OutboxPayload) -> OutboxRecord {
        OutboxRecord {
            id: gitvault_core::outbox::EventId(7),
            envelope: gitvault_core::outbox::OutboxEnvelope {
                repo: RepoId::new(1).unwrap(),
                occurred_at: gitvault_core::outbox::UnixMillis(5_500),
                actor: Some(3),
                payload,
            },
        }
    }

    #[test]
    fn outbox_push_events_do_not_decode() {
        let ev = record(OutboxPayload::RefUpdated {
            ref_name: gitvault_core::RefName::new("refs/heads/main").unwrap(),
            before: gitvault_core::Oid::new(&"0".repeat(40)).unwrap(),
            after: gitvault_core::Oid::new("0123456789012345678901234567890123456789").unwrap(),
            forced: None,
        });
        assert!(decode(&ev).is_none());
    }

    #[test]
    fn issue_and_comment_envelopes_decode() {
        let pr = decode(&record(OutboxPayload::IssueEvent {
            issue_id: 10,
            pull_request: true,
            action: IssueAction::Edited,
            body: Some("now @a".into()),
            previous_body: Some("was".into()),
        }))
        .unwrap();
        assert_eq!(pr.id, 7);
        assert_eq!(pr.thread, ThreadRef::issue(RepoId::new(1).unwrap(), IssueId(10)));
        assert_eq!(pr.trigger, Trigger::Update);
        assert_eq!(pr.subject_type, "PullRequest");
        assert_eq!(pr.actor, Some(UserId(3)));
        assert_eq!(pr.previous_body.as_deref(), Some("was"));
        assert_eq!(pr.occurred_at, UnixTime(5));

        let c = decode(&record(OutboxPayload::CommentCreated { comment_id: 2, issue_id: 10, pull_request: false, body: "hi".into() }))
            .unwrap();
        assert_eq!((c.trigger, c.subject_type.as_str(), c.comment), (Trigger::Create, "IssueComment", CommentKind::IssueComment));
        assert_eq!(c.current_body.as_deref(), Some("hi"));
    }

    struct FailingOutgoing;
    #[allow(clippy::manual_async_fn)]
    impl Outgoing for FailingOutgoing {
        fn send<'a>(
            &'a self,
            _h: Handler,
            _u: UserId,
            _s: crate::thread::SummaryId,
            _r: Reason,
        ) -> impl std::future::Future<Output = Result<(), StorageError>> + Send + 'a {
            async { Err(StorageError::Unavailable) }
        }
    }

    #[tokio::test]
    async fn failure_mid_way_leaves_event_unprocessed() {
        let repo = RepoId::new(1).unwrap();
        let thread = ThreadRef::issue(repo, IssueId(10));
        let (subs, entries, settings, dir, processed) = (
            MemSubscriptions::default(),
            MemEntries::default(),
            MemSettings::default(),
            MemDirectory::default(),
            MemProcessed::default(),
        );
        dir.participants
            .lock()
            .unwrap()
            .insert(thread.clone(), ThreadParticipants { author: Some(UserId(2)), ..Default::default() });
        // The author gets email, and the email hand-off fails.
        let email = DeliverySettings { participant: Some(Channels { email: true, web: true }), ..Default::default() };
        settings.by_user.lock().unwrap().insert(UserId(2), email);
        let consumer = Consumer {
            subs: &subs,
            entries: &entries,
            settings: &settings,
            directory: &dir,
            processed: &processed,
            outgoing: &FailingOutgoing,
            enterprise: true,
        };
        let ev = NotifyEvent {
            id: 1,
            thread,
            trigger: Trigger::Create,
            subject_type: "IssueComment".into(),
            comment: CommentKind::IssueComment,
            actor: Some(UserId(3)),
            previous_body: None,
            current_body: Some("hi".into()),
            occurred_at: UnixTime(1),
        };
        assert_eq!(consumer.handle(&ev, UnixTime(1)).await, Err(StorageError::Unavailable));
        assert!(!processed.is_processed(1).await.unwrap());
    }
}
