//! Use-case tests over the in-memory store.

use gitvault_authz::{MemAbilityStore, OrgRole};
use gitvault_core::auth::Principal;

use crate::field::{DataType, NewField};
use crate::model::{CollaboratorActor, ItemContent, NewProject, OwnerRef, ProjectRole, ITEM_LIMIT};
use crate::permissions::DenyNarrowedCredentials;
use crate::service::{self, ValueUpdate};
use crate::store::ProjectStore;
use crate::value::{FieldValue, InputValue};
use crate::view::{Layout, NewView};
use crate::{Collaborator, MemProjects, ProjectError};

fn new_project(title: &str) -> NewProject {
    NewProject { title: Some(title.into()), ..Default::default() }
}

#[tokio::test]
async fn create_project_numbers_and_defaults() {
    let s = MemProjects::new();
    let p1 = service::create_project(&s, OwnerRef::org(7), 1, new_project("A"), 10).await.unwrap();
    let p2 = service::create_project(&s, OwnerRef::org(7), 1, new_project("B"), 10).await.unwrap();
    let u1 = service::create_project(&s, OwnerRef::user(1), 1, new_project("C"), 10).await.unwrap();
    assert_eq!((p1.number, p2.number, u1.number), (1, 2, 1));
    let fields = s.fields(p1.id).await.unwrap();
    assert_eq!(fields.len(), 14);
    let views = s.views(p1.id).await.unwrap();
    assert_eq!(views[0].name, "View 1");
    assert_eq!(views[0].visible_fields, fields[..3].iter().map(|f| f.id).collect::<Vec<_>>());

    let err = service::create_project(&s, OwnerRef::org(7), 1, new_project(" "), 10).await.unwrap_err();
    assert_eq!(crate::to_sentence(err.validation()), "Title can't be blank");
}

#[tokio::test]
async fn items_unique_content_and_drafts() {
    let s = MemProjects::new();
    let p = service::create_project(&s, OwnerRef::org(7), 1, new_project("A"), 0).await.unwrap();
    let i1 = service::add_item(&s, &p, ItemContent::Issue { id: 5 }, 1, 1).await.unwrap();
    assert_eq!(
        service::add_item(&s, &p, ItemContent::Issue { id: 5 }, 1, 1).await.unwrap_err(),
        ProjectError::ContentAlreadyExists
    );
    let d = service::add_draft(&s, &p, "Draft".into(), None, 1, 2).await.unwrap();
    assert!(d.position > i1.position);
    let err = service::add_draft(&s, &p, "".into(), None, 1, 2).await.unwrap_err();
    assert_eq!(crate::to_sentence(err.validation()), "Draft issue title can't be blank");
    service::delete_item(&s, &p, &i1).await.unwrap();
    assert_eq!(service::delete_item(&s, &p, &i1).await.unwrap_err(), ProjectError::NotFound);
    assert_eq!(s.items(p.id).await.unwrap().len(), 1);
}

#[tokio::test]
async fn item_limit() {
    let s = MemProjects::new();
    let p = service::create_project(&s, OwnerRef::org(7), 1, new_project("A"), 0).await.unwrap();
    let item = crate::Item {
        id: 0,
        project_id: p.id,
        content: ItemContent::Issue { id: 1 },
        creator_id: 1,
        position: 0,
        archived_at: None,
        created_at: 0,
        updated_at: 0,
    };
    s.insert_item(item.clone(), 1).await.unwrap();
    let mut second = item;
    second.content = ItemContent::Issue { id: 2 };
    let err = s.insert_item(second, 1).await.unwrap_err();
    assert_eq!(
        crate::to_sentence(err.validation()),
        "Projects cannot have more than 1 items. To add more, please delete existing items from a view or the archive."
    );
    assert_eq!(ITEM_LIMIT, 50_000);
}

#[tokio::test]
async fn values_round_trip() {
    let s = MemProjects::new();
    let p = service::create_project(&s, OwnerRef::user(1), 1, new_project("A"), 0).await.unwrap();
    let f = service::add_field(
        &s,
        &p,
        &NewField { name: "Points".into(), data_type: DataType::Number, options: None, iteration: None },
        0,
        0,
    )
    .await
    .unwrap();
    let item = service::add_draft(&s, &p, "D".into(), None, 1, 0).await.unwrap();
    let ups = service::validate_updates(&[(f.clone(), InputValue::Number(3.0))]).unwrap();
    service::apply_updates(&s, &p, &item, ups, 1, 9).await.unwrap();
    let vals = s.values(p.id, &[item.id]).await.unwrap();
    assert_eq!(vals[0].value, FieldValue::Number(3.0));
    assert_eq!(s.item(p.id, item.id).await.unwrap().unwrap().updated_at, 9);

    let bad = service::validate_updates(&[(f.clone(), InputValue::Number(1e10))]).unwrap_err();
    assert_eq!(bad[0].error, "Value must be less than or equal to 2147483647");

    service::apply_updates(&s, &p, &item, vec![ValueUpdate::Set(f.id, None)], 1, 9).await.unwrap();
    assert!(s.values(p.id, &[item.id]).await.unwrap().is_empty());

    let err = service::apply_updates(&s, &p, &item, vec![ValueUpdate::DraftTitle("".into())], 1, 9).await.unwrap_err();
    assert_eq!(crate::to_sentence(err.validation()), "Draft issue title can't be blank");
}

#[tokio::test]
async fn views_and_closing() {
    let s = MemProjects::new();
    let p = service::create_project(&s, OwnerRef::org(7), 1, new_project("A"), 0).await.unwrap();
    let nv = NewView {
        name: "Board".into(),
        layout: Layout::Board,
        filter: Some("is:open".into()),
        visible_fields: vec![],
        sort_by: vec![],
        group_by: vec![],
        vertical_group_by: vec![],
    };
    let v = service::create_view(&s, &p, nv.clone(), 1, 0).await.unwrap();
    assert_eq!(v.number, 2);
    assert_eq!(v.visible_fields.len(), 3);
    assert_eq!(s.views(p.id).await.unwrap()[0].id, v.id);
    let closed = service::set_closed(&s, &p, true, 5).await.unwrap();
    assert_eq!(closed.state(), "closed");
    assert_eq!(service::create_view(&s, &closed, nv, 1, 0).await.unwrap_err(), ProjectError::ProjectClosed);
    let reopened = service::set_closed(&s, &closed, false, 6).await.unwrap();
    assert_eq!(reopened.closed_at, None);
}

#[tokio::test]
async fn permissions_through_membership() {
    let s = MemProjects::new();
    let m = MemAbilityStore::default();
    m.set_org_role(2, 7, OrgRole::Member);
    let p = service::create_project(&s, OwnerRef::org(7), 1, new_project("A"), 0).await.unwrap();
    let pol = DenyNarrowedCredentials;
    let member = Principal::actor(2);
    assert!(!service::can(&s, &m, &pol, &member, &p, ProjectRole::Read).await.unwrap());
    service::grant_role(&s, &p, Collaborator { actor: CollaboratorActor::User(2), role: ProjectRole::Write })
        .await
        .unwrap();
    assert!(service::can(&s, &m, &pol, &member, &p, ProjectRole::Write).await.unwrap());
    assert!(!service::can(&s, &m, &pol, &member, &p, ProjectRole::Admin).await.unwrap());
    assert!(service::revoke_role(&s, &p, CollaboratorActor::User(2)).await.unwrap());
    assert!(!service::can(&s, &m, &pol, &member, &p, ProjectRole::Read).await.unwrap());
}
