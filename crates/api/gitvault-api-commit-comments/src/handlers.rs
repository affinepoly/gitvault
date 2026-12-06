//! Handlers, in the legacy order of checks. Citations: `C` is
//! `app/api/repository_commit_comments.rb`, `R` is
//! `app/api/repository_commit_comment_reactions.rb`, `A` is
//! `config/access_control/commit_comments_access.rb`, `RA` is
//! `config/access_control/reactions_access.rb`, `AZ` is
//! `app/platform/authorization.rb`.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value};

use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::shared::request::{allowed, find_repo, principal, Authed};
use gitvault_api::shared::web_base_from_api;
use gitvault_api::Backend;
use gitvault_commit_comments::model::{
    content_denials, CommitComment, CommitCommentId, ContentDenial, ContentOperation, NewCommitComment, PositionInput,
};
use gitvault_commit_comments::reaction::{self, Emotion, ReactStatus, ReactionId};
use gitvault_commit_comments::ports::{CommitCommentReactionStore, CommitCommentStore};
use gitvault_commit_comments::{service, CommitCommentError};
use gitvault_core::auth::{Action, Credential, CredentialKind, Principal};
use gitvault_core::error::StorageError;
use gitvault_core::ports::RepoInfo;
use gitvault_timeline::ids::UserId;

use crate::json::{json, raw_text, Obj};
use crate::serial::{self, CommentParts, Fail};
use crate::{CommentLookups, CommitCommentsBackend, CommitResolver, WriteKind};

type R<T = Response> = Result<T, Fail>;

async fn run<B: CommitCommentsBackend>(b: &B, f: impl std::future::Future<Output = R>) -> Response {
    match f.await {
        Ok(r) => r,
        Err(e) => e.render(b.api().config()),
    }
}

fn storage(_: StorageError) -> Fail {
    Fail::server()
}

fn domain(e: CommitCommentError) -> Fail {
    match e {
        CommitCommentError::Invalid(errs) => Fail::validation(&errs),
        CommitCommentError::NotFound => Fail::not_found(),
        CommitCommentError::Storage(_) => Fail::server(),
    }
}

// ----------------------------------------------------------------- inputs

/// Ruby `String#to_i`: leading digits, else 0. `int_id_param!` uses it even
/// when its `\A\d+\z` check fails (`app/api/app/input_dependency.rb:364-376`).
fn ruby_to_i(s: &str) -> u64 {
    let digits: String = s.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().unwrap_or(0)
}

/// Rack's JSON body. An empty body is `nil`, read as `{}` (`receive_with_schema`,
/// `input_dependency.rb:207-231`).
fn parse_body(body: &[u8]) -> R<Option<Value>> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    serde_json::from_slice(body).map(Some).map_err(|_| Fail::new(400, "Problems parsing JSON"))
}

/// Ruby `inspect` for a JSON value, as the schema messages print it.
fn inspect(v: &Value) -> String {
    match v {
        Value::Null => "nil".into(),
        Value::Object(_) => {
            let m = v.as_object().expect("object");
            let parts: Vec<String> = m.iter().map(|(k, v)| format!("{:?}=>{}", k, inspect(v))).collect();
            format!("{{{}}}", parts.join(", "))
        }
        Value::Array(a) => format!("[{}]", a.iter().map(inspect).collect::<Vec<_>>().join(", ")),
        other => other.to_string(),
    }
}

/// An object body, as the `comment` and `reaction` schemas require
/// (`"type": "object"`).
fn object(v: Option<Value>) -> R<Map<String, Value>> {
    match v {
        None => Ok(Map::new()),
        Some(Value::Object(m)) => Ok(m),
        Some(other) => Err(Fail::invalid(format!("For 'links/0/schema', {} is not an object.", inspect(&other)))),
    }
}

/// `"required": [key]` and `"type": "string"` for one property
/// (`app/api/schemas/v3/schemas/comment.json`, `reaction.json`).
fn required_string(d: &Map<String, Value>, key: &str) -> R<String> {
    match d.get(key) {
        None => Err(Fail::invalid(format!("\"{key}\" wasn't supplied."))),
        Some(Value::String(s)) => Ok(s.clone()),
        Some(v) => Err(Fail::invalid(format!("For 'properties/{key}', {} is not a string.", inspect(v)))),
    }
}

fn optional_string(d: &Map<String, Value>, key: &str) -> R<Option<String>> {
    match d.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(v) => Err(Fail::invalid(format!("For 'properties/{key}', {} is not a string.", inspect(v)))),
    }
}

/// `path` as the string column stores it: strings as is, numbers as text.
fn path_attr(d: &Map<String, Value>) -> Option<String> {
    match d.get("path") {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

/// `position`, before the numericality check (cc.rb:51): numbers and numeric
/// strings are numbers; blank is absent; anything else is not a number.
fn position_attr(d: &Map<String, Value>) -> PositionInput {
    match d.get("position") {
        None | Some(Value::Null) => PositionInput::Absent,
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).map_or(PositionInput::NotANumber, PositionInput::Number),
        Some(Value::String(s)) if s.trim().is_empty() => PositionInput::Absent,
        Some(Value::String(s)) => match s.trim().parse::<f64>() {
            Ok(f) => PositionInput::Number(f as i64),
            Err(_) => PositionInput::NotANumber,
        },
        Some(Value::Bool(false)) => PositionInput::Absent,
        Some(_) => PositionInput::NotANumber,
    }
}

/// `line`, cast by the integer column (`to_i`).
fn line_attr(d: &Map<String, Value>) -> Option<i64> {
    match d.get("line") {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Some(Value::String(s)) if !s.trim().is_empty() => {
            let t = s.trim();
            let neg = t.starts_with('-');
            let n = ruby_to_i(t.trim_start_matches(['-', '+'])) as i64;
            Some(if neg { -n } else { n })
        }
        _ => None,
    }
}

fn query(raw: Option<&str>) -> Vec<(String, String)> {
    let decode = |s: &str| -> String {
        let b = s.as_bytes();
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                b'+' => out.push(b' '),
                b'%' if i + 2 < b.len() => {
                    match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                        Ok(v) => {
                            out.push(v);
                            i += 2;
                        }
                        Err(_) => out.push(b'%'),
                    }
                }
                c => out.push(c),
            }
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    };
    let mut out: Vec<(String, String)> = Vec::new();
    for pair in raw.unwrap_or("").split('&').filter(|s| !s.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let (k, v) = (decode(k), decode(v));
        match out.iter_mut().find(|(ek, _)| *ek == k) {
            Some(e) => e.1 = v,
            None => out.push((k, v)),
        }
    }
    out
}

fn param<'a>(q: &'a [(String, String)], k: &str) -> Option<&'a str> {
    q.iter().find(|(qk, _)| qk == k).map(|(_, v)| v.as_str())
}

// ----------------------------------------------------------------- access

struct Ctx {
    p: Principal,
    repo: RepoInfo,
}

impl Ctx {
    fn actor(&self) -> Option<UserId> {
        self.p.actor_id().map(UserId)
    }
}

/// The caller, then `find_repo!` (404 for an unknown repository).
async fn ctx<B: CommitCommentsBackend>(b: &B, authed: &Authed, headers: &HeaderMap, id: &str) -> R<Ctx> {
    let api = b.api();
    let p = principal(authed, api.authn(), headers)?;
    let repo = find_repo(api, id).await?;
    Ok(Ctx { p, repo })
}

fn can(b: &impl CommitCommentsBackend, c: &Ctx, action: Action) -> bool {
    allowed(b.api(), &c.p, action, c.repo.id)
}

fn readable(b: &impl CommitCommentsBackend, c: &Ctx) -> bool {
    can(b, c, Action::ReadRefs)
}

/// `repo.public?`: anonymous callers may read it.
fn public(b: &impl CommitCommentsBackend, c: &Ctx) -> bool {
    allowed(b.api(), &Principal::Anonymous, Action::ReadRefs, c.repo.id)
}

/// `deliver_authorization_error!` (AZ:423-432): a challenged anonymous
/// caller gets 401, a forbid message 403, anything else the 404 that hides
/// the resource.
fn auth_error(p: &Principal, challenge: bool, forbid: Option<&str>) -> Fail {
    if challenge && *p == Principal::Anonymous {
        Fail::status(401)
    } else if let Some(m) = forbid {
        Fail::new(403, m)
    } else {
        Fail::not_found()
    }
}

/// `:list_commit_comments` (A:5-9): everyone on a public repository, else
/// a metadata reader. `ReadRefs` stands in for metadata read.
fn list_access(b: &impl CommitCommentsBackend, c: &Ctx) -> R<()> {
    if readable(b, c) {
        Ok(())
    } else {
        Err(Fail::not_found())
    }
}

/// `:get_commit_comment` (A:17-23): the comment must exist in this
/// repository; then as for listing.
fn get_access(b: &impl CommitCommentsBackend, c: &Ctx, comment: Option<&CommitComment>) -> R<()> {
    if comment.is_none() {
        return Err(Fail::not_found());
    }
    list_access(b, c)
}

/// `:create_commit_comment` (A:33-53): a contents reader. Anonymous callers
/// hold no role.
fn create_access(b: &impl CommitCommentsBackend, c: &Ctx) -> R<UserId> {
    match c.actor() {
        Some(u) if readable(b, c) => Ok(u),
        _ => Err(Fail::not_found()),
    }
}

/// `:update_commit_comment` (A:55-62): the author, a contents writer or the
/// owner; `:delete_commit_comment` (A:64-71) has admin in place of owner.
/// The owner is approximated by admin. The author must still be able to read
/// the repository through the credential.
fn edit_access(b: &impl CommitCommentsBackend, c: &Ctx, comment: Option<&CommitComment>) -> R<(UserId, CommitComment)> {
    let Some(comment) = comment else { return Err(Fail::not_found()) };
    let Some(actor) = c.actor() else { return Err(Fail::not_found()) };
    let author = comment.authored_by(Some(actor)) && readable(b, c);
    if author || (readable(b, c) && (can(b, c, Action::WriteRef) || can(b, c, Action::AdminRepo))) {
        Ok((actor, comment.clone()))
    } else {
        Err(Fail::not_found())
    }
}

/// `authorize_content` (C:202-205, R:96-99) through
/// `deliver_content_authorization_denied!`
/// (`app/api/app/content_authorization_dependency.rb:8-11`): the first
/// error, as 403 with its message.
async fn authorize_content<B: CommitCommentsBackend>(b: &B, c: &Ctx, op: ContentOperation) -> R<Vec<ContentDenial>> {
    let verify = match c.actor() {
        Some(u) => b.lookups().must_verify_email(u).await,
        None => false,
    };
    let denials = content_denials(op, verify, c.repo.archived, c.repo.locked);
    if let Some(first) = denials.first() {
        let mut f = Fail::new(403, first.message());
        if let Some(path) = first.help_path() {
            f.documentation_url = Some(format!("{}{path}", b.settings().help_url));
        }
        return Err(f);
    }
    Ok(denials)
}

fn is_integration(p: &Principal) -> bool {
    match p {
        Principal::Installation { .. } => true,
        Principal::Actor { credential: Credential::Grant(g), .. } => g.0.kind() == CredentialKind::App,
        _ => false,
    }
}

/// `ensure_comment_edit_allowed!`
/// (`app/api/app/comment_edit_restriction_dependency.rb:17-25`): behind the
/// flag, only the author or an admin; a bare 403.
fn ensure_comment_edit_allowed<B: CommitCommentsBackend>(b: &B, c: &Ctx, comment: &CommitComment) -> R<()> {
    if is_integration(&c.p) || !b.settings().restrict_editing_to_authors {
        return Ok(());
    }
    if comment.authored_by(c.actor()) || can(b, c, Action::AdminRepo) {
        return Ok(());
    }
    Err(Fail::status(403))
}

/// `find_comment` (C:191-200): a comment hidden from the caller is a 404.
async fn find_comment<B: CommitCommentsBackend>(b: &B, c: &Ctx, raw_id: &str) -> R<Option<CommitComment>> {
    let found = CommitCommentStore::get(b.comments(), c.repo.id, CommitCommentId(ruby_to_i(raw_id))).await.map_err(storage)?;
    match found {
        Some(cm) if cm.hidden_from(c.actor()) => Err(Fail::not_found()),
        other => Ok(other),
    }
}

/// `repo.commit_comments.find_by_id` without the visibility check (R:10,34,66).
async fn find_comment_raw<B: CommitCommentsBackend>(b: &B, c: &Ctx, raw_id: &str) -> R<Option<CommitComment>> {
    CommitCommentStore::get(b.comments(), c.repo.id, CommitCommentId(ruby_to_i(raw_id))).await.map_err(storage)
}

// ------------------------------------------------------------------ output

fn web<B: CommitCommentsBackend>(b: &B) -> String {
    b.settings().web_base.clone().unwrap_or_else(|| web_base_from_api(&b.api().config().api_base))
}

async fn comment_obj<B: CommitCommentsBackend>(b: &B, c: &Ctx, cm: &CommitComment) -> R<Obj> {
    let l = b.lookups();
    let reactions = b.comments().list(cm.id).await.map_err(storage)?;
    let parts = CommentParts {
        user: raw_text(l.user_hash(cm.user).await),
        author_association: l.author_association(&c.repo, cm.user, c.actor()).await.as_str(),
        counts: reaction::counts(&reactions, b.settings().spamminess_check),
    };
    Ok(serial::commit_comment_hash(b.api().config(), &web(b), &c.repo, cm, parts))
}

/// `paginate_rel`: the pager for a collection of `len` items.
fn pager(raw_q: Option<&str>, len: usize) -> Paginator {
    let q = query(raw_q);
    let mut p = Paginator::new(param(&q, "page"), param(&q, "per_page"));
    p.collection_size = Some(len as u64);
    p
}

fn window<T>(p: &Paginator, items: &[T]) -> std::ops::Range<usize> {
    let start = (p.offset() as usize).min(items.len());
    let end = start.saturating_add(p.per_page as usize).min(items.len());
    start..end
}

/// The page body with its `Link` header (`set_pagination_headers`).
fn page_response<B: CommitCommentsBackend>(b: &B, raw_q: Option<&str>, path: &str, p: &Paginator, out: &[Obj]) -> Response {
    let mut res = json(StatusCode::OK, out);
    let mut links = LinkCollection::new(format!("{}{path}", b.api().config().api_base), raw_q);
    p.add_links(&mut links, false);
    if let Some(v) = links.to_header() {
        res.headers_mut().insert(header::LINK, v);
    }
    res
}

async fn comments_page<B: CommitCommentsBackend>(b: &B, c: &Ctx, raw_q: Option<&str>, path: &str, mut all: Vec<CommitComment>) -> R {
    // `filter_spam_for(current_user).order("id asc")` (C:30-31, :67).
    all.retain(|cm| !cm.hidden_from(c.actor()));
    all.sort_by_key(|cm| cm.id);
    let p = pager(raw_q, all.len());
    let mut out = Vec::new();
    for cm in &all[window(&p, &all)] {
        out.push(comment_obj(b, c, cm).await?);
    }
    Ok(page_response(b, raw_q, path, &p, &out))
}

// ------------------------------------------------------------------ routes

/// repos/list-commit-comments-for-repo (C:10-51).
pub async fn list_for_repo<B: CommitCommentsBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(id): Path<String>,
    RawQuery(raw_q): RawQuery,
) -> Response {
    run(&*b, async {
        let c = ctx(&*b, &authed, &headers, &id).await?;
        list_access(&*b, &c)?;
        let all = b.comments().list_for_repo(c.repo.id).await.map_err(storage)?;
        let path = format!("/repositories/{}/comments", c.repo.id.get());
        comments_page(&*b, &c, raw_q.as_deref(), &path, all).await
    })
    .await
}

/// The ref in `commits/*/comments`: everything before the final
/// `/comments`. Other paths under `commits/` are not ours: 404.
fn splat_ref(rest: &str) -> Option<String> {
    rest.strip_suffix("/comments").map(str::to_owned)
}

pub async fn commit_splat_list<B: CommitCommentsBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path((id, rest)): Path<(String, String)>,
    RawQuery(raw_q): RawQuery,
) -> Response {
    match splat_ref(&rest) {
        Some(rev) => list_for_commit(b, authed, headers, id, rev, raw_q).await,
        None => Fail::not_found().render(b.api().config()),
    }
}

/// repos/list-comments-for-commit (C:54-71). `rev` is the splat. A
/// 40-character alphanumeric value is used as given, without a lookup (C:61-66).
pub async fn list_for_commit<B: CommitCommentsBackend>(
    b: Arc<B>,
    authed: Authed,
    headers: HeaderMap,
    id: String,
    rev: String,
    raw_q: Option<String>,
) -> Response {
    run(&*b, async {
        let c = ctx(&*b, &authed, &headers, &id).await?;
        list_access(&*b, &c)?;
        let commit = if rev.len() == 40 && rev.bytes().all(|x| x.is_ascii_alphanumeric()) {
            rev.clone()
        } else {
            find_commit(&*b, &c, &rev).await?
        };
        let all = b.comments().list_for_commit(c.repo.id, &commit).await.map_err(storage)?;
        let path = format!("/repositories/{}/commits/{}/comments", c.repo.id.get(), rev);
        comments_page(&*b, &c, raw_q.as_deref(), &path, all).await
    })
    .await
}

/// `find_commit!` (`app/api/app/finders_dependency.rb:111-128`).
async fn find_commit<B: CommitCommentsBackend>(b: &B, c: &Ctx, rev: &str) -> R<String> {
    b.commits()
        .resolve(&c.repo, rev)
        .await
        .map_err(storage)?
        .ok_or_else(|| Fail::new(422, format!("No commit found for SHA: {rev}")))
}

/// Validates and saves a new comment (C:84-92, :108-119).
async fn save_new<B: CommitCommentsBackend>(b: &B, c: &Ctx, user: UserId, d: &Map<String, Value>, commit_id: Option<String>) -> R {
    let new = NewCommitComment {
        repo: c.repo.id,
        user,
        commit_id,
        body: optional_string(d, "body")?,
        path: path_attr(d),
        position: position_attr(d),
        line: line_attr(d),
    };
    let l = b.lookups();
    let mut facts = l.write_facts(&c.repo, user, new.commit_id.as_deref().unwrap_or(""), WriteKind::Create).await;
    facts.content = content_denials(ContentOperation::Create, l.must_verify_email(user).await, c.repo.archived, c.repo.locked);
    let hidden = l.is_spammy(user).await;
    let saved = service::create(b.comments(), &new, &facts, hidden, b.now()).await.map_err(domain)?;
    Ok(json(StatusCode::CREATED, &comment_obj(b, c, &saved).await?))
}

/// Deprecated create (C:74-93): `commit_id` comes from the body, unchecked.
pub async fn create_deprecated<B: CommitCommentsBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    run(&*b, async {
        let c = ctx(&*b, &authed, &headers, &id).await?;
        let user = create_access(&*b, &c)?;
        authorize_content(&*b, &c, ContentOperation::Create).await?;
        // receive_with_schema("comment", "deprecated-create").
        let d = object(parse_body(&body)?)?;
        required_string(&d, "body")?;
        let commit_id = optional_string(&d, "commit_id")?;
        save_new(&*b, &c, user, &d, commit_id).await
    })
    .await
}

pub async fn commit_splat_create<B: CommitCommentsBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path((id, rest)): Path<(String, String)>,
    body: Bytes,
) -> Response {
    match splat_ref(&rest) {
        Some(rev) => create_for_commit(b, authed, headers, id, rev, body).await,
        None => Fail::not_found().render(b.api().config()),
    }
}

/// repos/create-commit-comment (C:96-120): the commit is resolved first and
/// its oid replaces any `commit_id` in the body.
pub async fn create_for_commit<B: CommitCommentsBackend>(
    b: Arc<B>,
    authed: Authed,
    headers: HeaderMap,
    id: String,
    rev: String,
    body: Bytes,
) -> Response {
    run(&*b, async {
        let c = ctx(&*b, &authed, &headers, &id).await?;
        let user = create_access(&*b, &c)?;
        authorize_content(&*b, &c, ContentOperation::Create).await?;
        let oid = find_commit(&*b, &c, &rev).await?;
        // receive_with_schema("comment", "create-legacy").
        let d = object(parse_body(&body)?)?;
        required_string(&d, "body")?;
        save_new(&*b, &c, user, &d, Some(oid)).await
    })
    .await
}

/// repos/get-commit-comment (C:123-134), with `Last-Modified`
/// (`calc_last_modified_for_object`; the author's own timestamp is not
/// considered here).
pub async fn get_comment<B: CommitCommentsBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path((id, comment_id)): Path<(String, String)>,
) -> Response {
    run(&*b, async {
        let c = ctx(&*b, &authed, &headers, &id).await?;
        let cm = find_comment(&*b, &c, &comment_id).await?;
        get_access(&*b, &c, cm.as_ref())?;
        let cm = cm.expect("checked");
        let mut res = json(StatusCode::OK, &comment_obj(&*b, &c, &cm).await?);
        if let Ok(v) = HeaderValue::from_str(&serial::httpdate(cm.updated_at)) {
            res.headers_mut().insert(header::LAST_MODIFIED, v);
        }
        Ok(res)
    })
    .await
}

/// repos/update-commit-comment (C:137-163).
pub async fn update_comment<B: CommitCommentsBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path((id, comment_id)): Path<(String, String)>,
    body: Bytes,
) -> Response {
    run(&*b, async {
        let c = ctx(&*b, &authed, &headers, &id).await?;
        let cm = find_comment(&*b, &c, &comment_id).await?;
        let (actor, cm) = edit_access(&*b, &c, cm.as_ref())?;
        let denials = authorize_content(&*b, &c, ContentOperation::Update).await?;
        ensure_comment_edit_allowed(&*b, &c, &cm)?;
        // receive_with_schema("comment", "update-for-commit-legacy").
        let d = object(parse_body(&body)?)?;
        let text = required_string(&d, "body")?;
        let mut facts = b.lookups().write_facts(&c.repo, actor, &cm.commit_id, WriteKind::Update).await;
        facts.content = denials;
        let saved = service::update_body(b.comments(), &cm, &text, &facts, b.now()).await.map_err(domain)?;
        Ok(json(StatusCode::OK, &comment_obj(&*b, &c, &saved).await?))
    })
    .await
}

/// repos/delete-commit-comment (C:166-187). The body is parsed but not
/// validated (C:171).
pub async fn delete_comment<B: CommitCommentsBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path((id, comment_id)): Path<(String, String)>,
    body: Bytes,
) -> Response {
    run(&*b, async {
        parse_body(&body)?;
        let c = ctx(&*b, &authed, &headers, &id).await?;
        let cm = find_comment(&*b, &c, &comment_id).await?;
        let (_, cm) = edit_access(&*b, &c, cm.as_ref())?;
        authorize_content(&*b, &c, ContentOperation::Delete).await?;
        ensure_comment_edit_allowed(&*b, &c, &cm)?;
        match service::delete(b.comments(), c.repo.id, cm.id).await {
            Ok(()) | Err(CommitCommentError::NotFound) => Ok(StatusCode::NO_CONTENT.into_response()),
            Err(e) => Err(domain(e)),
        }
    })
    .await
}

// --------------------------------------------------------------- reactions

/// `ensure_content_visible` (R:101-103).
fn ensure_content_visible(c: &Ctx, cm: Option<CommitComment>) -> R<CommitComment> {
    match cm {
        Some(cm) if !cm.hidden_from(c.actor()) => Ok(cm),
        _ => Err(Fail::not_found()),
    }
}

/// reactions/list-for-commit-comment (R:8-29). An unknown `content` filter
/// is ignored (R:21).
pub async fn list_reactions<B: CommitCommentsBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path((id, comment_id)): Path<(String, String)>,
    RawQuery(raw_q): RawQuery,
) -> Response {
    run(&*b, async {
        let c = ctx(&*b, &authed, &headers, &id).await?;
        let cm = find_comment_raw(&*b, &c, &comment_id).await?;
        get_access(&*b, &c, cm.as_ref())?;
        let cm = ensure_content_visible(&c, cm)?;
        let q = query(raw_q.as_deref());
        let only = param(&q, "content").filter(|s| !s.trim().is_empty()).and_then(Emotion::from_label);
        let rows = reaction::listed(b.comments().list(cm.id).await.map_err(storage)?, only);
        let path = format!("/repositories/{}/comments/{}/reactions", c.repo.id.get(), cm.id.0);
        let p = pager(raw_q.as_deref(), rows.len());
        let mut out = Vec::new();
        for r in &rows[window(&p, &rows)] {
            let user = raw_text(b.lookups().simple_user_hash(r.user).await);
            out.push(serial::reaction_hash(c.repo.id, r, user));
        }
        Ok(page_response(&*b, raw_q.as_deref(), &path, &p, &out))
    })
    .await
}

/// R:37 `set_forbidden_message` for public repositories.
const REACT_FORBIDDEN: &str = "Insufficient scopes for reacting to this Commit Comment.";
/// AZ:1896-1899 default `forbid` message.
const DEFAULT_FORBIDDEN: &str = "Must have admin rights to Repository.";

/// `:reaction_writer`: a user or installation that may read the repository.
fn reaction_writer(b: &impl CommitCommentsBackend, c: &Ctx) -> bool {
    c.actor().is_some() && readable(b, c)
}

/// reactions/create-for-commit-comment (R:32-62).
pub async fn create_reaction<B: CommitCommentsBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path((id, comment_id)): Path<(String, String)>,
    body: Bytes,
) -> Response {
    run(&*b, async {
        let c = ctx(&*b, &authed, &headers, &id).await?;
        let cm = find_comment_raw(&*b, &c, &comment_id).await?;
        // `:create_commit_comment_reaction` (RA:5-10), challenged and
        // forbidden on public repositories (R:36-47).
        let is_public = public(&*b, &c);
        if cm.is_none() || !reaction_writer(&*b, &c) {
            return Err(auth_error(&c.p, is_public, is_public.then_some(REACT_FORBIDDEN)));
        }
        authorize_content(&*b, &c, ContentOperation::Update).await?;
        let cm = ensure_content_visible(&c, cm)?;
        // receive_with_schema("reaction", "create-for-commit-comment-legacy").
        let d = object(parse_body(&body)?)?;
        let content = required_string(&d, "content")?;
        let emotion = Emotion::ALL.into_iter().find(|e| e.label() == content).ok_or_else(|| {
            Fail::invalid(format!(
                "{content} is not a member of [\"+1\", \"-1\", \"laugh\", \"confused\", \"heart\", \"hooray\", \"rocket\", \"eyes\"]."
            ))
        })?;
        let user = c.actor().expect("reaction_writer has an actor");
        let hidden = b.lookups().is_spammy(user).await;
        let (status, r) = service::react(b.comments(), cm.id, user, emotion, hidden, b.now()).await.map_err(domain)?;
        let code = match status {
            ReactStatus::Created => StatusCode::CREATED,
            _ => StatusCode::OK,
        };
        let u = raw_text(b.lookups().simple_user_hash(r.user).await);
        Ok(json(code, &serial::reaction_hash(c.repo.id, &r, u)))
    })
    .await
}

/// reactions/delete-for-commit-comment (R:64-92). Missing records are 404s
/// before access is checked (`record_or_404`); the check itself is
/// challenged and forbidden, so a caller who may not delete gets 403 even
/// on a private repository.
pub async fn delete_reaction<B: CommitCommentsBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path((id, comment_id, reaction_id)): Path<(String, String, String)>,
    body: Bytes,
) -> Response {
    run(&*b, async {
        let c = ctx(&*b, &authed, &headers, &id).await?;
        let cm = find_comment_raw(&*b, &c, &comment_id).await?.ok_or_else(Fail::not_found)?;
        // receive_with_schema("reaction", "delete"): null or an object with
        // no properties.
        match parse_body(&body)? {
            None | Some(Value::Null) => {}
            Some(Value::Object(m)) if m.is_empty() => {}
            Some(Value::Object(m)) => {
                let mut keys: Vec<&String> = m.keys().collect();
                keys.sort();
                let list = keys.iter().map(|k| k.as_str()).collect::<Vec<_>>().join("\", \"");
                let tail = if keys.len() == 1 { "is not a permitted key." } else { "are not permitted keys." };
                return Err(Fail::invalid(format!("\"{list}\" {tail}")));
            }
            Some(other) => return Err(Fail::invalid(format!("For 'links/0/schema', {} is not a null or an object.", inspect(&other)))),
        }
        let r = CommitCommentReactionStore::get(b.comments(), cm.id, ReactionId(ruby_to_i(&reaction_id)))
            .await
            .map_err(storage)?
            .ok_or_else(Fail::not_found)?;
        // `:delete_reaction` (RA:40-48): granular actors may delete any
        // reaction; users only their own.
        let ok = reaction_writer(&*b, &c) && (is_integration(&c.p) || Some(r.user) == c.actor());
        if !ok {
            return Err(auth_error(&c.p, true, Some(DEFAULT_FORBIDDEN)));
        }
        let actor = c.actor().expect("reaction_writer has an actor");
        service::unreact(b.comments(), cm.id, actor, r.emotion).await.map_err(domain)?;
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn casts() {
        assert_eq!(ruby_to_i("12abc"), 12);
        assert_eq!(ruby_to_i("abc"), 0);
        let d: Map<String, Value> = serde_json::from_str(r#"{"position":"x","line":"7a","path":""}"#).unwrap();
        assert_eq!(position_attr(&d), PositionInput::NotANumber);
        assert_eq!(line_attr(&d), Some(7));
        let d: Map<String, Value> = serde_json::from_str(r#"{"position":"3","line":2.9}"#).unwrap();
        assert_eq!(position_attr(&d), PositionInput::Number(3));
        assert_eq!(line_attr(&d), Some(2));
        assert_eq!(inspect(&serde_json::json!({"a": [1, null]})), r#"{"a"=>[1, nil]}"#);
        let q = query(Some("content=%2B1&page=2"));
        assert_eq!(param(&q, "content"), Some("+1"));
    }
}
