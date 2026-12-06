//! Oneshot tests for the projects (v2) endpoints.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api_projects::memory::MemContentRow;
use gitvault_api_projects::{routes, Account, ContentInfo, MemProjectsBackend, ProjectsConfig};
use gitvault_authz::OrgRole;
use gitvault_core::auth::{CredentialGrant, CredentialKind, Principal, RepoFacts};
use gitvault_projects::service;
use gitvault_projects::{
    Collaborator, CollaboratorActor, ContentType, NewProject, OrgWideRole, OwnerKind, OwnerRef, Project, ProjectRole,
    ProjectStore,
};

type Backend = MemProjectsBackend;

#[derive(Debug)]
struct NoRepos;
impl CredentialGrant for NoRepos {
    fn kind(&self) -> CredentialKind {
        CredentialKind::PersonalAccessToken
    }
    fn permits(&self, _: gitvault_core::auth::Action, _: &RepoFacts) -> bool {
        false
    }
}

struct World {
    b: Arc<Backend>,
    /// octo's private project #1, public #2.
    private: Project,
    public: Project,
    /// acme's project #1.
    org: Project,
}

async fn world() -> World {
    let b = Arc::new(Backend::new(ProjectsConfig {
        api_base: "https://api.example.com".into(),
        docs_base: "https://docs.example.com".into(),
        web_base: "https://example.com".into(),
        avatars_base: "https://avatars.example.com".into(),
    }));
    for (id, login, kind) in [
        (1, "octo", OwnerKind::User),
        (2, "reader", OwnerKind::User),
        (3, "stranger", OwnerKind::User),
        (4, "member", OwnerKind::User),
        (10, "acme", OwnerKind::Organization),
    ] {
        b.accounts.insert(Account { id, login: login.into(), kind });
    }
    b.tokens.insert("owner", 1);
    b.tokens.insert("reader", 2);
    b.tokens.insert("stranger", 3);
    b.tokens.insert("member", 4);
    b.tokens.insert_principal("pat", Principal::with_grant(1, Arc::new(NoRepos)));
    b.membership.set_org_role(4, 10, OrgRole::Member);
    b.membership.set_org_role(1, 10, OrgRole::Owner);

    let new = |t: &str, public| NewProject { title: Some(t.into()), public, ..Default::default() };
    let private = service::create_project(&b.store, OwnerRef::user(1), 1, new("Roadmap", false), 1_000).await.unwrap();
    let public = service::create_project(&b.store, OwnerRef::user(1), 1, new("Public", true), 1_000).await.unwrap();
    let mut org = service::create_project(&b.store, OwnerRef::org(10), 1, new("Org board", false), 1_000).await.unwrap();
    org.org_wide_role = OrgWideRole::Read;
    b.store.save_project(&org).await.unwrap();
    service::grant_role(&b.store, &private, Collaborator { actor: CollaboratorActor::User(2), role: ProjectRole::Read })
        .await
        .unwrap();

    b.content.insert(MemContentRow {
        info: ContentInfo {
            content_type: ContentType::Issue,
            id: 500,
            repository_id: 7,
            title: "Fix the <bug>".into(),
            body: serde_json::value::to_raw_value(&json!({"id": 500, "title": "Fix the <bug>"})).unwrap(),
        },
        owner: "octo".into(),
        repo: "app".into(),
        number: 3,
        readers: None,
        special: HashMap::from([("assignees", json!([{"login": "octo"}]))]),
    });
    b.content.insert(MemContentRow {
        info: ContentInfo {
            content_type: ContentType::Issue,
            id: 501,
            repository_id: 8,
            title: "Secret".into(),
            body: serde_json::value::to_raw_value(&json!({"id": 501})).unwrap(),
        },
        owner: "octo".into(),
        repo: "secret".into(),
        number: 1,
        readers: Some(vec![1]),
        special: HashMap::new(),
    });
    World { b, private, public, org }
}

struct Res {
    status: StatusCode,
    link: Option<String>,
    body: Value,
    raw: String,
}

async fn call(w: &World, method: &str, uri: &str, token: Option<&str>, body: Option<Value>) -> Res {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let req = req.body(body.map_or(Body::empty(), |b| Body::from(b.to_string()))).unwrap();
    let res = routes::<Backend>().with_state(w.b.clone()).oneshot(req).await.unwrap();
    let status = res.status();
    let link = res.headers().get("link").map(|v| v.to_str().unwrap().to_owned());
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() };
    Res { status, link, body, raw: String::from_utf8_lossy(&bytes).into_owned() }
}

fn err(status: u16, message: &str) -> Value {
    json!({"message": message, "documentation_url": "https://docs.example.com/rest", "status": status.to_string()})
}

/// A JSON tree that keeps object key order (`serde_json::Map` sorts here).
enum Ordered {
    Obj(Vec<(String, Ordered)>),
    Arr(Vec<Ordered>),
    Other,
}

impl<'de> serde::Deserialize<'de> for Ordered {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Ordered;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("json")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut m: A) -> Result<Ordered, A::Error> {
                let mut out = Vec::new();
                while let Some((k, v)) = m.next_entry::<String, Ordered>()? {
                    out.push((k, v));
                }
                Ok(Ordered::Obj(out))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut s: A) -> Result<Ordered, A::Error> {
                let mut out = Vec::new();
                while let Some(v) = s.next_element::<Ordered>()? {
                    out.push(v);
                }
                Ok(Ordered::Arr(out))
            }
            fn visit_bool<E>(self, _: bool) -> Result<Ordered, E> {
                Ok(Ordered::Other)
            }
            fn visit_i64<E>(self, _: i64) -> Result<Ordered, E> {
                Ok(Ordered::Other)
            }
            fn visit_u64<E>(self, _: u64) -> Result<Ordered, E> {
                Ok(Ordered::Other)
            }
            fn visit_f64<E>(self, _: f64) -> Result<Ordered, E> {
                Ok(Ordered::Other)
            }
            fn visit_str<E>(self, _: &str) -> Result<Ordered, E> {
                Ok(Ordered::Other)
            }
            fn visit_unit<E>(self) -> Result<Ordered, E> {
                Ok(Ordered::Other)
            }
        }
        d.deserialize_any(V)
    }
}

/// Keys, in document order, of the object at `path` (keys or indexes).
fn keys(raw: &str, path: &[&str]) -> Vec<String> {
    let mut cur: Ordered = serde_json::from_str(raw).unwrap();
    for p in path {
        cur = match cur {
            Ordered::Obj(v) => v.into_iter().find(|(k, _)| k == p).unwrap().1,
            Ordered::Arr(v) => v.into_iter().nth(p.parse().unwrap()).unwrap(),
            Ordered::Other => panic!("not a container"),
        };
    }
    match cur {
        Ordered::Obj(v) => v.into_iter().map(|(k, _)| k).collect(),
        _ => panic!("not an object"),
    }
}

#[tokio::test]
async fn get_project_body_and_access() {
    let w = world().await;
    let r = call(&w, "GET", "/user/1/projectsV2/1", Some("owner"), None).await;
    assert_eq!(r.status, 200);
    assert_eq!(
        keys(&r.raw, &[]),
        [
            "id", "node_id", "owner", "creator", "title", "description", "public", "closed_at", "created_at",
            "updated_at", "number", "short_description", "deleted_at", "deleted_by", "state",
            "latest_status_update", "is_template"
        ]
    );
    assert_eq!(r.body["title"], "Roadmap");
    assert_eq!(r.body["state"], "open");
    assert_eq!(r.body["owner"]["login"], "octo");
    assert_eq!(r.body["created_at"], "1970-01-01T00:16:40Z");
    assert!(r.body["node_id"].as_str().unwrap().starts_with("PVT_"));

    assert_eq!(call(&w, "GET", "/user/1/projectsV2/1", Some("reader"), None).await.status, 200);
    let hidden = call(&w, "GET", "/user/1/projectsV2/1", Some("stranger"), None).await;
    assert_eq!((hidden.status, hidden.body), (StatusCode::NOT_FOUND, err(404, "Not Found")));
    assert_eq!(call(&w, "GET", "/user/1/projectsV2/1", None, None).await.status, 404);
    assert_eq!(call(&w, "GET", "/user/1/projectsV2/2", None, None).await.status, 200);
    // Wrong owner kind, unknown number, bad credentials.
    assert_eq!(call(&w, "GET", "/organizations/1/projectsV2/1", Some("owner"), None).await.status, 404);
    assert_eq!(call(&w, "GET", "/user/1/projectsV2/99", Some("owner"), None).await.status, 404);
    let bad = call(&w, "GET", "/user/1/projectsV2/1", Some("nope"), None).await;
    assert_eq!((bad.status, bad.body), (StatusCode::UNAUTHORIZED, err(401, "Bad credentials")));
}

#[tokio::test]
async fn list_projects_filters_and_pages() {
    let w = world().await;
    let all = call(&w, "GET", "/user/1/projectsV2", Some("owner"), None).await;
    assert_eq!(all.body.as_array().unwrap().len(), 2);
    let anon = call(&w, "GET", "/user/1/projectsV2", None, None).await;
    assert_eq!(anon.body.as_array().unwrap().iter().map(|p| p["number"].clone()).collect::<Vec<_>>(), [json!(2)]);
    let q = call(&w, "GET", "/user/1/projectsV2?q=road", Some("owner"), None).await;
    assert_eq!(q.body[0]["title"], "Roadmap");

    let p1 = call(&w, "GET", "/user/1/projectsV2?per_page=1", Some("owner"), None).await;
    assert_eq!(p1.body.as_array().unwrap().len(), 1);
    let link = p1.link.unwrap();
    assert!(link.starts_with("<https://api.example.com/user/1/projectsV2?per_page=1&after="), "{link}");
    assert!(link.ends_with("rel=\"next\""));
    let next = link[1..link.find('>').unwrap()].trim_start_matches("https://api.example.com").to_owned();
    let p2 = call(&w, "GET", &next, Some("owner"), None).await;
    assert_eq!(p2.body[0]["number"], 2);
    assert!(p2.link.unwrap().contains("rel=\"prev\""));

    let both = call(&w, "GET", "/user/1/projectsV2?after=a&before=b", Some("owner"), None).await;
    assert_eq!(both.body, err(400, "Please do not provide both 'before' and 'after' parameters."));
}

#[tokio::test]
async fn org_projects_roles_and_credentials() {
    let w = world().await;
    let _ = &w.org;
    assert_eq!(call(&w, "GET", "/organizations/10/projectsV2/1", Some("member"), None).await.status, 200);
    assert_eq!(call(&w, "GET", "/organizations/10/projectsV2/1", Some("stranger"), None).await.status, 404);
    // A member with the read base role cannot write: 403.
    let w403 = call(&w, "POST", "/organizations/10/projectsV2/1/drafts", Some("member"), Some(json!({"title": "x"}))).await;
    assert_eq!((w403.status, w403.body), (StatusCode::FORBIDDEN, err(403, "Forbidden")));
    // The org owner administers it.
    assert_eq!(
        call(&w, "POST", "/organizations/10/projectsV2/1/drafts", Some("owner"), Some(json!({"title": "x"}))).await.status,
        201
    );
    // A token without project permissions is narrowed to nothing.
    assert_eq!(call(&w, "GET", "/user/1/projectsV2/1", Some("pat"), None).await.status, 404);
    let list = call(&w, "GET", "/organizations/10/projectsV2", Some("pat"), None).await;
    assert_eq!(list.status, 404);
    // ...but public projects stay readable.
    assert_eq!(call(&w, "GET", "/user/1/projectsV2/2", Some("pat"), None).await.status, 200);
    let pat_write = call(&w, "POST", "/user/1/projectsV2/2/drafts", Some("pat"), Some(json!({"title": "x"}))).await;
    assert_eq!(pat_write.body, err(403, "Resource not accessible by personal access token"));
}

#[tokio::test]
async fn fields_list_get_add() {
    let w = world().await;
    let r = call(&w, "GET", "/user/1/projectsV2/1/fields", Some("owner"), None).await;
    let fields = r.body.as_array().unwrap();
    assert_eq!(fields.len(), 11);
    assert_eq!(keys(&r.raw, &["0"]), ["id", "name", "data_type", "created_at", "updated_at", "node_id", "project_url"]);
    assert_eq!(fields[0]["project_url"], "https://api.example.com/users/octo/projectsV2/1");
    let status = &fields[2];
    assert_eq!(status["data_type"], "single_select");
    assert!(status["node_id"].as_str().unwrap().starts_with("PVTSSF_"));
    assert_eq!(status["options"][0], json!({
        "id": "f75ad846",
        "name": {"raw": "Todo", "html": "Todo"},
        "description": {"raw": "This item hasn't been started", "html": "This item hasn&#39;t been started"},
        "color": "GREEN"
    }));
    let id = status["id"].as_u64().unwrap();
    let one = call(&w, "GET", &format!("/user/1/projectsV2/1/fields/{id}"), Some("reader"), None).await;
    assert_eq!(one.body["name"], "Status");
    assert_eq!(call(&w, "GET", "/user/1/projectsV2/1/fields/99999", Some("owner"), None).await.status, 404);

    let paged = call(&w, "GET", "/user/1/projectsV2/1/fields?per_page=5", Some("owner"), None).await;
    assert_eq!(paged.body.as_array().unwrap().len(), 5);
    assert!(paged.link.unwrap().contains("rel=\"next\""));

    let add = |body| call(&w, "POST", "/user/1/projectsV2/1/fields", Some("owner"), Some(body));
    let created = add(json!({"name": "Points", "data_type": "number"})).await;
    assert_eq!(created.status, 201);
    assert_eq!(created.body["data_type"], "number");
    let iter = add(json!({
        "name": "Sprint", "data_type": "iteration",
        "iteration_configuration": {"start_date": "2023-11-13", "duration": 7,
            "iterations": [{"title": "S1", "start_date": "2023-11-13", "duration": 7}]}
    }))
    .await;
    assert_eq!(iter.status, 201);
    assert_eq!(iter.body["configuration"]["start_day"], 1);
    assert_eq!(iter.body["configuration"]["iterations"][0]["title"], json!({"raw": "S1", "html": "S1"}));
    assert_eq!(iter.body["configuration"]["iterations"][0]["completed"], false);

    assert_eq!(
        add(json!({"name": "Status", "data_type": "text"})).await.body,
        err(422, "Name cannot have a reserved value and Name slug has already been taken")
    );
    assert_eq!(
        add(json!({"name": "Pri", "data_type": "single_select", "single_select_options": []})).await.body,
        err(422, "At least one single select option is required for data_type \"single_select\".")
    );
    assert_eq!(
        add(json!({"name": "Pri", "data_type": "single_select", "single_select_options": [{"name": "P0", "color": "TEAL"}]}))
            .await
            .body,
        err(422, "Settings option color is not included in the list")
    );
    assert_eq!(add(json!({"data_type": "text"})).await.status, 422);
    let r403 = call(&w, "POST", "/user/1/projectsV2/1/fields", Some("reader"), Some(json!({"name": "X", "data_type": "text"}))).await;
    assert_eq!(r403.status, 403);
    let r404 = call(&w, "POST", "/user/1/projectsV2/1/fields", Some("stranger"), Some(json!({"name": "X", "data_type": "text"}))).await;
    assert_eq!(r404.status, 404);
}

async fn field_id(w: &World, name: &str) -> u64 {
    w.b.store.fields(w.private.id).await.unwrap().into_iter().find(|f| f.name == name).unwrap().id
}

#[tokio::test]
async fn items_add_list_update_delete() {
    let w = world().await;
    let _ = &w.public;
    let draft = call(&w, "POST", "/user/1/projectsV2/1/drafts", Some("owner"), Some(json!({"title": "Plan", "body": "b"}))).await;
    assert_eq!(draft.status, 201);
    assert_eq!(
        keys(&draft.raw, &[]),
        ["id", "node_id", "content_type", "content", "creator", "created_at", "updated_at", "archived_at", "project_url", "item_url"]
    );
    assert_eq!(draft.body["content_type"], "DraftIssue");
    assert_eq!(keys(&draft.raw, &["content"]), ["id", "body", "created_at", "updated_at", "node_id", "title", "user"]);
    assert!(draft.body["content"]["node_id"].as_str().unwrap().starts_with("DI_"));
    let draft_id = draft.body["id"].as_u64().unwrap();

    let blank = call(&w, "POST", "/user/1/projectsV2/1/drafts", Some("owner"), Some(json!({"title": " "}))).await;
    assert_eq!(blank.body, err(422, "Draft issue title can't be blank"));

    let issue = call(&w, "POST", "/user/1/projectsV2/1/items", Some("owner"), Some(json!({"type": "Issue", "id": 500}))).await;
    assert_eq!(issue.status, 201);
    assert_eq!(issue.body["content"], json!({"id": 500, "title": "Fix the <bug>"}));
    let issue_id = issue.body["id"].as_u64().unwrap();
    let dup = call(&w, "POST", "/user/1/projectsV2/1/items", Some("owner"), Some(json!({"type": "Issue", "owner": "octo", "repo": "app", "number": 3}))).await;
    assert_eq!(dup.body, err(422, "Content already exists in this project"));
    let bad_type = call(&w, "POST", "/user/1/projectsV2/1/items", Some("owner"), Some(json!({"type": "Discussion", "id": 1}))).await;
    assert_eq!(bad_type.body, err(422, "Invalid content type: Discussion"));
    let missing = call(&w, "POST", "/user/1/projectsV2/1/items", Some("owner"), Some(json!({"type": "Issue", "id": 9}))).await;
    assert_eq!(missing.status, 404);
    // The reader cannot add; the secret issue is invisible to the reader.
    assert_eq!(
        call(&w, "POST", "/user/1/projectsV2/1/items", Some("reader"), Some(json!({"type": "Issue", "id": 501}))).await.status,
        403
    );
    assert_eq!(
        call(&w, "POST", "/user/1/projectsV2/1/items", Some("owner"), Some(json!({"type": "Issue", "id": 501}))).await.status,
        201
    );

    // Update the Status of the draft.
    let status = field_id(&w, "Status").await;
    let title = field_id(&w, "Title").await;
    let up = call(
        &w,
        "PATCH",
        &format!("/user/1/projectsV2/1/items/{draft_id}"),
        Some("owner"),
        Some(json!({"fields": [{"id": status, "value": "47fc9ee4"}, {"id": title, "value": "Plan v2"}]})),
    )
    .await;
    assert_eq!(up.status, 200, "{}", up.body);
    assert_eq!(up.body["fields"][0]["name"], "Title");
    assert_eq!(up.body["fields"][0]["value"], json!({"raw": "Plan v2", "html": "Plan v2"}));
    assert_eq!(up.body["fields"][1]["value"]["name"]["raw"], "In Progress");

    let bad = call(
        &w,
        "PATCH",
        &format!("/user/1/projectsV2/1/items/{draft_id}"),
        Some("owner"),
        Some(json!({"fields": [{"id": status, "value": "nope"}]})),
    )
    .await;
    assert_eq!(bad.status, 400);
    assert_eq!(bad.body["message"], "Invalid field values");
    assert_eq!(
        bad.body["errors"],
        json!({"invalid_field_values": [{"id": status, "value": "nope", "error": "Value is not a valid option for this column"}]})
    );
    let assignees = field_id(&w, "Assignees").await;
    let unsupported = call(
        &w,
        "PATCH",
        &format!("/user/1/projectsV2/1/items/{issue_id}"),
        Some("owner"),
        Some(json!({"fields": [{"id": assignees, "value": "x"}]})),
    )
    .await;
    assert_eq!(
        unsupported.body["errors"],
        json!({"unsupported_ids": [{"id": assignees, "message": "'assignees' fields are currently unsupported"}]})
    );
    // Title of an issue item is not updatable.
    let issue_title = call(
        &w,
        "PATCH",
        &format!("/user/1/projectsV2/1/items/{issue_id}"),
        Some("owner"),
        Some(json!({"fields": [{"id": title, "value": "x"}]})),
    )
    .await;
    assert_eq!(issue_title.status, 400);

    // List with fields; the reader sees the secret issue redacted.
    let list = call(
        &w,
        "GET",
        &format!("/user/1/projectsV2/1/items?fields={title},{status},{assignees}"),
        Some("reader"),
        None,
    )
    .await;
    let items = list.body.as_array().unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(
        keys(&list.raw, &["0"]),
        ["id", "node_id", "project_url", "content", "content_type", "creator", "created_at", "updated_at", "archived_at", "item_url", "fields"]
    );
    assert_eq!(items[1]["fields"][0]["value"], json!({"raw": "Fix the <bug>", "html": "Fix the &lt;bug&gt;"}));
    // Fields come back in position order: Title, Assignees, Status.
    assert_eq!(items[1]["fields"][1]["value"], json!([{"login": "octo"}]));
    assert_eq!(items[2]["content_type"], "RedactedItem");
    assert_eq!(items[2]["content"], Value::Null);
    let secret_id = items[2]["id"].as_u64().unwrap();
    assert_eq!(call(&w, "GET", &format!("/user/1/projectsV2/1/items/{secret_id}"), Some("reader"), None).await.status, 404);
    let default_fields = call(&w, "GET", &format!("/user/1/projectsV2/1/items/{draft_id}"), Some("owner"), None).await;
    assert_eq!(default_fields.body["fields"].as_array().unwrap().len(), 1);

    let paged = call(&w, "GET", "/user/1/projectsV2/1/items?per_page=2", Some("owner"), None).await;
    assert_eq!(paged.body.as_array().unwrap().len(), 2);
    assert!(paged.link.unwrap().contains("rel=\"next\""));
    let filtered = call(&w, "GET", "/user/1/projectsV2/1/items?q=is:draft", Some("owner"), None).await;
    assert_eq!(filtered.body.as_array().unwrap().len(), 1);

    // Field id validation.
    let ids = call(&w, "GET", "/user/1/projectsV2/1/items?fields=abc", Some("owner"), None).await;
    assert_eq!(ids.status, 400);
    assert_eq!(ids.body["errors"], json!({"invalid_ids": ["abc"]}));
    let unknown = call(&w, "GET", "/user/1/projectsV2/1/items?fields=99999", Some("owner"), None).await;
    assert_eq!(unknown.body["errors"], json!({"invalid_ids": [{"id": 99999, "message": "Field cannot be found"}]}));

    // Delete.
    let del = call(&w, "DELETE", &format!("/user/1/projectsV2/1/items/{draft_id}"), Some("owner"), None).await;
    assert_eq!(del.status, 204);
    assert_eq!(call(&w, "DELETE", &format!("/user/1/projectsV2/1/items/{draft_id}"), Some("owner"), None).await.status, 404);
    assert_eq!(call(&w, "DELETE", &format!("/user/1/projectsV2/1/items/{issue_id}"), Some("reader"), None).await.status, 403);
}

#[tokio::test]
async fn views_create_and_items() {
    let w = world().await;
    call(&w, "POST", "/user/1/projectsV2/1/drafts", Some("owner"), Some(json!({"title": "A"}))).await;
    call(&w, "POST", "/user/1/projectsV2/1/items", Some("owner"), Some(json!({"type": "Issue", "id": 500}))).await;
    let status = field_id(&w, "Status").await;
    let v = call(
        &w,
        "POST",
        "/user/1/projectsV2/1/views",
        Some("owner"),
        Some(json!({"name": "Drafts", "layout": "board", "filter": "is:draft", "visible_fields": [status], "sort_by": [[status, "asc"]]})),
    )
    .await;
    assert_eq!(v.status, 201, "{}", v.body);
    assert_eq!(
        keys(&v.raw, &[]),
        ["id", "number", "name", "layout", "node_id", "project_url", "html_url", "creator", "created_at", "updated_at", "filter", "visible_fields", "sort_by", "group_by", "vertical_group_by"]
    );
    assert_eq!(v.body["number"], 2);
    assert_eq!(v.body["layout"], "board");
    assert_eq!(v.body["html_url"], "https://example.com/users/octo/projects/1/views/2");
    assert_eq!(v.body["visible_fields"].as_array().unwrap().len(), 2, "title is prepended");
    assert_eq!(v.body["sort_by"], json!([[status, "asc"]]));

    let items = call(&w, "GET", "/user/1/projectsV2/1/views/2/items", Some("owner"), None).await;
    assert_eq!(items.body.as_array().unwrap().len(), 1);
    assert_eq!(call(&w, "GET", "/user/1/projectsV2/1/views/9/items", Some("owner"), None).await.status, 404);

    let bad_layout = call(&w, "POST", "/user/1/projectsV2/1/views", Some("owner"), Some(json!({"name": "X", "layout": "list"}))).await;
    assert_eq!(bad_layout.body, err(422, "Invalid layout: list. Must be one of: table, board, roadmap"));
    let bad_sort = call(&w, "POST", "/user/1/projectsV2/1/views", Some("owner"), Some(json!({"name": "X", "layout": "table", "sort_by": [[status, "up"]]}))).await;
    assert_eq!(bad_sort.body, err(422, "sort_by must be a list of [field_id, \"asc\" | \"desc\"]"));

    service::set_closed(&w.b.store, &w.private, true, 2_000).await.unwrap();
    let closed = call(&w, "POST", "/user/1/projectsV2/1/views", Some("owner"), Some(json!({"name": "X", "layout": "table"}))).await;
    assert_eq!(closed.body, err(422, "Cannot create view for closed project"));
    let got = call(&w, "GET", "/user/1/projectsV2/1", Some("owner"), None).await;
    assert_eq!(got.body["state"], "closed");
}
