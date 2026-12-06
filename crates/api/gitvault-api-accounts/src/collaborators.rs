//! `app/api/repository_collaborators.rb` (read endpoints) and
//! repos/list-teams (`app/api/repositories.rb:1291-1304`).
//!
//! Not modelled, so never listed: all-repository role grants
//! (`all_repo_role_grants`), business teams, and public organization
//! membership (a viewer outside the organization sees no one through the
//! organization or its teams, as `orgs/list-members` shows them no one).

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;

use gitvault_api::repos::RError;
use gitvault_api::shared::request::{parse_repo_id, Authed};
use gitvault_authz::{
    effective_permission, AbilityAction, AbilityStore, Owner, RepoFacts, RepoRole, RoleRef, Visibility,
};
use gitvault_core::auth::{Action, Authorizer, Decision, Principal};
use gitvault_core::RepoId;
use gitvault_orgs::{OrgId, OrgStore, Organization, Team, TeamPrivacy};
use gitvault_users::User;

use crate::body::{collaborator_hash, role_name, team_hash};
use crate::details::AccountDetails;
use crate::common::*;
use crate::json::Obj;
use crate::AccountsBackend;

/// `find_repo!`, then `list_collaborators` / `see_user_permission`
/// (repos_access.rb:378-393: `repo_resources_writer`). A public repository
/// answers 403 with `public_message` (and 401 to anonymous callers); a
/// private one hides itself with a 404.
async fn repo_for_writer<B: AccountsBackend>(
    b: &B,
    auth: &Authed,
    headers: &HeaderMap,
    id: &str,
    public_message: &str,
) -> Res<(RepoId, RepoFacts)> {
    let p = caller(b, auth, headers)?;
    let repo = parse_repo_id(id)?;
    let facts = b.abilities().repo(repo).map_err(|_| RError::status(500))?.ok_or_else(RError::not_found)?;
    let public = facts.visibility == Visibility::Public;
    let allowed = |a| b.authz().decide(&p, a, repo) == Decision::Allow;
    if !allowed(Action::ReadRefs) {
        return Err(RError::not_found());
    }
    if !allowed(Action::WriteRef) {
        let message = credential_message(&p).unwrap_or(public_message);
        return Err(deny(&p, public, public.then_some(message)));
    }
    Ok((repo, facts))
}

fn not_a_user(login: &str, doc: Option<&str>) -> RError {
    let e = RError::new(404, format!("{login} is not a user"));
    match doc {
        Some(d) => e.with_doc(d),
        None => e,
    }
}

/// `role_based_access_level`: the effective role; a public repository gives
/// any person read (ability_dependency.rb:612-623). Accounts that are not
/// people have none (:614).
fn role_of<B: AccountsBackend>(b: &B, user: &User, repo: RepoId, facts: &RepoFacts) -> Res<Option<RepoRole>> {
    if !user.account_type.is_user() {
        return Ok(None);
    }
    let eff = effective_permission(b.abilities(), user.id.0, repo).map_err(|_| RError::status(500))?;
    let public = (facts.visibility == Visibility::Public).then_some(RepoRole::Read);
    Ok(eff.role.max(public))
}

/// `direct_or_team_member_ids(immediate_only: false)`: a direct grant, or a
/// grant to one of the user's teams or their ancestors.
fn direct_or_team_member<B: AccountsBackend>(b: &B, user: u64, repo: RepoId) -> Res<bool> {
    let a = b.abilities();
    let err = |_| RError::status(500);
    if a.user_grant(user, repo).map_err(err)?.is_some() {
        return Ok(true);
    }
    for team in a.teams_of(user).map_err(err)? {
        let mut cur = Some(team);
        let mut depth = 0;
        while let Some(t) = cur {
            if a.team_grant(t, repo).map_err(err)?.is_some() {
                return Ok(true);
            }
            cur = a.parent_team(t).map_err(err)?;
            depth += 1;
            if depth > 64 {
                break;
            }
        }
    }
    Ok(false)
}

/// repos/check-collaborator (repository_collaborators.rb:112-144).
pub async fn check<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Path((id, login)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let (repo, _) =
            repo_for_writer(&*b, &auth, &headers, &id, "Must have push access to view repository collaborators.").await?;
        let collab =
            user_by_login(&*b, &login).await?.ok_or_else(|| not_a_user(&login, Some("/v3/repos/collaborators/#get")))?;
        if direct_or_team_member(&*b, collab.id.0, repo)? {
            Ok(empty(StatusCode::NO_CONTENT))
        } else {
            Err(RError::not_found())
        }
    })
    .await
}

/// repos/get-collaborator-permission-level (repository_collaborators.rb:147-170),
/// body `repository_collaborator_permission` (repositories_dependency.rb:1043-1052).
pub async fn permission<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Path((id, login)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let (repo, facts) =
            repo_for_writer(&*b, &auth, &headers, &id, "Must have push access to view collaborator permission.").await?;
        let collab = user_by_login(&*b, &login).await?.ok_or_else(|| not_a_user(&login, None))?;
        let role = role_of(&*b, &collab, repo, &facts)?;
        // `access_level_for` collapses to the stored ability action.
        let permission = match role.map(RepoRole::ability_action) {
            Some(AbilityAction::Admin) => "admin",
            Some(AbilityAction::Write) => "write",
            Some(AbilityAction::Read) => "read",
            None => "none",
        };
        let mut h = Obj::new();
        h.set("permission", permission)
            .set("user", collaborator_hash(&b.config().urls, &collab, role))
            .set("role_name", role_name(role));
        Ok(obj(StatusCode::OK, &h))
    })
    .await
}

fn store_err<E>(_: E) -> RError {
    RError::status(500)
}

/// `VALID_PERMISSIONS` (repository_collaborators.rb:8).
const VALID_PERMISSIONS: [&str; 5] = ["pull", "triage", "push", "maintain", "admin"];

/// `enforce_valid_permission!` (repository_collaborators.rb:411-417).
fn valid_permission(permission: Option<&str>) -> Res<()> {
    match permission {
        Some(p) if !VALID_PERMISSIONS.contains(&p) => Err(RError::new(
            422,
            format!("The permission '{p}' is not valid. Supported values are: {}.", VALID_PERMISSIONS.join(", ")),
        )
        .with_doc("/rest/collaborators/collaborators#list-repository-collaborators")),
        _ => Ok(()),
    }
}

/// `Repository.permission_to_action` narrowed through
/// `Ability::NEXT_HIGVEST_ABILITY_FOR_ROLE`: the ability action to query,
/// and the role whose holders are added (triage, maintain).
fn permission_filter(permission: &str) -> (AbilityAction, Option<RepoRole>) {
    match permission {
        "pull" => (AbilityAction::Read, None),
        "triage" => (AbilityAction::Write, Some(RepoRole::Triage)),
        "push" => (AbilityAction::Write, None),
        "maintain" => (AbilityAction::Admin, Some(RepoRole::Maintain)),
        _ => (AbilityAction::Admin, None),
    }
}

/// Who may appear in a repository's collaborator list, from the ability
/// store and the owning organization.
struct Membership<'a, S: AbilityStore + ?Sized> {
    store: &'a S,
    repo: RepoId,
    /// Direct collaborator grants with their stored ability action.
    direct: Vec<(u64, RoleRef, AbilityAction)>,
    /// The owner of a user-owned repository.
    owner_user: Option<u64>,
    org: Option<Organization>,
    /// `organization.default_repository_permission`.
    base: Option<RepoRole>,
    /// The viewer is an organization member or owner, so
    /// `limit_to_public_members?` is false.
    viewer_member: bool,
}

/// The `abilities.action` of a grant: a preset's, or a custom role's base.
fn grant_action<S: AbilityStore + ?Sized>(store: &S, r: RoleRef) -> Res<AbilityAction> {
    Ok(match r {
        RoleRef::Preset(p) => p.ability_action(),
        RoleRef::Custom(id) => {
            store.custom_role(id).map_err(store_err)?.map_or(AbilityAction::Read, |c| c.base.ability_action())
        }
    })
}

impl<S: AbilityStore + ?Sized> Membership<'_, S> {
    /// `member_ids(min_action:)`: direct collaborators at `min` or above.
    fn member_ids(&self, min: Option<AbilityAction>) -> BTreeSet<u64> {
        self.direct.iter().filter(|(_, _, a)| min.is_none_or(|m| *a >= m)).map(|(u, _, _)| *u).collect()
    }

    fn org_member_ids(&self) -> BTreeSet<u64> {
        self.org.iter().flat_map(|o| o.members().map(|(u, _)| u.0)).collect()
    }

    /// Organization members on a team (or a descendant of a team) whose
    /// grant on the repository satisfies `team_matches`
    /// (`Team.member_ids_of(team_ids, immediate_only: false)`).
    fn team_member_ids(&self, team_matches: impl Fn(RoleRef, AbilityAction) -> bool) -> Res<BTreeSet<u64>> {
        let mut out = BTreeSet::new();
        for user in self.org_member_ids() {
            'teams: for team in self.store.teams_of(user).map_err(store_err)? {
                let mut cur = Some(team);
                let mut depth = 0;
                while let Some(t) = cur {
                    if let Some(g) = self.store.team_grant(t, self.repo).map_err(store_err)? {
                        if team_matches(g, grant_action(self.store, g)?) {
                            out.insert(user);
                            break 'teams;
                        }
                    }
                    cur = self.store.parent_team(t).map_err(store_err)?;
                    depth += 1;
                    if depth > 64 {
                        break;
                    }
                }
            }
        }
        Ok(out)
    }

    /// `direct_or_team_member_ids(viewer:, immediate_only: false, min_action:)`
    /// (membership_dependency.rb:37-117).
    fn direct_or_team_member_ids(&self, min: Option<AbilityAction>) -> Res<BTreeSet<u64>> {
        let mut c = self.member_ids(min);
        let Some(org) = &self.org else {
            c.extend(self.owner_user);
            return Ok(c);
        };
        let any_direct = self.member_ids(None);
        if let Some(base) = self.base {
            if min.is_none_or(|m| base.ability_action() >= m) {
                if self.viewer_member {
                    c.extend(self.org_member_ids());
                } else if min.is_some() {
                    c.extend(self.org_member_ids().intersection(&any_direct));
                }
            }
        }
        // `all_team_member_ids(include_org_admins: true, ...)`
        let mut team = self.team_member_ids(|_, a| min.is_none_or(|m| a >= m))?;
        team.extend(org.owners().map(|u| u.0));
        if self.viewer_member {
            c.extend(team);
        } else if min.is_some() {
            c.extend(team.intersection(&any_direct));
        }
        Ok(c)
    }

    /// `outside_collaborators_ids(min_action:)`.
    fn outside_collaborators_ids(&self, min: Option<AbilityAction>) -> BTreeSet<u64> {
        let org = self.org_member_ids();
        self.member_ids(min).into_iter().filter(|u| !org.contains(u)).collect()
    }

    /// `direct_member_ids`: direct collaborators and a user owner.
    fn direct_member_ids(&self) -> BTreeSet<u64> {
        let mut c = self.member_ids(None);
        c.extend(self.owner_user);
        c
    }

    /// The member ids of list-collaborators (repository_collaborators.rb:49-84).
    fn list(&self, affiliation: Option<&str>, permission: Option<&str>) -> Res<BTreeSet<u64>> {
        let (action, role) = match permission.map(permission_filter) {
            Some((a, r)) => (Some(a), r),
            None => (None, None),
        };
        let mut ids = match affiliation {
            Some("outside") => self.outside_collaborators_ids(action),
            Some("direct") => {
                let direct = self.direct_member_ids();
                match action {
                    Some(_) => direct.intersection(&self.direct_or_team_member_ids(action)?).copied().collect(),
                    None => direct,
                }
            }
            _ => self.direct_or_team_member_ids(action)?,
        };
        if let Some(role) = role {
            // `actors_granted_role_on_target_repo`: holders of exactly `role`.
            let exact = RoleRef::Preset(role);
            let users: BTreeSet<u64> =
                self.direct.iter().filter(|(_, g, _)| *g == exact).map(|(u, _, _)| *u).collect();
            let by_team = self.team_member_ids(|g, _| g == exact)?;
            match affiliation {
                Some("direct") => {
                    ids.extend(users);
                    ids.extend(by_team.intersection(&self.direct_member_ids()));
                }
                Some("outside") => {
                    let outside = self.outside_collaborators_ids(None);
                    ids.extend(users.union(&by_team).filter(|u| outside.contains(u)));
                }
                _ => {
                    ids.extend(users);
                    ids.extend(by_team);
                }
            }
        }
        Ok(ids)
    }
}

async fn membership<'a, B: AccountsBackend>(
    b: &'a B,
    p: &Principal,
    repo: RepoId,
    facts: &RepoFacts,
) -> Res<Membership<'a, B::Abilities>> {
    let store = b.abilities();
    let mut direct = Vec::new();
    for user in store.repo_grant_users(repo).map_err(store_err)? {
        if let Some(g) = store.user_grant(user, repo).map_err(store_err)? {
            direct.push((user, g, grant_action(store, g)?));
        }
    }
    let (owner_user, org, base) = match facts.owner {
        Owner::User(u) => (Some(u), None, None),
        Owner::Org(o) => {
            let org = b.orgs().get_org(OrgId(o)).await.map_err(org_err)?;
            (None, Some(org), store.org_base_permission(o).map_err(store_err)?)
        }
    };
    let viewer_member = org.as_ref().is_some_and(|o| is_member(o, p.person_id()));
    Ok(Membership { store, repo, direct, owner_user, org, base, viewer_member })
}

/// repos/list-collaborators (repository_collaborators.rb:12-109). Ids are
/// ordered and paginated, then each page's users are loaded
/// (`member_ids.sort.paginate`, `User.where(id:).order(:id)`).
pub async fn list<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let (repo, facts) =
            repo_for_writer(&*b, &auth, &headers, &id, "Must have push access to view repository collaborators.").await?;
        let permission = q.get("permission").map(String::as_str);
        valid_permission(permission)?;
        let p = caller(&*b, &auth, &headers)?;
        let m = membership(&*b, &p, repo, &facts).await?;
        let ids: Vec<u64> = m.list(q.get("affiliation").map(String::as_str), permission)?.into_iter().collect();
        let cfg = &b.config().urls;
        let url = format!("{}/repositories/{}/collaborators", cfg.api_base, repo.get());
        let (page, link) = paginate(&ids, &q, url, raw.as_deref());
        let mut items = Vec::new();
        for uid in page {
            if let Some(u) = user_by_id(&*b, uid).await? {
                let role = role_of(&*b, &u, repo, &facts)?;
                items.push(collaborator_hash(cfg, &u, role));
            }
        }
        Ok(with_link(json_list(StatusCode::OK, &items), link))
    })
    .await
}

/// `Organization#visible_teams_for(user, with_business_teams: true)`
/// (organization.rb:2773-2835): owners see every team, members the closed
/// teams and the secret teams they are on, anyone else none.
fn team_visible(org: &Organization, viewer: Option<u64>, my_teams: &[u64], t: &Team) -> bool {
    is_owner(org, viewer)
        || (is_member(org, viewer) && (t.privacy == TeamPrivacy::Closed || my_teams.contains(&t.id.0)))
}

/// repos/list-teams (repositories.rb:1291-1304): `list_repo_teams`
/// (`repo_administration_reader`: the core `AdminRepo` decision, so
/// fine-grained credentials fail closed), then
/// `repo.visible_teams_for(current_user)`: the visible teams holding a
/// direct grant on the repository, by id. Each has `access_source`
/// `direct`; all-repository role grants and business teams, the other
/// sources, are not modelled.
pub async fn teams<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let repo = parse_repo_id(&id)?;
        let facts = b.abilities().repo(repo).map_err(store_err)?.ok_or_else(RError::not_found)?;
        let allowed = |a| b.authz().decide(&p, a, repo) == Decision::Allow;
        if !allowed(Action::ReadRefs) {
            return Err(RError::not_found());
        }
        if !allowed(Action::AdminRepo) {
            return Err(deny(&p, false, credential_message(&p)));
        }
        let cfg = &b.config().urls;
        let url = format!("{}/repositories/{}/teams", cfg.api_base, repo.get());
        let Owner::Org(o) = facts.owner else {
            // `return Team.none if !in_organization?`
            let (page, link) = paginate::<Obj>(&[], &q, url, raw.as_deref());
            return Ok(with_link(json_list(StatusCode::OK, &page), link));
        };
        let org = b.orgs().get_org(OrgId(o)).await.map_err(org_err)?;
        let account = user_by_id(&*b, o).await?.ok_or_else(RError::not_found)?;
        let all = b.orgs().list_teams(org.id).await.map_err(org_err)?;
        let viewer = p.person_id();
        let my_teams = match viewer {
            Some(v) => b.abilities().teams_of(v).map_err(store_err)?,
            None => Vec::new(),
        };
        let mut granted = Vec::new();
        for t in all.iter().filter(|t| !t.deleted && team_visible(&org, viewer, &my_teams, t)) {
            if b.abilities().team_grant(t.id.0, repo).map_err(store_err)?.is_some() {
                granted.push(t);
            }
        }
        granted.sort_by_key(|t| t.id.0);
        let (page, link) = paginate(&granted, &q, url, raw.as_deref());
        let items: Vec<Obj> = page
            .iter()
            .map(|t| {
                let details = b.details().team(t.id.0);
                let parent = t.parent.and_then(|pid| all.iter().find(|x| x.id == pid));
                let parent = parent.map(|pt| (pt, b.details().team(pt.id.0)));
                let parent = parent.as_ref().map(|(pt, d)| (*pt, d.as_ref()));
                team_hash(cfg, &account.login, t, details.as_ref(), parent, None, Some("direct"))
            })
            .collect();
        Ok(with_link(json_list(StatusCode::OK, &items), link))
    })
    .await
}
