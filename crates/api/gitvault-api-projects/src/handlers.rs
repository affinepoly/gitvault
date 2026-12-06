//! Handlers for `app/api/projects_v2.rb`. `ORG` selects the organization
//! route (`/organizations/{id}`) or the user route (`/user/{id}`).

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde::Serialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};

use gitvault_api::platform::pagination::{cgi_escape, DEFAULT_PER_PAGE, MAX_PER_PAGE};
use gitvault_api::response::json_response;
use gitvault_api::shared::request::{principal, Authed};
use gitvault_core::auth::Principal;
use gitvault_core::StorageError;
use gitvault_projects::field::{IterationConfigInput, IterationInput, OptionInput};
use gitvault_projects::permissions::may_list;
use gitvault_projects::query::{paginate, CursorArgs, Page, ProjectQuery};
use gitvault_projects::service::{self, InvalidValue};
use gitvault_projects::{
    to_sentence, ContentType, DataType, Field, FieldValue, InputValue, Item, ItemContent, Layout, NewField, NewView,
    OwnerKind, OwnerRef, Project, ProjectError, ProjectRole, ProjectStore, SortDirection, StoredValue,
};
use gitvault_projects::model::COLUMN_LIMIT;

use crate::body::{self, ItemBody, ItemFieldBody, RawHtml, SimpleItemBody};
use crate::{Account, AccountDirectory, ContentDirectory, ContentInfo, PError, ProjectsBackend};

type R<T> = Result<T, PError>;
type Params = HashMap<String, String>;

/// `Api::ProjectsV2::Helpers::CONTENT_ALREADY_EXISTS` and friends (helpers.rb:9-17).
const CONTENT_ALREADY_EXISTS: &str = "Content already exists in this project";
const FIELD_VALIDATION_ERROR_MESSAGE: &str = "Field validation errors";

async fn respond<B: ProjectsBackend>(b: &B, fut: impl Future<Output = R<Response>>) -> Response {
    match fut.await {
        Ok(r) => r,
        Err(e) => e.render(b.config()),
    }
}

fn ok<T: Serialize>(status: StatusCode, body: &T) -> Response {
    json_response(status, body)
}

fn store_err(e: ProjectError) -> PError {
    match e {
        ProjectError::Invalid(v) => PError::new(422, to_sentence(&v)),
        ProjectError::NotFound => PError::not_found(),
        ProjectError::ContentAlreadyExists => PError::new(422, CONTENT_ALREADY_EXISTS),
        ProjectError::ItemArchived => PError::new(422, "This item is archived and cannot be updated"),
        ProjectError::ProjectClosed => PError::new(422, "Cannot create view for closed project"),
        ProjectError::Storage(StorageError::Deadlock | StorageError::Unavailable) => {
            PError::new(503, "This project is temporarily unavailable. Please try again.")
        }
        ProjectError::Storage(StorageError::Conflict { .. }) => PError::status(409),
        ProjectError::Storage(StorageError::Other(_)) => PError::status(500),
    }
}

// ---- request steps ------------------------------------------------------

struct Ctx {
    principal: Principal,
    owner: Account,
    project: Project,
}

fn owner_kind(org: bool) -> OwnerKind {
    if org {
        OwnerKind::Organization
    } else {
        OwnerKind::User
    }
}

fn who<B: ProjectsBackend>(b: &B, authed: &Authed, headers: &HeaderMap) -> R<Principal> {
    principal(authed, b.authn(), headers).map_err(PError::from)
}

/// `find_user!` / `find_org!`.
fn find_owner<B: ProjectsBackend>(b: &B, org: bool, id: &str) -> R<Account> {
    id.parse::<u64>()
        .ok()
        .and_then(|id| b.accounts().by_id(id))
        .filter(|a| a.kind == owner_kind(org))
        .ok_or_else(PError::not_found)
}

/// `find_project!`: active (not deleted) projects of the owner by number.
async fn find_project<B: ProjectsBackend>(b: &B, owner: &Account, number: &str) -> R<Project> {
    let Ok(n) = number.parse::<u64>() else { return Err(PError::not_found()) };
    let owner = OwnerRef { kind: owner.kind, id: owner.id };
    b.store()
        .project_by_number(owner, n)
        .await
        .map_err(store_err)?
        .filter(|p| !p.deleted())
        .ok_or_else(PError::not_found)
}

async fn can<B: ProjectsBackend>(b: &B, p: &Principal, project: &Project, need: ProjectRole) -> R<bool> {
    service::can(b.store(), b.membership(), b.policy(), p, project, need).await.map_err(store_err)
}

/// The 403 a reader gets on a write. Credentials use the legacy messages
/// for a missing grant.
fn forbidden(p: &Principal) -> PError {
    match (p, p.grant()) {
        (_, Some(g)) => PError::new(403, g.kind().forbidden_message()),
        _ => PError::new(403, "Forbidden"),
    }
}

/// `control_access :project_v2_read`: hidden as 404.
async fn require_read<B: ProjectsBackend>(b: &B, c: &Ctx) -> R<()> {
    if can(b, &c.principal, &c.project, ProjectRole::Read).await? {
        Ok(())
    } else {
        Err(PError::not_found())
    }
}

/// `control_access :project_v2_write, forbid: access_allowed?(:project_v2_read)`:
/// 403 for readers, 404 otherwise.
async fn require_write<B: ProjectsBackend>(b: &B, c: &Ctx) -> R<()> {
    if can(b, &c.principal, &c.project, ProjectRole::Write).await? {
        return Ok(());
    }
    if can(b, &c.principal, &c.project, ProjectRole::Read).await? {
        Err(forbidden(&c.principal))
    } else {
        Err(PError::not_found())
    }
}

async fn context<B: ProjectsBackend>(
    b: &B,
    org: bool,
    path: &Params,
    authed: &Authed,
    headers: &HeaderMap,
) -> R<Ctx> {
    let principal = who(b, authed, headers)?;
    let owner = find_owner(b, org, path.get("owner_id").map_or("", String::as_str))?;
    let project = find_project(b, &owner, path.get("number").map_or("", String::as_str)).await?;
    Ok(Ctx { principal, owner, project })
}

fn today(b: &impl ProjectsBackend) -> i64 {
    b.now().div_euclid(86_400)
}

// ---- query parameters ---------------------------------------------------

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                let hex = |c: u8| (c as char).to_digit(16);
                match (hex(b[i + 1]), hex(b[i + 2])) {
                    (Some(h), Some(l)) => {
                        out.push((h * 16 + l) as u8);
                        i += 2;
                    }
                    _ => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn query_pairs(raw: Option<&str>) -> Vec<(String, String)> {
    raw.unwrap_or("")
        .split('&')
        .filter(|s| !s.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (percent_decode(k), percent_decode(v))
        })
        .collect()
}

/// Rack: the last value of a plain key wins.
fn param<'a>(pairs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    pairs.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

struct ListParams {
    query: String,
    per_page: usize,
    cursor: CursorArgs,
    field_ids: Vec<String>,
}

fn encode_cursor(key: u64) -> String {
    STANDARD.encode(format!("cursor:v1:{key}"))
}

fn decode_cursor(s: &str) -> R<u64> {
    STANDARD
        .decode(s)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .and_then(|s| s.strip_prefix("cursor:v1:").and_then(|n| n.parse().ok()))
        .ok_or_else(|| PError::status(400))
}

/// Ruby `String#to_i`.
fn ruby_to_i(s: &str) -> i64 {
    let t = s.trim_start();
    let (neg, digits) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let n: String = digits.chars().take_while(char::is_ascii_digit).collect();
    let v = n.parse::<i64>().unwrap_or(if n.is_empty() { 0 } else { i64::MAX });
    if neg {
        -v
    } else {
        v
    }
}

/// `parse_params!` (helpers.rb:627).
fn parse_params(pairs: &[(String, String)], max_per_page: usize) -> R<ListParams> {
    let has = |k: &str| pairs.iter().any(|(pk, _)| pk == k);
    if has("after") && has("before") {
        return Err(PError::new(400, "Please do not provide both 'before' and 'after' parameters."));
    }
    let query = param(pairs, "q").unwrap_or("").to_owned();
    let after = param(pairs, "after").filter(|s| !s.is_empty());
    let before = param(pairs, "before").filter(|s| !s.is_empty());
    let per_page = match param(pairs, "per_page").filter(|s| !s.trim().is_empty()) {
        Some(s) => ruby_to_i(s).max(0) as usize,
        None => DEFAULT_PER_PAGE as usize,
    }
    .min(max_per_page);
    let cursor = match (before, after) {
        (Some(b), _) => CursorArgs::Last { n: per_page, before: decode_cursor(b)? },
        (None, Some(a)) => CursorArgs::First { n: per_page, after: Some(decode_cursor(a)?) },
        (None, None) => CursorArgs::First { n: per_page, after: None },
    };
    // `fields[]=1&fields[]=2`, `fields=1,2`, or both.
    let mut field_ids: Vec<String> = Vec::new();
    let plain = param(pairs, "fields");
    let arrays = pairs.iter().filter(|(k, _)| k == "fields[]").map(|(_, v)| v.as_str());
    let sources: Vec<&str> = if pairs.iter().any(|(k, _)| k == "fields[]") { arrays.collect() } else { plain.into_iter().collect() };
    for s in sources {
        field_ids.extend(s.split(',').filter(|x| !x.is_empty()).map(str::to_owned));
    }
    if field_ids.len() > COLUMN_LIMIT {
        return Err(PError::new(422, format!("Cannot specify more than {COLUMN_LIMIT} field IDs.")));
    }
    Ok(ListParams { query, per_page, cursor, field_ids })
}

/// `@links.add_current(...)`: the current URL with the request's query,
/// `values` merged in (a `None` removes the key).
fn link(b: &impl ProjectsBackend, uri: &Uri, pairs: &[(String, String)], values: &[(&str, Option<String>)], rel: &str) -> String {
    let mut params: Vec<(String, String)> = Vec::new();
    for (k, v) in pairs {
        match params.iter_mut().find(|(ek, _)| ek == k) {
            Some(e) => e.1 = v.clone(),
            None => params.push((k.clone(), v.clone())),
        }
    }
    for (k, v) in values {
        match v {
            Some(v) => match params.iter_mut().find(|(ek, _)| ek == k) {
                Some(e) => e.1 = v.clone(),
                None => params.push(((*k).to_owned(), v.clone())),
            },
            None => params.retain(|(ek, _)| ek != k),
        }
    }
    let q: Vec<String> = params.iter().map(|(k, v)| format!("{}={}", cgi_escape(k), cgi_escape(v))).collect();
    format!("<{}{}?{}>; rel=\"{rel}\"", b.config().api_base, uri.path(), q.join("&"))
}

fn with_page_links<T>(
    b: &impl ProjectsBackend,
    mut res: Response,
    uri: &Uri,
    pairs: &[(String, String)],
    page: &Page<T>,
    per_page: usize,
    key: impl Fn(&T) -> u64,
) -> Response {
    let mut links = Vec::new();
    let pp = Some(per_page.to_string());
    if page.has_previous {
        if let Some(first) = page.items.first() {
            links.push(link(b, uri, pairs, &[("before", Some(encode_cursor(key(first)))), ("per_page", pp.clone()), ("after", None)], "prev"));
        }
    }
    if page.has_next {
        if let Some(last) = page.items.last() {
            links.push(link(b, uri, pairs, &[("after", Some(encode_cursor(key(last)))), ("per_page", pp), ("before", None)], "next"));
        }
    }
    if !links.is_empty() {
        if let Ok(v) = HeaderValue::from_str(&links.join(", ")) {
            res.headers_mut().insert(header::LINK, v);
        }
    }
    res
}

/// `receive_with_openapi` for a JSON object body.
fn parse_body(body: &[u8]) -> R<serde_json::Map<String, Value>> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Err(PError::new(400, "Body should be a JSON object"));
    }
    match serde_json::from_slice::<Value>(body) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(_) => Err(PError::new(400, "Body should be a JSON object")),
        Err(_) => Err(PError::new(400, "Problems parsing JSON")),
    }
}

/// The OpenAPI request validation message for a missing property.
fn missing(prop: &str) -> PError {
    PError::new(422, format!("Invalid request.\n\n\"{prop}\" wasn't supplied."))
}

fn invalid_prop(prop: &str, detail: &str) -> PError {
    PError::new(422, format!("Invalid request.\n\nInvalid property /{prop}: {detail}"))
}

fn str_prop<'a>(m: &'a serde_json::Map<String, Value>, k: &str) -> R<Option<&'a str>> {
    match m.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(invalid_prop(k, "is not of type `string`.")),
    }
}

fn u64_list(m: &serde_json::Map<String, Value>, k: &str) -> R<Option<Vec<u64>>> {
    match m.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| v.as_u64().ok_or_else(|| invalid_prop(k, "is not of type `integer`.")))
            .collect::<R<Vec<u64>>>()
            .map(Some),
        Some(_) => Err(invalid_prop(k, "is not of type `array`.")),
    }
}

// ---- fields -------------------------------------------------------------

/// `serializable_field_scope`: fields the REST API can show, by position.
async fn serializable_fields<B: ProjectsBackend>(b: &B, project: &Project) -> R<Vec<Field>> {
    let fields = b.store().fields(project.id).await.map_err(store_err)?;
    Ok(fields.into_iter().filter(|f| f.data_type.rest_api_serializable()).collect())
}

fn field_errors(errors: Value) -> PError {
    PError::new(400, FIELD_VALIDATION_ERROR_MESSAGE).with_errors(errors)
}

/// `ensure_valid_field_ids!`: ids must be positive integers (`to_i`).
fn ensure_valid_field_ids(ids: &[String]) -> R<Vec<u64>> {
    let mut seen: Vec<&String> = Vec::new();
    let mut valid = Vec::new();
    let mut invalid = Vec::new();
    for id in ids {
        if seen.contains(&id) {
            continue;
        }
        seen.push(id);
        match ruby_to_i(id) {
            n if n > 0 => valid.push(n as u64),
            _ => invalid.push(Value::String(id.clone())),
        }
    }
    if !invalid.is_empty() {
        return Err(field_errors(json!({ "invalid_ids": invalid })));
    }
    Ok(valid)
}

/// `ensure_valid_fields!`: every id must name a field of the project the
/// REST API can serialize. Returned in position order.
async fn ensure_valid_fields<B: ProjectsBackend>(b: &B, project: &Project, ids: &[u64]) -> R<Vec<Field>> {
    let all = b.store().fields(project.id).await.map_err(store_err)?;
    let found: Vec<Field> = all.into_iter().filter(|f| ids.contains(&f.id)).collect();
    let mut errors = serde_json::Map::new();
    let missing: Vec<Value> = ids
        .iter()
        .filter(|id| !found.iter().any(|f| f.id == **id))
        .map(|id| json!({ "id": id, "message": "Field cannot be found" }))
        .collect();
    if !missing.is_empty() {
        errors.insert("invalid_ids".into(), Value::Array(missing));
    }
    let unsupported: Vec<Value> =
        found.iter().filter(|f| !f.data_type.rest_api_serializable()).map(|f| Value::from(f.id)).collect();
    if !unsupported.is_empty() {
        errors.insert("unsupported_ids".into(), Value::Array(unsupported));
    }
    if !errors.is_empty() {
        return Err(field_errors(Value::Object(errors)));
    }
    Ok(found)
}

/// `find_default_field!`: the Title field.
async fn title_field<B: ProjectsBackend>(b: &B, project: &Project) -> R<Field> {
    b.store()
        .fields(project.id)
        .await
        .map_err(store_err)?
        .into_iter()
        .find(|f| f.data_type == DataType::Title)
        .ok_or_else(|| PError::new(500, "Error fetching project fields"))
}

/// `find_fields!`: the requested fields, or the Title field.
async fn find_fields<B: ProjectsBackend>(b: &B, project: &Project, ids: &[String]) -> R<Vec<Field>> {
    if ids.is_empty() {
        return Ok(vec![title_field(b, project).await?]);
    }
    let ids = ensure_valid_field_ids(ids)?;
    ensure_valid_fields(b, project, &ids).await
}

// ---- items --------------------------------------------------------------

/// An item with what rendering it needs.
struct Loaded {
    item: Item,
    /// `None` for drafts.
    content: Option<ContentInfo>,
    redacted: bool,
}

async fn load_items<B: ProjectsBackend>(b: &B, p: &Principal, items: Vec<Item>) -> Vec<Loaded> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let (content, redacted) = match item.content.linked_key() {
            None => (None, false),
            Some((ty, id)) => match b.content().find(ty, id).await {
                Some(c) => {
                    let readable = b.content().readable(p, &c).await;
                    (Some(c), !readable)
                }
                None => (None, true),
            },
        };
        out.push(Loaded { item, content, redacted });
    }
    out
}

fn to<T: Serialize>(v: T) -> Option<Box<RawValue>> {
    Some(body::raw(&v))
}

async fn field_value<B: ProjectsBackend>(
    b: &B,
    f: &Field,
    l: &Loaded,
    values: &[StoredValue],
    today: i64,
) -> Option<Box<RawValue>> {
    if l.redacted {
        return None;
    }
    match f.data_type {
        DataType::Title => match (&l.item.content, &l.content) {
            (ItemContent::DraftIssue(d), _) => to(RawHtml::new(&d.title)),
            (_, Some(c)) => to(RawHtml::new(&c.title)),
            _ => None,
        },
        dt if dt.is_special() => match &l.content {
            Some(c) => b.content().special_value(c, dt).await,
            None => None,
        },
        _ => {
            let v = values.iter().find(|v| v.item_id == l.item.id && v.field_id == f.id)?;
            match &v.value {
                FieldValue::Text(s) => to(RawHtml::new(s)),
                FieldValue::Number(n) => to(body::number_value(*n)),
                FieldValue::Date(s) => to(s),
                FieldValue::SingleSelect(id) => f.option(id).and_then(|o| to(body::option(o))),
                FieldValue::Iteration(id) => f.iteration(id).and_then(|i| to(body::iteration(i, today))),
            }
        }
    }
}

fn content_type_str(l: &Loaded) -> &'static str {
    if l.redacted {
        "RedactedItem"
    } else {
        l.item.content.content_type().as_str()
    }
}

fn item_content<B: ProjectsBackend>(b: &B, c: &Ctx, l: &Loaded, creator: Option<&Account>) -> Option<Box<RawValue>> {
    if l.redacted {
        return None;
    }
    match &l.content {
        Some(info) => Some(info.body.clone()),
        None => body::draft_content(b.config(), &c.project, &l.item, creator),
    }
}

async fn render_items<B: ProjectsBackend>(b: &B, c: &Ctx, loaded: &[Loaded], fields: &[Field]) -> R<Vec<ItemBody>> {
    let ids: Vec<u64> = loaded.iter().map(|l| l.item.id).collect();
    let values = b.store().values(c.project.id, &ids).await.map_err(store_err)?;
    let cfg = b.config();
    let base = body::project_api_url(cfg, &c.owner, c.project.number);
    let today = today(b);
    let now = b.now();
    let mut out = Vec::with_capacity(loaded.len());
    for l in loaded {
        let creator = if l.redacted { None } else { b.accounts().by_id(l.item.creator_id) };
        let mut fbodies = Vec::with_capacity(fields.len());
        for f in fields {
            fbodies.push(ItemFieldBody {
                id: f.id,
                name: f.name.clone(),
                data_type: f.data_type.as_str(),
                value: field_value(b, f, l, &values, today).await,
            });
        }
        // `redact!` resets the timestamps to now.
        let (created, updated) = if l.redacted { (now, now) } else { (l.item.created_at, l.item.updated_at) };
        out.push(ItemBody {
            id: l.item.id,
            node_id: body::item_gid(&c.project, l.item.id),
            project_url: base.clone(),
            content: item_content(b, c, l, creator.as_ref()),
            content_type: content_type_str(l),
            creator: creator.as_ref().map(|a| body::user(cfg, a)),
            created_at: body::time(Some(created)),
            updated_at: body::time(Some(updated)),
            archived_at: body::time(l.item.archived_at),
            item_url: format!("{base}/items/{}", l.item.id),
            fields: fbodies,
        });
    }
    Ok(out)
}

fn simple_item<B: ProjectsBackend>(b: &B, c: &Ctx, l: &Loaded) -> SimpleItemBody {
    let cfg = b.config();
    let base = body::project_api_url(cfg, &c.owner, c.project.number);
    let creator = b.accounts().by_id(l.item.creator_id);
    SimpleItemBody {
        id: l.item.id,
        node_id: body::item_gid(&c.project, l.item.id),
        content_type: l.item.content.content_type().as_str(),
        content: item_content(b, c, l, creator.as_ref()),
        creator: creator.as_ref().map(|a| body::user(cfg, a)),
        created_at: body::time(Some(l.item.created_at)),
        updated_at: body::time(Some(l.item.updated_at)),
        archived_at: body::time(l.item.archived_at),
        project_url: base.clone(),
        item_url: format!("{base}/items/{}", l.item.id),
    }
}

/// The subset of the item filter language this port understands:
/// `is:issue`, `is:pr`, `is:draft`, `is:archived`, and free text matched
/// against the title. Legacy runs the full `MemexProjectItemQuery` on
/// Elasticsearch; other qualifiers are refused rather than ignored.
struct ItemFilter {
    types: Vec<ContentType>,
    archived: bool,
    terms: Vec<String>,
}

fn parse_item_filter(q: &str) -> R<ItemFilter> {
    let mut f = ItemFilter { types: vec![], archived: false, terms: vec![] };
    for tok in q.split_whitespace() {
        match tok.to_ascii_lowercase().as_str() {
            "is:issue" => f.types.push(ContentType::Issue),
            "is:pr" => f.types.push(ContentType::PullRequest),
            "is:draft" => f.types.push(ContentType::DraftIssue),
            "is:archived" => f.archived = true,
            t if t.contains(':') => {
                return Err(PError::new(422, format!("Filter qualifier `{tok}` is not supported")));
            }
            t => f.terms.push(t.to_owned()),
        }
    }
    Ok(f)
}

fn title_of(l: &Loaded) -> String {
    match (&l.item.content, &l.content) {
        (ItemContent::DraftIssue(d), _) => d.title.to_lowercase(),
        (_, Some(c)) => c.title.to_lowercase(),
        _ => String::new(),
    }
}

/// `MemexProjectItemQuery` + `MemexProjectItemRedactor` for a list.
async fn query_items<B: ProjectsBackend>(b: &B, c: &Ctx, q: &str, cursor: CursorArgs) -> R<Page<Loaded>> {
    let filter = parse_item_filter(q)?;
    let items = b.store().items(c.project.id).await.map_err(store_err)?;
    let items: Vec<Item> = items
        .into_iter()
        .filter(|i| i.archived_at.is_some() == filter.archived)
        .filter(|i| filter.types.is_empty() || filter.types.contains(&i.content.content_type()))
        .collect();
    let mut loaded = load_items(b, &c.principal, items).await;
    if !filter.terms.is_empty() {
        loaded.retain(|l| !l.redacted && filter.terms.iter().all(|t| title_of(l).contains(t.as_str())));
    }
    Ok(paginate(loaded, |l| l.item.position, cursor))
}

async fn find_item<B: ProjectsBackend>(b: &B, c: &Ctx, path: &Params) -> R<Item> {
    let id = path.get("item_id").and_then(|s| s.parse::<u64>().ok()).ok_or_else(PError::not_found)?;
    b.store().item(c.project.id, id).await.map_err(store_err)?.ok_or_else(PError::not_found)
}

// ---- handlers: projects -------------------------------------------------

pub async fn list_projects<B: ProjectsBackend, const ORG: bool>(
    State(b): State<Arc<B>>,
    Path(path): Path<Params>,
    RawQuery(raw): RawQuery,
    uri: Uri,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let pairs = query_pairs(raw.as_deref());
        let params = parse_params(&pairs, MAX_PER_PAGE as usize)?;
        let principal = who(&*b, &authed, &headers)?;
        let owner = find_owner(&*b, ORG, path.get("owner_id").map_or("", String::as_str))?;
        let owner_ref = OwnerRef { kind: owner.kind, id: owner.id };
        if !may_list(&principal, owner_ref, b.policy()) {
            return Err(PError::not_found());
        }
        let query = ProjectQuery::parse(&params.query);
        let mut visible = Vec::new();
        for p in b.store().projects(owner_ref).await.map_err(store_err)? {
            if !p.deleted() && query.matches(&p) && can(&*b, &principal, &p, ProjectRole::Read).await? {
                visible.push(p);
            }
        }
        let page = paginate(visible, |p| p.number, params.cursor);
        let cfg = b.config();
        let bodies: Vec<_> = page
            .items
            .iter()
            .map(|p| {
                let creator = b.accounts().by_id(p.creator_id);
                let deleted_by = p.deleted_by.and_then(|id| b.accounts().by_id(id));
                body::project(cfg, p, Some(&owner), creator.as_ref(), deleted_by.as_ref())
            })
            .collect();
        let res = ok(StatusCode::OK, &bodies);
        Ok(with_page_links(&*b, res, &uri, &pairs, &page, params.per_page, |p| p.number))
    })
    .await
}

pub async fn get_project<B: ProjectsBackend, const ORG: bool>(
    State(b): State<Arc<B>>,
    Path(path): Path<Params>,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let c = context(&*b, ORG, &path, &authed, &headers).await?;
        require_read(&*b, &c).await?;
        let creator = b.accounts().by_id(c.project.creator_id);
        let deleted_by = c.project.deleted_by.and_then(|id| b.accounts().by_id(id));
        let body = body::project(b.config(), &c.project, Some(&c.owner), creator.as_ref(), deleted_by.as_ref());
        Ok(ok(StatusCode::OK, &body))
    })
    .await
}

// ---- handlers: fields ---------------------------------------------------

pub async fn list_fields<B: ProjectsBackend, const ORG: bool>(
    State(b): State<Arc<B>>,
    Path(path): Path<Params>,
    RawQuery(raw): RawQuery,
    uri: Uri,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let pairs = query_pairs(raw.as_deref());
        let params = parse_params(&pairs, MAX_PER_PAGE as usize)?;
        let c = context(&*b, ORG, &path, &authed, &headers).await?;
        require_read(&*b, &c).await?;
        let fields = serializable_fields(&*b, &c.project).await?;
        let page = paginate(fields, |f| f.position, params.cursor);
        let today = today(&*b);
        let bodies: Vec<_> =
            page.items.iter().map(|f| body::field(b.config(), &c.project, &c.owner, f, today)).collect();
        let res = ok(StatusCode::OK, &bodies);
        Ok(with_page_links(&*b, res, &uri, &pairs, &page, params.per_page, |f| f.position))
    })
    .await
}

pub async fn get_field<B: ProjectsBackend, const ORG: bool>(
    State(b): State<Arc<B>>,
    Path(path): Path<Params>,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let c = context(&*b, ORG, &path, &authed, &headers).await?;
        require_read(&*b, &c).await?;
        let id = path.get("field_id").and_then(|s| s.parse::<u64>().ok()).ok_or_else(PError::not_found)?;
        let field = serializable_fields(&*b, &c.project)
            .await?
            .into_iter()
            .find(|f| f.id == id)
            .ok_or_else(PError::not_found)?;
        Ok(ok(StatusCode::OK, &body::field(b.config(), &c.project, &c.owner, &field, today(&*b))))
    })
    .await
}

/// `add_user_defined_field!` / `add_org_field!` (helpers.rb:466-560).
pub async fn add_field<B: ProjectsBackend, const ORG: bool>(
    State(b): State<Arc<B>>,
    Path(path): Path<Params>,
    authed: Authed,
    headers: HeaderMap,
    raw_body: Bytes,
) -> Response {
    respond(&*b, async {
        let c = context(&*b, ORG, &path, &authed, &headers).await?;
        require_write(&*b, &c).await?;
        let m = parse_body(&raw_body)?;
        if ORG && m.get("issue_field_id").is_some_and(|v| !v.is_null()) {
            // Issue fields are not ported, so the feature is off for every project.
            return Err(PError::new(
                422,
                "Issue fields feature is not enabled. Please provide both name and data_type to create a user-defined field instead.",
            ));
        }
        let name = str_prop(&m, "name")?.ok_or_else(|| missing("name"))?;
        let dt_s = str_prop(&m, "data_type")?.ok_or_else(|| missing("data_type"))?;
        let data_type = DataType::parse_user_creatable(dt_s)
            .ok_or_else(|| invalid_prop("data_type", &format!("`{dt_s}` is not a possible value.")))?;
        let mut spec = NewField { name: name.to_owned(), data_type, options: None, iteration: None };
        if data_type == DataType::SingleSelect {
            let opts = match m.get("single_select_options") {
                Some(Value::Array(a)) => a.clone(),
                _ => vec![],
            };
            if opts.is_empty() {
                return Err(PError::new(
                    422,
                    "At least one single select option is required for data_type \"single_select\".",
                ));
            }
            let text = |o: &Value, k: &str| o.get(k).and_then(Value::as_str).map(str::to_owned);
            spec.options = Some(
                opts.iter()
                    .map(|o| OptionInput { name: text(o, "name"), color: text(o, "color"), description: text(o, "description") })
                    .collect(),
            );
        }
        if data_type == DataType::Iteration {
            if let Some(cfg) = m.get("iteration_configuration").filter(|v| v.as_object().is_some_and(|o| !o.is_empty())) {
                let start_date = cfg.get("start_date").and_then(Value::as_str).unwrap_or("");
                if gitvault_projects::validation::date::parse_ymd(start_date).is_none() {
                    return Err(invalid_prop("iteration_configuration/start_date", "is not a valid date."));
                }
                let iterations = cfg
                    .get("iterations")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .map(|i| IterationInput {
                                title: i.get("title").and_then(Value::as_str).map(str::to_owned),
                                start_date: i.get("start_date").and_then(Value::as_str).map(str::to_owned),
                                duration: i.get("duration").and_then(Value::as_i64),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                spec.iteration = Some(IterationConfigInput {
                    start_date: start_date.to_owned(),
                    duration: cfg.get("duration").and_then(Value::as_i64),
                    iterations,
                });
            }
        }
        let field = service::add_field(b.store(), &c.project, &spec, today(&*b), b.now()).await.map_err(store_err)?;
        Ok(ok(StatusCode::CREATED, &body::field(b.config(), &c.project, &c.owner, &field, today(&*b))))
    })
    .await
}

// ---- handlers: items ----------------------------------------------------

pub async fn list_items<B: ProjectsBackend, const ORG: bool>(
    State(b): State<Arc<B>>,
    Path(path): Path<Params>,
    RawQuery(raw): RawQuery,
    uri: Uri,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let pairs = query_pairs(raw.as_deref());
        let params = parse_params(&pairs, MAX_PER_PAGE as usize)?;
        let c = context(&*b, ORG, &path, &authed, &headers).await?;
        require_read(&*b, &c).await?;
        let fields = find_fields(&*b, &c.project, &params.field_ids).await?;
        let page = query_items(&*b, &c, &params.query, params.cursor).await?;
        let bodies = render_items(&*b, &c, &page.items, &fields).await?;
        let res = ok(StatusCode::OK, &bodies);
        Ok(with_page_links(&*b, res, &uri, &pairs, &page, params.per_page, |l| l.item.position))
    })
    .await
}

pub async fn list_view_items<B: ProjectsBackend, const ORG: bool>(
    State(b): State<Arc<B>>,
    Path(path): Path<Params>,
    RawQuery(raw): RawQuery,
    uri: Uri,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let pairs = query_pairs(raw.as_deref());
        let params = parse_params(&pairs, MAX_PER_PAGE as usize)?;
        let c = context(&*b, ORG, &path, &authed, &headers).await?;
        require_read(&*b, &c).await?;
        let number = path.get("view_number").and_then(|s| s.parse::<u64>().ok()).ok_or_else(PError::not_found)?;
        let view = b
            .store()
            .views(c.project.id)
            .await
            .map_err(store_err)?
            .into_iter()
            .find(|v| v.number == number)
            .ok_or_else(PError::not_found)?;
        let fields = find_fields(&*b, &c.project, &params.field_ids).await?;
        // Only the view's saved filter (projects_v2.rb:525).
        let page = query_items(&*b, &c, view.filter.as_deref().unwrap_or(""), params.cursor).await?;
        let bodies = render_items(&*b, &c, &page.items, &fields).await?;
        let res = ok(StatusCode::OK, &bodies);
        Ok(with_page_links(&*b, res, &uri, &pairs, &page, params.per_page, |l| l.item.position))
    })
    .await
}

pub async fn get_item<B: ProjectsBackend, const ORG: bool>(
    State(b): State<Arc<B>>,
    Path(path): Path<Params>,
    RawQuery(raw): RawQuery,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let pairs = query_pairs(raw.as_deref());
        let params = parse_params(&pairs, MAX_PER_PAGE as usize)?;
        let c = context(&*b, ORG, &path, &authed, &headers).await?;
        require_read(&*b, &c).await?;
        let item = find_item(&*b, &c, &path).await?;
        let fields = find_fields(&*b, &c.project, &params.field_ids).await?;
        let loaded = load_items(&*b, &c.principal, vec![item]).await;
        // `ensure_non_redacted_item!`.
        if loaded[0].redacted {
            return Err(PError::not_found());
        }
        let mut bodies = render_items(&*b, &c, &loaded, &fields).await?;
        Ok(ok(StatusCode::OK, &bodies.remove(0)))
    })
    .await
}

/// `find_content_for_project_item` + `ensure_valid_content_for_project_item!`
/// (helpers.rb:411-462).
pub async fn add_item<B: ProjectsBackend, const ORG: bool>(
    State(b): State<Arc<B>>,
    Path(path): Path<Params>,
    authed: Authed,
    headers: HeaderMap,
    raw_body: Bytes,
) -> Response {
    respond(&*b, async {
        let c = context(&*b, ORG, &path, &authed, &headers).await?;
        require_write(&*b, &c).await?;
        let m = parse_body(&raw_body)?;
        let ty_s = str_prop(&m, "type")?.ok_or_else(|| missing("type"))?;
        let ty = ContentType::parse_linkable(ty_s)
            .ok_or_else(|| PError::new(422, format!("Invalid content type: {ty_s}")))?;
        let content = if let Some(id) = m.get("id").filter(|v| !v.is_null()) {
            let id = id.as_u64().ok_or_else(|| invalid_prop("id", "is not of type `integer`."))?;
            b.content().find(ty, id).await
        } else {
            let owner = str_prop(&m, "owner")?.ok_or_else(|| missing("id"))?;
            let repo = str_prop(&m, "repo")?.ok_or_else(|| missing("repo"))?;
            let number = m.get("number").and_then(Value::as_u64).ok_or_else(|| missing("number"))?;
            b.content().find_by_number(ty, owner, repo, number).await
        }
        .ok_or_else(PError::not_found)?;
        let exists = b
            .store()
            .items(c.project.id)
            .await
            .map_err(store_err)?
            .iter()
            .any(|i| i.content.linked_key() == Some((ty, content.id)));
        if exists {
            return Err(PError::new(422, CONTENT_ALREADY_EXISTS));
        }
        if !b.content().readable(&c.principal, &content).await {
            return Err(PError::not_found());
        }
        let linked = match ty {
            ContentType::Issue => ItemContent::Issue { id: content.id },
            _ => ItemContent::PullRequest { id: content.id },
        };
        let actor = c.principal.actor_id().unwrap_or(0);
        let item = service::add_item(b.store(), &c.project, linked, actor, b.now()).await.map_err(store_err)?;
        let l = Loaded { item, content: Some(content), redacted: false };
        Ok(ok(StatusCode::CREATED, &simple_item(&*b, &c, &l)))
    })
    .await
}

pub async fn add_draft<B: ProjectsBackend, const ORG: bool>(
    State(b): State<Arc<B>>,
    Path(path): Path<Params>,
    authed: Authed,
    headers: HeaderMap,
    raw_body: Bytes,
) -> Response {
    respond(&*b, async {
        let c = context(&*b, ORG, &path, &authed, &headers).await?;
        require_write(&*b, &c).await?;
        let m = parse_body(&raw_body)?;
        let title = str_prop(&m, "title")?.ok_or_else(|| missing("title"))?;
        let body_text = str_prop(&m, "body")?.map(str::to_owned);
        let actor = c.principal.actor_id().unwrap_or(0);
        let item = service::add_draft(b.store(), &c.project, title.to_owned(), body_text, actor, b.now())
            .await
            .map_err(store_err)?;
        let l = Loaded { item, content: None, redacted: false };
        Ok(ok(StatusCode::CREATED, &simple_item(&*b, &c, &l)))
    })
    .await
}

/// projects/update-item-for-* (projects_v2.rb:741-830).
pub async fn update_item<B: ProjectsBackend, const ORG: bool>(
    State(b): State<Arc<B>>,
    Path(path): Path<Params>,
    authed: Authed,
    headers: HeaderMap,
    raw_body: Bytes,
) -> Response {
    respond(&*b, async {
        let c = context(&*b, ORG, &path, &authed, &headers).await?;
        require_write(&*b, &c).await?;
        let m = parse_body(&raw_body)?;
        let entries = match m.get("fields") {
            Some(Value::Array(a)) => a.clone(),
            Some(_) => return Err(invalid_prop("fields", "is not of type `array`.")),
            None => return Err(missing("fields")),
        };
        let item = find_item(&*b, &c, &path).await?;
        if item.archived_at.is_some() {
            return Err(PError::new(422, "This item is archived and cannot be updated"));
        }
        // `values_by_field_id = body[:fields].index_by { |field| field["id"] }`: the last entry wins.
        let mut by_id: Vec<(String, Value)> = Vec::new();
        for e in &entries {
            let id = match e.get("id") {
                Some(Value::Number(n)) => n.to_string(),
                Some(Value::String(s)) => s.clone(),
                _ => return Err(missing("fields/id")),
            };
            let v = e.get("value").cloned().unwrap_or(Value::Null);
            match by_id.iter_mut().find(|(k, _)| *k == id) {
                Some(x) => x.1 = v,
                None => by_id.push((id, v)),
            }
        }
        // `find_updateable_fields!`.
        let ids: Vec<String> = by_id.iter().map(|(k, _)| k.clone()).collect();
        let valid = ensure_valid_field_ids(&ids)?;
        let fields = ensure_valid_fields(&*b, &c.project, &valid).await?;
        let is_draft = matches!(item.content, ItemContent::DraftIssue(_));
        let unsupported: Vec<Value> = fields
            .iter()
            .filter(|f| f.data_type.is_special() && !(is_draft && f.data_type == DataType::Title))
            .map(|f| json!({ "id": f.id, "message": format!("'{}' fields are currently unsupported", f.data_type.as_str()) }))
            .collect();
        if !unsupported.is_empty() {
            return Err(field_errors(json!({ "unsupported_ids": unsupported })));
        }
        let loaded = load_items(&*b, &c.principal, vec![item.clone()]).await;
        if loaded[0].redacted {
            return Err(PError::not_found());
        }
        // `build_updates!`.
        let mut inputs = Vec::new();
        for f in &fields {
            let raw = by_id.iter().find(|(k, _)| ruby_to_i(k) as u64 == f.id).map(|(_, v)| v.clone()).unwrap_or(Value::Null);
            let input = match raw {
                Value::Null => InputValue::Null,
                Value::Number(n) => InputValue::Number(n.as_f64().unwrap_or(0.0)),
                Value::String(s) => InputValue::String(s),
                other => InputValue::String(other.to_string()),
            };
            inputs.push((f.clone(), input));
        }
        let updates = match service::validate_updates(&inputs) {
            Ok(u) => u,
            Err(errs) => {
                let list: Vec<InvalidValueBody> = errs
                    .iter()
                    .map(|InvalidValue { field_id, error }| {
                        let value = inputs.iter().find(|(f, _)| f.id == *field_id).map_or(Value::Null, |(f, i)| echo(f, i));
                        InvalidValueBody { id: *field_id, value, error: error.clone() }
                    })
                    .collect();
                return Err(PError::new(400, "Invalid field values").with_errors(json!({ "invalid_field_values": list })));
            }
        };
        let actor = c.principal.actor_id().unwrap_or(0);
        let updated = match service::apply_updates(b.store(), &c.project, &item, updates, actor, b.now()).await {
            Ok(i) => i,
            Err(ProjectError::Invalid(v)) => {
                let msgs: Vec<Value> = v.iter().map(|e| Value::String(e.full_message())).collect();
                return Err(PError::new(422, "Validation failed").with_errors(Value::Array(msgs)));
            }
            Err(e) => return Err(store_err(e)),
        };
        let content = loaded.into_iter().next().and_then(|l| l.content);
        let l = Loaded { item: updated, content, redacted: false };
        let mut bodies = render_items(&*b, &c, std::slice::from_ref(&l), &fields).await?;
        Ok(ok(StatusCode::OK, &bodies.remove(0)))
    })
    .await
}

/// One `invalid_field_values` entry (helpers.rb:160): id, value, error.
#[derive(Serialize)]
struct InvalidValueBody {
    id: u64,
    value: Value,
    error: String,
}

/// The value echoed in an invalid-value error: text is coerced to a string.
fn echo(f: &Field, i: &InputValue) -> Value {
    match i {
        InputValue::Null => Value::Null,
        InputValue::String(s) => Value::String(s.clone()),
        InputValue::Number(n) if matches!(f.data_type, DataType::Text | DataType::Title) => {
            Value::String(gitvault_projects::value::ruby_number_to_s(*n))
        }
        InputValue::Number(n) => serde_json::Number::from_f64(*n).map_or(Value::Null, Value::Number),
    }
}

pub async fn delete_item<B: ProjectsBackend, const ORG: bool>(
    State(b): State<Arc<B>>,
    Path(path): Path<Params>,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let c = context(&*b, ORG, &path, &authed, &headers).await?;
        require_write(&*b, &c).await?;
        let item = find_item(&*b, &c, &path).await?;
        service::delete_item(b.store(), &c.project, &item).await.map_err(store_err)?;
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

// ---- handlers: views ----------------------------------------------------

/// projects/create-view-for-* (projects_v2.rb:1012-1070, helpers.rb:758-873).
pub async fn create_view<B: ProjectsBackend, const ORG: bool>(
    State(b): State<Arc<B>>,
    Path(path): Path<Params>,
    authed: Authed,
    headers: HeaderMap,
    raw_body: Bytes,
) -> Response {
    respond(&*b, async {
        let c = context(&*b, ORG, &path, &authed, &headers).await?;
        require_write(&*b, &c).await?;
        let m = parse_body(&raw_body)?;
        let name = str_prop(&m, "name")?.ok_or_else(|| missing("name"))?.to_owned();
        let layout_s = str_prop(&m, "layout")?.ok_or_else(|| missing("layout"))?.to_owned();
        let filter = str_prop(&m, "filter")?.map(str::to_owned);

        let mut visible = u64_list(&m, "visible_fields")?.unwrap_or_default();
        if layout_s == "roadmap" {
            visible.clear();
        } else if !visible.is_empty() {
            // `ensure_valid_view_create_fields!`: the Title field always comes first.
            let fields = ensure_valid_fields(&*b, &c.project, &visible).await?;
            if !fields.iter().any(|f| f.data_type == DataType::Title) {
                visible.insert(0, title_field(&*b, &c.project).await?.id);
            }
        }
        let mut sort_by = Vec::new();
        if let Some(Value::Array(specs)) = m.get("sort_by").filter(|v| v.as_array().is_some_and(|a| !a.is_empty())) {
            for s in specs {
                let spec = s.as_array().filter(|a| a.len() == 2).and_then(|a| Some((a[0].as_u64()?, SortDirection::parse(a[1].as_str()?)?)));
                match spec {
                    Some(x) => sort_by.push(x),
                    None => return Err(PError::new(422, "sort_by must be a list of [field_id, \"asc\" | \"desc\"]")),
                }
            }
            let ids: Vec<u64> = sort_by.iter().map(|(f, _)| *f).collect();
            ensure_valid_fields(&*b, &c.project, &ids).await?;
        }
        let group_by = u64_list(&m, "group_by")?.unwrap_or_default();
        if !group_by.is_empty() {
            ensure_valid_fields(&*b, &c.project, &group_by).await?;
        }
        let vertical_group_by = u64_list(&m, "vertical_group_by")?.unwrap_or_default();
        if !vertical_group_by.is_empty() {
            ensure_valid_fields(&*b, &c.project, &vertical_group_by).await?;
        }
        if c.project.closed() {
            return Err(PError::new(422, "Cannot create view for closed project"));
        }
        let layout = Layout::parse_creatable(&layout_s).ok_or_else(|| {
            PError::new(422, format!("Invalid layout: {layout_s}. Must be one of: table, board, roadmap"))
        })?;
        let new = NewView { name, layout, filter, visible_fields: visible, sort_by, group_by, vertical_group_by };
        let actor = c.principal.actor_id().unwrap_or(0);
        let view = service::create_view(b.store(), &c.project, new, actor, b.now()).await.map_err(store_err)?;
        let creator = b.accounts().by_id(view.creator_id);
        Ok(ok(StatusCode::CREATED, &body::view(b.config(), &c.project, &c.owner, &view, creator.as_ref())))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params() {
        let pairs = query_pairs(Some("fields[]=1,2&fields[]=3&per_page=500"));
        let p = parse_params(&pairs, 100).unwrap();
        assert_eq!(p.field_ids, ["1", "2", "3"]);
        assert_eq!(p.per_page, 100);
        let pairs = query_pairs(Some("after=x&before=y"));
        assert_eq!(parse_params(&pairs, 100).err().unwrap().status, 400);
        assert_eq!(ruby_to_i("12abc"), 12);
        assert_eq!(ruby_to_i("abc"), 0);
        assert_eq!(decode_cursor(&encode_cursor(42)).unwrap(), 42);
        assert_eq!(percent_decode("a%2Cb+c"), "a,b c");
    }
}
