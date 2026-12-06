//! `app/api/organization_teams.rb`, `organization_team_repositories.rb`.
//!
//! Team maintainers are not modelled (team membership roles live nowhere
//! yet), so `admin_team` is org owners only. Team membership for secret-team
//! visibility comes from `AbilityStore::teams_of`.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::{json, Map, Value};

use gitvault_api::repos::RError;
use gitvault_api::shared::request::{parse_repo_id, Authed};
use gitvault_authz::AbilityStore;
use gitvault_core::auth::{account, AccountScope, Action, Authorizer, Decision, Principal};
use gitvault_orgs::{OrgError, OrgStore, Organization, Team, TeamId, TeamPrivacy, TeamValidationError as E};
use gitvault_users::User;

use crate::body::{apply_repo_counts, org_hash, team_hash, OrgOpts, OrgView};
use crate::common::*;
use crate::details::{AccountDetails, TeamDetails, NOTIFICATIONS_DISABLED, NOTIFICATIONS_ENABLED};
use crate::json::Obj;
use crate::AccountsBackend;

/// `forbid: true` default (app/platform/authorization.rb:1896-1899).
const FORBID: &str = "Must have admin rights to Repository.";
const UPDATE_DOC: &str = "/rest/reference/teams#update-a-team";

/// Team validation errors as `errors.full_messages` (team.rb:185-193, 2562-2616).
fn full_message(e: &E) -> String {
    match e {
        E::NameBlank => "Name can't be blank".into(),
        E::NameTooLong => {
            format!("Name is too long (maximum is {} characters)", gitvault_orgs::team::MAX_TEAM_NAME_LENGTH)
        }
        E::NameNotUnicode3 => "Name doesn't accept 4-byte Unicode".into(),
        E::NameTaken => "Name must be unique for this org".into(),
        E::SlugTaken => "Slug must be unique for this org".into(),
        E::ParentInOtherOrg => "Parent team must be a member of the same org".into(),
        E::ParentCycle => "Parent team can't be a child of the current team".into(),
        E::ParentSecret => "Parent team can't be a secret team".into(),
        E::ParentExternallyManaged => "Parent team can't have team sync enabled".into(),
        E::ParentEnterpriseManaged => "Parent team can't be enterprise team managed".into(),
        E::SecretChild => "Visibility can't be secret for a child team".into(),
        E::SecretParent => "Visibility can't be secret for a parent team".into(),
    }
}

/// `deliver_team_creation_error!` / `deliver_team_update_error!` /
/// `deliver_team_deletion_error!` (organization_teams.rb:981-985, 1071-1074, 1104-1107).
fn team_error(message: &str, doc: Option<&str>) -> RError {
    let e = json!({ "resource": "Team", "code": "unprocessable", "field": "data", "message": message });
    let err = RError::status(422).with_errors(vec![e]);
    match doc {
        Some(d) => err.with_doc(d),
        None => err,
    }
}

/// `team_permission_error_message` (organization_teams.rb:1061-1069).
fn permission_error(permission: &str) -> Option<RError> {
    (permission.eq_ignore_ascii_case("admin"))
        .then(|| RError::new(422, "Setting team permission to admin is no longer supported"))
}

struct Ctx {
    p: Principal,
    /// The endpoint's account scope (its `control_access` verb).
    scope: &'static AccountScope,
    account: User,
    org: Organization,
    teams: Vec<Team>,
    my_teams: Vec<u64>,
}

impl Ctx {
    fn subject(&self) -> Option<u64> {
        org_subject(&self.p, self.scope, &self.org)
    }
    fn owner(&self) -> bool {
        is_owner(&self.org, self.subject())
    }
    fn member(&self) -> bool {
        is_member(&self.org, self.subject())
    }
    /// `visible_teams_for` / `team_member_reader`: owners see every team,
    /// members see closed teams and the secret teams they belong to.
    fn visible(&self, t: &Team) -> bool {
        self.owner()
            || (self.member() && (t.privacy == TeamPrivacy::Closed || self.my_teams.contains(&t.id.0)))
    }
    fn live(&self) -> impl Iterator<Item = &Team> {
        self.teams.iter().filter(|t| !t.deleted)
    }
    /// `find_team!` on `:team_id` (the router rewrote `/orgs/:org/teams/:slug`).
    fn by_id(&self, id: &str) -> Res<Team> {
        let id = path_id(id)?;
        self.live().find(|t| t.id.0 == id).cloned().ok_or_else(RError::not_found)
    }
    fn parent_of(&self, t: &Team) -> Option<&Team> {
        t.parent.and_then(|p| self.teams.iter().find(|x| x.id == p))
    }
}

async fn ctx<B: AccountsBackend>(
    b: &B,
    auth: &Authed,
    headers: &HeaderMap,
    login: &str,
    scope: &'static AccountScope,
) -> Res<Ctx> {
    let p = caller(b, auth, headers)?;
    let (account, org) = find_org(b, login).await?;
    let teams = b.orgs().list_teams(org.id).await.map_err(org_err)?;
    let my_teams = match org_subject(&p, scope, &org) {
        Some(id) => b.abilities().teams_of(id).map_err(|_| RError::status(500))?,
        None => Vec::new(),
    };
    Ok(Ctx { p, scope, account, org, teams, my_teams })
}

/// A grant that can see the organization but lacks the endpoint's scope is
/// told so (403 with its message); other missing scopes leave the caller a
/// non-member.
fn refuse_credential(c: &Ctx) -> Res<()> {
    match org_credential_message(&c.p, c.scope, &c.org) {
        Some(m) => Err(RError::new(403, m)),
        None => Ok(()),
    }
}

fn body<B: AccountsBackend>(b: &B, c: &Ctx, t: &Team, full: bool) -> Obj {
    let cfg = &b.config().urls;
    let details = b.details().team(t.id.0);
    let parent = c.parent_of(t).map(|p| (p, b.details().team(p.id.0)));
    let parent = parent.as_ref().map(|(p, d)| (*p, d.as_ref()));
    let org = full.then(|| {
        let opts = OrgOpts { view: OrgView::Full, plan: false, signed_in: true, base_permission: None };
        let mut h = org_hash(cfg, &c.account, b.details().profile(c.account.id.0).as_ref(), &opts);
        if let Some(n) = b.repo_counts(c.account.id.0, true) {
            apply_repo_counts(&mut h, &n);
        }
        h
    });
    team_hash(cfg, &c.account.login, t, details.as_ref(), parent, org, None)
}

/// teams/list (organization_teams.rb:28-59).
pub async fn list<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Path(login): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let c = ctx(&*b, &auth, &headers, &login, &account::READ_ORG_MEMBERS).await?;
        refuse_credential(&c)?;
        if !c.member() {
            return Err(deny(&c.p, true, Some(FORBID)));
        }
        let mut teams: Vec<&Team> = c.live().filter(|t| c.visible(t)).collect();
        teams.sort_by(|a, b| a.slug.cmp(&b.slug));
        let items: Vec<Obj> = teams.iter().map(|t| body(&*b, &c, t, false)).collect();
        let url = format!("{}/organizations/{}/teams", b.config().urls.api_base, login);
        let (page, link) = paginate(&items, &q, url, raw.as_deref());
        Ok(with_link(json_list(StatusCode::OK, &page), link))
    })
    .await
}

/// teams/get-by-name (organization_teams.rb:256-270).
pub async fn get<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Path((login, slug)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let c = ctx(&*b, &auth, &headers, &login, &account::GET_TEAM).await?;
        let team = c.by_id(&slug)?;
        if !c.visible(&team) {
            return Err(deny(&c.p, false, org_credential_message(&c.p, c.scope, &c.org)));
        }
        Ok(obj(StatusCode::OK, &body(&*b, &c, &team, true)))
    })
    .await
}

fn str_attr(data: &Map<String, Value>, k: &str) -> Option<String> {
    match data.get(k) {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(other) => Some(other.to_string()),
    }
}

fn present(s: &Option<String>) -> bool {
    s.as_ref().is_some_and(|s| !s.trim().is_empty())
}

/// The parent named by `parent_team_id` (organization_teams.rb:122-147, 306-340):
/// unknown is 403 "Invalid parent team id"; a parent the caller cannot
/// administer is 403 "You must be a maintainer of the parent team" when
/// visible and 404 otherwise.
fn resolve_parent(c: &Ctx, raw: &str) -> Res<Team> {
    let parent = raw.parse::<u64>().ok().and_then(|id| c.live().find(|t| t.id.0 == id)).cloned();
    match parent {
        None => Err(deny(&c.p, false, Some("Invalid parent team id"))),
        Some(t) if c.owner() => Ok(t),
        Some(t) if c.visible(&t) => Err(deny(&c.p, false, Some("You must be a maintainer of the parent team"))),
        Some(_) => Err(RError::not_found()),
    }
}

fn store_error(e: OrgError, doc: Option<&str>) -> RError {
    match e {
        OrgError::InvalidTeam(errs) => {
            let msgs: Vec<String> = errs.iter().map(full_message).collect();
            team_error(&msgs.join(", "), doc)
        }
        other => org_err(other),
    }
}

/// teams/create (organization_teams.rb:103-253). `repo_names`,
/// `maintainers` and `ldap_dn` are not modelled (the creator's maintainer
/// membership neither).
pub async fn create<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Path(login): Path<String>,
    auth: Authed,
    headers: HeaderMap,
    raw_body: Bytes,
) -> Response {
    respond(&*b, async {
        let c = ctx(&*b, &auth, &headers, &login, &account::CREATE_TEAM).await?;
        refuse_credential(&c)?;
        // `create_team` -> `team_creator`: org members.
        if !c.member() {
            return Err(deny(&c.p, true, Some(FORBID)));
        }
        let data = parse_object(&raw_body)?;
        let name = match data.get("name") {
            Some(Value::String(s)) => s.clone(),
            None | Some(Value::Null) => return Err(invalid("\"name\" wasn't supplied.")),
            Some(_) => return Err(invalid("\"name\" must be a string.")),
        };
        let parent_raw = str_attr(&data, "parent_team_id");
        let parent = if present(&parent_raw) { Some(resolve_parent(&c, parent_raw.as_deref().unwrap_or(""))?) } else { None };
        let permission = str_attr(&data, "permission").filter(|s| !s.is_empty());
        if let Some(e) = permission.as_deref().and_then(permission_error) {
            return Err(e);
        }
        let privacy = str_attr(&data, "privacy")
            .and_then(|s| TeamPrivacy::parse(&s))
            .unwrap_or(if parent.is_some() { TeamPrivacy::Closed } else { TeamPrivacy::Secret });
        let notification = str_attr(&data, "notification_setting")
            .filter(|s| s == NOTIFICATIONS_ENABLED || s == NOTIFICATIONS_DISABLED)
            .unwrap_or_else(|| NOTIFICATIONS_ENABLED.into());
        let mut details = TeamDetails::new(b.details().now());
        details.description = str_attr(&data, "description");
        details.notification_setting = notification;
        if let Some(perm) = permission {
            let lower = perm.to_lowercase();
            if !["pull", "push"].contains(&lower.as_str()) {
                return Err(team_error(&format!("{perm} is not a valid team permission."), None));
            }
            details.permission = lower;
        }
        let mut team = Team::new(TeamId(b.details().next_team_id()), c.org.id, name);
        team.privacy = privacy;
        team.parent = parent.map(|p| p.id);
        let team = b.orgs().create_team(team).await.map_err(|e| store_error(e, None))?;
        b.details().put_team(team.id.0, details);
        let mut c = c;
        c.teams.push(team.clone());
        Ok(obj(StatusCode::CREATED, &body(&*b, &c, &team, true)))
    })
    .await
}

/// `admin_team` (orgs_access.rb:224-234) without team maintainers: owners.
/// No forbidden message is set, so a refusal is a 404.
fn require_team_admin(c: &Ctx) -> Res<()> {
    refuse_credential(c)?;
    if c.owner() {
        Ok(())
    } else {
        Err(RError::not_found())
    }
}

/// teams/update-in-org (organization_teams.rb:273-410).
pub async fn update<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Path((login, slug)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    raw_body: Bytes,
) -> Response {
    respond(&*b, async {
        let mut c = ctx(&*b, &auth, &headers, &login, &account::ADMIN_TEAM).await?;
        let mut team = c.by_id(&slug)?;
        require_team_admin(&c)?;
        let data = parse_object(&raw_body)?;
        if data.contains_key("parent_team_id") {
            let raw = str_attr(&data, "parent_team_id");
            team.parent = if present(&raw) { Some(resolve_parent(&c, raw.as_deref().unwrap_or(""))?.id) } else { None };
        }
        let mut details = b.details().team(team.id.0).unwrap_or_else(|| TeamDetails::new(b.details().now()));
        if let Some(name) = str_attr(&data, "name") {
            team.name = name;
        }
        if let Some(d) = str_attr(&data, "description") {
            details.description = Some(d);
        }
        if let Some(p) = str_attr(&data, "privacy").and_then(|s| TeamPrivacy::parse(&s)) {
            team.privacy = p;
        }
        if let Some(n) = str_attr(&data, "notification_setting")
            .filter(|s| s == NOTIFICATIONS_ENABLED || s == NOTIFICATIONS_DISABLED)
        {
            details.notification_setting = n;
        }
        if let Some(perm) = str_attr(&data, "permission").filter(|s| !s.is_empty()) {
            if let Some(e) = permission_error(&perm) {
                return Err(e.with_doc(UPDATE_DOC));
            }
            let lower = perm.to_lowercase();
            if !["pull", "push"].contains(&lower.as_str()) {
                return Err(team_error(&format!("{perm} is not a valid team permission."), Some(UPDATE_DOC)));
            }
            details.permission = lower;
        }
        let team = b.orgs().update_team(team).await.map_err(|e| store_error(e, Some(UPDATE_DOC)))?;
        details.updated_at = b.details().now();
        b.details().put_team(team.id.0, details);
        if let Some(slot) = c.teams.iter_mut().find(|t| t.id == team.id) {
            *slot = team.clone();
        }
        Ok(obj(StatusCode::OK, &body(&*b, &c, &team, true)))
    })
    .await
}

/// teams/delete-in-org (organization_teams.rb:413-466): the row is
/// soft-deleted (`deleted`), as legacy does before the destroy job.
pub async fn delete<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Path((login, slug)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    raw_body: Bytes,
) -> Response {
    respond(&*b, async {
        parse_body(&raw_body)?;
        let c = ctx(&*b, &auth, &headers, &login, &account::ADMIN_TEAM).await?;
        let mut team = c.by_id(&slug)?;
        require_team_admin(&c)?;
        team.deleted = true;
        b.orgs().update_team(team).await.map_err(|e| match e {
            OrgError::InvalidTeam(errs) => {
                let msgs: Vec<String> = errs.iter().map(full_message).collect();
                team_error(&msgs.join(", "), None)
            }
            other => org_err(other),
        })?;
        Ok(empty(StatusCode::NO_CONTENT))
    })
    .await
}

/// teams/list-child-in-org (organization_teams.rb:469-493).
pub async fn children<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Path((login, slug)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let c = ctx(&*b, &auth, &headers, &login, &account::GET_TEAM).await?;
        let team = c.by_id(&slug)?;
        refuse_credential(&c)?;
        if !c.visible(&team) {
            return Err(deny(&c.p, true, Some(FORBID)));
        }
        let mut kids: Vec<&Team> = c.live().filter(|t| t.parent == Some(team.id)).collect();
        kids.sort_by_key(|t| t.id);
        let items: Vec<Obj> = kids.iter().map(|t| body(&*b, &c, t, false)).collect();
        let url = format!("{}/organizations/{}/team/{}/teams", b.config().urls.api_base, login, slug);
        let (page, link) = paginate(&items, &q, url, raw.as_deref());
        Ok(with_link(json_list(StatusCode::OK, &page), link))
    })
    .await
}

/// teams/list-members-in-org and teams/list-members-legacy
/// (organization_teams.rb:522-555).
pub struct TeamMembers;

impl TeamMembers {
    /// The team's members, its child teams' included
    /// (`Team::Membership::ScopeBuilder`, `membership: "all"`), ordered by
    /// user id, as `simple_user_hash`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `login`, `slug`: the organization and the team id (the router
    ///   rewrote `/orgs/{org}/teams/{slug}`).
    /// - `q`: `role` (`maintainer`, `member`, anything else for all) and
    ///   the pagination parameters.
    /// - `raw`: the raw query, for the `Link` header.
    /// - `auth`, `headers`: the caller.
    ///
    /// # Note
    /// Authorization is `control_access :get_team`, as for the team
    /// itself: a team the caller cannot see is 404 (403 with the
    /// credential's message for a grant that lacks the scope). Team
    /// maintainers are not modelled, so `maintainer` is the members who
    /// own the organization (legacy adds org owners to the team's
    /// maintainers) and `member` the others.
    ///
    /// # Returns
    /// 200 and the page of users, with a `Link` header.
    pub async fn list<B: AccountsBackend>(
        State(b): State<Arc<B>>,
        Path((login, slug)): Path<(String, String)>,
        Query(q): Query<HashMap<String, String>>,
        RawQuery(raw): RawQuery,
        auth: Authed,
        headers: HeaderMap,
    ) -> Response {
        respond(&*b, async {
            let c = ctx(&*b, &auth, &headers, &login, &account::GET_TEAM).await?;
            let team = c.by_id(&slug)?;
            if !c.visible(&team) {
                return Err(deny(&c.p, false, org_credential_message(&c.p, c.scope, &c.org)));
            }
            let mut subtree = vec![team.id];
            let mut i = 0;
            while i < subtree.len() {
                let parent = subtree[i];
                subtree.extend(c.live().filter(|t| t.parent == Some(parent)).map(|t| t.id));
                i += 1;
            }
            let owner_ids: Vec<u64> =
                c.org.members().filter(|(_, r)| *r == gitvault_orgs::MemberRole::Owner).map(|(u, _)| u.0).collect();
            let role = q.get("role").map(String::as_str);
            let mut ids = Vec::new();
            for (u, _) in c.org.members() {
                let teams = b.abilities().teams_of(u.0).map_err(|_| RError::status(500))?;
                if !teams.iter().any(|t| subtree.iter().any(|s| s.0 == *t)) {
                    continue;
                }
                let owner = owner_ids.contains(&u.0);
                match role {
                    Some("maintainer") if !owner => continue,
                    Some("member") if owner => continue,
                    _ => {}
                }
                ids.push(u.0);
            }
            ids.sort_unstable();
            ids.dedup();
            let mut users = Vec::new();
            for id in ids {
                if let Some(u) = user_by_id(&*b, id).await? {
                    users.push(u);
                }
            }
            let cfg = &b.config().urls;
            let items: Vec<Obj> = users.iter().map(|u| crate::body::simple_user(cfg, u)).collect();
            let url = format!("{}/organizations/{}/team/{}/members", cfg.api_base, login, slug);
            let (page, link) = paginate(&items, &q, url, raw.as_deref());
            Ok(with_link(json_list(StatusCode::OK, &page), link))
        })
        .await
    }
}

/// teams/check-permissions-for-repo-in-org
/// (organization_team_repositories.rb:91-128). The
/// `application/vnd.github.repository+json` variant (200 with a repository
/// body) is not ported; access is always answered with 204.
pub async fn check_repo<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Path((login, slug, id)): Path<(String, String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let c = ctx(&*b, &auth, &headers, &login, &account::GET_TEAM_REPO).await?;
        let team = c.by_id(&slug)?;
        let repo = parse_repo_id(&id)?;
        // `team_repo_reader`: the caller sees the team and can read the repository.
        let readable = b.authz().decide(&c.p, Action::ReadRefs, repo) == Decision::Allow;
        if !c.visible(&team) || !readable {
            return Err(RError::not_found());
        }
        // `direct_or_inherited_repo_ids`: the team or an ancestor holds a grant.
        let mut cur = Some(team.id);
        let mut depth = 0;
        while let Some(t) = cur {
            if b.abilities().team_grant(t.0, repo).map_err(|_| RError::status(500))?.is_some() {
                return Ok(empty(StatusCode::NO_CONTENT));
            }
            cur = c.teams.iter().find(|x| x.id == t).and_then(|x| x.parent);
            depth += 1;
            if depth > 64 {
                break;
            }
        }
        Err(RError::not_found())
    })
    .await
}
