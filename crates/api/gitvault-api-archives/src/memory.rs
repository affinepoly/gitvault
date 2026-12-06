//! In-memory adapters and [`MemArchives`], a backend for tests: any
//! object-reading API backend, an archive generator (normally
//! [`crate::git::GitArchiver`]), and in-memory tokens, repository facts,
//! licenses and a plain-text markup renderer.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use gitvault_api::git_objects::ObjectsBackend;
use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RepoInfo;

use crate::{
    ArchiveGenerator, ArchiveSettings, ArchiveTokens, ArchivesBackend, License, LicenseStore, MarkupRenderer,
    RepoCatalog, TokenGrant,
};

/// Opaque tokens kept in a table. Production tokens are signed
/// (`SignedAuthToken`); this adapter only records what was issued.
#[derive(Default)]
pub struct MemArchiveTokens {
    next: AtomicU64,
    issued: Mutex<HashMap<String, (TokenGrant, String, i64)>>,
}

impl MemArchiveTokens {
    /// Every issued token: (token, scope, expires_at).
    pub fn issued(&self) -> Vec<(String, String, i64)> {
        let mut v: Vec<_> =
            self.issued.lock().unwrap().iter().map(|(t, (_, s, e))| (t.clone(), s.clone(), *e)).collect();
        v.sort();
        v
    }

    pub fn grant(&self, token: &str) -> Option<TokenGrant> {
        self.issued.lock().unwrap().get(token).map(|(g, _, _)| g.clone())
    }
}

impl ArchiveTokens for MemArchiveTokens {
    fn issue<'a>(
        &'a self,
        grant: TokenGrant,
        scope: &'a str,
        expires_at: i64,
    ) -> impl Future<Output = Result<String, StorageError>> + Send + 'a {
        let n = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        let token = format!("ARCHIVE{n:06}");
        self.issued.lock().unwrap().insert(token.clone(), (grant, scope.to_owned(), expires_at));
        async move { Ok(token) }
    }

    fn verify<'a>(
        &'a self,
        token: &'a str,
        scope: &'a str,
        now: i64,
    ) -> impl Future<Output = Result<Option<TokenGrant>, StorageError>> + Send + 'a {
        let found = self.issued.lock().unwrap().get(token).and_then(|(g, s, e)| (s == scope && now < *e).then(|| g.clone()));
        async move { Ok(found) }
    }
}

#[derive(Default)]
pub struct MemRepoCatalog {
    pub public: Mutex<HashSet<RepoId>>,
    pub repos: Mutex<Vec<RepoInfo>>,
    /// (repo, old name) -> new name.
    pub renames: Mutex<HashMap<(RepoId, String), String>>,
    pub spammy: Mutex<HashSet<u64>>,
}

impl MemRepoCatalog {
    pub fn add(&self, repo: RepoInfo, public: bool) {
        if public {
            self.public.lock().unwrap().insert(repo.id);
        }
        self.repos.lock().unwrap().push(repo);
    }

    pub fn rename(&self, repo: RepoId, old: &str, new: &str) {
        self.renames.lock().unwrap().insert((repo, old.to_owned()), new.to_owned());
    }
}

impl RepoCatalog for MemRepoCatalog {
    fn is_public(&self, repo: RepoId) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        let v = self.public.lock().unwrap().contains(&repo);
        async move { Ok(v) }
    }

    fn find_by_name<'a>(
        &'a self,
        owner: &'a str,
        name: &'a str,
    ) -> impl Future<Output = Result<Option<RepoInfo>, StorageError>> + Send + 'a {
        let v = self
            .repos
            .lock()
            .unwrap()
            .iter()
            .find(|r| r.owner_login.eq_ignore_ascii_case(owner) && r.name.eq_ignore_ascii_case(name))
            .cloned();
        async move { Ok(v) }
    }

    fn branch_rename<'a>(
        &'a self,
        repo: RepoId,
        old_name: &'a str,
    ) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + 'a {
        let v = self.renames.lock().unwrap().get(&(repo, old_name.to_owned())).cloned();
        async move { Ok(v) }
    }

    fn is_spammy(&self, user_id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        let v = self.spammy.lock().unwrap().contains(&user_id);
        async move { Ok(v) }
    }
}

#[derive(Default)]
pub struct MemLicenses {
    pub repository: Mutex<HashMap<RepoId, License>>,
    /// (repo, ref) -> detected license.
    pub detected: Mutex<HashMap<(RepoId, String), License>>,
}

impl LicenseStore for MemLicenses {
    fn repository_license(&self, repo: RepoId) -> impl Future<Output = Result<Option<License>, StorageError>> + Send + '_ {
        let v = self.repository.lock().unwrap().get(&repo).cloned();
        async move { Ok(v) }
    }

    fn detect<'a>(
        &'a self,
        repo: RepoId,
        git_ref: &'a str,
    ) -> impl Future<Output = Result<Option<License>, StorageError>> + Send + 'a {
        let v = self.detected.lock().unwrap().get(&(repo, git_ref.to_owned())).cloned();
        async move { Ok(v) }
    }
}

/// Renders every file as escaped text in a `<pre>`.
#[derive(Default)]
pub struct PlainMarkup;

impl MarkupRenderer for PlainMarkup {
    fn render<'a>(&'a self, _path: &'a str, data: &'a [u8]) -> impl Future<Output = String> + Send + 'a {
        let text = String::from_utf8_lossy(data);
        let mut out = String::from("<pre>");
        for c in text.chars() {
            match c {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                c => out.push(c),
            }
        }
        out.push_str("</pre>");
        async move { out }
    }
}

pub struct MemArchives<A, G> {
    pub api: Arc<A>,
    pub archiver: G,
    pub tokens: MemArchiveTokens,
    pub repos: MemRepoCatalog,
    pub licenses: MemLicenses,
    pub markup: PlainMarkup,
    pub settings: ArchiveSettings,
    pub clock: AtomicI64,
}

impl<A, G> MemArchives<A, G> {
    pub fn new(api: Arc<A>, archiver: G, now: i64) -> Self {
        Self {
            api,
            archiver,
            tokens: MemArchiveTokens::default(),
            repos: MemRepoCatalog::default(),
            licenses: MemLicenses::default(),
            markup: PlainMarkup,
            settings: ArchiveSettings::default(),
            clock: AtomicI64::new(now),
        }
    }

    pub fn set_now(&self, now: i64) {
        self.clock.store(now, Ordering::SeqCst);
    }
}

impl<A: ObjectsBackend, G: ArchiveGenerator + 'static> ArchivesBackend for MemArchives<A, G> {
    type Api = A;
    type Archiver = G;
    type Tokens = MemArchiveTokens;
    type Repos = MemRepoCatalog;
    type Licenses = MemLicenses;
    type Markup = PlainMarkup;

    fn api(&self) -> &A {
        &self.api
    }
    fn archiver(&self) -> &G {
        &self.archiver
    }
    fn tokens(&self) -> &MemArchiveTokens {
        &self.tokens
    }
    fn repos(&self) -> &MemRepoCatalog {
        &self.repos
    }
    fn licenses(&self) -> &MemLicenses {
        &self.licenses
    }
    fn markup(&self) -> &PlainMarkup {
        &self.markup
    }
    fn settings(&self) -> &ArchiveSettings {
        &self.settings
    }
    fn now(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }
}
