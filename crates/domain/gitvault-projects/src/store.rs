//! Ports. Adapters must make every method atomic; number and position
//! allocation must never hand out the same value twice.

use std::future::Future;

use gitvault_authz::{AbilityStore, OrgRole};
use gitvault_core::StorageError;

use crate::error::ProjectError;
use crate::field::{Field, FieldId};
use crate::model::{Collaborator, CollaboratorActor, Item, ItemId, OwnerRef, Project, ProjectId};
use crate::value::{FieldValue, StoredValue};
use crate::view::View;

/// Persistence for projects and everything they own (legacy `memex_*`
/// tables on the Memex cluster).
pub trait ProjectStore: Send + Sync {
    /// Inserts a project with its default fields and first view, in one
    /// transaction. Assigns the project id, the next number of the owner's
    /// sequence (`set_number`, memex_project.rb:1371), field ids and the view
    /// id. `project.id`/`number` and the ids in `fields`/`view` are ignored;
    /// `view.visible_fields` holds indexes into `fields` and is rewritten to
    /// the assigned ids.
    fn create_project<'a>(
        &'a self,
        project: Project,
        fields: Vec<Field>,
        view: View,
    ) -> impl Future<Output = Result<Project, ProjectError>> + Send + 'a;

    fn project<'a>(&'a self, id: ProjectId) -> impl Future<Output = Result<Option<Project>, ProjectError>> + Send + 'a;

    fn project_by_number<'a>(
        &'a self,
        owner: OwnerRef,
        number: u64,
    ) -> impl Future<Output = Result<Option<Project>, ProjectError>> + Send + 'a;

    /// The owner's projects, deleted ones included, by number.
    fn projects<'a>(&'a self, owner: OwnerRef) -> impl Future<Output = Result<Vec<Project>, ProjectError>> + Send + 'a;

    /// Replaces the stored row (matched by id).
    fn save_project<'a>(&'a self, project: &'a Project) -> impl Future<Output = Result<(), ProjectError>> + Send + 'a;

    /// Fields by position.
    fn fields<'a>(&'a self, project: ProjectId) -> impl Future<Output = Result<Vec<Field>, ProjectError>> + Send + 'a;

    /// Inserts a validated field; assigns its id. Fails with
    /// `Storage(Conflict)` when the name slug or position is taken
    /// (legacy unique indexes).
    fn insert_field<'a>(&'a self, field: Field) -> impl Future<Output = Result<Field, ProjectError>> + Send + 'a;

    /// Items by position.
    fn items<'a>(&'a self, project: ProjectId) -> impl Future<Output = Result<Vec<Item>, ProjectError>> + Send + 'a;

    fn item<'a>(
        &'a self,
        project: ProjectId,
        id: ItemId,
    ) -> impl Future<Output = Result<Option<Item>, ProjectError>> + Send + 'a;

    /// Inserts an item at the bottom: assigns the id, the position (after
    /// every other item) and the draft issue id. Fails with
    /// `ContentAlreadyExists` when the issue or pull request is already in
    /// the project, and with the item limit error when the project holds
    /// `limit` items (`item_can_be_created`, memex_project_item.rb:1041).
    fn insert_item<'a>(&'a self, item: Item, limit: usize) -> impl Future<Output = Result<Item, ProjectError>> + Send + 'a;

    fn save_item<'a>(&'a self, item: &'a Item) -> impl Future<Output = Result<(), ProjectError>> + Send + 'a;

    /// Deletes the item and its values. `false` when it did not exist.
    fn delete_item<'a>(&'a self, project: ProjectId, id: ItemId) -> impl Future<Output = Result<bool, ProjectError>> + Send + 'a;

    /// Stored values of the given items.
    fn values<'a>(
        &'a self,
        project: ProjectId,
        items: &'a [ItemId],
    ) -> impl Future<Output = Result<Vec<StoredValue>, ProjectError>> + Send + 'a;

    /// Sets (`Some`) or clears (`None`) values of one item in one
    /// transaction and touches the item's `updated_at`
    /// (`update_column_values`, `belongs_to :memex_project_item, touch: true`).
    fn apply_values<'a>(
        &'a self,
        project: ProjectId,
        item: ItemId,
        updates: Vec<(FieldId, Option<FieldValue>)>,
        creator_id: u64,
        now: i64,
    ) -> impl Future<Output = Result<(), ProjectError>> + Send + 'a;

    /// Views by position.
    fn views<'a>(&'a self, project: ProjectId) -> impl Future<Output = Result<Vec<View>, ProjectError>> + Send + 'a;

    /// Inserts a view at the top (`save_view_with_priority!(view, position: :top)`);
    /// assigns the id, the next view number and the position.
    fn insert_view<'a>(&'a self, view: View) -> impl Future<Output = Result<View, ProjectError>> + Send + 'a;

    fn collaborators<'a>(
        &'a self,
        project: ProjectId,
    ) -> impl Future<Output = Result<Vec<Collaborator>, ProjectError>> + Send + 'a;

    /// Grants a role, replacing the actor's previous role on the project.
    fn set_collaborator<'a>(
        &'a self,
        project: ProjectId,
        grant: Collaborator,
    ) -> impl Future<Output = Result<(), ProjectError>> + Send + 'a;

    /// `true` when a grant was removed.
    fn remove_collaborator<'a>(
        &'a self,
        project: ProjectId,
        actor: CollaboratorActor,
    ) -> impl Future<Output = Result<bool, ProjectError>> + Send + 'a;
}

/// Organization membership facts for project permissions. Implemented for
/// every [`AbilityStore`], so the accounts adapters serve it as they are.
pub trait Membership: Send + Sync {
    fn org_role(&self, user: u64, org: u64) -> Result<Option<OrgRole>, StorageError>;
    fn teams_of(&self, user: u64) -> Result<Vec<u64>, StorageError>;
}

impl<T: AbilityStore> Membership for T {
    fn org_role(&self, user: u64, org: u64) -> Result<Option<OrgRole>, StorageError> {
        AbilityStore::org_role(self, user, org).map_err(|e| StorageError::Other(e.0))
    }
    fn teams_of(&self, user: u64) -> Result<Vec<u64>, StorageError> {
        AbilityStore::teams_of(self, user).map_err(|e| StorageError::Other(e.0))
    }
}
