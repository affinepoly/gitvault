//! `gitvault-api-projects`: projects (v2) of users and organizations.
//!
//! The crate authorizes with its own rules (`gitvault_projects`
//! permissions over the ability store's organization roles and teams) and
//! a credential policy; the policy here is `DenyNarrowedCredentials`, the
//! domain's default until credential grants carry project permissions, so
//! tokens and installations are refused (never looser than legacy).
//!
//! Issue and pull request items need `issue_hash` / `pull_request_hash`
//! from those crates, which are not exposed: [`ContentDirectory`] finds no
//! content, so only draft items can be added.

use std::future::{ready, Future};

use serde_json::value::RawValue;

use gitvault_api_projects::gitvault_projects::{ContentType, DataType, DenyNarrowedCredentials, MemProjects, OwnerKind};
use gitvault_api_projects::{Account, AccountDirectory, ContentDirectory, ContentInfo, ProjectsBackend, ProjectsConfig};
use gitvault_auth::{MemTokenStore, TokenAuthenticator};
use gitvault_authz::MemAbilityStore;
use gitvault_core::auth::Principal;
use gitvault_repos::model::AccountKind;
use gitvault_repos::store::AccountLookup;

use crate::state::{Core, Full};

pub fn config(core: &Core) -> ProjectsConfig {
    ProjectsConfig {
        api_base: core.config.api_base.clone(),
        docs_base: core.config.docs_base.clone(),
        web_base: core.config.web_base.clone(),
        avatars_base: core.config.avatars_base.clone(),
    }
}

impl AccountDirectory for Full {
    fn by_id(&self, id: u64) -> Option<Account> {
        let a = self.core.accounts.by_id(id)?;
        let kind = match a.kind {
            AccountKind::Organization => OwnerKind::Organization,
            _ => OwnerKind::User,
        };
        Some(Account { id: a.id, login: a.login, kind })
    }
}

impl ContentDirectory for Full {
    fn find(&self, _ty: ContentType, _id: u64) -> impl Future<Output = Option<ContentInfo>> + Send + '_ {
        ready(None)
    }
    fn find_by_number<'a>(
        &'a self,
        _ty: ContentType,
        _owner: &'a str,
        _repo: &'a str,
        _number: u64,
    ) -> impl Future<Output = Option<ContentInfo>> + Send + 'a {
        ready(None)
    }
    fn readable<'a>(&'a self, _principal: &'a Principal, _content: &'a ContentInfo) -> impl Future<Output = bool> + Send + 'a {
        ready(false)
    }
    fn special_value<'a>(
        &'a self,
        _content: &'a ContentInfo,
        _data_type: DataType,
    ) -> impl Future<Output = Option<Box<RawValue>>> + Send + 'a {
        ready(None)
    }
}

impl ProjectsBackend for Full {
    type Store = MemProjects;
    type Members = MemAbilityStore;
    type Policy = DenyNarrowedCredentials;
    type Accounts = Full;
    type Content = Full;
    type Authn = TokenAuthenticator<MemTokenStore>;

    fn store(&self) -> &MemProjects {
        &self.collab.projects
    }
    fn membership(&self) -> &MemAbilityStore {
        &self.core.abilities
    }
    fn policy(&self) -> &DenyNarrowedCredentials {
        &DenyNarrowedCredentials
    }
    fn accounts(&self) -> &Full {
        self
    }
    fn content(&self) -> &Full {
        self
    }
    fn authn(&self) -> &Self::Authn {
        &self.core.tokens
    }
    fn config(&self) -> &ProjectsConfig {
        &self.collab.projects_config
    }
    fn now(&self) -> i64 {
        Full::now(self)
    }
}
