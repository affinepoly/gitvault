//! Recipient computation for one event, as pure functions over inputs.
//!
//! Sources:
//! - `packages/notifications/app/models/notifyd/recipients_helper.rb`
//!   (`KNOWN_ACTIONS` 9, `explicit_recipients` 26-56, `recipients_to_reasons`
//!   60-73, and the per-source collectors 75-213).
//! - `packages/notifications/app/models/notifications/subscriptions.rb:605`
//!   (`subscribers`, see `subscription::subscribers`).
//! - `packages/notifications/app/jobs/hydro_notifyd_deliver_web_job.rb:215`
//!   (one reason per recipient, by precedence).
//! - `lib/newsies/handlers/web_handler.rb:93-103` (the author of the comment
//!   is not notified, except for actions notifications).
//!
//! Database lookups are inputs: the caller resolves mentioned logins and team
//! members, and passes thread participants as loaded from storage.

use std::collections::{BTreeMap, BTreeSet};

use crate::mention::mention_diff;
use crate::reason::{delivery_reason, Reason};
use crate::subscription::Subscriber;
use crate::{TeamId, ThreadType, UserId};

/// `RecipientsHelper::KNOWN_ACTIONS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    Create,
    Update,
    Closed,
    Reopened,
    ConvertedToDiscussion,
}

impl Trigger {
    /// Unknown triggers yield no explicit recipients.
    pub fn parse(s: &str) -> Option<Trigger> {
        match s {
            "create" => Some(Trigger::Create),
            "update" => Some(Trigger::Update),
            "closed" => Some(Trigger::Closed),
            "reopened" => Some(Trigger::Reopened),
            "converted_to_discussion" => Some(Trigger::ConvertedToDiscussion),
            _ => None,
        }
    }
}

/// A team named in a body, resolved by the caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedTeam {
    pub id: TeamId,
    /// `team.notifications_disabled?`: such teams are skipped.
    pub notifications_disabled: bool,
    /// `thread.subscribable_team_members(team)`: members that can read the thread.
    pub subscribable_members: Vec<UserId>,
}

/// Everything `RecipientsHelper` reads, already loaded.
#[derive(Clone, Debug, Default)]
pub struct ThreadParticipants {
    /// `notifications_thread.user_id`.
    pub author: Option<UserId>,
    /// Distinct `comments.user_id` on the thread (same repository).
    pub commenters: Vec<UserId>,
    /// Distinct creators of project status changes (`memex_project_statuses`).
    pub project_status_creators: Vec<UserId>,
    /// Current assignees (`assignee_ids_from_assignments`).
    pub current_assignees: Vec<UserId>,
    /// Historical assignees from `assigned` events, already filtered by the
    /// `notifyd_assignees_from_assigned_events` flag (legacy includes them
    /// only for flagged users).
    pub historical_assignees: Vec<UserId>,
    /// Distinct actors of `closed`, `reopened` and `converted_to_discussion` events.
    pub state_change_actors: Vec<UserId>,
}

/// Input for `explicit_recipients`.
pub struct ExplicitInput<'a> {
    pub trigger: Option<Trigger>,
    pub thread_type: &'a ThreadType,
    /// Previous body; `None` (or empty) for creates.
    pub previous_body: Option<&'a str>,
    /// Current body; `None` means no mention lookup.
    pub current_body: Option<&'a str>,
    pub participants: &'a ThreadParticipants,
    /// Resolves a mentioned login to a user that may be notified.
    pub resolve_user: &'a dyn Fn(&str) -> Option<UserId>,
    /// Resolves `org`/`team` (org empty for enterprise teams).
    pub resolve_team: &'a dyn Fn(&str, &str) -> Option<ResolvedTeam>,
}

/// Explicit recipients and all their reasons, in insertion order per user.
pub type ReasonsByUser = BTreeMap<UserId, Vec<Reason>>;

fn push(map: &mut ReasonsByUser, user: UserId, reason: Reason) {
    map.entry(user).or_default().push(reason);
}

/// `RecipientsHelper#recipients_to_reasons`: mentions and team mentions of
/// newly added names; for triggers other than `update` also author,
/// commenters, project status creators (`state_change`), assignees and
/// state-change actors. Reasons may repeat across sources, as in legacy.
pub fn recipients_to_reasons(input: &ExplicitInput<'_>) -> ReasonsByUser {
    let mut out = ReasonsByUser::new();
    let Some(trigger) = input.trigger else { return out };
    if let Some(current) = input.current_body {
        let diff = mention_diff(input.previous_body.unwrap_or(""), current);
        for login in &diff.added_users {
            if let Some(u) = (input.resolve_user)(login) {
                push(&mut out, u, Reason::Mention);
            }
        }
        if *input.thread_type != ThreadType::Gist {
            for t in &diff.added_teams {
                let Some(team) = (input.resolve_team)(&t.org, &t.team) else { continue };
                if team.notifications_disabled {
                    continue;
                }
                for m in &team.subscribable_members {
                    push(&mut out, *m, Reason::TeamMention);
                }
            }
        }
    }
    if trigger == Trigger::Update {
        return out;
    }
    let p = input.participants;
    if let Some(a) = p.author {
        push(&mut out, a, Reason::Author);
    }
    for u in dedup(&p.commenters) {
        push(&mut out, u, Reason::Comment);
    }
    for u in dedup(&p.project_status_creators) {
        push(&mut out, u, Reason::StateChange);
    }
    // current | (historical - current)
    let mut assignees = dedup(&p.current_assignees);
    for u in dedup(&p.historical_assignees) {
        if !assignees.contains(&u) {
            assignees.push(u);
        }
    }
    for u in assignees {
        push(&mut out, u, Reason::Assign);
    }
    for u in dedup(&p.state_change_actors) {
        push(&mut out, u, Reason::StateChange);
    }
    out
}

fn dedup(v: &[UserId]) -> Vec<UserId> {
    let mut seen = BTreeSet::new();
    v.iter().copied().filter(|u| seen.insert(*u)).collect()
}

/// `RecipientsHelper#explicit_recipients`, grouped by reason. For gists a
/// mentioned user keeps only `mention` (so ignore settings for other
/// reasons do not apply to them).
pub fn explicit_recipients(input: &ExplicitInput<'_>) -> BTreeMap<Reason, Vec<UserId>> {
    let mut by_reason: BTreeMap<Reason, Vec<UserId>> = BTreeMap::new();
    for (user, reasons) in recipients_to_reasons(input) {
        if reasons.contains(&Reason::Mention) && *input.thread_type == ThreadType::Gist {
            by_reason.entry(Reason::Mention).or_default().push(user);
            continue;
        }
        for r in reasons {
            by_reason.entry(r).or_default().push(user);
        }
    }
    by_reason
}

/// Per-user filtering state for the final merge.
#[derive(Clone, Debug, Default)]
pub struct Exclusions {
    /// Users who ignore this thread.
    pub thread_ignored: BTreeSet<UserId>,
    /// Users who muted the repository.
    pub repo_muted: BTreeSet<UserId>,
    /// The actor whose comment caused the event (`WebHandler#deliver?`).
    pub comment_author: Option<UserId>,
    /// Actions notifications (check suites, gate requests) notify the author.
    pub actions_notification: bool,
}

/// A final recipient with the single reason it is notified for, plus every
/// reason that applied (useful for delivery and email headers).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipient {
    pub user: UserId,
    pub reason: Reason,
    pub all_reasons: Vec<Reason>,
}

/// Merges explicit recipients with subscribers and picks one reason per user
/// by precedence (`delivery_reason`). Subscriber reasons are normalized with
/// `valid_reason_from` ("list"/"thread_type" become `subscribed`; the
/// default "thread" reason has no normalized form and becomes `subscribed`,
/// as the API does for blank reasons, notifications_dependency.rb:67).
///
/// Ignored threads and muted repositories drop the user, the comment author
/// is dropped unless this is an actions notification. Output is sorted by user.
pub fn compute_recipients(
    subject_type: &str,
    explicit: &ReasonsByUser,
    subscribers: &[Subscriber],
    excl: &Exclusions,
) -> Vec<Recipient> {
    let mut all: ReasonsByUser = explicit.clone();
    for s in subscribers {
        let r = Reason::valid_reason_from(&s.reason).unwrap_or(Reason::Subscribed);
        push(&mut all, s.user, r);
    }
    all.into_iter()
        .filter(|(u, _)| !excl.thread_ignored.contains(u) && !excl.repo_muted.contains(u))
        .filter(|(u, _)| excl.actions_notification || excl.comment_author != Some(*u))
        .filter_map(|(user, mut reasons)| {
            let mut seen = BTreeSet::new();
            reasons.retain(|r| seen.insert(*r));
            delivery_reason(subject_type, &reasons).map(|reason| Recipient { user, reason, all_reasons: reasons })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve_user(login: &str) -> Option<UserId> {
        match login {
            "alice" => Some(UserId(1)),
            "bob" => Some(UserId(2)),
            _ => None,
        }
    }

    fn resolve_team(org: &str, team: &str) -> Option<ResolvedTeam> {
        match (org, team) {
            ("acme", "core") => Some(ResolvedTeam {
                id: TeamId(1),
                notifications_disabled: false,
                subscribable_members: vec![UserId(2), UserId(3)],
            }),
            ("acme", "quiet") => Some(ResolvedTeam {
                id: TeamId(2),
                notifications_disabled: true,
                subscribable_members: vec![UserId(9)],
            }),
            _ => None,
        }
    }

    fn participants() -> ThreadParticipants {
        ThreadParticipants {
            author: Some(UserId(4)),
            commenters: vec![UserId(5), UserId(5), UserId(1)],
            current_assignees: vec![UserId(1)],
            historical_assignees: vec![UserId(6), UserId(1)],
            state_change_actors: vec![UserId(7)],
            ..Default::default()
        }
    }

    #[test]
    fn create_collects_all_sources() {
        let p = participants();
        let it = ThreadType::Issue;
        let input = ExplicitInput {
            trigger: Some(Trigger::Create),
            thread_type: &it,
            previous_body: None,
            current_body: Some("hey @alice @ghost @acme/core @acme/quiet"),
            participants: &p,
            resolve_user: &resolve_user,
            resolve_team: &resolve_team,
        };
        let r = recipients_to_reasons(&input);
        assert_eq!(r[&UserId(1)], vec![Reason::Mention, Reason::Comment, Reason::Assign]);
        assert_eq!(r[&UserId(2)], vec![Reason::TeamMention]);
        assert_eq!(r[&UserId(4)], vec![Reason::Author]);
        assert_eq!(r[&UserId(5)], vec![Reason::Comment]);
        assert_eq!(r[&UserId(6)], vec![Reason::Assign]);
        assert_eq!(r[&UserId(7)], vec![Reason::StateChange]);
        assert!(!r.contains_key(&UserId(9)));
    }

    #[test]
    fn update_only_new_mentions() {
        let p = participants();
        let it = ThreadType::Issue;
        let input = ExplicitInput {
            trigger: Some(Trigger::Update),
            thread_type: &it,
            previous_body: Some("@alice"),
            current_body: Some("@alice @bob"),
            participants: &p,
            resolve_user: &resolve_user,
            resolve_team: &resolve_team,
        };
        let r = recipients_to_reasons(&input);
        assert_eq!(r.len(), 1);
        assert_eq!(r[&UserId(2)], vec![Reason::Mention]);
        let unknown = ExplicitInput { trigger: Trigger::parse("labeled"), ..input };
        assert!(recipients_to_reasons(&unknown).is_empty());
    }

    #[test]
    fn gist_mentions_only_mention_and_no_teams() {
        let p = ThreadParticipants { author: Some(UserId(1)), ..Default::default() };
        let g = ThreadType::Gist;
        let input = ExplicitInput {
            trigger: Some(Trigger::Create),
            thread_type: &g,
            previous_body: None,
            current_body: Some("@alice @acme/core"),
            participants: &p,
            resolve_user: &resolve_user,
            resolve_team: &resolve_team,
        };
        let e = explicit_recipients(&input);
        assert_eq!(e[&Reason::Mention], vec![UserId(1)]);
        assert!(!e.contains_key(&Reason::Author));
        assert!(!e.contains_key(&Reason::TeamMention));
    }

    #[test]
    fn merge_and_precedence() {
        let mut explicit = ReasonsByUser::new();
        explicit.insert(UserId(1), vec![Reason::Mention, Reason::Assign]);
        explicit.insert(UserId(2), vec![Reason::Author]);
        explicit.insert(UserId(3), vec![Reason::Comment]);
        let subs = vec![
            Subscriber { user: UserId(2), reason: "list".into() },
            Subscriber { user: UserId(4), reason: "thread".into() },
            Subscriber { user: UserId(5), reason: "review_requested".into() },
            Subscriber { user: UserId(6), reason: "list".into() },
        ];
        let excl = Exclusions {
            thread_ignored: [UserId(6)].into_iter().collect(),
            comment_author: Some(UserId(3)),
            ..Default::default()
        };
        let got = compute_recipients("Issue", &explicit, &subs, &excl);
        let pairs: Vec<(u64, Reason)> = got.iter().map(|r| (r.user.0, r.reason)).collect();
        assert_eq!(
            pairs,
            vec![
                (1, Reason::Assign),
                (2, Reason::Author),
                (4, Reason::Subscribed),
                (5, Reason::ReviewRequested)
            ]
        );
        let got = compute_recipients("PullRequest", &explicit, &[], &Exclusions::default());
        assert_eq!(got[0].reason, Reason::Mention);
        assert_eq!(got.len(), 3);
    }
}
