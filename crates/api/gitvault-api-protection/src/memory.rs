//! In-memory adapters and a test backend.

use std::collections::HashMap;
use std::future::{ready, Future};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;

use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;
use gitvault_core::ports::{ProtectionStore, RepoInfo, RulesetStore};
use gitvault_core::protection::BranchProtection;
use gitvault_core::rulesets::{RepositoryRulesets, Target};
use gitvault_orgs::MemOrgStore;

use crate::model::ProtectionRecord;
use crate::ruleset::{RulesetRecord, RulesetSource};
use crate::{
    ActorDirectory, AppSummary, OrgPolicy, PolicySource, ProtectionBackend, ProtectionSettings, ProtectionWriter,
    RepoPolicy, RuleSuite, RuleSuiteQuery, RuleSuiteStore, RulesetWriter, TeamSummary, UserSummary,
};

/// Classic protections. Also the core [`ProtectionStore`], so ref updates
/// enforce what the API writes.
#[derive(Default)]
pub struct MemProtectionStore {
    state: Mutex<(u64, Vec<ProtectionRecord>)>,
}

impl MemProtectionStore {
    pub fn all(&self) -> Vec<ProtectionRecord> {
        self.state.lock().unwrap().1.clone()
    }
}

impl ProtectionWriter for MemProtectionStore {
    fn list(&self, repo: RepoId) -> impl Future<Output = Result<Vec<ProtectionRecord>, StorageError>> + Send + '_ {
        let mut rows: Vec<ProtectionRecord> = self.state.lock().unwrap().1.iter().filter(|r| r.repo == repo).cloned().collect();
        rows.sort_by_key(|r| r.id);
        ready(Ok(rows))
    }

    fn save(&self, mut rec: ProtectionRecord) -> impl Future<Output = Result<ProtectionRecord, StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        if s.1.iter().any(|r| r.repo == rec.repo && r.name == rec.name && r.id != rec.id) {
            return ready(Err(StorageError::Conflict { table: "protected_branches" }));
        }
        if rec.id == 0 {
            s.0 += 1;
            rec.id = s.0;
            s.1.push(rec.clone());
        } else {
            match s.1.iter_mut().find(|r| r.id == rec.id) {
                Some(row) => *row = rec.clone(),
                None => return ready(Err(StorageError::Other("protection not found".into()))),
            }
        }
        ready(Ok(rec))
    }

    fn delete(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        let before = s.1.len();
        s.1.retain(|r| !(r.repo == repo && r.id == id));
        ready(Ok(s.1.len() != before))
    }
}

impl ProtectionStore for MemProtectionStore {
    fn protections(&self, repo: RepoId) -> impl Future<Output = Result<Vec<BranchProtection>, StorageError>> + Send + '_ {
        let rows = self.state.lock().unwrap().1.iter().filter(|r| r.repo == repo).map(ProtectionRecord::to_core).collect();
        ready(Ok(rows))
    }
}

/// Rulesets of repositories and organizations. As the core
/// [`RulesetStore`] it needs each repository's organization, name and
/// default branch: register them with [`MemRulesetStore::link_repo`].
#[derive(Default)]
pub struct MemRulesetStore {
    state: Mutex<(u64, Vec<RulesetRecord>)>,
    repos: Mutex<HashMap<RepoId, (Option<u64>, RepoInfo)>>,
}

impl MemRulesetStore {
    pub fn all(&self) -> Vec<RulesetRecord> {
        self.state.lock().unwrap().1.clone()
    }

    pub fn link_repo(&self, repo: RepoInfo, org: Option<u64>) {
        self.repos.lock().unwrap().insert(repo.id, (org, repo));
    }
}

impl RulesetWriter for MemRulesetStore {
    fn list(&self, source: RulesetSource) -> impl Future<Output = Result<Vec<RulesetRecord>, StorageError>> + Send + '_ {
        let mut rows: Vec<RulesetRecord> = self.state.lock().unwrap().1.iter().filter(|r| r.source == source).cloned().collect();
        rows.sort_by_key(|r| r.id);
        ready(Ok(rows))
    }

    fn save(&self, mut rec: RulesetRecord) -> impl Future<Output = Result<RulesetRecord, StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        let lower = rec.name.to_lowercase();
        if s.1.iter().any(|r| r.source == rec.source && r.id != rec.id && r.name.to_lowercase() == lower) {
            return ready(Err(StorageError::Conflict { table: "repository_rulesets" }));
        }
        if rec.id == 0 {
            s.0 += 1;
            rec.id = s.0;
            s.1.push(rec.clone());
        } else {
            match s.1.iter_mut().find(|r| r.id == rec.id) {
                Some(row) => *row = rec.clone(),
                None => return ready(Err(StorageError::Other("ruleset not found".into()))),
            }
        }
        ready(Ok(rec))
    }

    fn delete(&self, source: RulesetSource, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        let before = s.1.len();
        s.1.retain(|r| !(r.source == source && r.id == id));
        ready(Ok(s.1.len() != before))
    }
}

impl RulesetStore for MemRulesetStore {
    fn rulesets(&self, repo: RepoId) -> impl Future<Output = Result<RepositoryRulesets, StorageError>> + Send + '_ {
        let link = self.repos.lock().unwrap().get(&repo).cloned();
        let rows = self.state.lock().unwrap().1.clone();
        let (org, info) = match link {
            Some((org, info)) => (org, Some(info)),
            None => (None, None),
        };
        let name = info.as_ref().map(|i| i.name.clone()).unwrap_or_default();
        let rulesets = rows
            .iter()
            .filter(|r| match r.source {
                RulesetSource::Repository(id) => id == repo,
                RulesetSource::Organization(o) => Some(o) == org && r.applies_to_repo(repo, &name),
            })
            .map(|r| r.to_core(&crate::ruleset::RoleNames::system()))
            .filter(|r| matches!(r.target, Target::Branch | Target::Tag))
            .collect();
        ready(Ok(RepositoryRulesets { default_branch: info.map(|i| i.default_branch), rulesets }))
    }
}

/// Users, teams and apps.
#[derive(Default)]
pub struct MemActors {
    pub users: Mutex<Vec<UserSummary>>,
    /// Each team with the repositories it can access.
    pub teams: Mutex<Vec<(TeamSummary, Vec<RepoId>)>>,
    pub apps: Mutex<Vec<AppSummary>>,
    /// `(org, repository name, id)`.
    pub org_repos: Mutex<Vec<(u64, String, RepoId)>>,
}

impl MemActors {
    pub fn add_user(&self, id: u64, login: &str) {
        self.users.lock().unwrap().push(UserSummary { id, login: login.into(), kind: "User".into(), site_admin: false });
    }

    pub fn add_team(&self, team: TeamSummary, repos: Vec<RepoId>) {
        self.teams.lock().unwrap().push((team, repos));
    }

    pub fn add_app(&self, app: AppSummary) {
        self.apps.lock().unwrap().push(app);
    }
}

impl ActorDirectory for MemActors {
    fn users_by_login<'a>(&'a self, logins: &'a [String]) -> impl Future<Output = Result<Vec<UserSummary>, StorageError>> + Send + 'a {
        let lower: Vec<String> = logins.iter().map(|l| l.to_lowercase()).collect();
        let rows = self.users.lock().unwrap().iter().filter(|u| lower.contains(&u.login.to_lowercase())).cloned().collect();
        ready(Ok(rows))
    }

    fn users<'a>(&'a self, ids: &'a [u64]) -> impl Future<Output = Result<Vec<UserSummary>, StorageError>> + Send + 'a {
        let rows = self.users.lock().unwrap().iter().filter(|u| ids.contains(&u.id)).cloned().collect();
        ready(Ok(rows))
    }

    fn repo_teams_by_slug<'a>(&'a self, repo: RepoId, slugs: &'a [String]) -> impl Future<Output = Result<Vec<TeamSummary>, StorageError>> + Send + 'a {
        let rows = self
            .teams
            .lock()
            .unwrap()
            .iter()
            .filter(|(t, repos)| repos.contains(&repo) && slugs.contains(&t.slug))
            .map(|(t, _)| t.clone())
            .collect();
        ready(Ok(rows))
    }

    fn teams<'a>(&'a self, ids: &'a [u64]) -> impl Future<Output = Result<Vec<TeamSummary>, StorageError>> + Send + 'a {
        let rows = self.teams.lock().unwrap().iter().filter(|(t, _)| ids.contains(&t.id)).map(|(t, _)| t.clone()).collect();
        ready(Ok(rows))
    }

    fn apps_by_slug<'a>(&'a self, slugs: &'a [String]) -> impl Future<Output = Result<Vec<AppSummary>, StorageError>> + Send + 'a {
        let rows = self.apps.lock().unwrap().iter().filter(|a| slugs.contains(&a.slug)).cloned().collect();
        ready(Ok(rows))
    }

    fn apps<'a>(&'a self, ids: &'a [u64]) -> impl Future<Output = Result<Vec<AppSummary>, StorageError>> + Send + 'a {
        let rows = self.apps.lock().unwrap().iter().filter(|a| ids.contains(&a.id)).cloned().collect();
        ready(Ok(rows))
    }

    fn org_repository<'a>(&'a self, org: u64, name: &'a str) -> impl Future<Output = Result<Option<RepoId>, StorageError>> + Send + 'a {
        let r = self.org_repos.lock().unwrap().iter().find(|(o, n, _)| *o == org && n == name).map(|(_, _, id)| *id);
        ready(Ok(r))
    }
}

/// Plan and policy facts, [`RepoPolicy::default`] / [`OrgPolicy::default`]
/// unless set.
#[derive(Default)]
pub struct MemPolicy {
    pub repos: Mutex<HashMap<RepoId, RepoPolicy>>,
    pub orgs: Mutex<HashMap<u64, OrgPolicy>>,
}

impl MemPolicy {
    pub fn set_repo(&self, repo: RepoId, p: RepoPolicy) {
        self.repos.lock().unwrap().insert(repo, p);
    }
    pub fn set_org(&self, org: u64, p: OrgPolicy) {
        self.orgs.lock().unwrap().insert(org, p);
    }
}

impl PolicySource for MemPolicy {
    fn repo<'a>(&'a self, repo: &'a RepoInfo, _actor: Option<u64>) -> impl Future<Output = Result<RepoPolicy, StorageError>> + Send + 'a {
        ready(Ok(self.repos.lock().unwrap().get(&repo.id).cloned().unwrap_or_default()))
    }
    fn org(&self, org: u64) -> impl Future<Output = Result<OrgPolicy, StorageError>> + Send + '_ {
        ready(Ok(self.orgs.lock().unwrap().get(&org).cloned().unwrap_or_default()))
    }
}

/// Recorded rule suites per source, newest (highest id) first.
#[derive(Default)]
pub struct MemRuleSuites {
    pub rows: Mutex<Vec<(RulesetSource, RuleSuite)>>,
    /// Makes `list` fail with this error (`Unavailable` is the timeout).
    pub fail: Mutex<Option<StorageError>>,
}

impl MemRuleSuites {
    pub fn insert(&self, source: RulesetSource, s: RuleSuite) {
        self.rows.lock().unwrap().push((source, s));
    }
}

impl RuleSuiteStore for MemRuleSuites {
    fn list<'a>(&'a self, source: RulesetSource, q: &'a RuleSuiteQuery) -> impl Future<Output = Result<(Vec<RuleSuite>, bool), StorageError>> + Send + 'a {
        if let Some(e) = self.fail.lock().unwrap().clone() {
            return ready(Err(e));
        }
        let mut all: Vec<RuleSuite> = self
            .rows
            .lock()
            .unwrap()
            .iter()
            .filter(|(s, r)| {
                *s == source
                    && q.ref_name.as_ref().is_none_or(|n| *n == r.ref_name)
                    && q.actor_id.is_none_or(|a| r.actor_id == Some(a))
                    && q.repository_id.is_none_or(|id| r.repository_id == id)
                    && (q.rule_suite_result == "all" || q.rule_suite_result == r.result)
            })
            .map(|(_, r)| r.clone())
            .collect();
        all.sort_by_key(|r| std::cmp::Reverse(r.id));
        let per = q.per_page as usize;
        let start = (q.page.max(1) as usize - 1) * per;
        let page: Vec<RuleSuite> = all.iter().skip(start).take(per).cloned().collect();
        let more = start + per < all.len();
        ready(Ok((page, more)))
    }

    fn get(&self, source: RulesetSource, id: u64) -> impl Future<Output = Result<Option<RuleSuite>, StorageError>> + Send + '_ {
        let r = self.rows.lock().unwrap().iter().find(|(s, r)| *s == source && r.id == id).map(|(_, r)| r.clone());
        ready(Ok(r))
    }
}

/// A [`ProtectionBackend`] over any API backend with in-memory stores.
pub struct MemProtection<A> {
    pub api: A,
    pub orgs: MemOrgStore,
    pub protections: MemProtectionStore,
    pub rulesets: MemRulesetStore,
    pub actors: MemActors,
    pub policy: MemPolicy,
    pub suites: MemRuleSuites,
    pub settings: ProtectionSettings,
    pub clock: AtomicI64,
}

impl<A> MemProtection<A> {
    pub fn new(api: A) -> Self {
        Self {
            api,
            orgs: MemOrgStore::default(),
            protections: MemProtectionStore::default(),
            rulesets: MemRulesetStore::default(),
            actors: MemActors::default(),
            policy: MemPolicy::default(),
            suites: MemRuleSuites::default(),
            settings: ProtectionSettings::default(),
            clock: AtomicI64::new(1_700_000_000),
        }
    }
}

impl<A: gitvault_api::Backend> ProtectionBackend for MemProtection<A> {
    type Api = A;
    type Orgs = MemOrgStore;
    type Protections = MemProtectionStore;
    type Rulesets = MemRulesetStore;
    type Actors = MemActors;
    type Policy = MemPolicy;
    type Suites = MemRuleSuites;

    fn api(&self) -> &A {
        &self.api
    }
    fn orgs(&self) -> &MemOrgStore {
        &self.orgs
    }
    fn protections(&self) -> &MemProtectionStore {
        &self.protections
    }
    fn rulesets(&self) -> &MemRulesetStore {
        &self.rulesets
    }
    fn actors(&self) -> &MemActors {
        &self.actors
    }
    fn policy(&self) -> &MemPolicy {
        &self.policy
    }
    fn suites(&self) -> &MemRuleSuites {
        &self.suites
    }
    fn settings(&self) -> &ProtectionSettings {
        &self.settings
    }
    fn now(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }
}
