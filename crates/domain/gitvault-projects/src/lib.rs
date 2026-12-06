//! Projects (the current "projects v2" model, legacy "memex" projects),
//! ported from `packages/planning` (`MemexProject`, `MemexProjectColumn`,
//! `MemexProjectItem`, `MemexProjectColumnValue`, `MemexProjectView`,
//! `DraftIssue`) and the REST helpers in `app/api/projects_v2/helpers.rb`.
//!
//! - [`model`]: projects owned by users or organizations, items linking
//!   issues, pull requests and draft issues, roles and collaborators;
//! - [`field`]: fields (text, number, date, single-select, iteration, and
//!   the system fields) with their settings validation;
//! - [`value`]: field values with the legacy validation messages;
//! - [`view`]: views as stored configuration;
//! - [`permissions`]: read/write/admin decisions, credentials only narrow;
//! - [`query`]: cursor paging and the project list filter;
//! - [`store`], [`memory`]: the ports and in-memory adapter;
//! - [`service`]: the use cases.
//!
//! The classic projects (`Project`, `ProjectColumn`, `ProjectCard`) are
//! sunset in legacy (`packages/planning/app/models/projects_classic_sunset`,
//! and no `app/api` endpoints remain for them) and are not ported. Copilot
//! agent tasks (`MemexAgentTask`) are out of scope.

pub mod error;
pub mod field;
pub mod memory;
pub mod model;
pub mod permissions;
pub mod query;
pub mod service;
pub mod store;
pub mod validation;
pub mod value;
pub mod view;

#[cfg(test)]
mod tests;

pub use error::{to_sentence, ProjectError, ValidationError};
pub use field::{DataType, Field, FieldId, FieldSettings, Iteration, IterationConfig, NewField, SelectOption};
pub use memory::MemProjects;
pub use model::{
    Collaborator, CollaboratorActor, ContentType, DraftIssue, Item, ItemContent, ItemId, NewProject, OrgWideRole,
    OwnerKind, OwnerRef, Project, ProjectId, ProjectRole,
};
pub use permissions::{DenyNarrowedCredentials, ProjectCredentialPolicy, ViewerFacts};
pub use store::{Membership, ProjectStore};
pub use value::{FieldValue, InputValue, StoredValue};
pub use view::{Layout, NewView, SortDirection, View};
