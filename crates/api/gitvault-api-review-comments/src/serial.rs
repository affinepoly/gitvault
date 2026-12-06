//! Response bodies: `pull_request_review_comment_hash`
//! (app/api/serializer/pull_request_reviews_dependency.rb:148-226),
//! `reaction_hash` and `reactions_rollup`
//! (app/api/serializer/reactions_dependency.rb:33-58), and error bodies
//! (`deliver_error_data`, app/api/app/error_dependency.rb:62-112).

use axum::http::StatusCode;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use axum::response::Response;
use serde::ser::{Serialize, SerializeMap, Serializer};
use serde_json::Value;

use gitvault_api::encode::legacy_encode;
use gitvault_api::response::{default_message, json_response};
use gitvault_api::shared::node_id::{msgpack_uint, repo_scoped_node_id};
use gitvault_api::shared::time::xmlschema;
use gitvault_api::ApiConfig;
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RepoInfo;
use gitvault_review_comments::model::{Comment, Invalid, Reaction, Side, SubjectType, Thread};
use gitvault_timeline::reaction::{Emotion, ReactionCounts};

/// A JSON object that keeps its key order (serde_json's map sorts keys).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Obj(pub Vec<(String, Json)>);

/// A JSON value whose objects keep their key order.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    V(Value),
    O(Obj),
    A(Vec<Json>),
}

impl Obj {
    pub fn put(mut self, k: &str, v: impl Into<Json>) -> Self {
        self.set(k, v);
        self
    }

    /// Ruby `Hash#[]=`: replaces in place, or appends.
    pub fn set(&mut self, k: &str, v: impl Into<Json>) {
        let v = v.into();
        match self.0.iter_mut().find(|(ek, _)| ek == k) {
            Some(e) => e.1 = v,
            None => self.0.push((k.to_owned(), v)),
        }
    }
}

impl<T: Into<Value>> From<T> for Json {
    fn from(v: T) -> Self {
        Json::V(v.into())
    }
}

impl From<Obj> for Json {
    fn from(o: Obj) -> Self {
        Json::O(o)
    }
}

impl Serialize for Obj {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(Some(self.0.len()))?;
        for (k, v) in &self.0 {
            m.serialize_entry(k, v)?;
        }
        m.end()
    }
}

impl Serialize for Json {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Json::V(v) => v.serialize(s),
            Json::O(o) => o.serialize(s),
            Json::A(a) => a.serialize(s),
        }
    }
}

// ------------------------------------------------------------------ errors

/// An error response: message, errors (when given), documentation_url,
/// status (error_dependency.rb:62-112).
#[derive(Clone, Debug, PartialEq)]
pub struct Fail {
    pub status: u16,
    pub message: String,
    pub errors: Option<Vec<Obj>>,
    /// A path under the docs site; `/rest` when `None`.
    pub doc_path: Option<&'static str>,
}

impl Fail {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Self { status, message: message.into(), errors: None, doc_path: None }
    }

    pub fn status(status: u16) -> Self {
        Self::new(status, default_message(status))
    }

    pub fn not_found() -> Self {
        Self::status(404)
    }

    /// `deliver_schema_validation_error!` (error_dependency.rb:176-182).
    pub fn invalid(details: &[String]) -> Self {
        Self::new(422, format!("Invalid request.\n\n{}", details.join("\n")))
    }

    /// 422 "Validation Failed" with error entries.
    pub fn validation(errors: Vec<Obj>) -> Self {
        Self { errors: Some(errors), ..Self::status(422) }
    }

    pub fn render(&self, cfg: &ApiConfig) -> Response {
        let mut body = Obj::default().put("message", self.message.as_str());
        if let Some(e) = &self.errors {
            body.set("errors", Json::A(e.iter().cloned().map(Json::O).collect()));
        }
        body.set("documentation_url", format!("{}{}", cfg.docs_base, self.doc_path.unwrap_or("/rest")));
        body.set("status", self.status.to_string());
        json_response(StatusCode::from_u16(self.status).expect("valid status"), &body)
    }
}

impl From<gitvault_api::response::ApiError> for Fail {
    fn from(e: gitvault_api::response::ApiError) -> Self {
        Self { status: e.status.as_u16(), message: e.message, errors: None, doc_path: e.documentation_path }
    }
}

/// `Api::Serializer.validation_errors` (app/api/serializer.rb:250-286) with
/// `ERROR_MAP` (error_dependency.rb:11-16).
pub fn validation_errors(errors: &[Invalid]) -> Vec<Obj> {
    errors
        .iter()
        .map(|e| {
            let o = Obj::default().put("resource", e.resource.name());
            let code = match e.message.as_str() {
                "has already been taken" => Some("already_exists"),
                "is invalid" => Some("invalid"),
                "can't be blank" => Some("missing_field"),
                _ => None,
            };
            match code {
                Some(c) => o.put("code", c).put("field", e.attribute),
                None if e.attribute == "base" => o.put("code", "custom").put("message", e.message.as_str()),
                None => o
                    .put("code", "custom")
                    .put("field", e.attribute)
                    .put("message", format!("{} {}", e.attribute, e.message)),
            }
        })
        .collect()
}

/// `api_error(resource, field, code, options)`: the options hash first, then
/// resource, field and code (error_dependency.rb:37-39).
pub fn api_error(message: Option<&str>, resource: &str, field: &str, code: &str) -> Obj {
    let mut o = Obj::default();
    if let Some(m) = message {
        o.set("message", m);
    }
    o.put("resource", resource).put("field", field).put("code", code)
}

// ------------------------------------------------------------------- bodies

/// URL bases for one repository.
pub struct Urls {
    /// `<api>/repos/<owner>/<name>`.
    pub api_repo: String,
    /// `<web>/<owner>/<name>`.
    pub html_repo: String,
}

impl Urls {
    pub fn new(cfg: &ApiConfig, web_base: &str, repo: &RepoInfo) -> Self {
        let path = legacy_encode(&format!("{}/{}", repo.owner_login, repo.name));
        Self { api_repo: format!("{}/repos/{path}", cfg.api_base), html_repo: format!("{web_base}/{path}") }
    }

    pub fn comment(&self, id: u64) -> String {
        format!("{}/pulls/comments/{id}", self.api_repo)
    }
}

fn side_name(s: Side) -> &'static str {
    match s {
        Side::Left => "LEFT",
        Side::Right => "RIGHT",
    }
}

/// What the serializer reads beside the comment and its thread.
pub struct CommentView<'a> {
    pub comment: &'a Comment,
    /// `None` for an orphaned comment.
    pub thread: Option<&'a Thread>,
    pub user: Value,
    pub author_association: String,
    pub reactions: &'a [Reaction],
}

/// `pull_request_review_comment_hash`. Only the `body` media part is
/// rendered (`mime_body_hash` without `html`/`text` params).
pub fn comment_hash(urls: &Urls, v: &CommentView<'_>) -> Obj {
    let c = v.comment;
    let t = v.thread;
    let url = urls.comment(c.id.0);
    let number = t.map_or(0, |t| t.pull_number.0);
    let pull_url = format!("{}/pulls/{number}", urls.api_repo);
    let html_url = format!("{}/pull/{number}#discussion_r{}", urls.html_repo, c.id.0);
    let link = |href: &str| Obj::default().put("href", href);
    let mut o = Obj::default()
        .put("url", url.as_str())
        .put("pull_request_review_id", c.review.0)
        .put("id", c.id.0)
        .put("node_id", repo_scoped_node_id("PRRC", c.repo, c.id.0))
        .put("diff_hunk", t.and_then(|t| t.diff_hunk.clone()).unwrap_or_default())
        .put("path", t.map(|t| Value::from(t.path.as_str())).unwrap_or(Value::Null))
        .put("commit_id", t.map(|t| Value::from(t.commit_id.as_str())).unwrap_or(Value::Null))
        .put("original_commit_id", t.map(|t| Value::from(t.original_commit_id.as_str())).unwrap_or(Value::Null))
        .put("user", v.user.clone())
        .put("body", c.body.as_str())
        .put("created_at", xmlschema(c.created_at))
        .put("updated_at", xmlschema(c.updated_at))
        .put("html_url", html_url.as_str())
        .put("pull_request_url", pull_url.as_str())
        .put(
            "_links",
            Obj::default()
                .put("self", link(&url))
                .put("html", link(&html_url))
                .put("pull_request", link(&pull_url)),
        );
    let counts = ReactionCounts(v.reactions.iter().filter(|r| !r.user_hidden).fold(
        std::collections::BTreeMap::new(),
        |mut m, r| {
            *m.entry(r.emotion).or_insert(0) += 1;
            m
        },
    ));
    o.set("reactions", rollup(&counts, &format!("{url}/reactions")));
    let opt = |n: Option<u32>| n.map(Value::from).unwrap_or(Value::Null);
    match t {
        None => {
            o.set("start_line", Value::Null);
            o.set("original_start_line", Value::Null);
            o.set("start_side", Value::Null);
            o.set("line", 1);
            o.set("original_line", 1);
            o.set("side", Value::Null);
        }
        Some(t) => {
            o.set("start_line", opt(t.start_line));
            o.set("original_start_line", opt(t.original_start_line));
            o.set("start_side", t.start_side.map(|s| Value::from(side_name(s))).unwrap_or(Value::Null));
            o.set("line", if t.on_line() { opt(t.line) } else { Value::from(1) });
            o.set("original_line", if t.on_line() { opt(t.original_line) } else { Value::from(1) });
            o.set("side", side_name(t.side()));
        }
    }
    if let Some(r) = c.reply_to {
        o.set("in_reply_to_id", r.0);
    }
    o.set("author_association", v.author_association.as_str());
    o.set("original_position", t.and_then(|t| t.original_position).unwrap_or(1));
    o.set("position", t.and_then(|t| t.position).unwrap_or(1));
    o.set(
        "subject_type",
        t.map(|t| {
            Value::from(match t.subject_type {
                SubjectType::Line => "line",
                SubjectType::File => "file",
            })
        })
        .unwrap_or(Value::Null),
    );
    o
}

/// `reactions_rollup`: url, total_count, then every emotion label.
pub fn rollup(counts: &ReactionCounts, url: &str) -> Obj {
    let r = counts.rollup(url);
    let mut o = Obj::default().put("url", r.url.as_str()).put("total_count", r.total_count);
    for (e, n) in &r.counts {
        o.set(e.label(), *n);
    }
    o
}

/// Reaction node id: template `[:rprrcr, repo_id, comment_id, reaction_id]`,
/// index 4 of `Platform::Objects::Reaction` (app/platform/objects/reaction.rb:60-71).
pub fn reaction_node_id(repo: RepoId, comment: u64, reaction: u64) -> String {
    let mut buf = vec![0x94, 0x04];
    msgpack_uint(&mut buf, repo.get());
    msgpack_uint(&mut buf, comment);
    msgpack_uint(&mut buf, reaction);
    format!("REA_{}", URL_SAFE_NO_PAD.encode(&buf))
}

/// `reaction_hash`.
pub fn reaction_hash(repo: RepoId, r: &Reaction, user: Value) -> Obj {
    Obj::default()
        .put("id", r.id.0)
        .put("node_id", reaction_node_id(repo, r.comment.0, r.id.0))
        .put("user", user)
        .put("content", r.emotion.label())
        .put("created_at", xmlschema(r.created_at))
}

/// The emotion for a REST label (`Emotion.find_by_label`).
pub fn emotion(label: &str) -> Option<Emotion> {
    Emotion::from_label(label)
}
