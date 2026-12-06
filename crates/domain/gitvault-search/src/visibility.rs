//! Which repositories a viewer may see results from.
//!
//! Port of `Search::Filters::RepositoryFilter`
//! (packages/search/app/models/search/filters/repository_filter.rb). Every
//! issue, pull request and repository query carries a [`RepositoryScope`];
//! the backend must apply [`RepositoryScope::filter`] to every query and may
//! not drop it. Anyone may see documents with `public: true`; anything else
//! needs its `repo_id` in the scope.
//!
//! The database and authorization lookups the legacy filter makes are behind
//! [`RepoAccess`]; the decisions (which ids go into must, must_not and
//! should, when the filter is invalid, the size cap) are here.

use serde_json::Value;

use crate::filter::Filter;
use crate::qualifiers::{Qualifiers, Val};

/// Legacy `MAX_REPO_FILTER_SIZE` (repository_filter.rb:21).
pub const MAX_REPO_FILTER_SIZE: usize = 4_000;

/// Legacy `GENERIC_INVALID_REASON` (repository_filter.rb:37-38).
pub const GENERIC_INVALID_REASON: &str =
    "The listed users and repositories cannot be searched either because the resources do not exist or you do not have permission to view them.";

/// Legacy `SCOPED_QUALIFIERS` without the finder-only `contributed-by` and
/// `admin` (repository_filter.rb:34).
pub const SCOPED_QUALIFIERS: [&str; 4] = ["user", "repo", "org", "owner"];

/// The signed-in actor, as the filter needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Viewer {
    pub user_id: i64,
    pub login: String,
    /// Legacy `Api::AccessControl.scope?(current_user, "repo")`: the token
    /// (or session) may read private repositories.
    pub can_search_private: bool,
    /// Bots see public repositories through `associated_repository_ids` too.
    pub bot: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RepoRef {
    pub id: i64,
    pub public: bool,
    pub owner_id: i64,
}

/// Lookups for the repository filter. Implementations apply the legacy
/// authorization rules (abilities, OAuth app policies, fine-grained token
/// grants, IP allow lists); this module never decides access by itself.
pub trait RepoAccess {
    /// Legacy `Repository.nwo(name_with_owner)`.
    fn repo_by_nwo(&self, nwo: &str) -> Option<RepoRef>;
    /// Legacy `searchable_user_ids`: non-spammy users with visible profiles.
    fn searchable_owner_ids(&self, logins: &[String], viewer: Option<&Viewer>) -> Vec<i64>;
    /// Active public repositories owned by these accounts.
    fn public_repo_ids_owned_by(&self, owner_ids: &[i64]) -> Vec<i64>;
    /// Private and internal repositories owned by these accounts that the
    /// viewer may read (legacy `private_repo_ids_by_owner_for_actor` plus
    /// internal repositories of accessible businesses).
    fn readable_private_repo_ids_owned_by(&self, viewer: &Viewer, owner_ids: &[i64]) -> Vec<i64>;
    /// The subset of `repo_ids` the viewer may read.
    fn readable_repo_ids(&self, viewer: &Viewer, repo_ids: &[i64]) -> Vec<i64>;
    /// Legacy `associated_repository_ids(min_action: :read)` plus internal
    /// repositories of accessible businesses, sources first then most recently
    /// updated (legacy `apply_recently_updated_sort`).
    fn associated_repo_ids(&self, viewer: &Viewer, exclude_public: bool) -> Vec<i64>;
    /// Repositories of owners blocked for this viewer by a conditional
    /// access policy (legacy `protected_repo_ids`).
    fn protected_repo_ids(&self, viewer: &Viewer) -> Vec<i64>;
    /// Legacy `accessible_business_ids`.
    fn accessible_business_ids(&self, _viewer: &Viewer) -> Vec<i64> {
        vec![]
    }
}

/// Options of the legacy constructor.
#[derive(Clone, Debug, Default)]
pub struct ScopeOptions {
    /// Restrict to one repository (repository pages).
    pub repo_id: Option<i64>,
    /// Restrict results to these repository ids.
    pub limit_to_repo_ids: Option<Vec<i64>>,
}

/// The computed scope: legacy `bool_collection` of the repository filter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepositoryScope {
    pub must: Vec<i64>,
    pub must_not: Vec<i64>,
    pub should: Vec<i64>,
    pub valid: bool,
    pub hit_max_repo_filter_limit: bool,
    pub accessible_business_ids: Vec<i64>,
}

fn uniq(v: Vec<i64>) -> Vec<i64> {
    let mut out = Vec::with_capacity(v.len());
    for x in v {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}

fn strings(vals: &[Val]) -> Vec<String> {
    vals.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()
}

struct Ctx<'a> {
    q: &'a Qualifiers,
    viewer: Option<&'a Viewer>,
    access: &'a dyn RepoAccess,
    limit: Option<&'a [i64]>,
    protected: Vec<i64>,
}

impl Ctx<'_> {
    fn can_search_private(&self) -> bool {
        self.viewer.is_some_and(|v| v.can_search_private)
    }

    /// Legacy `filter_repository_ids`.
    fn filter_ids(&self, ids: Vec<i64>) -> Vec<i64> {
        let ids: Vec<i64> = ids.into_iter().filter(|i| !self.protected.contains(i)).collect();
        match self.limit {
            Some(l) => ids.into_iter().filter(|i| l.contains(i)).collect(),
            None => ids,
        }
    }

    /// Legacy `repository_ids_from_repo` (repository_filter.rb:359-408).
    fn ids_from_repo(&self, nwos: &[String]) -> Vec<i64> {
        let repos: Vec<RepoRef> = nwos.iter().filter_map(|n| self.access.repo_by_nwo(n)).collect();
        let (public, private): (Vec<RepoRef>, Vec<RepoRef>) = repos.into_iter().partition(|r| r.public);
        let mut ids: Vec<i64> = public.iter().map(|r| r.id).collect();
        match self.viewer {
            Some(v) if self.can_search_private() && !private.is_empty() => {
                let private_ids: Vec<i64> = private.iter().map(|r| r.id).collect();
                let readable = self.access.readable_repo_ids(v, &private_ids);
                ids.extend(private_ids.into_iter().filter(|i| readable.contains(i)));
                self.filter_ids(ids)
            }
            _ => self.filter_ids(ids),
        }
    }

    /// Legacy `repository_ids_from_user` (repository_filter.rb:418-450).
    fn ids_from_user(&self, logins: &[String], limit: Option<&[i64]>) -> Vec<i64> {
        if logins.is_empty() {
            return vec![];
        }
        let owners = self.access.searchable_owner_ids(logins, self.viewer);
        let mut ids = self.access.public_repo_ids_owned_by(&owners);
        if let (true, Some(v)) = (self.can_search_private(), self.viewer) {
            ids.extend(self.access.readable_private_repo_ids_owned_by(v, &owners));
        }
        let ids = uniq(ids);
        match limit {
            Some(l) if !l.is_empty() => ids.into_iter().filter(|i| l.contains(i)).collect(),
            _ => ids,
        }
    }

    fn values(&self, key: &str, with_and_should: bool, negated: bool) -> Vec<String> {
        let Some(bc) = self.q.get(key) else { return vec![] };
        if negated {
            return strings(&bc.must_not);
        }
        let mut v = strings(&bc.must);
        if with_and_should {
            for g in &bc.and_should {
                v.extend(strings(g));
            }
        }
        v
    }

    fn scoped_qualifiers(&self) -> bool {
        SCOPED_QUALIFIERS.iter().any(|k| self.q.get(k).is_some_and(|b| b.must_p() || b.and_should_p()))
    }

    /// Legacy `single_repo_filter?` (repository_filter.rb).
    fn single_repo(&self) -> Option<String> {
        let repo = self.q.get("repo")?;
        if repo.blank() || ["user", "org", "owner"].iter().any(|k| !self.q.blank(k)) {
            return None;
        }
        let musts = uniq_strings(strings(&repo.must));
        (musts.len() == 1 && !repo.must_not_p() && !repo.should_p()).then(|| musts[0].clone())
    }

    /// Legacy `include_single_repo_via_org_membership`.
    fn single_repo_via_membership(&self) -> Option<i64> {
        let nwo = self.single_repo()?;
        let viewer = self.viewer?;
        let repo = self.access.repo_by_nwo(&nwo)?;
        if self.protected.contains(&repo.id) {
            return None;
        }
        let readable = repo.public || self.access.readable_repo_ids(viewer, &[repo.id]).contains(&repo.id);
        if !readable || (!repo.public && !viewer.can_search_private) {
            return None;
        }
        Some(repo.id)
    }

    /// Legacy `private_repos_permitted?`.
    fn private_repos_permitted(&self) -> bool {
        let is_public = self.q.get("is").is_some_and(|b| b.must.contains(&Val::s("public")));
        !is_public && self.can_search_private()
    }
}

fn uniq_strings(v: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for s in v {
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

impl RepositoryScope {
    /// Legacy `RepositoryFilter#bool_collection` (repository_filter.rb:277-336).
    pub fn build(q: &Qualifiers, viewer: Option<&Viewer>, access: &dyn RepoAccess, opts: &ScopeOptions) -> Self {
        let mut scope = RepositoryScope { valid: true, ..Self::default() };
        if let Some(l) = &opts.limit_to_repo_ids {
            if l.is_empty() {
                scope.valid = false;
                return scope;
            }
        }
        let protected = viewer.map(|v| access.protected_repo_ids(v)).unwrap_or_default();
        scope.accessible_business_ids = viewer.map(|v| access.accessible_business_ids(v)).unwrap_or_default();
        let ctx = Ctx { q, viewer, access, limit: opts.limit_to_repo_ids.as_deref(), protected };

        if let Some(id) = opts.repo_id.or_else(|| ctx.single_repo_via_membership()) {
            scope.must = vec![id];
            return scope;
        }

        // must_repository_ids
        let mut must = vec![];
        let repos = ctx.values("repo", true, false);
        if !repos.is_empty() {
            must.extend(ctx.ids_from_repo(&repos));
        }
        let mut owners = ctx.values("user", true, false);
        owners.extend(ctx.values("org", true, false));
        owners.extend(ctx.values("owner", true, false));
        if !owners.is_empty() {
            must.extend(ctx.ids_from_user(&owners, ctx.limit));
        }
        let must = ctx.filter_ids(uniq(must));

        // must_not_repository_ids
        let mut must_not = ctx.ids_from_repo(&ctx.values("repo", false, true));
        let mut not_owners = ctx.values("user", false, true);
        not_owners.extend(ctx.values("org", false, true));
        not_owners.extend(ctx.values("owner", false, true));
        if !not_owners.is_empty() {
            must_not.extend(ctx.ids_from_user(&not_owners, None));
        }
        let must_not = uniq(must_not);

        // should_repository_ids
        let scoped = ctx.scoped_qualifiers();
        let mut should = vec![];
        if let (true, Some(v)) = (ctx.private_repos_permitted() && !(scoped && !must.is_empty()), viewer) {
            let ids = access.associated_repo_ids(v, !v.bot);
            let ids: Vec<i64> = ctx.filter_ids(ids).into_iter().filter(|i| !must_not.contains(i)).collect();
            let ids = uniq(ids);
            scope.hit_max_repo_filter_limit = ids.len() > MAX_REPO_FILTER_SIZE;
            should = ids.into_iter().take(MAX_REPO_FILTER_SIZE).collect();
        }

        scope.must = must;
        scope.must_not = must_not;
        scope.should = should;

        if scoped {
            scope.must = ctx.filter_ids(uniq(std::mem::take(&mut scope.must)));
            scope.valid &= !scope.must.is_empty();
        } else if let Some(l) = &opts.limit_to_repo_ids {
            scope.must.extend(ctx.filter_ids(l.clone()));
        }

        // intersect!
        let not = scope.must_not.clone();
        scope.must.retain(|i| !not.contains(i));
        scope.should.retain(|i| !not.contains(i));
        scope
    }

    /// Legacy `global?`: the filter admits all public repositories.
    pub fn global(&self) -> bool {
        self.must.is_empty()
    }

    pub fn invalid_reason(&self) -> Option<&'static str> {
        (!self.valid).then_some(GENERIC_INVALID_REASON)
    }

    fn ids_filter(ids: &[i64]) -> Filter {
        match ids {
            [one] => Filter::term("repo_id", *one),
            many => Filter::terms("repo_id", many.iter().map(|i| Value::from(*i)).collect()),
        }
    }

    /// The filter the backend must apply (legacy `must` and `must_not`,
    /// repository_filter.rb:163-182).
    pub fn filter(&self) -> Filter {
        if !self.valid {
            return Filter::MatchNone;
        }
        let must = if !self.must.is_empty() {
            Self::ids_filter(&self.must)
        } else if !self.should.is_empty() {
            Filter::any(vec![Filter::term("public", true), Self::ids_filter(&self.should)])
        } else {
            Filter::term("public", true)
        };
        let must_not = if self.must_not.is_empty() { vec![] } else { vec![Self::ids_filter(&self.must_not)] };
        Filter::Bool { must: vec![must], must_not, should: vec![] }
    }

    /// Legacy `accessible_repository_ids`.
    pub fn accessible_repository_ids(&self) -> Vec<i64> {
        uniq(self.must.iter().chain(self.should.iter()).copied().collect())
    }

    /// Legacy `accessible_repository?`, for checking each result again
    /// after the backend returns it.
    pub fn accessible_repository(&self, repo_id: i64, public: bool, business_id: Option<i64>) -> bool {
        public
            || self.accessible_repository_ids().contains(&repo_id)
            || business_id.is_some_and(|b| self.accessible_business_ids.contains(&b))
    }
}
