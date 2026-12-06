//! In-memory backend: [`MemProjects`], [`MemAbilityStore`] for membership,
//! [`MemTokens`] for authentication, and in-memory accounts and content.

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;

use serde_json::value::RawValue;
use serde_json::Value;

use gitvault_authz::MemAbilityStore;
use gitvault_core::auth::Principal;
use gitvault_core::memory::MemTokens;
use gitvault_projects::{ContentType, DataType, MemProjects, ProjectCredentialPolicy};

use crate::{Account, AccountDirectory, ContentDirectory, ContentInfo, ProjectsBackend, ProjectsConfig};

/// Accounts by id.
#[derive(Default)]
pub struct MemAccounts {
    accounts: Mutex<HashMap<u64, Account>>,
}

impl MemAccounts {
    pub fn insert(&self, a: Account) {
        self.accounts.lock().unwrap().insert(a.id, a);
    }
}

impl AccountDirectory for MemAccounts {
    fn by_id(&self, id: u64) -> Option<Account> {
        self.accounts.lock().unwrap().get(&id).cloned()
    }
}

/// A stored issue or pull request.
#[derive(Clone, Debug)]
pub struct MemContentRow {
    pub info: ContentInfo,
    pub owner: String,
    pub repo: String,
    pub number: u64,
    /// User ids that may read it; `None` means public.
    pub readers: Option<Vec<u64>>,
    /// Content-derived field values by data type.
    pub special: HashMap<&'static str, Value>,
}

/// In-memory [`ContentDirectory`].
#[derive(Default)]
pub struct MemContent {
    rows: Mutex<Vec<MemContentRow>>,
}

impl MemContent {
    pub fn insert(&self, row: MemContentRow) {
        self.rows.lock().unwrap().push(row);
    }

    fn find_row(&self, f: impl Fn(&MemContentRow) -> bool) -> Option<MemContentRow> {
        self.rows.lock().unwrap().iter().find(|r| f(r)).cloned()
    }
}

impl ContentDirectory for MemContent {
    fn find(&self, ty: ContentType, id: u64) -> impl Future<Output = Option<ContentInfo>> + Send + '_ {
        std::future::ready(self.find_row(|r| r.info.content_type == ty && r.info.id == id).map(|r| r.info))
    }

    fn find_by_number<'a>(
        &'a self,
        ty: ContentType,
        owner: &'a str,
        repo: &'a str,
        number: u64,
    ) -> impl Future<Output = Option<ContentInfo>> + Send + 'a {
        std::future::ready(
            self.find_row(|r| {
                r.info.content_type == ty
                    && r.owner.eq_ignore_ascii_case(owner)
                    && r.repo.eq_ignore_ascii_case(repo)
                    && r.number == number
            })
            .map(|r| r.info),
        )
    }

    fn readable<'a>(&'a self, principal: &'a Principal, content: &'a ContentInfo) -> impl Future<Output = bool> + Send + 'a {
        let row = self.find_row(|r| r.info.content_type == content.content_type && r.info.id == content.id);
        std::future::ready(match row.and_then(|r| r.readers) {
            None => true,
            Some(readers) => principal.actor_id().is_some_and(|id| readers.contains(&id)),
        })
    }

    fn special_value<'a>(
        &'a self,
        content: &'a ContentInfo,
        data_type: DataType,
    ) -> impl Future<Output = Option<Box<RawValue>>> + Send + 'a {
        let row = self.find_row(|r| r.info.content_type == content.content_type && r.info.id == content.id);
        std::future::ready(row.and_then(|r| r.special.get(data_type.as_str()).map(crate::body::raw)))
    }
}

/// An in-memory [`ProjectsBackend`]. `P` is the credential policy.
pub struct MemProjectsBackend<P = gitvault_projects::DenyNarrowedCredentials> {
    pub store: MemProjects,
    pub membership: MemAbilityStore,
    pub policy: P,
    pub accounts: MemAccounts,
    pub content: MemContent,
    pub tokens: MemTokens,
    pub config: ProjectsConfig,
    pub now: AtomicI64,
}

impl<P: Default> MemProjectsBackend<P> {
    pub fn new(config: ProjectsConfig) -> Self {
        Self {
            store: MemProjects::new(),
            membership: MemAbilityStore::default(),
            policy: P::default(),
            accounts: MemAccounts::default(),
            content: MemContent::default(),
            tokens: MemTokens::default(),
            config,
            now: AtomicI64::new(1_700_000_000),
        }
    }
}

impl<P: ProjectCredentialPolicy + 'static> ProjectsBackend for MemProjectsBackend<P> {
    type Store = MemProjects;
    type Members = MemAbilityStore;
    type Policy = P;
    type Accounts = MemAccounts;
    type Content = MemContent;
    type Authn = MemTokens;

    fn store(&self) -> &MemProjects {
        &self.store
    }
    fn membership(&self) -> &MemAbilityStore {
        &self.membership
    }
    fn policy(&self) -> &P {
        &self.policy
    }
    fn accounts(&self) -> &MemAccounts {
        &self.accounts
    }
    fn content(&self) -> &MemContent {
        &self.content
    }
    fn authn(&self) -> &MemTokens {
        &self.tokens
    }
    fn config(&self) -> &ProjectsConfig {
        &self.config
    }
    fn now(&self) -> i64 {
        self.now.load(Ordering::SeqCst)
    }
}
