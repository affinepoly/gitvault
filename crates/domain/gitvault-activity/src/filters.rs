//! Viewer filters (`lib/stratocaster/filters/*.rb`) and the chains each
//! timeline applies (`timeline.rb:173-224`, `org_all_timeline.rb:120-130`).
//!
//! Filters are pure: the facts they need about the viewer, actors,
//! repositories and organizations are gathered first into a
//! [`FilterContext`] by the [`crate::ports::FilterFacts`] port.

use std::collections::HashSet;

use crate::event::{Event, EventType};
use crate::{OrgId, RepoId, UnixTime, UserId};

/// How the viewer authenticated; chooses the credential filters
/// (`timeline.rb:220-222`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewerKind {
    /// No user (`viewer_can_view_entire_timeline?`, `timeline.rb:230-232`).
    Anonymous,
    /// A session or a credential that does not narrow.
    User,
    /// OAuth app token (`OauthApplicationFilter`).
    OauthApp,
    /// Classic personal access token (`PATFilter`).
    PersonalAccessToken,
    /// GitVault App or fine-grained token (`can_have_granular_permissions?`,
    /// `AppsFilter`).
    Granular,
}

/// Who is reading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewer {
    pub id: Option<UserId>,
    pub kind: ViewerKind,
}

impl Viewer {
    pub const ANONYMOUS: Viewer = Viewer { id: None, kind: ViewerKind::Anonymous };
}

/// Facts the filters read, for one batch of events.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilterContext {
    /// Users the viewer ignores (blocks), among the events' actors and
    /// targets (`IgnoredUsersFilter`).
    pub ignored: HashSet<UserId>,
    /// Spammy actors (`SpamFilter`).
    pub spammy: HashSet<UserId>,
    /// Actors with a private profile (`PrivateProfilesFilter`).
    pub private_profiles: HashSet<UserId>,
    /// Repositories that are public now (`ReleaseEventsFilter`).
    pub public_repos: HashSet<RepoId>,
    /// Repositories that still exist and are not deleted (`DeletedReposFilter`).
    pub existing_repos: HashSet<RepoId>,
    /// Actors that still exist (`DeletedActorsFilter`).
    pub existing_actors: HashSet<UserId>,
    /// Organizations whose OAuth app policy the viewer's app does not meet
    /// (`Organization.oauth_app_policy_met_by_filter`).
    pub oauth_blocked_orgs: HashSet<OrgId>,
    /// Organizations that restrict classic personal access tokens
    /// (`legacy_personal_access_tokens_restricted?`).
    pub pat_restricted_orgs: HashSet<OrgId>,
    /// The viewer's fine-grained permission names (`installation.permissions`).
    pub app_permissions: HashSet<String>,
    /// `GitVault.enterprise?`: disables `ReleaseEventsFilter`.
    pub enterprise: bool,
}

/// One filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    IgnoredUsers,
    Spam,
    Labeled,
    Follow,
    OrgFollow,
    PrivateProfiles,
    Sponsor,
    Release,
    OauthApplication,
    Apps,
    Pat,
    TeamMembers,
    DeletedRepos,
    DeletedActors,
    OrgAllEventTypes,
}

/// `ReleaseEventsFilter::FILTER_START_TIME` / `FILTER_END_TIME`
/// (`filters/release_events_filter.rb:9-10`): 2021-04-16T17:20:00Z to
/// 21:10:00Z, when release events of private repositories were fanned out
/// too widely.
pub const RELEASE_FILTER_START: UnixTime = UnixTime(1_618_593_600);
pub const RELEASE_FILTER_END: UnixTime = UnixTime(1_618_607_400);

/// `AppsFilter::EVENT_PERMISSION_REQUIREMENTS` (`filters/apps_filter.rb:24-41`).
fn app_permission_ok(event: &Event, perms: &HashSet<String>) -> bool {
    let has = |p: &str| perms.contains(p);
    match event.event_type {
        EventType::CommitComment
        | EventType::Create
        | EventType::Delete
        | EventType::Fork
        | EventType::Gollum
        | EventType::Push
        | EventType::Release => has("contents"),
        EventType::Follow => false,
        EventType::IssueComment => {
            if event.payload.is_pull_request_comment() {
                has("pull_requests")
            } else {
                has("issues")
            }
        }
        EventType::Issues => has("issues"),
        EventType::Member => has("administration"),
        EventType::Public | EventType::Watch => has("metadata"),
        EventType::PullRequest | EventType::PullRequestReview | EventType::PullRequestReviewComment => {
            has("pull_requests")
        }
        // Not in the table: `next false unless filter`.
        EventType::Sponsor => false,
    }
}

/// Whether `event` survives `filter`.
pub fn keeps(filter: Filter, event: &Event, viewer: &Viewer, ctx: &FilterContext) -> bool {
    let actor = event.actor.id;
    match filter {
        Filter::IgnoredUsers => {
            !ctx.ignored.contains(&actor) && !event.target().is_some_and(|(t, _)| ctx.ignored.contains(&t))
        }
        Filter::Spam => !ctx.spammy.contains(&actor),
        Filter::Labeled => !event.has_labeled_action(),
        Filter::Follow => event.event_type != EventType::Follow,
        Filter::OrgFollow => {
            !(event.event_type == EventType::Follow && event.target().is_some_and(|(_, k)| k == "Organization"))
        }
        Filter::PrivateProfiles => Some(actor) == viewer.id || !ctx.private_profiles.contains(&actor),
        Filter::Sponsor => event.event_type != EventType::Sponsor,
        Filter::Release => {
            ctx.enterprise
                || !(event.event_type == EventType::Release
                    && event.created_at >= RELEASE_FILTER_START
                    && event.created_at <= RELEASE_FILTER_END
                    && !event.repo.as_ref().is_some_and(|r| ctx.public_repos.contains(&r.id)))
        }
        Filter::OauthApplication => {
            event.is_public() || event.org.as_ref().is_none_or(|o| !ctx.oauth_blocked_orgs.contains(&o.id))
        }
        Filter::Apps => event.is_public() || app_permission_ok(event, &ctx.app_permissions),
        Filter::Pat => !event.org.as_ref().is_some_and(|o| ctx.pat_restricted_orgs.contains(&o.id)),
        Filter::TeamMembers => viewer.id.is_some_and(|v| event.team_members.contains(&v)),
        Filter::DeletedRepos => {
            event.event_type.is_user_event() || event.repo.as_ref().is_some_and(|r| ctx.existing_repos.contains(&r.id))
        }
        Filter::DeletedActors => ctx.existing_actors.contains(&actor),
        Filter::OrgAllEventTypes => event.event_type != EventType::Watch,
    }
}

/// Runs `filters` in order.
pub fn apply(events: Vec<Event>, filters: &[Filter], viewer: &Viewer, ctx: &FilterContext) -> Vec<Event> {
    events.into_iter().filter(|e| filters.iter().all(|f| keeps(*f, e, viewer, ctx))).collect()
}

/// The anonymous chain (`timeline.rb:176-183`).
pub const ANONYMOUS: [Filter; 5] =
    [Filter::Labeled, Filter::Follow, Filter::Sponsor, Filter::Release, Filter::PrivateProfiles];

/// `basic_filters` (`timeline.rb:208-224`). `ConditionalAccessFilter` is not
/// ported (see the crate report).
pub fn basic(viewer: &Viewer) -> Vec<Filter> {
    let mut f = vec![
        Filter::IgnoredUsers,
        Filter::Spam,
        Filter::Labeled,
        Filter::Follow,
        Filter::OrgFollow,
        Filter::PrivateProfiles,
        Filter::Sponsor,
        Filter::Release,
    ];
    match viewer.kind {
        ViewerKind::OauthApp => f.push(Filter::OauthApplication),
        ViewerKind::Granular => f.push(Filter::Apps),
        ViewerKind::PersonalAccessToken => f.push(Filter::Pat),
        ViewerKind::Anonymous | ViewerKind::User => {}
    }
    f
}

/// What a plain timeline applies: everything for an anonymous viewer gets
/// [`ANONYMOUS`], everyone else [`basic`].
pub fn rest(viewer: &Viewer) -> Vec<Filter> {
    if viewer.id.is_none() {
        ANONYMOUS.to_vec()
    } else {
        basic(viewer)
    }
}

/// `org_all_filters` (`org_all_timeline.rb:120-125`).
pub fn org_all(viewer: &Viewer) -> Vec<Filter> {
    let mut f = basic(viewer);
    f.extend([Filter::TeamMembers, Filter::DeletedRepos, Filter::DeletedActors]);
    f
}

/// `public_filters` (`org_all_timeline.rb:128-130`).
pub fn org_public_fallback(viewer: &Viewer) -> Vec<Filter> {
    let mut f = basic(viewer);
    f.push(Filter::OrgAllEventTypes);
    f
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{ActorRef, OrgRef, RepoRef};
    use crate::json::Json;
    use crate::payload::Payload;
    use crate::EventId;

    fn ev(t: EventType, public: bool, payload: Payload) -> Event {
        Event {
            id: EventId(1),
            event_type: t,
            actor: ActorRef { id: UserId(1), login: "a".into(), display_login: "a".into() },
            repo: Some(RepoRef { id: RepoId::new(2).unwrap(), name: "r".into(), owner_login: "o".into(), network_id: 2 }),
            org: Some(OrgRef { id: OrgId(3), login: "o".into() }),
            public,
            created_at: UnixTime(1_700_000_000),
            updated_at: UnixTime(1_700_000_000),
            payload,
            team_members: vec![UserId(7)],
        }
    }

    const V: Viewer = Viewer { id: Some(UserId(7)), kind: ViewerKind::User };

    #[test]
    fn labeled_and_follow() {
        let ctx = FilterContext::default();
        let labeled = ev(
            EventType::Issues,
            true,
            Payload::Issues { action: "labeled".into(), issue: Json::null(), meta: vec![] },
        );
        assert!(!keeps(Filter::Labeled, &labeled, &V, &ctx));
        let follow = ev(
            EventType::Follow,
            false,
            Payload::Other { json: Json::null(), action: None, target: Some((UserId(9), "Organization".into())) },
        );
        assert!(follow.is_public());
        assert!(!keeps(Filter::OrgFollow, &follow, &V, &ctx));
        let ignore = FilterContext { ignored: [UserId(9)].into(), ..Default::default() };
        assert!(!keeps(Filter::IgnoredUsers, &follow, &V, &ignore));
    }

    #[test]
    fn private_profile_hidden_except_from_self() {
        let ctx = FilterContext { private_profiles: [UserId(1)].into(), ..Default::default() };
        let e = ev(EventType::Push, true, Payload::Public);
        assert!(!keeps(Filter::PrivateProfiles, &e, &V, &ctx));
        let me = Viewer { id: Some(UserId(1)), kind: ViewerKind::User };
        assert!(keeps(Filter::PrivateProfiles, &e, &me, &ctx));
    }

    #[test]
    fn apps_need_permissions_for_private_events() {
        let mut ctx = FilterContext::default();
        let e = ev(EventType::Push, false, Payload::Public);
        assert!(!keeps(Filter::Apps, &e, &V, &ctx));
        ctx.app_permissions.insert("contents".into());
        assert!(keeps(Filter::Apps, &e, &V, &ctx));
        assert!(keeps(Filter::Apps, &ev(EventType::Issues, true, Payload::Public), &V, &FilterContext::default()));
    }

    #[test]
    fn release_window_and_team_members() {
        let mut e = ev(EventType::Release, false, Payload::Public);
        e.created_at = UnixTime(1_618_600_000);
        let ctx = FilterContext::default();
        assert!(!keeps(Filter::Release, &e, &V, &ctx));
        assert!(keeps(Filter::Release, &e, &V, &FilterContext { enterprise: true, ..Default::default() }));
        assert!(keeps(Filter::TeamMembers, &e, &V, &ctx));
        assert!(!keeps(Filter::TeamMembers, &e, &Viewer { id: Some(UserId(8)), kind: ViewerKind::User }, &ctx));
    }

    #[test]
    fn chains() {
        assert_eq!(rest(&Viewer::ANONYMOUS), ANONYMOUS.to_vec());
        assert!(basic(&Viewer { id: Some(UserId(1)), kind: ViewerKind::PersonalAccessToken }).contains(&Filter::Pat));
        assert!(org_all(&V).ends_with(&[Filter::TeamMembers, Filter::DeletedRepos, Filter::DeletedActors]));
    }
}
