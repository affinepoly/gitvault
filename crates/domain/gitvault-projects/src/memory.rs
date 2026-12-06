//! In-memory [`ProjectStore`].

use std::collections::HashMap;
use std::future::Future;
use std::sync::Mutex;

use gitvault_core::StorageError;

use crate::error::{ProjectError, ValidationError};
use crate::field::{name_slug, Field, FieldId};
use crate::model::{Collaborator, CollaboratorActor, Item, ItemContent, ItemId, OwnerRef, Project, ProjectId};
use crate::store::ProjectStore;
use crate::value::{FieldValue, StoredValue};
use crate::view::View;

#[derive(Default)]
struct State {
    next_id: u64,
    sequences: HashMap<OwnerRef, u64>,
    projects: Vec<Project>,
    fields: Vec<Field>,
    items: Vec<Item>,
    values: Vec<(ProjectId, StoredValue)>,
    views: Vec<View>,
    view_numbers: HashMap<ProjectId, u64>,
    collaborators: Vec<(ProjectId, Collaborator)>,
}

impl State {
    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
}

/// In-memory store. Every method holds one lock, so each is atomic.
#[derive(Default)]
pub struct MemProjects {
    state: Mutex<State>,
}

impl MemProjects {
    pub fn new() -> Self {
        Self::default()
    }

    fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        f(&mut self.state.lock().expect("projects store lock"))
    }
}

fn ready<T: Send>(v: T) -> impl Future<Output = T> + Send {
    std::future::ready(v)
}

impl ProjectStore for MemProjects {
    fn create_project<'a>(
        &'a self,
        mut project: Project,
        fields: Vec<Field>,
        mut view: View,
    ) -> impl Future<Output = Result<Project, ProjectError>> + Send + 'a {
        ready(self.with(|s| {
            project.id = s.id();
            let seq = s.sequences.entry(project.owner).or_insert(0);
            *seq += 1;
            project.number = *seq;
            let mut ids = Vec::with_capacity(fields.len());
            for mut f in fields {
                f.id = s.id();
                f.project_id = project.id;
                ids.push(f.id);
                s.fields.push(f);
            }
            view.visible_fields = view.visible_fields.iter().filter_map(|i| ids.get(*i as usize).copied()).collect();
            view.id = s.id();
            view.project_id = project.id;
            view.number = 1;
            view.position = 0;
            s.view_numbers.insert(project.id, 1);
            s.views.push(view);
            s.projects.push(project.clone());
            Ok(project)
        }))
    }

    fn project<'a>(&'a self, id: ProjectId) -> impl Future<Output = Result<Option<Project>, ProjectError>> + Send + 'a {
        ready(Ok(self.with(|s| s.projects.iter().find(|p| p.id == id).cloned())))
    }

    fn project_by_number<'a>(
        &'a self,
        owner: OwnerRef,
        number: u64,
    ) -> impl Future<Output = Result<Option<Project>, ProjectError>> + Send + 'a {
        ready(Ok(self.with(|s| s.projects.iter().find(|p| p.owner == owner && p.number == number).cloned())))
    }

    fn projects<'a>(&'a self, owner: OwnerRef) -> impl Future<Output = Result<Vec<Project>, ProjectError>> + Send + 'a {
        ready(Ok(self.with(|s| {
            let mut v: Vec<Project> = s.projects.iter().filter(|p| p.owner == owner).cloned().collect();
            v.sort_by_key(|p| p.number);
            v
        })))
    }

    fn save_project<'a>(&'a self, project: &'a Project) -> impl Future<Output = Result<(), ProjectError>> + Send + 'a {
        ready(self.with(|s| match s.projects.iter_mut().find(|p| p.id == project.id) {
            Some(p) => {
                *p = project.clone();
                Ok(())
            }
            None => Err(ProjectError::NotFound),
        }))
    }

    fn fields<'a>(&'a self, project: ProjectId) -> impl Future<Output = Result<Vec<Field>, ProjectError>> + Send + 'a {
        ready(Ok(self.with(|s| {
            let mut v: Vec<Field> = s.fields.iter().filter(|f| f.project_id == project).cloned().collect();
            v.sort_by_key(|f| (f.position, f.created_at, f.id));
            v
        })))
    }

    fn insert_field<'a>(&'a self, mut field: Field) -> impl Future<Output = Result<Field, ProjectError>> + Send + 'a {
        ready(self.with(|s| {
            let slug = name_slug(&field.name);
            let clash = s.fields.iter().any(|f| {
                f.project_id == field.project_id && (name_slug(&f.name) == slug || f.position == field.position)
            });
            if clash {
                return Err(StorageError::Conflict { table: "memex_project_columns" }.into());
            }
            field.id = s.id();
            s.fields.push(field.clone());
            Ok(field)
        }))
    }

    fn items<'a>(&'a self, project: ProjectId) -> impl Future<Output = Result<Vec<Item>, ProjectError>> + Send + 'a {
        ready(Ok(self.with(|s| {
            let mut v: Vec<Item> = s.items.iter().filter(|i| i.project_id == project).cloned().collect();
            v.sort_by_key(|i| i.position);
            v
        })))
    }

    fn item<'a>(
        &'a self,
        project: ProjectId,
        id: ItemId,
    ) -> impl Future<Output = Result<Option<Item>, ProjectError>> + Send + 'a {
        ready(Ok(self.with(|s| s.items.iter().find(|i| i.project_id == project && i.id == id).cloned())))
    }

    fn insert_item<'a>(&'a self, mut item: Item, limit: usize) -> impl Future<Output = Result<Item, ProjectError>> + Send + 'a {
        ready(self.with(|s| {
            let in_project = || s.items.iter().filter(|i| i.project_id == item.project_id);
            if let Some(key) = item.content.linked_key() {
                if in_project().any(|i| i.content.linked_key() == Some(key)) {
                    return Err(ProjectError::ContentAlreadyExists);
                }
            }
            if in_project().count() >= limit {
                return Err(ProjectError::Invalid(vec![ValidationError::base(format!(
                    "Projects cannot have more than {limit} items. To add more, please delete existing items from a view or the archive."
                ))]));
            }
            item.position = in_project().map(|i| i.position).max().unwrap_or(0) + 1;
            item.id = s.id();
            if let ItemContent::DraftIssue(d) = &mut item.content {
                d.id = s.id();
            }
            s.items.push(item.clone());
            Ok(item)
        }))
    }

    fn save_item<'a>(&'a self, item: &'a Item) -> impl Future<Output = Result<(), ProjectError>> + Send + 'a {
        ready(self.with(|s| match s.items.iter_mut().find(|i| i.id == item.id) {
            Some(i) => {
                *i = item.clone();
                Ok(())
            }
            None => Err(ProjectError::NotFound),
        }))
    }

    fn delete_item<'a>(&'a self, project: ProjectId, id: ItemId) -> impl Future<Output = Result<bool, ProjectError>> + Send + 'a {
        ready(Ok(self.with(|s| {
            let before = s.items.len();
            s.items.retain(|i| !(i.project_id == project && i.id == id));
            s.values.retain(|(p, v)| !(*p == project && v.item_id == id));
            s.items.len() != before
        })))
    }

    fn values<'a>(
        &'a self,
        project: ProjectId,
        items: &'a [ItemId],
    ) -> impl Future<Output = Result<Vec<StoredValue>, ProjectError>> + Send + 'a {
        ready(Ok(self.with(|s| {
            s.values
                .iter()
                .filter(|(p, v)| *p == project && items.contains(&v.item_id))
                .map(|(_, v)| v.clone())
                .collect()
        })))
    }

    fn apply_values<'a>(
        &'a self,
        project: ProjectId,
        item: ItemId,
        updates: Vec<(FieldId, Option<FieldValue>)>,
        creator_id: u64,
        now: i64,
    ) -> impl Future<Output = Result<(), ProjectError>> + Send + 'a {
        ready(self.with(|s| {
            let Some(row) = s.items.iter_mut().find(|i| i.project_id == project && i.id == item) else {
                return Err(ProjectError::NotFound);
            };
            row.updated_at = now;
            for (field_id, value) in updates {
                s.values.retain(|(p, v)| !(*p == project && v.item_id == item && v.field_id == field_id));
                if let Some(value) = value {
                    s.values.push((project, StoredValue { item_id: item, field_id, value, creator_id }));
                }
            }
            Ok(())
        }))
    }

    fn views<'a>(&'a self, project: ProjectId) -> impl Future<Output = Result<Vec<View>, ProjectError>> + Send + 'a {
        ready(Ok(self.with(|s| {
            let mut v: Vec<View> = s.views.iter().filter(|v| v.project_id == project).cloned().collect();
            v.sort_by_key(|v| v.position);
            v
        })))
    }

    fn insert_view<'a>(&'a self, mut view: View) -> impl Future<Output = Result<View, ProjectError>> + Send + 'a {
        ready(self.with(|s| {
            let n = s.view_numbers.entry(view.project_id).or_insert(0);
            *n += 1;
            view.number = *n;
            view.position = s.views.iter().filter(|v| v.project_id == view.project_id).map(|v| v.position).min().unwrap_or(1) - 1;
            view.id = s.id();
            s.views.push(view.clone());
            Ok(view)
        }))
    }

    fn collaborators<'a>(
        &'a self,
        project: ProjectId,
    ) -> impl Future<Output = Result<Vec<Collaborator>, ProjectError>> + Send + 'a {
        ready(Ok(self.with(|s| s.collaborators.iter().filter(|(p, _)| *p == project).map(|(_, c)| *c).collect())))
    }

    fn set_collaborator<'a>(
        &'a self,
        project: ProjectId,
        grant: Collaborator,
    ) -> impl Future<Output = Result<(), ProjectError>> + Send + 'a {
        self.with(|s| {
            s.collaborators.retain(|(p, c)| !(*p == project && c.actor == grant.actor));
            s.collaborators.push((project, grant));
        });
        ready(Ok(()))
    }

    fn remove_collaborator<'a>(
        &'a self,
        project: ProjectId,
        actor: CollaboratorActor,
    ) -> impl Future<Output = Result<bool, ProjectError>> + Send + 'a {
        ready(Ok(self.with(|s| {
            let before = s.collaborators.len();
            s.collaborators.retain(|(p, c)| !(*p == project && c.actor == actor));
            s.collaborators.len() != before
        })))
    }
}
