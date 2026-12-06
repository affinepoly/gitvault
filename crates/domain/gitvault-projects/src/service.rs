//! Use cases over the ports. Each validates first, then makes one store
//! call that is atomic.

use gitvault_core::auth::Principal;

use crate::error::{ProjectError, ValidationError};
use crate::field::{build_user_field, system_fields, DataType, Field, FieldId, NewField};
use crate::model::{
    validate_draft, validate_project, Collaborator, CollaboratorActor, DraftIssue, Item, ItemContent, NewProject,
    OwnerKind, OwnerRef, Project, ProjectRole, UserId, ITEM_LIMIT,
};
use crate::permissions::{allowed, ProjectCredentialPolicy, ViewerFacts};
use crate::store::{Membership, ProjectStore};
use crate::value::{build_value, FieldValue, InputValue};
use crate::view::{dedup_keep_first, validate_view, Layout, NewView, View};

/// Creates a project with the default fields and a first table view
/// (`MemexProject` creation: `default_columns_pending`,
/// `MemexProjectView.new_with_defaults`).
pub async fn create_project<S: ProjectStore>(
    store: &S,
    owner: OwnerRef,
    creator_id: UserId,
    new: NewProject,
    now: i64,
) -> Result<Project, ProjectError> {
    let errs = validate_project(new.title.as_deref(), new.short_description.as_deref());
    if !errs.is_empty() {
        return Err(ProjectError::Invalid(errs));
    }
    let defaults = system_fields();
    let visible: Vec<u64> =
        defaults.iter().enumerate().filter(|(_, (_, d))| *d).map(|(i, _)| i as u64).collect();
    let fields = defaults
        .into_iter()
        .map(|(mut f, _)| {
            f.created_at = now;
            f.updated_at = now;
            f
        })
        .collect();
    let project = Project {
        id: 0,
        owner,
        number: 0,
        creator_id,
        title: new.title,
        description: new.description,
        short_description: new.short_description,
        public: new.public,
        closed_at: None,
        deleted_at: None,
        deleted_by: None,
        is_template: false,
        org_wide_role: Default::default(),
        created_at: now,
        updated_at: now,
    };
    let view = View {
        id: 0,
        project_id: 0,
        number: 1,
        name: "View 1".into(),
        layout: Layout::Table,
        filter: None,
        visible_fields: visible,
        sort_by: vec![],
        group_by: vec![],
        vertical_group_by: vec![],
        creator_id,
        position: 0,
        created_at: now,
        updated_at: now,
    };
    store.create_project(project, fields, view).await
}

/// Closes (`closed: true`) or reopens a project. Writers may do both
/// (`async_closable_by?` / `async_reopenable_by?` alias `async_viewer_can_write?`).
pub async fn set_closed<S: ProjectStore>(store: &S, project: &Project, closed: bool, now: i64) -> Result<Project, ProjectError> {
    let mut p = project.clone();
    if p.closed() == closed {
        return Ok(p);
    }
    p.closed_at = closed.then_some(now);
    p.updated_at = now;
    store.save_project(&p).await?;
    Ok(p)
}

/// Marks or unmarks the project as an owner template
/// (`MemexProject::TemplatesDependency`; template copying is not ported).
pub async fn set_template<S: ProjectStore>(store: &S, project: &Project, template: bool, now: i64) -> Result<Project, ProjectError> {
    let mut p = project.clone();
    p.is_template = template;
    p.updated_at = now;
    store.save_project(&p).await?;
    Ok(p)
}

/// Adds a user-defined field (`add_user_defined_column`).
pub async fn add_field<S: ProjectStore>(
    store: &S,
    project: &Project,
    spec: &NewField,
    today_days: i64,
    now: i64,
) -> Result<Field, ProjectError> {
    let existing = store.fields(project.id).await?;
    let field = build_user_field(project.id, &existing, spec, today_days, now).map_err(ProjectError::Invalid)?;
    store.insert_field(field).await
}

/// Adds an issue or pull request (`build_item(content:)` then
/// `save_with_priority!(item, position: :bottom)`).
pub async fn add_item<S: ProjectStore>(
    store: &S,
    project: &Project,
    content: ItemContent,
    creator_id: UserId,
    now: i64,
) -> Result<Item, ProjectError> {
    if let ItemContent::DraftIssue(d) = &content {
        let errs = validate_draft(&d.title, d.body.as_deref());
        if !errs.is_empty() {
            return Err(ProjectError::Invalid(errs));
        }
    }
    let item = Item {
        id: 0,
        project_id: project.id,
        content,
        creator_id,
        position: 0,
        archived_at: None,
        created_at: now,
        updated_at: now,
    };
    store.insert_item(item, ITEM_LIMIT).await
}

/// Adds a draft issue (`build_draft_issue`). Converting a title that
/// references an issue into that issue (`DraftIssueReferenceFilter`) is not
/// ported.
pub async fn add_draft<S: ProjectStore>(
    store: &S,
    project: &Project,
    title: String,
    body: Option<String>,
    creator_id: UserId,
    now: i64,
) -> Result<Item, ProjectError> {
    add_item(store, project, ItemContent::DraftIssue(DraftIssue { id: 0, title, body }), creator_id, now).await
}

pub async fn delete_item<S: ProjectStore>(store: &S, project: &Project, item: &Item) -> Result<(), ProjectError> {
    if store.delete_item(project.id, item.id).await? {
        Ok(())
    } else {
        Err(ProjectError::NotFound)
    }
}

/// One rejected value of an update (`build_updates!` errors, helpers.rb:160).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvalidValue {
    pub field_id: FieldId,
    pub error: String,
}

/// A validated update.
#[derive(Clone, Debug, PartialEq)]
pub enum ValueUpdate {
    Set(FieldId, Option<FieldValue>),
    /// A draft issue's title (the Title field on a draft item).
    DraftTitle(String),
}

/// Validates requested values (`build_updates!`). Fields must already be
/// known to be updatable (generic fields, and Title on drafts).
pub fn validate_updates(fields: &[(Field, InputValue)]) -> Result<Vec<ValueUpdate>, Vec<InvalidValue>> {
    let mut out = Vec::new();
    let mut errs = Vec::new();
    for (field, input) in fields {
        if field.data_type == DataType::Title {
            match input {
                InputValue::Null => out.push(ValueUpdate::DraftTitle(String::new())),
                InputValue::String(s) => out.push(ValueUpdate::DraftTitle(s.clone())),
                InputValue::Number(n) => out.push(ValueUpdate::DraftTitle(crate::value::ruby_number_to_s(*n))),
            }
            continue;
        }
        match build_value(field, input) {
            Ok(v) => out.push(ValueUpdate::Set(field.id, v)),
            Err(e) => errs.extend(e.iter().map(|e| InvalidValue { field_id: field.id, error: e.full_message() })),
        }
    }
    if errs.is_empty() {
        Ok(out)
    } else {
        Err(errs)
    }
}

/// Applies validated updates (`item.update_column_values`). A draft title
/// that fails the draft validations is `Invalid` (legacy
/// `ActiveRecord::RecordInvalid`).
pub async fn apply_updates<S: ProjectStore>(
    store: &S,
    project: &Project,
    item: &Item,
    updates: Vec<ValueUpdate>,
    actor_id: UserId,
    now: i64,
) -> Result<Item, ProjectError> {
    if item.archived_at.is_some() {
        return Err(ProjectError::ItemArchived);
    }
    let mut item = item.clone();
    let mut sets = Vec::new();
    for u in updates {
        match u {
            ValueUpdate::Set(f, v) => sets.push((f, v)),
            ValueUpdate::DraftTitle(t) => {
                let ItemContent::DraftIssue(d) = &mut item.content else {
                    return Err(ProjectError::invalid("", "'title' fields are currently unsupported"));
                };
                let errs = validate_draft(&t, d.body.as_deref());
                if !errs.is_empty() {
                    return Err(ProjectError::Invalid(errs));
                }
                d.title = t;
                item.updated_at = now;
                store.save_item(&item).await?;
            }
        }
    }
    if !sets.is_empty() {
        store.apply_values(project.id, item.id, sets, actor_id, now).await?;
        item.updated_at = now;
    }
    Ok(item)
}

/// Creates a view (`create_view!`, helpers.rb:758). Field ids must already
/// be checked against the project.
pub async fn create_view<S: ProjectStore>(
    store: &S,
    project: &Project,
    mut new: NewView,
    creator_id: UserId,
    now: i64,
) -> Result<View, ProjectError> {
    if project.closed() {
        return Err(ProjectError::ProjectClosed);
    }
    let fields = store.fields(project.id).await?;
    let views = store.views(project.id).await?;
    let errs: Vec<ValidationError> = validate_view(&new, views.len());
    if !errs.is_empty() {
        return Err(ProjectError::Invalid(errs));
    }
    if new.visible_fields.is_empty() {
        // `default_visible_field_ids`: the system fields shown by default.
        let defaults: Vec<String> =
            system_fields().into_iter().filter(|(_, d)| *d).map(|(f, _)| f.name).collect();
        new.visible_fields =
            fields.iter().filter(|f| !f.user_defined && defaults.contains(&f.name)).map(|f| f.id).collect();
    }
    let view = View {
        id: 0,
        project_id: project.id,
        number: 0,
        name: new.name,
        layout: new.layout,
        filter: new.filter,
        visible_fields: dedup_keep_first(&new.visible_fields),
        sort_by: dedup_keep_first(&new.sort_by),
        group_by: dedup_keep_first(&new.group_by),
        vertical_group_by: dedup_keep_first(&new.vertical_group_by),
        creator_id,
        position: 0,
        created_at: now,
        updated_at: now,
    };
    store.insert_view(view).await
}

/// Grants a project role (`grant_role`). Teams only on organization
/// projects (`remove_collaborators` refuses them on user projects; the
/// message here is not a legacy one, legacy raises `GrantFailure`).
pub async fn grant_role<S: ProjectStore>(store: &S, project: &Project, grant: Collaborator) -> Result<(), ProjectError> {
    if matches!(grant.actor, CollaboratorActor::Team(_)) && project.owner.kind == OwnerKind::User {
        return Err(ProjectError::invalid("", "Teams cannot collaborate on user-owned projects"));
    }
    store.set_collaborator(project.id, grant).await
}

pub async fn revoke_role<S: ProjectStore>(store: &S, project: &Project, actor: CollaboratorActor) -> Result<bool, ProjectError> {
    store.remove_collaborator(project.id, actor).await
}

/// Resolves the facts the permission check needs. A membership read that
/// fails yields no facts, so the check denies (fundamental 07, decision 2).
pub fn viewer_facts<M: Membership + ?Sized>(membership: &M, principal: &Principal, project: &Project) -> ViewerFacts {
    let Principal::Actor { id, .. } = principal else { return ViewerFacts::default() };
    let org_role = match project.owner.kind {
        OwnerKind::Organization => membership.org_role(*id, project.owner.id).ok().flatten(),
        OwnerKind::User => None,
    };
    let team_ids = membership.teams_of(*id).unwrap_or_default();
    ViewerFacts { org_role, team_ids }
}

/// [`allowed`] with the collaborators and facts loaded.
pub async fn can<S: ProjectStore, M: Membership + ?Sized>(
    store: &S,
    membership: &M,
    policy: &dyn ProjectCredentialPolicy,
    principal: &Principal,
    project: &Project,
    need: ProjectRole,
) -> Result<bool, ProjectError> {
    if need == ProjectRole::Read && project.public {
        return Ok(true);
    }
    let collaborators = store.collaborators(project.id).await?;
    let facts = viewer_facts(membership, principal, project);
    Ok(allowed(principal, project, &collaborators, &facts, policy, need))
}
