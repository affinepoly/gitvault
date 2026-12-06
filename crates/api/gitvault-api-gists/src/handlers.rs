//! Handlers. Each one follows its legacy route in `app/api/gists.rb` or
//! `app/api/gist_comments.rb`.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};

use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::shared::request::{principal, Authed};
use gitvault_core::auth::Principal;
use gitvault_core::refs::Oid;
use gitvault_gists::model::{Gist, Page, MAX_PUBLIC_GISTS_TO_PAGINATE};
use gitvault_gists::service::{UpdateGist, HISTORY_SAMPLE};
use gitvault_gists::validation::{Content, FileParam};
use gitvault_gists::GistError;
use serde_json::Value;

use crate::body::{comment_json, fork_json, gist_json, history_json, GistData, Shape, J};
use crate::{json, GErr, GistsBackend};

type R = Result<Response, GErr>;

async fn respond<B: GistsBackend>(b: &B, fut: impl Future<Output = R>) -> Response {
    match fut.await {
        Ok(r) => r,
        Err(e) => e.render(b.gists_config()),
    }
}

/// Authentication, then the `before` filter (`gists.rb:7`).
fn caller<B: GistsBackend>(b: &B, auth: &Authed, headers: &HeaderMap) -> Result<Principal, GErr> {
    let p = principal(auth, b.authn(), headers).map_err(|e| GErr::new(e.status.as_u16(), e.message))?;
    if !b.gists_enabled() {
        return Err(GErr::new(403, "Rate Limit Exceeded"));
    }
    Ok(p)
}

fn g(e: GistError) -> GErr {
    GErr::from_gist(e)
}

fn query(raw: &Option<String>) -> HashMap<String, String> {
    raw.as_deref()
        .unwrap_or("")
        .split('&')
        .filter(|s| !s.is_empty())
        .map(|pair| {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            (decode(k), decode(v))
        })
        .collect()
}

fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => match std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
            {
                Some(v) => {
                    out.push(v);
                    i += 2;
                }
                None => out.push(b'%'),
            },
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn paginator(q: &HashMap<String, String>) -> Paginator {
    Paginator::new(q.get("page").map(String::as_str), q.get("per_page").map(String::as_str))
}

fn page_of(p: &Paginator) -> Page {
    Page { page: p.page, per_page: p.per_page }
}

/// `cap_paginated_entries!` (`app/api/app.rb:1365`).
fn cap(p: &Paginator) -> Result<(), GErr> {
    if MAX_PUBLIC_GISTS_TO_PAGINATE < p.page * p.per_page {
        return Err(GErr::new(
            422,
            "In order to keep the API fast for everyone, pagination is limited for this resource.",
        )
        .doc("/v3/#pagination"));
    }
    Ok(())
}

/// `filter`: the `since` parameter (`gists.rb`).
fn since(q: &HashMap<String, String>) -> Result<Option<i64>, GErr> {
    match q.get("since").filter(|s| !s.trim().is_empty()) {
        None => Ok(None),
        Some(s) => parse_iso8601(s).map(Some).ok_or_else(|| {
            GErr::new(422, format!("Invalid since parameter: '{s}'. Must be an ISO 8601 timestamp."))
                .doc("/v3/gists/#parameters")
        }),
    }
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `YYYY-MM-DDTHH:MM:SS[.frac](Z|±HH:MM)`, or a bare date.
pub fn parse_iso8601(s: &str) -> Option<i64> {
    let s = s.trim();
    let num = |t: &str| -> Option<i64> { (t.bytes().all(|b| b.is_ascii_digit()) && !t.is_empty()).then(|| t.parse().ok())? };
    let (date, time) = match s.split_once(['T', 't', ' ']) {
        Some((d, t)) => (d, Some(t)),
        None => (s, None),
    };
    let mut dp = date.split('-');
    let (y, m, d) = (num(dp.next()?)?, num(dp.next()?)?, num(dp.next()?)?);
    if dp.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let mut secs = days_from_civil(y, m, d) * 86_400;
    if let Some(t) = time {
        let (clock, offset) = if let Some(c) = t.strip_suffix(['Z', 'z']) {
            (c, 0)
        } else if let Some(i) = t.rfind(['+', '-']) {
            let (c, o) = t.split_at(i);
            let sign = if o.starts_with('-') { -1 } else { 1 };
            let o = &o[1..];
            let (oh, om) = o.split_once(':').unwrap_or((&o[..o.len().min(2)], o.get(2..).unwrap_or("0")));
            (c, sign * (num(oh)? * 3600 + num(om)? * 60))
        } else {
            (t, 0)
        };
        let clock = clock.split('.').next()?;
        let mut tp = clock.split(':');
        let (h, mi, se) = (num(tp.next()?)?, num(tp.next()?)?, num(tp.next().unwrap_or("0"))?);
        if h > 23 || mi > 59 || se > 60 {
            return None;
        }
        secs += h * 3600 + mi * 60 + se - offset;
    }
    Some(secs)
}

/// `receive_with_openapi`: an empty body is `{}`; malformed JSON is 400.
fn parse_body(bytes: &Bytes) -> Result<Value, GErr> {
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Ok(Value::Object(Default::default()));
    }
    serde_json::from_slice(bytes).map_err(|_| GErr::new(400, "Problems parsing JSON"))
}

/// The `files` object in request order (serde_json's map sorts keys).
fn files_in_order(bytes: &Bytes) -> Vec<(String, Value)> {
    use serde::de::{Deserializer, IgnoredAny, MapAccess, Visitor};
    struct Ordered(Vec<(String, Value)>);
    impl<'de> serde::Deserialize<'de> for Ordered {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            struct V;
            impl<'de> Visitor<'de> for V {
                type Value = Ordered;
                fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    f.write_str("an object")
                }
                fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<Ordered, A::Error> {
                    let mut out = Vec::new();
                    while let Some((k, v)) = m.next_entry::<String, Value>()? {
                        out.push((k, v));
                    }
                    Ok(Ordered(out))
                }
            }
            d.deserialize_map(V)
        }
    }
    #[derive(serde::Deserialize)]
    struct Body {
        #[serde(default)]
        files: Option<Ordered>,
        #[serde(flatten)]
        _rest: HashMap<String, IgnoredAny>,
    }
    serde_json::from_slice::<Body>(bytes).ok().and_then(|b| b.files).map(|o| o.0).unwrap_or_default()
}

/// Ruby `blank?` for a JSON value that is not a string.
fn ruby_blank(v: &Value) -> bool {
    match v {
        Value::Null | Value::Bool(false) => true,
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        Value::String(s) => s.chars().all(char::is_whitespace),
        _ => false,
    }
}

fn file_params(bytes: &Bytes) -> Vec<FileParam> {
    files_in_order(bytes)
        .into_iter()
        .map(|(key, v)| match v {
            Value::Object(o) => FileParam {
                key,
                filename: o.get("filename").and_then(Value::as_str).map(str::to_string),
                content: match o.get("content") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(s)) => Some(Content::Text(s.clone())),
                    Some(other) => Some(Content::Other { blank: ruby_blank(other) }),
                },
                null: false,
            },
            Value::Null => FileParam { key, filename: None, content: None, null: true },
            _ => FileParam { key, filename: None, content: None, null: false },
        })
        .collect()
}

fn links_response(mut res: Response, links: &LinkCollection) -> Response {
    if let Some(h) = links.to_header() {
        res.headers_mut().insert(axum::http::header::LINK, h);
    }
    res
}

fn ok(body: &J) -> Response {
    json(StatusCode::OK, body)
}

fn empty(status: u16) -> Response {
    StatusCode::from_u16(status).expect("status").into_response()
}

// ------------------------------------------------------------- gist bodies

/// Loads and serializes one gist. `version` is the commit to show and
/// `label` the `:version` in the URL when it is not the default branch.
async fn gist_body<B: GistsBackend>(
    b: &B,
    p: &Principal,
    gist: &Gist,
    commit: Option<Oid>,
    label: Option<String>,
    shape: Shape,
) -> Result<J, GErr> {
    let svc = b.gists();
    let cfg = b.gists_config();
    let owner = match gist.owner_id {
        Some(id) => svc.user(id).await,
        None => None,
    };
    let files = if shape.files || shape.full { svc.files_at(gist, commit.as_ref()).await.map_err(g)? } else { Vec::new() };
    let mut data = GistData {
        gist,
        owner,
        comments: svc.comment_count(gist).await.map_err(g)?,
        version: label,
        files,
        fork_of: None,
        forks: Vec::new(),
        history: Vec::new(),
    };
    if shape.full {
        if let Some(parent) = svc.parent(gist).await.map_err(g)? {
            let parent_body = Box::pin(gist_body(b, p, &parent, None, None, Shape::default())).await?;
            data.fork_of = Some(parent_body);
        }
        let (forks, _) = svc.forks(p, gist, Page { page: 1, per_page: u64::MAX / 2 }).await.map_err(g)?;
        for f in &forks {
            let owner = match f.owner_id {
                Some(id) => svc.user(id).await,
                None => None,
            };
            data.forks.push(fork_json(cfg, f, owner.as_ref()));
        }
        if let Some(c) = &commit {
            for e in svc.history(gist, Some(c), 0, HISTORY_SAMPLE).await.map_err(g)? {
                let user = svc.author_user(&e).await;
                data.history.push(history_json(cfg, gist, &e, user.as_ref()));
            }
        }
    }
    Ok(gist_json(cfg, data, shape))
}

/// A page of gists with `files: true` and the pagination links.
#[allow(clippy::too_many_arguments)]
async fn gist_list<B: GistsBackend>(
    b: &B,
    p: &Principal,
    path: &str,
    raw: &Option<String>,
    mut pg: Paginator,
    (gists, total): (Vec<Gist>, u64),
    shape: Shape,
    skip_last: bool,
) -> R {
    let mut items = Vec::new();
    for gist in &gists {
        let head = if shape.files { b.gists().head(gist).await.map_err(g)? } else { None };
        items.push(gist_body(b, p, gist, head, None, shape).await?);
    }
    pg.collection_size = Some(total);
    let mut links = LinkCollection::new(format!("{}{}", b.gists_config().api_base, path), raw.as_deref());
    pg.add_links(&mut links, skip_last);
    Ok(links_response(ok(&J::A(items)), &links))
}

const FILES: Shape = Shape { files: true, full: false };
const FULL: Shape = Shape { files: false, full: true };

// ------------------------------------------------------------------ lists

/// `GET /user/:user_id/gists` (gists/list-for-user).
pub async fn list_for_user<B: GistsBackend>(
    State(b): State<Arc<B>>,
    Path(user_id): Path<String>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let user = user_id.parse::<u64>().ok().ok_or_else(GErr::not_found)?;
        b.gists().user(user).await.ok_or_else(GErr::not_found)?;
        let q = query(&raw);
        let pg = paginator(&q);
        let page = b.gists().list_for_user(&p, user, since(&q)?, page_of(&pg)).await.map_err(g)?;
        gist_list(&*b, &p, &format!("/user/{user}/gists"), &raw, pg, page, FILES, false).await
    })
    .await
}

/// `GET /gists/public` (gists/list-public).
pub async fn list_public<B: GistsBackend>(
    State(b): State<Arc<B>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let q = query(&raw);
        let pg = paginator(&q);
        cap(&pg)?;
        let (gists, _) = b.gists().list_public(&p, since(&q)?, page_of(&pg)).await.map_err(g)?;
        // `skip_total_entries_count`: the total is the cap.
        let page = (gists, MAX_PUBLIC_GISTS_TO_PAGINATE);
        gist_list(&*b, &p, "/gists/public", &raw, pg, page, FILES, true).await
    })
    .await
}

/// `GET /gists` (gists/list): the caller's gists, or public gists when
/// anonymous.
pub async fn list<B: GistsBackend>(
    State(b): State<Arc<B>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let q = query(&raw);
        let pg = paginator(&q);
        let page = match gitvault_gists::authz::viewer(&p).map_err(g)? {
            Some(user) => b.gists().list_for_user(&p, user, since(&q)?, page_of(&pg)).await.map_err(g)?,
            None => {
                cap(&pg)?;
                b.gists().list_public(&p, since(&q)?, page_of(&pg)).await.map_err(g)?
            }
        };
        gist_list(&*b, &p, "/gists", &raw, pg, page, FILES, false).await
    })
    .await
}

/// `GET /gists/starred` (gists/list-starred).
pub async fn list_starred<B: GistsBackend>(
    State(b): State<Arc<B>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let q = query(&raw);
        let pg = paginator(&q);
        let page = b.gists().list_starred(&p, since(&q)?, page_of(&pg)).await.map_err(g)?;
        gist_list(&*b, &p, "/gists/starred", &raw, pg, page, FILES, false).await
    })
    .await
}

// ------------------------------------------------------------ single gist

/// `GET /gists/:gist_id` (gists/get).
pub async fn get<B: GistsBackend>(
    State(b): State<Arc<B>>,
    Path(gist_id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let gist = b.gists().find(&p, &gist_id).await.map_err(g)?;
        let head = b.gists().head(&gist).await.map_err(g)?;
        Ok(ok(&gist_body(&*b, &p, &gist, head, None, FULL).await?))
    })
    .await
}

/// `GET /gists/:gist_id/:version` (gists/get-revision).
pub async fn get_revision<B: GistsBackend>(
    State(b): State<Arc<B>>,
    Path((gist_id, version)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let gist = b.gists().find(&p, &gist_id).await.map_err(g)?;
        let commit = b
            .gists()
            .resolve(&gist, &version)
            .await
            .map_err(g)?
            .ok_or_else(|| g(GistError::NoCommit(version.clone())))?;
        let label = (commit.as_str() != gist.default_branch).then(|| commit.as_str().to_string());
        Ok(ok(&gist_body(&*b, &p, &gist, Some(commit), label, FULL).await?))
    })
    .await
}

/// `POST /gists` (gists/create).
pub async fn create<B: GistsBackend>(State(b): State<Arc<B>>, auth: Authed, headers: HeaderMap, bytes: Bytes) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let data = parse_body(&bytes)?;
        // data.fetch("public", false); the schema also allows "true"/"false".
        let public = match data.get("public") {
            Some(Value::Bool(v)) => *v,
            Some(Value::String(s)) => s == "true",
            _ => false,
        };
        let description = data.get("description").and_then(Value::as_str).map(str::to_string);
        let gist = match b.gists().create(&p, public, description, &file_params(&bytes)).await {
            Ok(gist) => gist,
            Err(GistError::Invalid(errs)) => {
                return Err(GErr::invalid("Gist", &crate::map_gist_errors(&errs)).doc("/v3/gists/#create-a-gist"))
            }
            Err(e) => return Err(g(e)),
        };
        let head = b.gists().head(&gist).await.map_err(g)?;
        Ok(json(StatusCode::CREATED, &gist_body(&*b, &p, &gist, head, None, FULL).await?))
    })
    .await
}

/// `PATCH`/`POST /gists/:gist_id` (gists/update).
pub async fn update<B: GistsBackend>(
    State(b): State<Arc<B>>,
    Path(gist_id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
    bytes: Bytes,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        // control_access runs before the body is read.
        let gist = b.gists().find(&p, &gist_id).await.map_err(g)?;
        gitvault_gists::authz::editor(&p, &b.gists().creds, &gist).map_err(g)?;
        let data = parse_body(&bytes)?;
        let description = data.as_object().and_then(|o| o.get("description")).map(|d| d.as_str().map(str::to_string));
        let req = UpdateGist { description, files: file_params(&bytes) };
        let gist = b.gists().update(&p, &gist_id, req).await.map_err(g)?;
        let head = b.gists().head(&gist).await.map_err(g)?;
        Ok(ok(&gist_body(&*b, &p, &gist, head, None, FULL).await?))
    })
    .await
}

/// `DELETE /gists/:gist_id` (gists/delete).
pub async fn delete<B: GistsBackend>(
    State(b): State<Arc<B>>,
    Path(gist_id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        b.gists().delete(&p, &gist_id).await.map_err(g)?;
        Ok(empty(204))
    })
    .await
}

// ------------------------------------------------------------------ forks

/// `POST /gists/:gist_id/forks` (gists/fork).
pub async fn fork<B: GistsBackend>(
    State(b): State<Arc<B>>,
    Path(gist_id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
    bytes: Bytes,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        parse_body(&bytes)?;
        let fork = match b.gists().fork(&p, &gist_id).await {
            Ok(f) => f,
            Err(GistError::Invalid(errs)) => {
                return Err(GErr::invalid("Gist", &crate::map_gist_errors(&errs)).doc("/v3/gists/#fork-a-gist"))
            }
            Err(e) => return Err(g(e)),
        };
        let head = b.gists().head(&fork).await.map_err(g)?;
        Ok(json(StatusCode::CREATED, &gist_body(&*b, &p, &fork, head, None, FILES).await?))
    })
    .await
}

/// `GET /gists/:gist_id/forks` (gists/list-forks): bodies without files.
pub async fn list_forks<B: GistsBackend>(
    State(b): State<Arc<B>>,
    Path(gist_id): Path<String>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let gist = b.gists().find(&p, &gist_id).await.map_err(g)?;
        let q = query(&raw);
        let pg = paginator(&q);
        let page = b.gists().forks(&p, &gist, page_of(&pg)).await.map_err(g)?;
        gist_list(&*b, &p, &format!("/gists/{gist_id}/forks"), &raw, pg, page, Shape::default(), false).await
    })
    .await
}

// ------------------------------------------------------------------ stars

/// `GET /gists/:gist_id/star` (gists/check-is-starred): 204 or an empty 404.
pub async fn check_star<B: GistsBackend>(
    State(b): State<Arc<B>>,
    Path(gist_id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let starred = b.gists().is_starred(&p, &gist_id).await.map_err(g)?;
        Ok(empty(if starred { 204 } else { 404 }))
    })
    .await
}

/// `PUT /gists/:gist_id/star` (gists/star).
pub async fn star<B: GistsBackend>(
    State(b): State<Arc<B>>,
    Path(gist_id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        b.gists().set_star(&p, &gist_id, true).await.map_err(g)?;
        Ok(empty(204))
    })
    .await
}

/// `DELETE /gists/:gist_id/star` (gists/unstar).
pub async fn unstar<B: GistsBackend>(
    State(b): State<Arc<B>>,
    Path(gist_id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        b.gists().set_star(&p, &gist_id, false).await.map_err(g)?;
        Ok(empty(204))
    })
    .await
}

// ---------------------------------------------------------------- commits

/// `GET /gists/:gist_id/commits` (gists/list-commits): `next` when the page
/// is full, `first` and `prev` after page 1.
pub async fn commits<B: GistsBackend>(
    State(b): State<Arc<B>>,
    Path(gist_id): Path<String>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let gist = b.gists().find(&p, &gist_id).await.map_err(g)?;
        let q = query(&raw);
        let pg = paginator(&q);
        let cfg = b.gists_config();
        let entries = b
            .gists()
            .history(&gist, None, page_of(&pg).offset(), pg.per_page as usize)
            .await
            .map_err(g)?;
        let mut items = Vec::new();
        for e in &entries {
            let user = b.gists().author_user(e).await;
            items.push(history_json(cfg, &gist, e, user.as_ref()));
        }
        let mut links = LinkCollection::new(format!("{}/gists/{gist_id}/commits", cfg.api_base), raw.as_deref());
        if entries.len() as u64 == pg.per_page {
            links.add_current("page", &(pg.page + 1).to_string(), "next");
        }
        if pg.page > 1 {
            links.add_current("page", "1", "first");
            links.add_current("page", &(pg.page - 1).to_string(), "prev");
        }
        Ok(links_response(ok(&J::A(items)), &links))
    })
    .await
}

// --------------------------------------------------------------- comments

fn comment_id(raw: &str) -> Result<u64, GErr> {
    raw.parse().map_err(|_| GErr::not_found())
}

async fn comment_body<B: GistsBackend>(b: &B, gist: &Gist, c: &gitvault_gists::GistComment) -> J {
    let user = b.gists().user(c.user_id).await;
    comment_json(b.gists_config(), gist, c, user.as_ref())
}

fn comment_err(e: GistError) -> GErr {
    match e {
        GistError::Invalid(errs) => GErr::invalid("GistComment", &errs),
        e => g(e),
    }
}

/// `GET /gists/:gist_id/comments` (gists/list-comments).
pub async fn list_comments<B: GistsBackend>(
    State(b): State<Arc<B>>,
    Path(gist_id): Path<String>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let gist = b.gists().find(&p, &gist_id).await.map_err(g)?;
        let q = query(&raw);
        let mut pg = paginator(&q);
        let (comments, total) = b.gists().comments(&p, &gist, page_of(&pg)).await.map_err(g)?;
        let mut items = Vec::new();
        for c in &comments {
            items.push(comment_body(&*b, &gist, c).await);
        }
        pg.collection_size = Some(total);
        let mut links =
            LinkCollection::new(format!("{}/gists/{gist_id}/comments", b.gists_config().api_base), raw.as_deref());
        pg.add_links(&mut links, false);
        Ok(links_response(ok(&J::A(items)), &links))
    })
    .await
}

/// `GET /gists/:gist_id/comments/:comment_id` (gists/get-comment).
pub async fn get_comment<B: GistsBackend>(
    State(b): State<Arc<B>>,
    Path((gist_id, cid)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let gist = b.gists().find(&p, &gist_id).await.map_err(g)?;
        let c = b.gists().comment(&p, &gist, comment_id(&cid)?).await.map_err(g)?;
        Ok(ok(&comment_body(&*b, &gist, &c).await))
    })
    .await
}

fn body_field(data: &Value) -> Option<String> {
    data.get("body").and_then(Value::as_str).map(str::to_string)
}

/// `POST /gists/:gist_id/comments` (gists/create-comment).
pub async fn create_comment<B: GistsBackend>(
    State(b): State<Arc<B>>,
    Path(gist_id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
    bytes: Bytes,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let gist = b.gists().find(&p, &gist_id).await.map_err(g)?;
        gitvault_gists::authz::writer(&p, &b.gists().creds).map_err(g)?;
        let data = parse_body(&bytes)?;
        let c = b.gists().create_comment(&p, &gist, body_field(&data)).await.map_err(comment_err)?;
        Ok(json(StatusCode::CREATED, &comment_body(&*b, &gist, &c).await))
    })
    .await
}

/// `PATCH`/`POST /gists/:gist_id/comments/:comment_id` (gists/update-comment).
pub async fn update_comment<B: GistsBackend>(
    State(b): State<Arc<B>>,
    Path((gist_id, cid)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    bytes: Bytes,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let gist = b.gists().find(&p, &gist_id).await.map_err(g)?;
        let id = comment_id(&cid)?;
        let data = parse_body(&bytes)?;
        let c = b.gists().update_comment(&p, &gist, id, body_field(&data)).await.map_err(comment_err)?;
        Ok(ok(&comment_body(&*b, &gist, &c).await))
    })
    .await
}

/// `DELETE /gists/:gist_id/comments/:comment_id` (gists/delete-comment).
pub async fn delete_comment<B: GistsBackend>(
    State(b): State<Arc<B>>,
    Path((gist_id, cid)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let gist = b.gists().find(&p, &gist_id).await.map_err(g)?;
        b.gists().delete_comment(&p, &gist, comment_id(&cid)?).await.map_err(g)?;
        Ok(empty(204))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso8601() {
        assert_eq!(parse_iso8601("1970-01-02T00:00:00Z"), Some(86_400));
        assert_eq!(parse_iso8601("1970-01-01T01:00:00+01:00"), Some(0));
        assert_eq!(parse_iso8601("2023-11-14T22:13:20Z"), Some(1_700_000_000));
        assert_eq!(parse_iso8601("nope"), None);
    }

    #[test]
    fn decodes_queries() {
        assert_eq!(decode("a%20b+c"), "a b c");
        assert_eq!(decode("100%"), "100%");
    }
}
