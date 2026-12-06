//! Pre-receive hooks as one concrete type, so the assembled state needs no
//! type parameters.

use gitvault_core::auth::Principal;
use gitvault_core::error::GitError;
use gitvault_core::memory::MemHooks;
use gitvault_core::ports::{HookOutcome, PreReceiveHooks};
use gitvault_core::refs::UpdateRef;
use gitvault_git::hooks::ScriptHooks;
use gitvault_git::FlatLocator;

/// No hooks (`MemHooks`, which accepts every update unless told otherwise)
/// or the pre-receive scripts of `GITVAULT_HOOKS_DIR`.
pub enum AnyHooks {
    Memory(MemHooks),
    Scripts(ScriptHooks<FlatLocator>),
}

impl Default for AnyHooks {
    fn default() -> Self {
        AnyHooks::Memory(MemHooks::default())
    }
}

impl PreReceiveHooks for AnyHooks {
    async fn run(&self, cmd: &UpdateRef, principal: &Principal) -> Result<HookOutcome, GitError> {
        match self {
            AnyHooks::Memory(h) => h.run(cmd, principal).await,
            AnyHooks::Scripts(h) => h.run(cmd, principal).await,
        }
    }
}
