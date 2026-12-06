//! Authentication and authorization ports (fundamental 07).
//!
//! One authenticator turns a credential into a `Principal`. One pure decision
//! function answers "may this principal do this action on this repository?".

use crate::ids::RepoId;

/// Who is making the request. Produced only by an `Authenticator`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Principal {
    Anonymous,
    Actor { id: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Read refs (legacy `control_access :get_ref` / `:list_refs`).
    ReadRefs,
    /// Create, update, or delete a ref (legacy `:create_ref_v2`, `:update_ref_v2`, `:delete_ref_v2`).
    WriteRef,
    /// Administer the repository. Admins can bypass protection rules whose
    /// enforcement level is "non-admins" (legacy `actor_bypass_authorized?`).
    AdminRepo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Deny,
}

/// A missing or unreadable answer is a deny (fundamental 07, decision 2).
pub trait Authorizer: Send + Sync {
    fn decide(&self, principal: &Principal, action: Action, repo: RepoId) -> Decision;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthError {
    /// A credential was sent and is not valid. Legacy: 401 "Bad credentials".
    BadCredentials,
}

/// The only code that reads credentials (fundamental 07, decision 4).
/// `None` means no credential was sent, which yields `Principal::Anonymous`.
pub trait Authenticator: Send + Sync {
    fn authenticate(&self, credential: Option<&str>) -> Result<Principal, AuthError>;
}
