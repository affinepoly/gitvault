//! Outbox consumer skeleton: turns domain events into notifications.
//!
//! Follows fundamental 08: at-least-once delivery, idempotent by event id,
//! jobs load current state (participants, subscriptions, settings) when they
//! run instead of trusting a payload.
//!
//! `gitvault_core::ports::OutboxEvent` is push-shaped (`kind`, `repo`,
//! `ref_name`, `new_oid`) and carries no id or issue fields, so it cannot
//! describe issue or comment activity yet. `decode` maps it to `None` for
//! every kind; issue-side producers are expected to emit `NotifyEvent` (or
//! an extended `OutboxEvent`) once the issues and timeline crates write to
//! the outbox.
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

use gitvault_core::ports::OutboxEvent;
use gitvault_core::StorageError;

use crate::delivery::{handlers, CommentKind, DeliveryContext, Handler};
use crate::mention::mention_diff;
use crate::ports::{Directory, EntryStore, Outgoing, ProcessedEvents, SettingsStore, SubscriptionStore};
use crate::reason::Reason;
use crate::recipients::{compute_recipients, recipients_to_reasons, Exclusions, ExplicitInput, Recipient, ResolvedTeam, Trigger};
use crate::subscription::{apply_subscribe, subscribe_options, subscribers};
use crate::thread::{apply_delivery, Delivery};
use crate::{ThreadRef, ThreadType, UnixTime, UserId};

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

/// Maps a relayed outbox row to a notification event. No current kind maps.
pub fn decode(_event: &OutboxEvent) -> Option<NotifyEvent> {
    None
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
    /// Handles one event. Not transactional across ports yet: the processed
    /// marker is written first, so a crash mid-way loses the rest (see gaps).
    pub async fn handle(&self, ev: &NotifyEvent, now: UnixTime) -> Result<Outcome, StorageError> {
        if !self.processed.record(ev.id).await? {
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

    #[test]
    fn outbox_push_events_do_not_decode() {
        let ev = OutboxEvent {
            kind: "ref_updated",
            repo: RepoId::new(1).unwrap(),
            ref_name: gitvault_core::RefName::new("refs/heads/main").unwrap(),
            new_oid: gitvault_core::Oid::new("0123456789012345678901234567890123456789").unwrap(),
        };
        assert!(decode(&ev).is_none());
    }
}
