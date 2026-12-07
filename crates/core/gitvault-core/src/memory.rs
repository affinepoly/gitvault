//! In-memory adapters for tests. They model the contracts closely enough to
//! check ordering and error handling: CAS semantics, all-or-nothing commits,
//! and the reconcile hand-off. Thread-safe, so they can back an HTTP server.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use crate::auth::{Action, AuthError, Authenticator, Authorizer, Decision, Principal, RepoFacts, RepoFactsSource};
use crate::error::{GitError, StorageError};
use crate::ids::RepoId;
use crate::ports::{
    CommitInfo, HookOutcome, OutboxEnvelope, PreReceiveHooks, ProtectionStore, PushRecord, ReconcileQueue, RefEntry,
    RefReader, RefStore, RepoDirectory, RepoInfo, RulesetStore, StatusCheckOracle, StatusCheckQuery, Transactional,
};
use crate::outbox::{DeadLetters, EventId, OutboxRecord, OutboxSource, ProcessedLog, Undecodable};
use crate::protection::{missing_status_checks_message, BranchProtection, StatusCheckVerdict};
use crate::rulesets::{RepositoryRulesets, Ruleset};
use crate::refs::{ObjectType, Oid, RefName, UpdateRef};

#[derive(Default)]
pub struct MemRefs {
    refs: Mutex<BTreeMap<(RepoId, String), Oid>>,
    objects: Mutex<HashMap<Oid, ObjectType>>,
    /// `(ancestor, descendant)` pairs; reflexive pairs are implied.
    ancestry: Mutex<HashSet<(Oid, Oid)>>,
    /// Commits whose history (as pushed) contains a merge commit.
    merges: Mutex<HashSet<Oid>>,
    /// Blobs `path -> oid` in the tree of a commit.
    trees: Mutex<HashMap<Oid, BTreeMap<String, Oid>>>,
    commits: Mutex<HashMap<Oid, CommitInfo>>,
    cas_calls: AtomicU32,
}

impl MemRefs {
    pub fn set(&self, repo: RepoId, name: &RefName, oid: Oid) {
        self.refs.lock().unwrap().insert((repo, name.as_str().to_owned()), oid);
    }

    pub fn get(&self, repo: RepoId, name: &RefName) -> Option<Oid> {
        self.refs.lock().unwrap().get(&(repo, name.as_str().to_owned())).cloned()
    }

    pub fn add_object(&self, oid: Oid, ty: ObjectType) {
        self.objects.lock().unwrap().insert(oid, ty);
    }

    pub fn add_ancestry(&self, ancestor: Oid, descendant: Oid) {
        self.ancestry.lock().unwrap().insert((ancestor, descendant));
    }

    /// Marks `new` as bringing a merge commit into any range it ends.
    pub fn add_merge_tip(&self, new: Oid) {
        self.merges.lock().unwrap().insert(new);
    }

    /// Sets the blob at `path` in the tree of `commit`.
    pub fn add_file(&self, commit: Oid, path: &str, blob: Oid) {
        self.trees.lock().unwrap().entry(commit).or_default().insert(path.to_owned(), blob);
    }

    /// Records a commit's tree and parents for `commit_info`.
    pub fn add_commit(&self, oid: Oid, info: CommitInfo) {
        self.commits.lock().unwrap().insert(oid, info);
    }

    pub fn cas_calls(&self) -> u32 {
        self.cas_calls.load(Ordering::SeqCst)
    }

    fn cas_now(&self, cmd: &UpdateRef) -> Result<(), GitError> {
        self.cas_calls.fetch_add(1, Ordering::SeqCst);
        let key = (cmd.repo, cmd.name.as_str().to_owned());
        let mut refs = self.refs.lock().unwrap();
        let actual = refs.get(&key).cloned();
        let expected: Option<Oid> = if cmd.is_create() { None } else { Some(cmd.expected_old.clone()) };
        if actual != expected {
            return Err(GitError::RefMoved { actual });
        }
        if cmd.is_delete() {
            refs.remove(&key);
        } else {
            refs.insert(key, cmd.new.clone());
        }
        Ok(())
    }

    fn list_now(&self, repo: RepoId, prefix: &str) -> Vec<RefEntry> {
        let objects = self.objects.lock().unwrap();
        self.refs
            .lock()
            .unwrap()
            .iter()
            .filter(|((r, name), _)| *r == repo && name.starts_with(prefix))
            .filter_map(|((_, name), oid)| {
                Some(RefEntry {
                    name: RefName::new(name).ok()?,
                    oid: oid.clone(),
                    object_type: *objects.get(oid).unwrap_or(&ObjectType::Commit),
                })
            })
            .collect()
    }
}

impl RefStore for MemRefs {
    fn current<'a>(
        &'a self,
        repo: RepoId,
        name: &'a RefName,
    ) -> impl Future<Output = Result<Option<Oid>, GitError>> + Send + 'a {
        std::future::ready(Ok(self.get(repo, name)))
    }

    fn compare_and_swap<'a>(&'a self, cmd: &'a UpdateRef) -> impl Future<Output = Result<(), GitError>> + Send + 'a {
        std::future::ready(self.cas_now(cmd))
    }
}

impl RefReader for MemRefs {
    fn list_refs<'a>(
        &'a self,
        repo: RepoId,
        prefix: &'a str,
    ) -> impl Future<Output = Result<Vec<RefEntry>, GitError>> + Send + 'a {
        std::future::ready(Ok(self.list_now(repo, prefix)))
    }

    fn object_type<'a>(
        &'a self,
        _repo: RepoId,
        oid: &'a Oid,
    ) -> impl Future<Output = Result<Option<ObjectType>, GitError>> + Send + 'a {
        std::future::ready(Ok(self.objects.lock().unwrap().get(oid).copied()))
    }

    fn is_ancestor<'a>(
        &'a self,
        _repo: RepoId,
        ancestor: &'a Oid,
        descendant: &'a Oid,
    ) -> impl Future<Output = Result<bool, GitError>> + Send + 'a {
        let yes = ancestor == descendant
            || self.ancestry.lock().unwrap().contains(&(ancestor.clone(), descendant.clone()));
        std::future::ready(Ok(yes))
    }

    fn contains_merge_commit<'a>(
        &'a self,
        _repo: RepoId,
        new: &'a Oid,
        _exclude: Option<&'a Oid>,
    ) -> impl Future<Output = Result<bool, GitError>> + Send + 'a {
        std::future::ready(Ok(self.merges.lock().unwrap().contains(new)))
    }

    fn files_under<'a>(
        &'a self,
        _repo: RepoId,
        commitish: &'a Oid,
        dirs: &'a [&'a str],
    ) -> impl Future<Output = Result<Vec<(String, Oid)>, GitError>> + Send + 'a {
        let files = self
            .trees
            .lock()
            .unwrap()
            .get(commitish)
            .map(|t| {
                t.iter()
                    .filter(|(p, _)| dirs.iter().any(|d| p.starts_with(d)))
                    .map(|(p, o)| (p.clone(), o.clone()))
                    .collect()
            })
            .unwrap_or_default();
        std::future::ready(Ok(files))
    }

    fn blob_at<'a>(
        &'a self,
        _repo: RepoId,
        commitish: &'a Oid,
        path: &'a str,
    ) -> impl Future<Output = Result<Option<Oid>, GitError>> + Send + 'a {
        let oid = self.trees.lock().unwrap().get(commitish).and_then(|t| t.get(path).cloned());
        std::future::ready(Ok(oid))
    }

    fn commit_info<'a>(
        &'a self,
        _repo: RepoId,
        oid: &'a Oid,
    ) -> impl Future<Output = Result<Option<CommitInfo>, GitError>> + Send + 'a {
        std::future::ready(Ok(self.commits.lock().unwrap().get(oid).cloned()))
    }
}

/// The status check oracle used where no status data is wired in: every
/// required check is missing ("expected"), so the rule fails closed.
#[derive(Clone, Copy, Debug, Default)]
pub struct FailClosedStatusChecks;

impl StatusCheckOracle for FailClosedStatusChecks {
    fn evaluate<'a>(
        &'a self,
        query: StatusCheckQuery<'a>,
    ) -> impl Future<Output = Result<StatusCheckVerdict, StorageError>> + Send + 'a {
        let message = missing_status_checks_message(&query.requirement.checks);
        std::future::ready(Ok(StatusCheckVerdict::Failed { message }))
    }
}

/// A status check oracle with fixed answers by context set, for tests.
/// Unknown requirements fail closed.
#[derive(Default)]
pub struct MemStatusChecks {
    verdicts: Mutex<Vec<(Vec<String>, StatusCheckVerdict)>>,
    queries: Mutex<Vec<crate::ports::StatusCheckCommits>>,
}

impl MemStatusChecks {
    pub fn set(&self, contexts: &[&str], verdict: StatusCheckVerdict) {
        let key: Vec<String> = contexts.iter().map(|c| (*c).to_owned()).collect();
        let mut v = self.verdicts.lock().unwrap();
        v.retain(|(k, _)| *k != key);
        v.push((key, verdict));
    }

    /// The commit data of every query, in order.
    pub fn queries(&self) -> Vec<crate::ports::StatusCheckCommits> {
        self.queries.lock().unwrap().clone()
    }
}

impl StatusCheckOracle for MemStatusChecks {
    fn evaluate<'a>(
        &'a self,
        query: StatusCheckQuery<'a>,
    ) -> impl Future<Output = Result<StatusCheckVerdict, StorageError>> + Send + 'a {
        self.queries.lock().unwrap().push(query.commits.clone());
        let key: Vec<String> = query.requirement.checks.iter().map(|c| c.context.clone()).collect();
        let found = self.verdicts.lock().unwrap().iter().find(|(k, _)| *k == key).map(|(_, v)| v.clone());
        let verdict = found.unwrap_or_else(|| StatusCheckVerdict::Failed {
            message: missing_status_checks_message(&query.requirement.checks),
        });
        std::future::ready(Ok(verdict))
    }
}

#[derive(Default)]
pub struct MemDb {
    fail_with: Mutex<Option<StorageError>>,
    records: Mutex<Vec<PushRecord>>,
    outbox: Mutex<Vec<OutboxEnvelope>>,
}

impl MemDb {
    /// The next commit fails with `err` and writes nothing.
    pub fn fail_next(&self, err: StorageError) {
        *self.fail_with.lock().unwrap() = Some(err);
    }

    pub fn records(&self) -> Vec<PushRecord> {
        self.records.lock().unwrap().clone()
    }

    pub fn outbox(&self) -> Vec<OutboxEnvelope> {
        self.outbox.lock().unwrap().clone()
    }

    fn commit_now(&self, record: &PushRecord, outbox: &[OutboxEnvelope]) -> Result<(), StorageError> {
        // All-or-nothing: check failure before any write.
        if let Some(e) = self.fail_with.lock().unwrap().take() {
            return Err(e);
        }
        self.records.lock().unwrap().push(record.clone());
        self.outbox.lock().unwrap().extend_from_slice(outbox);
        Ok(())
    }
}

impl Transactional for MemDb {
    fn commit_ref_update<'a>(
        &'a self,
        record: &'a PushRecord,
        outbox: &'a [OutboxEnvelope],
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        std::future::ready(self.commit_now(record, outbox))
    }
}

#[derive(Default)]
pub struct MemReconcile {
    queued: Mutex<Vec<UpdateRef>>,
}

impl MemReconcile {
    pub fn queued(&self) -> Vec<UpdateRef> {
        self.queued.lock().unwrap().clone()
    }
}

impl ReconcileQueue for MemReconcile {
    fn enqueue<'a>(&'a self, cmd: &'a UpdateRef) -> impl Future<Output = ()> + Send + 'a {
        self.queued.lock().unwrap().push(cmd.clone());
        std::future::ready(())
    }
}

#[derive(Default)]
pub struct MemDirectory {
    repos: Mutex<HashMap<RepoId, RepoInfo>>,
}

impl MemDirectory {
    pub fn insert(&self, info: RepoInfo) {
        self.repos.lock().unwrap().insert(info.id, info);
    }
}

impl RepoDirectory for MemDirectory {
    fn get(&self, repo: RepoId) -> impl Future<Output = Option<RepoInfo>> + Send + '_ {
        std::future::ready(self.repos.lock().unwrap().get(&repo).cloned())
    }
}

pub struct AllowAll;

impl Authorizer for AllowAll {
    fn decide(&self, _: &Principal, _: Action, _: RepoId) -> Decision {
        Decision::Allow
    }
}

pub struct DenyAll;

impl Authorizer for DenyAll {
    fn decide(&self, _: &Principal, _: Action, _: RepoId) -> Decision {
        Decision::Deny
    }
}

/// Table-driven authorizer for tests: explicit `(principal, action, repo)` grants.
#[derive(Default)]
pub struct MemGrants {
    grants: Mutex<HashSet<(u64, ActionKey, RepoId)>>,
    /// Repositories anyone (including anonymous) may read.
    public: Mutex<HashSet<RepoId>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ActionKey {
    Read,
    Write,
    Admin,
}

impl From<Action> for ActionKey {
    fn from(a: Action) -> Self {
        match a {
            Action::ReadRefs
            | Action::ReadMetadata
            | Action::ReadStatuses
            | Action::ReadDeployments
            | Action::ReadChecks
            | Action::ReadIssues
            | Action::ReadPullRequests
            | Action::ReadDiscussions
            | Action::ReadActions
            | Action::ReadPages
            | Action::Fork => Self::Read,
            Action::WriteRef
            | Action::WriteWorkflowRef
            | Action::WriteStatuses
            | Action::WriteDeployments
            | Action::WriteChecks
            | Action::WriteIssues
            | Action::WritePullRequests
            | Action::WriteDiscussions
            | Action::WriteActions
            | Action::WritePages
            | Action::ReadSecrets
            | Action::WriteSecrets
            | Action::ReadVariables
            | Action::WriteVariables
            | Action::ReadEnvironments
            | Action::WriteEnvironments
            | Action::ReadSecurityEvents
            | Action::WriteSecurityEvents => Self::Write,
            Action::AdminRepo
            | Action::ReadAdministration
            | Action::BypassBranchProtection
            | Action::EditRepo
            | Action::DeleteRepo
            | Action::AdminPages
            | Action::ReadRepoHooks
            | Action::WriteRepoHooks
            | Action::AdminRepoHooks => Self::Admin,
        }
    }
}

impl MemGrants {
    pub fn grant(&self, actor: u64, action: Action, repo: RepoId) {
        self.grants.lock().unwrap().insert((actor, action.into(), repo));
    }

    pub fn make_public(&self, repo: RepoId) {
        self.public.lock().unwrap().insert(repo);
    }
}

impl Authorizer for MemGrants {
    fn decide(&self, principal: &Principal, action: Action, repo: RepoId) -> Decision {
        if action.public_read() && self.public.lock().unwrap().contains(&repo) {
            return Decision::Allow;
        }
        // User layer only: a principal carrying a credential grant is denied
        // unless `CredentialAuthorizer` strips it (see `auth`).
        let allowed = match principal.user_id() {
            None => false,
            Some(id) => {
                let grants = self.grants.lock().unwrap();
                let has = |k: ActionKey| grants.contains(&(id, k, repo));
                // Admin implies write; write implies read. The fake treats
                // bypass as part of admin.
                match ActionKey::from(action) {
                    ActionKey::Read => has(ActionKey::Read) || has(ActionKey::Write) || has(ActionKey::Admin),
                    ActionKey::Write => has(ActionKey::Write) || has(ActionKey::Admin),
                    ActionKey::Admin => has(ActionKey::Admin),
                }
            }
        };
        if allowed { Decision::Allow } else { Decision::Deny }
    }
}

/// Maps literal tokens to principals. A token not in the table is bad
/// credentials; `fail_unavailable` simulates a token store outage.
#[derive(Default)]
pub struct MemTokens {
    tokens: Mutex<HashMap<String, Principal>>,
    unavailable: std::sync::atomic::AtomicBool,
}

impl MemTokens {
    /// A token for `actor` that does not narrow.
    pub fn insert(&self, token: &str, actor: u64) {
        self.insert_principal(token, Principal::actor(actor));
    }

    /// A token resolving to any principal (a grant-carrying user, an installation).
    pub fn insert_principal(&self, token: &str, principal: Principal) {
        self.tokens.lock().unwrap().insert(token.to_owned(), principal);
    }

    pub fn fail_unavailable(&self, on: bool) {
        self.unavailable.store(on, Ordering::SeqCst);
    }
}

/// Repository facts per repository.
#[derive(Default)]
pub struct MemRepoFacts {
    facts: Mutex<HashMap<RepoId, RepoFacts>>,
}

impl MemRepoFacts {
    pub fn insert(&self, facts: RepoFacts) {
        self.facts.lock().unwrap().insert(facts.id, facts);
    }
}

impl RepoFactsSource for MemRepoFacts {
    fn facts(&self, repo: RepoId) -> Option<RepoFacts> {
        self.facts.lock().unwrap().get(&repo).copied()
    }
}

impl Authenticator for MemTokens {
    fn authenticate(&self, credential: Option<&str>) -> Result<Principal, AuthError> {
        match credential {
            None => Ok(Principal::Anonymous),
            Some(_) if self.unavailable.load(Ordering::SeqCst) => Err(AuthError::Unavailable),
            Some(token) => self.tokens.lock().unwrap().get(token).cloned().ok_or(AuthError::BadCredentials),
        }
    }
}

/// Protections per repository.
#[derive(Default)]
pub struct MemProtections {
    by_repo: Mutex<HashMap<RepoId, Vec<BranchProtection>>>,
}

impl MemProtections {
    pub fn add(&self, repo: RepoId, protection: BranchProtection) {
        self.by_repo.lock().unwrap().entry(repo).or_default().push(protection);
    }
}

impl ProtectionStore for MemProtections {
    fn protections(&self, repo: RepoId) -> impl Future<Output = Result<Vec<BranchProtection>, StorageError>> + Send + '_ {
        std::future::ready(Ok(self.by_repo.lock().unwrap().get(&repo).cloned().unwrap_or_default()))
    }
}

/// Rulesets and default branch per repository.
#[derive(Default)]
pub struct MemRulesets {
    by_repo: Mutex<HashMap<RepoId, RepositoryRulesets>>,
}

impl MemRulesets {
    pub fn add(&self, repo: RepoId, ruleset: Ruleset) {
        self.by_repo.lock().unwrap().entry(repo).or_default().rulesets.push(ruleset);
    }

    pub fn set_default_branch(&self, repo: RepoId, branch: &str) {
        self.by_repo.lock().unwrap().entry(repo).or_default().default_branch = Some(branch.to_owned());
    }
}

impl RulesetStore for MemRulesets {
    fn rulesets(&self, repo: RepoId) -> impl Future<Output = Result<RepositoryRulesets, StorageError>> + Send + '_ {
        std::future::ready(Ok(self.by_repo.lock().unwrap().get(&repo).cloned().unwrap_or_default()))
    }
}

/// Hooks that reject refs whose name contains a configured substring, and
/// record every invocation.
#[derive(Default)]
pub struct MemHooks {
    reject_containing: Mutex<Option<(String, String)>>,
    calls: AtomicU32,
}

impl MemHooks {
    /// Reject any ref whose name contains `needle`, with `output`.
    pub fn reject_when_name_contains(&self, needle: &str, output: &str) {
        *self.reject_containing.lock().unwrap() = Some((needle.to_owned(), output.to_owned()));
    }

    pub fn calls(&self) -> u32 {
        self.calls.load(Ordering::SeqCst)
    }
}

impl PreReceiveHooks for MemHooks {
    fn run<'a>(
        &'a self,
        cmd: &'a UpdateRef,
        _principal: &'a Principal,
    ) -> impl Future<Output = Result<HookOutcome, GitError>> + Send + 'a {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let outcome = match &*self.reject_containing.lock().unwrap() {
            Some((needle, output)) if cmd.name.as_str().contains(needle.as_str()) => {
                HookOutcome::Rejected { output: output.clone() }
            }
            _ => HookOutcome::Accepted,
        };
        std::future::ready(Ok(outcome))
    }
}

/// In-memory outbox table for relay tests.
#[derive(Default)]
pub struct MemOutbox {
    rows: Mutex<Vec<(EventId, String, bool)>>,
    fail_next_mark: Mutex<bool>,
}

impl MemOutbox {
    /// Appends an encoded envelope and returns its id.
    pub fn append(&self, env: OutboxEnvelope) -> EventId {
        self.append_raw(&env.encode())
    }

    pub fn append_raw(&self, json: &str) -> EventId {
        let mut rows = self.rows.lock().unwrap();
        let id = EventId(rows.len() as u64 + 1);
        rows.push((id, json.to_owned(), false));
        id
    }

    /// The next `mark_published` fails, as if the relay crashed after dispatch.
    pub fn fail_next_mark(&self) {
        *self.fail_next_mark.lock().unwrap() = true;
    }

    pub fn unpublished(&self) -> Vec<EventId> {
        self.rows.lock().unwrap().iter().filter(|r| !r.2).map(|r| r.0).collect()
    }
}

type Fetched = Vec<Result<OutboxRecord, Undecodable>>;

impl OutboxSource for MemOutbox {
    fn fetch_unpublished(&self, limit: usize) -> impl Future<Output = Result<Fetched, StorageError>> + Send + '_ {
        let rows = self.rows.lock().unwrap();
        let out = rows
            .iter()
            .filter(|r| !r.2)
            .take(limit)
            .map(|(id, json, _)| match OutboxEnvelope::decode(json) {
                Ok(envelope) => Ok(OutboxRecord { id: *id, envelope }),
                Err(error) => Err(Undecodable { id: *id, error }),
            })
            .collect();
        std::future::ready(Ok(out))
    }

    fn mark_published(&self, id: EventId) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        let result = if std::mem::take(&mut *self.fail_next_mark.lock().unwrap()) {
            Err(StorageError::Unavailable)
        } else {
            for r in self.rows.lock().unwrap().iter_mut().filter(|r| r.0 == id) {
                r.2 = true;
            }
            Ok(())
        };
        std::future::ready(result)
    }
}

impl<T: OutboxSource + Sync> OutboxSource for &T {
    fn fetch_unpublished(&self, limit: usize) -> impl Future<Output = Result<Fetched, StorageError>> + Send + '_ {
        (**self).fetch_unpublished(limit)
    }
    fn mark_published(&self, id: EventId) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        (**self).mark_published(id)
    }
}

/// In-memory processed-id log, keyed by consumer name.
#[derive(Default)]
pub struct MemProcessedLog {
    ids: Mutex<std::collections::BTreeSet<(String, EventId)>>,
}

impl ProcessedLog for MemProcessedLog {
    fn is_processed<'a>(&'a self, consumer: &'a str, id: EventId) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        std::future::ready(Ok(self.ids.lock().unwrap().contains(&(consumer.to_owned(), id))))
    }
    fn mark<'a>(&'a self, consumer: &'a str, id: EventId) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.ids.lock().unwrap().insert((consumer.to_owned(), id));
        std::future::ready(Ok(()))
    }
}

impl<T: ProcessedLog + Sync> ProcessedLog for &T {
    fn is_processed<'a>(&'a self, consumer: &'a str, id: EventId) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        (**self).is_processed(consumer, id)
    }
    fn mark<'a>(&'a self, consumer: &'a str, id: EventId) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        (**self).mark(consumer, id)
    }
}

/// In-memory dead-letter queue.
#[derive(Default)]
pub struct MemDeadLetters {
    letters: Mutex<Vec<(EventId, String)>>,
}

impl MemDeadLetters {
    pub fn letters(&self) -> Vec<(EventId, String)> {
        self.letters.lock().unwrap().clone()
    }
}

impl DeadLetters for MemDeadLetters {
    fn dead_letter<'a>(&'a self, id: EventId, reason: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.letters.lock().unwrap().push((id, reason.to_owned()));
        std::future::ready(Ok(()))
    }
}

impl<T: DeadLetters + Sync> DeadLetters for &T {
    fn dead_letter<'a>(&'a self, id: EventId, reason: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        (**self).dead_letter(id, reason)
    }
}
