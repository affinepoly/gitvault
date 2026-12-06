//! Response bodies, in legacy key order.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::ser::{Serialize, SerializeMap, SerializeSeq, Serializer};
use serde_json::Value;

use gitvault_api::encode::legacy_encode;
use gitvault_api::shared::node_id::{msgpack_uint, node_id};
use gitvault_api::shared::time::xmlschema;
use gitvault_api::shared::web_base_from_api;
use gitvault_api::Backend;
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RepoInfo;
use gitvault_issues::Issue;
use gitvault_timeline::association::{author_association, Associable, AssociationFacts};
use gitvault_timeline::comment::IssueComment;
use gitvault_timeline::event::{EventPayload, EventType, IssueEvent, Reviewer};
use gitvault_timeline::ids::{Timestamp, UserId};
use gitvault_timeline::reaction::{Emotion, Reaction, ReactionCounts, ReactionSubject};

use crate::{TimelineBackend, UserKind, UserView};

/// A JSON value whose objects keep insertion order.
pub enum J {
    V(Value),
    O(Obj),
    A(Vec<J>),
}

#[derive(Default)]
pub struct Obj(Vec<(&'static str, J)>);

impl Obj {
    pub fn new() -> Self {
        Self::default()
    }

    /// Ruby `hash[k] = v`: replaces in place, or appends.
    pub fn set(&mut self, k: &'static str, v: impl Into<J>) -> &mut Self {
        let v = v.into();
        match self.0.iter_mut().find(|(key, _)| *key == k) {
            Some(slot) => slot.1 = v,
            None => self.0.push((k, v)),
        }
        self
    }

    /// Ruby `hash.delete(k)`.
    pub fn remove(&mut self, k: &str) -> Option<J> {
        let i = self.0.iter().position(|(key, _)| *key == k)?;
        Some(self.0.remove(i).1)
    }
}

impl From<Value> for J {
    fn from(v: Value) -> Self {
        J::V(v)
    }
}
impl From<Obj> for J {
    fn from(o: Obj) -> Self {
        J::O(o)
    }
}
impl From<Option<Obj>> for J {
    fn from(o: Option<Obj>) -> Self {
        o.map_or(J::V(Value::Null), J::O)
    }
}
impl From<&str> for J {
    fn from(s: &str) -> Self {
        J::V(Value::from(s))
    }
}
impl From<String> for J {
    fn from(s: String) -> Self {
        J::V(Value::from(s))
    }
}
impl From<Option<String>> for J {
    fn from(s: Option<String>) -> Self {
        J::V(s.map_or(Value::Null, Value::from))
    }
}
impl From<u64> for J {
    fn from(n: u64) -> Self {
        J::V(Value::from(n))
    }
}
impl From<bool> for J {
    fn from(b: bool) -> Self {
        J::V(Value::from(b))
    }
}

impl Serialize for J {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            J::V(v) => v.serialize(s),
            J::O(o) => o.serialize(s),
            J::A(a) => {
                let mut seq = s.serialize_seq(Some(a.len()))?;
                for x in a {
                    seq.serialize_element(x)?;
                }
                seq.end()
            }
        }
    }
}

impl Serialize for Obj {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(Some(self.0.len()))?;
        for (k, v) in &self.0 {
            m.serialize_entry(k, v)?;
        }
        m.end()
    }
}

// ------------------------------------------------------------- helpers

pub fn time(t: Timestamp) -> String {
    xmlschema(t.0.div_euclid(1_000_000))
}

/// `owner/name` for API URLs.
pub fn repo_path(repo: &RepoInfo) -> String {
    legacy_encode(&format!("{}/{}", repo.owner_login, repo.name))
}

fn web<B: TimelineBackend>(b: &B) -> String {
    web_base_from_api(&b.api().config().api_base)
}

fn api<B: TimelineBackend>(b: &B) -> &str {
    &b.api().config().api_base
}

/// Node id with template index `idx` and integer parts
/// (`Platform::Helpers::GlobalId`; the leading template symbol is not
/// encoded, the index is).
fn templated_node_id(prefix: &str, idx: u64, parts: &[u64]) -> String {
    let mut buf = vec![0x90 | (parts.len() as u8 + 1)];
    msgpack_uint(&mut buf, idx);
    for p in parts {
        msgpack_uint(&mut buf, *p);
    }
    format!("{prefix}_{}", URL_SAFE_NO_PAD.encode(&buf))
}

/// `IC`, template `[:ric, :repo_id, :issue_comment_id]`
/// (app/platform/objects/issue_comment.rb:23).
pub fn comment_node_id(repo: RepoId, id: u64) -> String {
    templated_node_id("IC", 0, &[repo.get(), id])
}

/// `REA`: `[:rir, repo, issue, reaction]` is template 1 and
/// `[:ricr, repo, issue_comment, reaction]` template 2
/// (app/platform/objects/reaction.rb:60-70).
pub fn reaction_node_id(repo: RepoId, r: &Reaction) -> String {
    match r.subject {
        ReactionSubject::Issue(i) => templated_node_id("REA", 1, &[repo.get(), i.0, r.id.0]),
        ReactionSubject::IssueComment(c) => templated_node_id("REA", 2, &[repo.get(), c.0, r.id.0]),
    }
}

/// Short names from `implements_node ... as:` in app/platform/objects/*_event.rb.
fn event_short_name(t: EventType) -> &'static str {
    use EventType as E;
    match t {
        E::AddedToStack => "ATSE",
        E::Closed => "CE",
        E::Reopened => "REE",
        E::Merged => "ME",
        E::Mentioned => "MEE",
        E::Subscribed => "SE",
        E::Unsubscribed => "UE",
        E::Referenced => "REFE",
        E::Labeled => "LE",
        E::Unlabeled => "UNLE",
        E::Assigned => "AE",
        E::Unassigned => "UNE",
        E::Milestoned => "MIE",
        E::Demilestoned => "DEME",
        E::Locked => "LOE",
        E::Unlocked => "UNLOE",
        E::Renamed => "RTE",
        E::Deployed => "DEE",
        E::DeploymentEnvironmentChanged => "DECE",
        E::HeadRefDeleted => "HRDE",
        E::HeadRefRestored => "HRRE",
        E::BaseRefForcePushed => "BRFPE",
        E::HeadRefForcePushed => "HRFPE",
        E::BaseRefChanged => "BRCE",
        E::BaseRefDeleted => "BRDE",
        E::AutomaticBaseChangeSucceeded => "ABCSE",
        E::AutomaticBaseChangeFailed => "ABCFE",
        E::AddedToMergeQueue => "ATMQE",
        E::RemovedFromMergeQueue => "RFMQE",
        E::ReadyForReview => "RFRE",
        E::ReviewDismissed => "RDE",
        E::ReviewRequested => "RRE",
        E::ReviewRequestRemoved => "RRRE",
        E::ConvertToDraft => "CTDE",
        E::AddedToProject => "ATPE",
        E::MovedColumnsInProject => "MCIPE",
        E::RemovedFromProject => "RFPE",
        E::ConvertedNoteToIssue => "CNTIE",
        E::CommentDeleted => "CDE",
        E::MarkedAsDuplicate => "MADE",
        E::UnmarkedAsDuplicate => "UADE",
        E::Transferred => "TRE",
        E::Pinned => "PE",
        E::Unpinned => "UNPE",
        E::UserBlocked => "UBE",
        E::Connected => "COE",
        E::Disconnected => "DIE",
        E::AutoMergeEnabled => "AMEE",
        E::AutoRebaseEnabled => "AREE",
        E::AutoSquashEnabled => "ASEE",
        E::AutoMergeDisabled => "AMDE",
        E::ConvertedToDiscussion => "CITDE",
        E::AddedToProjectV2 => "ATPVTE",
        E::ConvertedFromDraft => "CFDE",
        E::RemovedFromProjectV2 => "RFPVTE",
        E::ProjectV2ItemStatusChanged => "PVTISC",
        E::BlockedByAdded => "BBAE",
        E::BlockedByRemoved => "BBRE",
        E::BlockingAdded => "BAE",
        E::BlockingRemoved => "BRE",
        E::RelatesToAdded => "RLTAE",
        E::RelatesToRemoved => "RLTRE",
        E::IssueTypeAdded => "ITAE",
        E::IssueTypeRemoved => "ITRE",
        E::IssueTypeChanged => "ITCE",
        E::IssueFieldAdded => "IFAE",
        E::IssueFieldRemoved => "IFRE",
        E::IssueFieldChanged => "IFCE",
        E::SubIssueAdded => "SIAE",
        E::SubIssueRemoved => "SIRE",
        E::ParentIssueAdded => "PIAE",
        E::ParentIssueRemoved => "PIRE",
        E::CopilotWorkStarted => "CWSE",
        E::CopilotWorkFinished => "CWFE",
        E::CopilotWorkFinishedFailure => "CWFFE",
        E::IssueCommentPinned => "ICPE",
        E::IssueCommentUnpinned => "ICUPE",
        E::Archived => "ARE",
        E::Unarchived => "UARE",
        E::RemovedFromStack => "RFSE",
    }
}

/// Template `[:r.., :repo_id, :issue_id, :id]`, index 0.
pub fn event_node_id(e: &IssueEvent) -> String {
    templated_node_id(event_short_name(e.event), 0, &[e.repo_id.get(), e.issue_id.0, e.id.0])
}

// ------------------------------------------------------------- users

/// `simple_user_hash` (user_dependency.rb:17-52).
pub fn user_view_hash<B: TimelineBackend>(b: &B, u: &UserView) -> Obj {
    let base = format!("{}{}", api(b), legacy_encode(&format!("/users/{}", u.login)));
    let (prefix, ty) = match u.kind {
        UserKind::User => ("U", "User"),
        UserKind::Bot => ("BOT", "Bot"),
        UserKind::Organization => ("O", "Organization"),
    };
    let mut h = Obj::new();
    h.set("login", u.login.as_str())
        .set("id", u.id)
        .set("node_id", node_id(prefix, u.id))
        .set("avatar_url", format!("{}/u/{}?v=4", b.avatars_base(), u.id))
        .set("gravatar_id", "")
        .set("url", base.clone())
        .set("html_url", format!("{}/{}", web(b), u.login))
        .set("followers_url", format!("{base}/followers"))
        .set("following_url", format!("{base}/following{{/other_user}}"))
        .set("gists_url", format!("{base}/gists{{/gist_id}}"))
        .set("starred_url", format!("{base}/starred{{/owner}}{{/repo}}"))
        .set("subscriptions_url", format!("{base}/subscriptions"))
        .set("organizations_url", format!("{base}/orgs"))
        .set("repos_url", format!("{base}/repos"))
        .set("events_url", format!("{base}/events{{/privacy}}"))
        .set("received_events_url", format!("{base}/received_events"))
        .set("type", ty)
        .set("user_view_type", "public")
        .set("site_admin", false);
    h
}

/// `user_hash(user)`: `null` for a missing user.
pub fn user_hash<B: TimelineBackend>(b: &B, id: Option<UserId>) -> J {
    id.and_then(|id| b.user(id)).map(|u| user_view_hash(b, &u)).into()
}

/// `user_hash(comment.safe_user)`: the ghost for a deleted author.
pub fn safe_user_hash<B: TimelineBackend>(b: &B, id: Option<UserId>) -> Obj {
    let u = id.and_then(|id| b.user(id)).unwrap_or_else(|| b.ghost());
    user_view_hash(b, &u)
}

// ------------------------------------------------------------- reactions

/// `reactions_rollup` (reactions_dependency.rb:33-45): every emotion, in
/// `Emotion.all` order.
pub fn rollup(counts: &ReactionCounts, url: String) -> Obj {
    let r = counts.rollup(url);
    let mut h = Obj::new();
    h.set("url", r.url).set("total_count", r.total_count);
    for (e, c) in r.counts {
        h.set(e.label(), c);
    }
    h
}

/// `reaction_hash` (reactions_dependency.rb:47-58); the GraphQL variant
/// (:60-72) has the same keys.
pub fn reaction_hash<B: TimelineBackend>(b: &B, repo: &RepoInfo, r: &Reaction) -> Obj {
    let mut h = Obj::new();
    h.set("id", r.id.0)
        .set("node_id", reaction_node_id(repo.id, r))
        .set("user", user_hash(b, Some(r.user_id)))
        .set("content", r.emotion.label())
        .set("created_at", time(r.created_at));
    h
}

pub fn emotion_by_label(s: &str) -> Option<Emotion> {
    Emotion::from_label(s)
}

// ------------------------------------------------------------- comments

/// Which comment serializer: `issue_comment_hash` (list, update, timeline)
/// or `graphql_issue_comment_hash` (get, create).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CommentShape {
    Rest,
    Graphql,
}

pub struct CommentFacts {
    pub counts: ReactionCounts,
    pub viewer: Option<UserId>,
}

/// `author_association_symbol(viewer)` from what the backend knows.
fn association<B: TimelineBackend>(b: &B, repo: &RepoInfo, c: &IssueComment, viewer: Option<UserId>) -> &'static str {
    let settings = b.repo_settings(repo.id);
    let author = c.user_id.and_then(|u| b.user(u));
    let role = c.user_id.and_then(|u| b.role(u, repo.id));
    let viewer_role = viewer.and_then(|v| b.role(v, repo.id));
    let facts = AssociationFacts {
        author_present: author.is_some(),
        author_is_bot: author.as_ref().is_some_and(|u| u.kind == UserKind::Bot),
        author_is_repo_owner: c.user_id.is_some_and(|u| u.0 == settings.owner_id),
        author_is_repo_admin: role == Some(gitvault_authz::RepoRole::Admin),
        author_is_repo_member: role.is_some(),
        viewer_present: viewer.is_some(),
        viewer_is_repo_owner: viewer.is_some_and(|v| v.0 == settings.owner_id),
        viewer_is_repo_member: viewer_role.is_some(),
        ..AssociationFacts::default()
    };
    author_association(Associable::Comment, &facts).as_str()
}

/// `minimized`: `null`, or `{reason}` with the classifier normalised
/// (issues_dependency.rb:178-188).
fn minimized(c: &IssueComment) -> Option<Obj> {
    if !c.minimized.hidden {
        return None;
    }
    let reason = match c.minimized.classifier {
        Some(cl) => Some(cl.as_str().to_owned()),
        None => c.minimized.reason.clone(),
    };
    let mut h = Obj::new();
    h.set("reason", reason);
    Some(h)
}

/// `issue_comment_hash` (issues_dependency.rb:20-53) and
/// `graphql_issue_comment_hash` (:102-139). Body is the raw body
/// (`mime_body_hash` without html/text media types).
pub fn comment_hash<B: TimelineBackend>(
    b: &B,
    repo: &RepoInfo,
    issue: &Issue,
    c: &IssueComment,
    f: &CommentFacts,
    shape: CommentShape,
) -> Obj {
    let rp = repo_path(repo);
    let kind = if issue.is_pull_request() { "pull" } else { "issues" };
    let mut h = Obj::new();
    h.set("url", format!("{}/repos/{rp}/issues/comments/{}", api(b), c.id.0))
        .set(
            "html_url",
            format!("{}/{rp}/{kind}/{}#issuecomment-{}", web(b), issue.number.0, c.id.0),
        )
        .set("issue_url", format!("{}/repos/{rp}/issues/{}", api(b), issue.number.0))
        .set("id", c.id.0)
        .set("node_id", comment_node_id(repo.id, c.id.0))
        .set("user", safe_user_hash(b, c.user_id))
        .set("created_at", time(c.created_at))
        .set("updated_at", time(c.updated_at));
    let assoc = association(b, repo, c, f.viewer);
    if shape == CommentShape::Graphql {
        h.set("author_association", assoc);
    }
    h.set("body", c.body.as_str());
    if shape == CommentShape::Rest {
        h.set("author_association", assoc);
        if !issue.is_pull_request() {
            // Pins are not modelled: `pinned_issue_comment_hash(nil)`.
            h.set("pin", Value::Null);
        }
    }
    h.set("reactions", rollup(&f.counts, format!("{}/repos/{rp}/issues/comments/{}/reactions", api(b), c.id.0)))
        .set("performed_via_gitvault_app", Value::Null)
        .set("minimized", minimized(c));
    if shape == CommentShape::Graphql {
        h.set("pin", Value::Null);
    }
    h
}

// ------------------------------------------------------------- events

/// `issue_event_hash` (issues_dependency.rb:293-327) with
/// `issue_event_meta_data` (:358-503). Feature-flagged metadata (issue
/// types, sub-issues, dependencies, intents, connection subjects) is off,
/// as it defaults in legacy.
pub async fn event_hash<B: TimelineBackend>(
    b: &B,
    repo: &RepoInfo,
    e: &IssueEvent,
    issue: Option<&Issue>,
    filter_project_events: bool,
) -> Obj {
    let rp = repo_path(repo);
    // IssueEvent stores (un)assigned with actor = assignee.
    let actor = match &e.payload {
        EventPayload::Assignment { assignee, .. } => Some(*assignee),
        _ => e.actor_id,
    };
    let (commit_id, commit_url) = commit_fields(b, repo, e).await;
    let mut h = Obj::new();
    h.set("id", e.id.0)
        .set("node_id", event_node_id(e))
        .set("url", format!("{}/repos/{rp}/issues/events/{}", api(b), e.id.0))
        .set("actor", user_hash(b, actor))
        .set("event", e.event.as_str())
        .set("commit_id", commit_id)
        .set("commit_url", commit_url)
        .set("created_at", time(e.created_at));
    meta(b, e, filter_project_events, &mut h);
    if let Some(i) = issue {
        h.set("issue", b.issue_json(repo, i));
    }
    h.set("performed_via_gitvault_app", Value::Null);
    h
}

/// `commit_id_for` / `referenced_commit_url` (issues_dependency.rb:1579-1599):
/// shown when the commit's repository is this one or public.
async fn commit_fields<B: TimelineBackend>(b: &B, repo: &RepoInfo, e: &IssueEvent) -> (Option<String>, Option<String>) {
    let id = if e.event == EventType::HeadRefForcePushed {
        match &e.payload {
            EventPayload::Ref { after_commit_oid, .. } => after_commit_oid.clone(),
            _ => None,
        }
    } else {
        e.commit_id.clone()
    };
    let Some(id) = id else { return (None, None) };
    let commit_repo = match e.commit_repo_id {
        Some(r) if r != repo.id => {
            if !b.repo_settings(r).public {
                return (None, None);
            }
            match gitvault_core::ports::RepoDirectory::get(b.api().directory(), r).await {
                Some(info) => info,
                None => return (None, None),
            }
        }
        _ => repo.clone(),
    };
    let url = format!("{}/repos/{}/commits/{id}", api(b), repo_path(&commit_repo));
    (Some(id), Some(url))
}

fn meta<B: TimelineBackend>(b: &B, e: &IssueEvent, filter_project_events: bool, h: &mut Obj) {
    use EventType as E;
    match (&e.payload, e.event) {
        (EventPayload::Label { name, color, .. }, E::Labeled | E::Unlabeled) => {
            let mut l = Obj::new();
            l.set("name", name.as_str()).set("color", color.as_str());
            h.set("label", l);
        }
        (_, E::Labeled | E::Unlabeled) => {
            let mut l = Obj::new();
            l.set("name", Value::Null).set("color", Value::Null);
            h.set("label", l);
        }
        (p, E::Closed | E::Reopened) => {
            let r = match p {
                EventPayload::State { state_reason } => state_reason.clone(),
                _ => None,
            };
            h.set("state_reason", r);
        }
        (EventPayload::Assignment { assignee, assigner }, E::Assigned | E::Unassigned) => {
            h.set("assignee", user_hash(b, Some(*assignee))).set("assigner", user_hash(b, *assigner));
        }
        (p, E::Milestoned | E::Demilestoned) => {
            let title = match p {
                EventPayload::Milestone { title, .. } => Some(title.clone()),
                _ => None,
            };
            let mut m = Obj::new();
            m.set("title", title);
            h.set("milestone", m);
        }
        (p, E::Renamed) => {
            let (from, to) = match p {
                EventPayload::Rename { from, to } => (Some(from.clone()), Some(to.clone())),
                _ => (None, None),
            };
            let mut r = Obj::new();
            r.set("from", from).set("to", to);
            h.set("rename", r);
        }
        (p, E::ReviewRequested | E::ReviewRequestRemoved) => {
            h.set("review_requester", user_hash(b, e.actor_id));
            match p {
                EventPayload::ReviewRequest { reviewer: Reviewer::Team(t) } => {
                    h.set("requested_team", b.team_json(*t));
                }
                EventPayload::ReviewRequest { reviewer: Reviewer::User(u) } => {
                    h.set("requested_reviewer", user_hash(b, Some(*u)));
                }
                _ => {
                    h.set("requested_reviewer", Value::Null);
                }
            }
        }
        (EventPayload::ReviewDismissed { review_id, state_was, message, dismissal_commit_id }, E::ReviewDismissed) => {
            let mut d = Obj::new();
            d.set("state", state_was.as_str())
                .set("review_id", review_id.0)
                .set("dismissal_message", message.clone());
            if let Some(c) = dismissal_commit_id {
                d.set("dismissal_commit_id", c.as_str());
            }
            h.set("dismissed_review", d);
        }
        (EventPayload::ProjectCard { card_id, project_id, column_name, previous_column_name }, t)
            if t.is_project_classic() =>
        {
            if filter_project_events {
                // `visible_to?` for project events is not modelled: hidden.
                return;
            }
            let mut c = Obj::new();
            c.set("id", card_id.0)
                .set("url", format!("{}/projects/columns/cards/{}", api(b), card_id.0))
                .set("project_id", project_id.0)
                .set("project_url", format!("{}/projects/{}", api(b), project_id.0))
                .set("column_name", column_name.as_str());
            if let Some(p) = previous_column_name {
                c.set("previous_column_name", p.as_str());
            }
            h.set("project_card", c);
        }
        (p, E::Locked) => {
            let r = match p {
                EventPayload::Locked { lock_reason } => lock_reason.clone(),
                _ => None,
            };
            h.set("lock_reason", r);
        }
        _ => {}
    }
}
