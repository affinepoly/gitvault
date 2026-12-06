//! In-memory [`ModerationBackend`] for tests.
//!
//! [`MemLookups::allows`] grants the user-level abilities to every user
//! acting with a full credential, and the organization and repository
//! abilities to the `(user, ability)` pairs in `grants`. Narrowing
//! credentials and installations are allowed only by `grants`.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use gitvault_core::auth::{Credential, Principal};
use gitvault_moderation::interaction::RepoRef;
use gitvault_moderation::memory::{MemBlocks, MemDirectory, MemLimits};
use gitvault_moderation::{AccountId, RepoId, Settings, Timestamp};

use crate::{Ability, ModerationBackend, ModerationLookups};

#[derive(Default)]
pub struct MemLookups {
    pub users: Mutex<HashMap<AccountId, String>>,
    pub repositories: Mutex<HashMap<RepoId, RepoRef>>,
    /// `(actor id, ability)` pairs allowed.
    pub grants: Mutex<HashSet<(u64, Ability)>>,
}

impl MemLookups {
    pub fn grant(&self, actor: u64, ability: Ability) {
        self.grants.lock().unwrap().insert((actor, ability));
    }
}

fn user_level(a: Ability) -> bool {
    matches!(
        a,
        Ability::ReadBlocks | Ability::ManageBlocks | Ability::ReadUserInteractionLimits | Ability::WriteUserInteractionLimits
    )
}

impl ModerationLookups for MemLookups {
    fn user_json(&self, user: AccountId) -> Option<String> {
        self.users.lock().unwrap().get(&user).cloned()
    }

    fn repository(&self, repo: RepoId) -> Option<RepoRef> {
        self.repositories.lock().unwrap().get(&repo).copied()
    }

    fn allows(&self, p: &Principal, ability: Ability) -> bool {
        let Some(id) = p.actor_id() else { return false };
        if self.grants.lock().unwrap().contains(&(id, ability)) {
            return true;
        }
        matches!(p, Principal::Actor { credential: Credential::Full, .. }) && user_level(ability)
    }
}

pub struct MemModeration<A> {
    pub api: Arc<A>,
    pub blocks: MemBlocks,
    pub limits: MemLimits,
    pub directory: MemDirectory,
    pub lookups: MemLookups,
    pub settings: Mutex<Settings>,
    pub clock: AtomicI64,
}

impl<A> MemModeration<A> {
    pub fn new(api: Arc<A>, now: i64) -> Self {
        Self {
            api,
            blocks: MemBlocks::default(),
            limits: MemLimits::default(),
            directory: MemDirectory::default(),
            lookups: MemLookups::default(),
            settings: Mutex::new(Settings::default()),
            clock: AtomicI64::new(now),
        }
    }

    pub fn set_now(&self, now: i64) {
        self.clock.store(now, Ordering::SeqCst);
    }
}

impl<A: gitvault_api::Backend> ModerationBackend for MemModeration<A> {
    type Api = A;
    type Blocks = MemBlocks;
    type Limits = MemLimits;
    type Directory = MemDirectory;
    type Lookups = MemLookups;

    fn api(&self) -> &A {
        &self.api
    }
    fn blocks(&self) -> &MemBlocks {
        &self.blocks
    }
    fn limits(&self) -> &MemLimits {
        &self.limits
    }
    fn directory(&self) -> &MemDirectory {
        &self.directory
    }
    fn lookups(&self) -> &MemLookups {
        &self.lookups
    }
    fn settings(&self) -> Settings {
        *self.settings.lock().unwrap()
    }
    fn now(&self) -> Timestamp {
        Timestamp(self.clock.load(Ordering::SeqCst))
    }
}
