//! Label endpoints (`app/api/labels.rb`).

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::{Map, Value};

use gitvault_api::shared::request::Authed;
use gitvault_issues::label::normalize_text;
use gitvault_issues::permissions::{can, can_delete_label_or_milestone, can_manage_labels};
use gitvault_issues::{IssueAction, IssueStore, Label, LabelSpec, LABEL_LIMIT};

use crate::access::{deny_write, ensure_writable, find_issue, parse_number, read_ctx, Ctx};
use crate::body::{empty, label_body, ok, Page, Renderer};
use crate::error::{api_error, domain, internal, invalid_request, msg, not_found, opt_string, parse_object, parse_value, ErrorEntry, Failure, Result};
use crate::issues::run;
use crate::IssuesBackend;

/// Finds labels by name, creating the missing ones (`labels_for`,
/// labels.rb:62-127). `null` or an empty list is no labels.
pub(crate) async fn labels_for<B: IssuesBackend>(b: &B, ctx: &Ctx, data: &Value) -> Result<Vec<Label>> {
    // Array(data)
    let items: Vec<&Value> = match data {
        Value::Null => return Ok(vec![]),
        Value::Array(a) => a.iter().filter(|v| !v.is_null()).collect(),
        v => vec![v],
    };
    if items.is_empty() {
        return Ok(vec![]);
    }
    let names: Vec<Option<String>> = items
        .iter()
        .map(|v| match v {
            Value::Object(o) => o.get("name").and_then(Value::as_str).map(str::to_owned),
            Value::String(s) => Some(s.clone()),
            _ => None,
        })
        .collect();
    if names.iter().any(|n| n.as_deref().is_none_or(|s| s.trim().is_empty())) {
        return Err(Failure::Errors {
            status: 422,
            message: None,
            errors: vec![ErrorEntry::Api { message: None, value: None, resource: "Label", field: "name", code: "missing_field" }],
        });
    }
    let mut out: Vec<Label> = Vec::new();
    for name in names.into_iter().flatten() {
        out.push(find_or_create(b, ctx, &name, None, None).await?);
    }
    Ok(out)
}

async fn find_or_create<B: IssuesBackend>(
    b: &B,
    ctx: &Ctx,
    name: &str,
    color: Option<&str>,
    description: Option<&str>,
) -> Result<Label> {
    let store = b.issues();
    if let Some(l) = store.label_by_name(ctx.repo.id, name).await.map_err(internal)? {
        return Ok(l);
    }
    if let Some(l) = store.label_by_name(ctx.repo.id, &normalize_text(name)).await.map_err(internal)? {
        return Ok(l);
    }
    store
        .create_label(ctx.repo.id, LabelSpec::new(name, color, description))
        .await
        .map_err(|_| api_error("Label", "name", "invalid", Some(Value::String(name.to_owned()))))
}

/// The label name in a splat (`params[:splat].shift`).
fn splat_name(s: &str) -> &str {
    s.trim_start_matches('/')
}

// ------------------------------------------------------------- repository labels

/// issues/list-labels-for-repo: `GET /repositories/:repository_id/labels` (labels.rb:164-180).
pub async fn list<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let ctx = read_ctx(&*b, &auth, &headers, &id).await?;
        let labels = b.issues().list_labels(ctx.repo.id).await.map_err(internal)?;
        let page = Page::new(&q, labels.len());
        let out: Vec<_> = page.slice(&labels).iter().map(|l| label_body(&cfg.api_base, &ctx.repo, l)).collect();
        Ok(page.respond(&out, format!("{}/repositories/{}/labels", cfg.api_base, id), raw.as_deref()))
    })
    .await
}

fn label_input(data: &Map<String, Value>) -> Result<(Option<String>, Option<String>, Option<String>)> {
    Ok((opt_string(data, "name")?, opt_string(data, "color")?, opt_string(data, "description")?))
}

/// issues/create-label: `POST /repositories/:repository_id/labels` (labels.rb:183-212).
pub async fn create<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let ctx = read_ctx(&*b, &auth, &headers, &id).await?;
        // control_access :create_repo_label, no forbid: 404.
        if ctx.actor().is_none() || !can_manage_labels(ctx.role) {
            return Err(not_found());
        }
        ensure_writable(&ctx.repo)?;
        let data = parse_object(&body)?;
        let (name, color, description) = label_input(&data)?;
        let Some(name) = name else { return Err(invalid_request("\"name\" wasn't supplied.")) };
        let label = b
            .issues()
            .create_label(ctx.repo.id, LabelSpec::new(name, color.as_deref(), description.as_deref()))
            .await
            .map_err(|e| domain("Label", e))?;
        Ok(ok(StatusCode::CREATED, &label_body(&cfg.api_base, &ctx.repo, &label)))
    })
    .await
}

/// issues/get-label: `GET /repositories/:repository_id/labels/*` (labels.rb:216-230).
pub async fn get_one<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path((id, name)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let ctx = read_ctx(&*b, &auth, &headers, &id).await?;
        let label = b.issues().label_by_name(ctx.repo.id, splat_name(&name)).await.map_err(internal)?.ok_or_else(not_found)?;
        Ok(ok(StatusCode::OK, &label_body(&cfg.api_base, &ctx.repo, &label)))
    })
    .await
}

/// issues/update-label: `PATCH|POST /repositories/:repository_id/labels/*`
/// (labels.rb:234-277). `new_name` is accepted for `name`; archiving is not ported.
pub async fn update<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path((id, name)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let ctx = read_ctx(&*b, &auth, &headers, &id).await?;
        if ctx.actor().is_none() || !can_manage_labels(ctx.role) {
            return Err(not_found());
        }
        ensure_writable(&ctx.repo)?;
        let store = b.issues();
        let label = store.label_by_name(ctx.repo.id, splat_name(&name)).await.map_err(internal)?.ok_or_else(not_found)?;
        let data = parse_object(&body)?;
        let (new, color, description) = label_input(&data)?;
        let new = match new {
            Some(n) => Some(n),
            None => opt_string(&data, "new_name")?,
        };
        let spec = LabelSpec {
            name: new.unwrap_or(label.name.clone()),
            color: Some(color.unwrap_or(label.color.clone())),
            description: if data.contains_key("description") { description } else { label.description.clone() },
        };
        let updated = store.update_label(label.id, spec).await.map_err(|e| domain("Label", e))?;
        Ok(ok(StatusCode::OK, &label_body(&cfg.api_base, &ctx.repo, &updated)))
    })
    .await
}

/// issues/delete-label: `DELETE /repositories/:repository_id/labels/*` (labels.rb:280-302).
pub async fn delete<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path((id, name)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let ctx = read_ctx(&*b, &auth, &headers, &id).await?;
        if ctx.actor().is_none() || !can_delete_label_or_milestone(ctx.role) {
            return Err(not_found());
        }
        ensure_writable(&ctx.repo)?;
        let store = b.issues();
        let label = store.label_by_name(ctx.repo.id, splat_name(&name)).await.map_err(internal)?.ok_or_else(not_found)?;
        store.delete_label(label.id).await.map_err(internal)?;
        Ok(empty(StatusCode::NO_CONTENT))
    })
    .await
}

// ------------------------------------------------------------- issue labels

/// issues/list-labels-on-issue: `GET /repositories/:repository_id/issues/:issue_number/labels`
/// (labels.rb:330-375).
pub async fn list_for_issue<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let ctx = read_ctx(&*b, &auth, &headers, &id).await?;
        let issue = find_issue(&*b, &ctx, &number).await?;
        let r = Renderer::load(&*b, &ctx.repo, &ctx.principal).await?;
        let labels = r.issue_labels(&issue);
        let page = Page::new(&q, labels.len());
        let out: Vec<_> = page.slice(&labels).iter().map(|l| label_body(&cfg.api_base, &ctx.repo, l)).collect();
        Ok(page.respond(&out, format!("{}/repositories/{}/issues/{}/labels", cfg.api_base, id, number), raw.as_deref()))
    })
    .await
}

/// `label_attributes_from_input` (labels.rb:140-156): a list of names or
/// `{name, color, description}` objects, bare or under `labels`.
fn label_attributes(data: &Value) -> Result<Vec<Map<String, Value>>> {
    let list = match data {
        Value::Array(a) => a,
        Value::Object(o) => match o.get("labels") {
            Some(Value::Array(a)) => a,
            _ => return Err(invalid_request("\"labels\" wasn't supplied.")),
        },
        _ => return Err(invalid_request("Request body must be an array or an object.")),
    };
    list.iter()
        .map(|v| match v {
            Value::Object(o) => Ok(o.clone()),
            Value::String(s) => Ok(Map::from_iter([("name".to_owned(), Value::String(s.clone()))])),
            _ => Err(invalid_request("Each label must be a string or an object.")),
        })
        .collect()
}

async fn resolve_attributes<B: IssuesBackend>(b: &B, ctx: &Ctx, attrs: &[Map<String, Value>]) -> Result<Vec<Label>> {
    let mut out = Vec::new();
    for a in attrs {
        let name = opt_string(a, "name")?.unwrap_or_default();
        if normalize_text(&name).is_empty() {
            return Err(api_error("Label", "name", "invalid", Some(Value::String("<empty_label>".into()))));
        }
        let color = opt_string(a, "color")?;
        let description = opt_string(a, "description")?;
        out.push(find_or_create(b, ctx, &name, color.as_deref(), description.as_deref()).await?);
    }
    Ok(out)
}

/// Shared steps of the issue label writes: read, issue, the `challenge`/`forbid`
/// control_access for `action`, writable.
async fn issue_write<B: IssuesBackend>(
    b: &B,
    auth: &Authed,
    headers: &HeaderMap,
    id: &str,
    number: &str,
    action: IssueAction,
) -> Result<(Ctx, gitvault_issues::Issue)> {
    let ctx = read_ctx(b, auth, headers, id).await?;
    let issue = find_issue(b, &ctx, number).await?;
    if !ctx.access().is_some_and(|a| can(&a, action, &issue)) {
        return Err(deny_write(b, &ctx));
    }
    ensure_writable(&ctx.repo)?;
    Ok((ctx, issue))
}

async fn labels_response<B: IssuesBackend>(b: &B, ctx: &Ctx, issue: &gitvault_issues::Issue) -> Result<Response> {
    let r = Renderer::load(b, &ctx.repo, &ctx.principal).await?;
    let out: Vec<_> = r.issue_labels(issue).iter().map(|l| label_body(&b.config().api_base, &ctx.repo, l)).collect();
    Ok(ok(StatusCode::OK, &out))
}

/// issues/add-labels: `POST /repositories/:repository_id/issues/:issue_number/labels`
/// (labels.rb:400-470).
pub async fn add_to_issue<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let (ctx, mut issue) = issue_write(&*b, &auth, &headers, &id, &number, IssueAction::AddLabel).await?;
        let attrs = label_attributes(&parse_value(&body)?)?;
        for a in &attrs {
            if let Some(Value::String(n)) = a.get("name") {
                if normalize_text(n).is_empty() {
                    return Err(api_error("Label", "name", "invalid", Some(Value::String("<empty_label>".into()))));
                }
            }
        }
        if issue.labels.len() + attrs.len() > LABEL_LIMIT {
            return Err(Failure::Errors {
                status: 422,
                message: Some(format!("Validation Failed. Issues cannot have more than {LABEL_LIMIT} labels")),
                errors: vec![ErrorEntry::Api {
                    message: None,
                    value: Some(Value::Array(attrs.into_iter().map(Value::Object).collect())),
                    resource: "Label",
                    field: "labels",
                    code: "invalid",
                }],
            });
        }
        let labels = resolve_attributes(&*b, &ctx, &attrs).await?;
        let mut ids = issue.labels.clone();
        ids.extend(labels.iter().map(|l| l.id));
        issue.set_labels(ids).map_err(|e| domain("Label", e))?;
        b.issues().save_issue(&issue).await.map_err(|e| domain("Label", e))?;
        labels_response(&*b, &ctx, &issue).await
    })
    .await
}

/// issues/set-labels: `PUT /repositories/:repository_id/issues/:issue_number/labels`
/// (labels.rb:556-605).
pub async fn set_for_issue<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let (ctx, mut issue) = issue_write(&*b, &auth, &headers, &id, &number, IssueAction::AddLabel).await?;
        let attrs = label_attributes(&parse_value(&body)?)?;
        let labels = resolve_attributes(&*b, &ctx, &attrs).await?;
        issue.set_labels(labels.iter().map(|l| l.id).collect()).map_err(|e| domain("Label", e))?;
        b.issues().save_issue(&issue).await.map_err(|e| domain("Label", e))?;
        labels_response(&*b, &ctx, &issue).await
    })
    .await
}

/// issues/remove-all-labels: `DELETE /repositories/:repository_id/issues/:issue_number/labels`
/// (labels.rb:622-668).
pub async fn clear_issue<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let (_ctx, mut issue) = issue_write(&*b, &auth, &headers, &id, &number, IssueAction::RemoveLabel).await?;
        issue.labels.clear();
        b.issues().save_issue(&issue).await.map_err(|e| domain("Label", e))?;
        Ok(empty(StatusCode::NO_CONTENT))
    })
    .await
}

/// issues/remove-label: `DELETE /repositories/:repository_id/issues/:issue_number/labels/*`
/// (labels.rb:490-537).
pub async fn remove_from_issue<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path((id, number, name)): Path<(String, String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let (ctx, mut issue) = issue_write(&*b, &auth, &headers, &id, &number, IssueAction::RemoveLabel).await?;
        let r = Renderer::load(&*b, &ctx.repo, &ctx.principal).await?;
        let lower = splat_name(&name).to_lowercase();
        let Some(label) = r.issue_labels(&issue).into_iter().find(|l| l.lowercase_name() == lower) else {
            return Err(msg(404, "Label does not exist"));
        };
        issue.labels.retain(|l| *l != label.id);
        b.issues().save_issue(&issue).await.map_err(|e| domain("Label", e))?;
        labels_response(&*b, &ctx, &issue).await
    })
    .await
}

/// issues/list-labels-for-milestone: `GET /repositories/:repository_id/milestones/:milestone_number/labels`
/// (labels.rb:671-680).
pub async fn list_for_milestone<B: IssuesBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    run(&cfg, async {
        let ctx = read_ctx(&*b, &auth, &headers, &id).await?;
        let n = parse_number(&number)?;
        let store = b.issues();
        let m = store.milestone(ctx.repo.id, n).await.map_err(internal)?.ok_or_else(not_found)?;
        let issues = store.list_issues(ctx.repo.id).await.map_err(internal)?;
        let mut ids: Vec<_> = issues.iter().filter(|i| i.milestone == Some(m.id)).flat_map(|i| i.labels.clone()).collect();
        ids.sort();
        ids.dedup();
        let labels: Vec<Label> =
            store.list_labels(ctx.repo.id).await.map_err(internal)?.into_iter().filter(|l| ids.contains(&l.id)).collect();
        let page = Page::new(&q, labels.len());
        let out: Vec<_> = page.slice(&labels).iter().map(|l| label_body(&cfg.api_base, &ctx.repo, l)).collect();
        Ok(page.respond(&out, format!("{}/repositories/{}/milestones/{}/labels", cfg.api_base, id, number), raw.as_deref()))
    })
    .await
}
