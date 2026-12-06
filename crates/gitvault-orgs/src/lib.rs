//! Organizations, teams and enterprise accounts (unit 1c).
//!
//! Ported from legacy `packages/orgs` (`Organization`, `Team`) and
//! `packages/admin/app/models/business.rb` (`Business`, the enterprise account).
//!
//! - `ids`: `OrgId`, `TeamId`, `BusinessId` and a local `UserId`.
//! - `slug`: ActiveSupport `parameterize` and slug generation.
//! - `team`: `Team`, privacy, name/slug and hierarchy validation.
//! - `org`: `Organization` membership roles and the last-owner invariant.
//! - `business`: `Business` slug rules and the last-owner invariant.
//! - `error`: `OrgError` (fundamental 04).
//! - `store`: the `OrgStore` port; `memory`: its in-memory adapter.

pub mod business;
pub mod error;
pub mod ids;
pub mod memory;
pub mod org;
pub mod slug;
pub mod store;
pub mod team;

pub use business::{Business, BusinessRole};
pub use error::{OrgError, TeamValidationError};
pub use ids::{BusinessId, OrgId, TeamId, UserId};
pub use memory::MemOrgStore;
pub use org::{MemberRole, Organization, RoleType};
pub use store::OrgStore;
pub use team::{Team, TeamPrivacy};
