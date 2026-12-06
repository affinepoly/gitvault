//! In-memory adapters.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use gitvault_core::auth::Principal;
use gitvault_core::ids::RepoId;
use gitvault_core::refs::Oid;

use crate::model::{ChangeStats, Gist, GistComment, GistUser, HistoryEntry, ListFilter, NewGist, Page};
use crate::ports::{
    Author, Clock, GistCredentials, GistGit, GistStore, GistUsers, GitStoreError, Stage, StoreError, StoredFile,
};
use crate::ref_writer::GistOwnerIndex;

#[derive(Default)]
struct StoreInner {
    gists: BTreeMap<u64, (Gist, bool)>,
    stars: BTreeSet<(u64, u64)>,
    comments: BTreeMap<u64, GistComment>,
    next_gist: u64,
    next_comment: u64,
}

/// Gists, stars and comments in memory. Clones share state.
#[derive(Clone, Default)]
pub struct MemGistStore {
    inner: Arc<Mutex<StoreInner>>,
}

/// A 32-hex-digit name derived from the id (legacy uses
/// `SecureRandom.hex`; tests want determinism).
fn repo_name_for(id: u64) -> String {
    let a = id.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let b = a.rotate_left(29) ^ 0xD1B5_4A32_D192_ED03;
    format!("{a:016x}{b:016x}")
}

impl MemGistStore {
    fn lock(&self) -> std::sync::MutexGuard<'_, StoreInner> {
        self.inner.lock().expect("store lock")
    }
}

impl GistOwnerIndex for MemGistStore {
    fn owner(&self, repo: RepoId) -> Option<Option<u64>> {
        self.lock().gists.values().find(|(g, _)| g.repo_id == repo).map(|(g, _)| g.owner_id)
    }
}

impl GistStore for MemGistStore {
    async fn insert(&self, n: NewGist) -> Result<Gist, StoreError> {
        let mut s = self.lock();
        s.next_gist += 1;
        let id = s.next_gist;
        let gist = Gist {
            id,
            repo_name: repo_name_for(id),
            repo_id: RepoId::new(id).expect("nonzero"),
            owner_id: n.owner_id,
            public: n.public,
            description: n.description,
            parent_id: n.parent_id,
            default_branch: n.default_branch,
            comments_enabled: true,
            created_at: n.now,
            updated_at: n.now,
        };
        s.gists.insert(id, (gist.clone(), true));
        Ok(gist)
    }

    async fn by_repo_name(&self, repo_name: &str) -> Result<Option<Gist>, StoreError> {
        Ok(self.lock().gists.values().find(|(g, a)| *a && g.repo_name == repo_name).map(|(g, _)| g.clone()))
    }

    async fn by_id(&self, id: u64) -> Result<Option<Gist>, StoreError> {
        Ok(self.lock().gists.get(&id).filter(|(_, a)| *a).map(|(g, _)| g.clone()))
    }

    async fn update(&self, gist: &Gist) -> Result<(), StoreError> {
        if let Some(slot) = self.lock().gists.get_mut(&gist.id) {
            slot.0 = gist.clone();
        }
        Ok(())
    }

    async fn remove(&self, id: u64) -> Result<(), StoreError> {
        if let Some(slot) = self.lock().gists.get_mut(&id) {
            slot.1 = false;
        }
        Ok(())
    }

    async fn list(&self, f: ListFilter, page: Page) -> Result<(Vec<Gist>, u64), StoreError> {
        let s = self.lock();
        let all: Vec<Gist> = s
            .gists
            .values()
            .rev()
            .filter(|(g, active)| {
                *active
                    && f.owner.is_none_or(|o| g.owner_id == Some(o))
                    && f.fork_of.is_none_or(|p| g.parent_id == Some(p))
                    && f.starred_by.is_none_or(|u| s.stars.contains(&(g.id, u)))
                    && (!f.public_only || g.public)
                    && f.since.is_none_or(|t| g.updated_at >= t)
            })
            .map(|(g, _)| g.clone())
            .collect();
        let total = all.len() as u64;
        Ok((all.into_iter().skip(page.offset()).take(page.per_page as usize).collect(), total))
    }

    async fn fork_by(&self, parent_id: u64, user_id: u64) -> Result<Option<Gist>, StoreError> {
        Ok(self
            .lock()
            .gists
            .values()
            .find(|(g, a)| *a && g.parent_id == Some(parent_id) && g.owner_id == Some(user_id))
            .map(|(g, _)| g.clone()))
    }

    async fn star(&self, gist_id: u64, user_id: u64, _now: i64) -> Result<(), StoreError> {
        self.lock().stars.insert((gist_id, user_id));
        Ok(())
    }

    async fn unstar(&self, gist_id: u64, user_id: u64) -> Result<(), StoreError> {
        self.lock().stars.remove(&(gist_id, user_id));
        Ok(())
    }

    async fn is_starred(&self, gist_id: u64, user_id: u64) -> Result<bool, StoreError> {
        Ok(self.lock().stars.contains(&(gist_id, user_id)))
    }

    async fn add_comment(&self, gist_id: u64, user_id: u64, body: String, now: i64) -> Result<GistComment, StoreError> {
        let mut s = self.lock();
        s.next_comment += 1;
        let c = GistComment { id: s.next_comment, gist_id, user_id, body, created_at: now, updated_at: now };
        s.comments.insert(c.id, c.clone());
        Ok(c)
    }

    async fn comment(&self, gist_id: u64, id: u64) -> Result<Option<GistComment>, StoreError> {
        Ok(self.lock().comments.get(&id).filter(|c| c.gist_id == gist_id).cloned())
    }

    async fn update_comment(&self, comment: &GistComment) -> Result<(), StoreError> {
        self.lock().comments.insert(comment.id, comment.clone());
        Ok(())
    }

    async fn delete_comment(&self, gist_id: u64, id: u64) -> Result<(), StoreError> {
        let mut s = self.lock();
        if s.comments.get(&id).is_some_and(|c| c.gist_id == gist_id) {
            s.comments.remove(&id);
        }
        Ok(())
    }

    async fn comments(&self, gist_id: u64, page: Page) -> Result<(Vec<GistComment>, u64), StoreError> {
        let s = self.lock();
        let all: Vec<_> = s.comments.values().filter(|c| c.gist_id == gist_id).cloned().collect();
        let total = all.len() as u64;
        Ok((all.into_iter().skip(page.offset()).take(page.per_page as usize).collect(), total))
    }

    async fn comment_count(&self, gist_id: u64) -> Result<u64, StoreError> {
        Ok(self.lock().comments.values().filter(|c| c.gist_id == gist_id).count() as u64)
    }
}

/// Users in memory.
#[derive(Clone, Default)]
pub struct MemUsers {
    users: Arc<Mutex<HashMap<u64, GistUser>>>,
    blocks: Arc<Mutex<HashSet<(u64, u64)>>>,
}

impl MemUsers {
    pub fn insert(&self, user: GistUser) {
        self.users.lock().expect("users").insert(user.id, user);
    }
    /// A plain verified user `id` with login `login`.
    pub fn add(&self, id: u64, login: &str) {
        self.insert(GistUser {
            id,
            login: login.into(),
            default_branch: None,
            verified_email: true,
            email: format!("{id}+{login}@users.noreply.gitvault.com"),
        });
    }
    /// `owner` blocks `user`.
    pub fn block(&self, owner: u64, user: u64) {
        self.blocks.lock().expect("blocks").insert((owner, user));
    }
}

impl GistUsers for MemUsers {
    async fn user(&self, id: u64) -> Option<GistUser> {
        self.users.lock().expect("users").get(&id).cloned()
    }
    async fn by_email(&self, email: &str) -> Option<GistUser> {
        self.users.lock().expect("users").values().find(|u| u.email == email).cloned()
    }
    async fn blocked_by(&self, user_id: u64, owner_id: u64) -> bool {
        self.blocks.lock().expect("blocks").contains(&(owner_id, user_id))
    }
}

/// Token users listed here may write gists; sessions always may.
#[derive(Clone, Default)]
pub struct MemCredentials {
    allowed: Arc<Mutex<HashSet<u64>>>,
}

impl MemCredentials {
    pub fn allow(&self, user: u64) {
        self.allowed.lock().expect("creds").insert(user);
    }
}

impl GistCredentials for MemCredentials {
    fn may_write_gists(&self, principal: &Principal) -> bool {
        matches!(principal, Principal::Actor { id, .. } if self.allowed.lock().expect("creds").contains(id))
    }
}

/// A clock that only moves when told.
#[derive(Default)]
pub struct FixedClock(pub AtomicI64);

impl FixedClock {
    pub fn at(t: i64) -> Self {
        Self(AtomicI64::new(t))
    }
    pub fn set(&self, t: i64) {
        self.0.store(t, Ordering::SeqCst);
    }
}

impl Clock for FixedClock {
    fn now(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Clone)]
struct MemCommit {
    tree: BTreeMap<String, (Oid, Vec<u8>)>,
    parent: Option<Oid>,
    author: Author,
}

#[derive(Default)]
struct GitInner {
    commits: HashMap<Oid, MemCommit>,
    repos: HashMap<RepoId, HashSet<Oid>>,
    next: u64,
}

/// Gist objects in memory. Oids are counters, not hashes.
#[derive(Clone, Default)]
pub struct MemGistGit {
    inner: Arc<Mutex<GitInner>>,
}

impl MemGistGit {
    fn lock(&self) -> std::sync::MutexGuard<'_, GitInner> {
        self.inner.lock().expect("git lock")
    }
}

fn next_oid(g: &mut GitInner) -> Oid {
    g.next += 1;
    Oid::new(&format!("{:040x}", g.next)).expect("hex oid")
}

fn line_count(b: &[u8]) -> u64 {
    if b.is_empty() {
        0
    } else {
        b.split(|c| *c == b'\n').filter(|l| !l.is_empty()).count() as u64
    }
}

fn stats(old: Option<&MemCommit>, new: &MemCommit) -> ChangeStats {
    let empty = BTreeMap::new();
    let before = old.map_or(&empty, |c| &c.tree);
    let mut s = ChangeStats { additions: 0, deletions: 0 };
    for (name, (oid, data)) in &new.tree {
        match before.get(name) {
            Some((o, _)) if o == oid => {}
            Some((_, d)) => {
                s.deletions += line_count(d);
                s.additions += line_count(data);
            }
            None => s.additions += line_count(data),
        }
    }
    for (name, (_, d)) in before {
        if !new.tree.contains_key(name) {
            s.deletions += line_count(d);
        }
    }
    s
}

impl GistGit for MemGistGit {
    async fn init(&self, repo: RepoId) -> Result<(), GitStoreError> {
        self.lock().repos.entry(repo).or_default();
        Ok(())
    }

    async fn import(&self, repo: RepoId, from: RepoId, _oid: &Oid) -> Result<(), GitStoreError> {
        let mut g = self.lock();
        let objects = g.repos.get(&from).cloned().ok_or(GitStoreError::RepoNotFound)?;
        g.repos.entry(repo).or_default().extend(objects);
        Ok(())
    }

    async fn commit(
        &self,
        repo: RepoId,
        parent: Option<&Oid>,
        stages: &[Stage],
        author: &Author,
    ) -> Result<Oid, GitStoreError> {
        let mut g = self.lock();
        if !g.repos.contains_key(&repo) {
            return Err(GitStoreError::RepoNotFound);
        }
        let mut tree = match parent {
            Some(p) => g.commits.get(p).ok_or_else(|| GitStoreError::Other("missing parent".into()))?.tree.clone(),
            None => BTreeMap::new(),
        };
        for stage in stages {
            match stage {
                Stage::Add { name, data } => {
                    let oid = next_oid(&mut g);
                    tree.insert(name.clone(), (oid, data.clone()));
                }
                Stage::Remove { name } => {
                    tree.remove(name).ok_or_else(|| GitStoreError::MissingFile(name.clone()))?;
                }
                Stage::Move { from, to, data } => {
                    tree.remove(from).ok_or_else(|| GitStoreError::MissingFile(from.clone()))?;
                    let oid = next_oid(&mut g);
                    tree.insert(to.clone(), (oid, data.clone()));
                }
            }
        }
        let oid = next_oid(&mut g);
        g.commits.insert(oid.clone(), MemCommit { tree, parent: parent.cloned(), author: author.clone() });
        g.repos.entry(repo).or_default().insert(oid.clone());
        Ok(oid)
    }

    async fn files(&self, repo: RepoId, commit: &Oid) -> Result<Vec<StoredFile>, GitStoreError> {
        let g = self.lock();
        if !g.repos.get(&repo).is_some_and(|r| r.contains(commit)) {
            return Err(GitStoreError::Other("unknown commit".into()));
        }
        let c = &g.commits[commit];
        Ok(c.tree
            .iter()
            .map(|(name, (oid, data))| StoredFile { name: name.clone(), oid: oid.clone(), data: data.clone() })
            .collect())
    }

    async fn resolve(&self, repo: RepoId, rev: &str) -> Result<Option<Oid>, GitStoreError> {
        let g = self.lock();
        let Some(objects) = g.repos.get(&repo) else { return Ok(None) };
        if rev.len() < 4 || !rev.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(None);
        }
        let mut hits = objects.iter().filter(|o| o.as_str().starts_with(rev));
        match (hits.next(), hits.next()) {
            (Some(o), None) => Ok(Some(o.clone())),
            _ => Ok(None),
        }
    }

    async fn history(&self, repo: RepoId, from: &Oid, skip: usize, limit: usize) -> Result<Vec<HistoryEntry>, GitStoreError> {
        let g = self.lock();
        if !g.repos.get(&repo).is_some_and(|r| r.contains(from)) {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        let mut cur = Some(from.clone());
        while let Some(oid) = cur {
            let c = &g.commits[&oid];
            out.push(HistoryEntry {
                oid: oid.clone(),
                author_name: c.author.name.clone(),
                author_email: c.author.email.clone(),
                authored_at: c.author.time,
                stats: Some(stats(c.parent.as_ref().and_then(|p| g.commits.get(p)), c)),
            });
            cur = c.parent.clone();
        }
        Ok(out.into_iter().skip(skip).take(limit).collect())
    }
}

/// The ref side of the in-memory assembly: `UpdateRefService` over
/// `gitvault-core`'s in-memory adapters, authorized by gist ownership.
pub type MemGistRefs<I> = crate::ref_writer::CoreGistRefs<
    gitvault_core::memory::MemRefs,
    gitvault_core::memory::MemDb,
    gitvault_core::memory::MemReconcile,
    crate::ref_writer::GistRefAuthorizer<I>,
    gitvault_core::memory::MemProtections,
    gitvault_core::memory::MemHooks,
    gitvault_core::memory::MemRulesets,
>;

/// [`MemGistRefs`] with empty stores.
pub fn mem_refs<I: GistOwnerIndex>(index: I) -> MemGistRefs<I> {
    crate::ref_writer::CoreGistRefs {
        refs: Default::default(),
        tx: Default::default(),
        reconcile: Default::default(),
        authz: crate::ref_writer::GistRefAuthorizer(index),
        protections: Default::default(),
        hooks: Default::default(),
        rulesets: Default::default(),
    }
}

/// A complete in-memory service.
pub type MemService =
    crate::service::GistService<MemGistStore, MemGistGit, MemGistRefs<MemGistStore>, MemUsers, MemCredentials, FixedClock>;

/// [`MemService`] at time `now`; seed users through `service.users`.
pub fn mem_service(now: i64) -> MemService {
    let store = MemGistStore::default();
    crate::service::GistService {
        refs: mem_refs(store.clone()),
        store,
        git: MemGistGit::default(),
        users: MemUsers::default(),
        creds: MemCredentials::default(),
        clock: FixedClock::at(now),
    }
}
