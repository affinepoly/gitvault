//! Contents API writes (`app/api/repository_contents.rb`): create or update
//! a file (`:126`) and delete a file (`:259`). Each appends one commit to a
//! branch (`Git::Ref#append_commit`, `packages/refs/app/models/git/ref.rb:650`)
//! and moves the branch through `UpdateRefService`.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde::Serialize;
use serde_json::{Map, Value};

use gitvault_api::git_objects::serial::{self, ContentBody, ContentCtx, GitCommitBody};
use gitvault_api::response::json_response;
use gitvault_api::shared::request::Authed;
use gitvault_core::auth::Principal;
use gitvault_core::error::{GitError, Rejection, ServiceError};
use gitvault_core::ports::{RefReader, RefStore, RepoInfo};
use gitvault_core::protection::AUTHORIZATION_DOCS_PLACEHOLDER;
use gitvault_core::refs::{ObjectType, Oid, RefName, UpdateRef};
use gitvault_git::objects::{ObjectReader, TreeEntry};
use gitvault_git_write::{Ident, NewCommit, ObjectWriter, TreeChange};

use crate::common::{self, api_error, invalid_request, optional_string, required_string, Fail, Result};
use crate::ContentsBackend;

const PROTECTED_DOC: &str = "/articles/about-protected-branches";

/// `contents_crud_hash` (`serializer/repositories_dependency.rb:1559`).
#[derive(Serialize)]
struct CrudBody {
    content: Option<ContentBody>,
    commit: GitCommitBody,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Create,
    Update,
    Delete,
}

impl Op {
    fn word(self) -> &'static str {
        match self {
            Op::Create => "create",
            Op::Update => "update",
            Op::Delete => "delete",
        }
    }
}

/// repos/create-or-update-file-contents: `PUT /repositories/{id}/contents/{*path}`.
pub async fn put_file<B: ContentsBackend>(
    State(b): State<Arc<B>>,
    Path((id, path)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    common::respond(&cfg, async {
        let b = &*b;
        let p = common::principal(b, &auth, &headers)?;
        // control_access :update_file, ensure_repo_writable!
        let repo = common::writable_repo(b, &p, &id).await?;
        common::ensure_writable(&repo)?;
        check_path(&path)?;
        let data = common::parse_object(&body, true)?;

        // ensure_file_writable! with the given sha, or the new blob's id.
        let content = decode_content(data.get("content"))?;
        let oid = match data.get("sha").and_then(Value::as_str) {
            Some(s) => Oid::new(s),
            None => Some(b.writer().hash_blob(repo.id, &content).await?),
        };
        if let Some(oid) = &oid {
            common::ensure_file_writable(b, &p, &repo, &path, oid).await?;
        }

        let branch = branch_param(&data, &repo)?;
        let tip = branch_tip(b, &repo, &branch).await?;
        let present = match &tip {
            Some(t) => b.objects().entry_at(repo.id, t, &path).await?.is_some(),
            None => false,
        };
        let op = if present { Op::Update } else { Op::Create };
        // ensure_data_satisfies_schema!(attributes, "file", action)
        validate_schema(&data, op)?;
        let (author, committer) = metadata(b, &p, &data)?;

        let heads_empty = b.refs().list_refs(repo.id, "refs/heads/").await?.is_empty();
        // `repo.heads.find_or_build(branch)` for a first file in an empty repository.
        let tip = match tip {
            Some(t) => Some(t),
            None if op == Op::Create && heads_empty => None,
            None => return Err(Fail::not_found_branch(&branch)),
        };

        let mut mode = "100644".to_owned();
        if let Some(t) = &tip {
            if op == Op::Create && !valid_file_path(b, &repo, t, &path).await? {
                return Err(Fail::new(
                    409,
                    "Sorry, a file exists where you’re trying to create a subdirectory. Choose a new path and try again.",
                ));
            }
            if op == Op::Update {
                let entry = existing_blob(b, &repo, t, &path, &data).await?;
                mode = entry.mode;
            }
        }

        let change = TreeChange::Content { path: path.clone(), mode, data: content };
        let commit = append_commit(b, &p, &repo, &branch, tip, change, &data, author, committer, op).await?;
        let new_entry = b.objects().entry_at(repo.id, &commit, &path).await?.ok_or_else(|| Fail::status(500))?;
        let urls = common::urls(b, &repo);
        let content = ContentCtx { urls: &urls, git_ref: &branch }.file(&new_entry, None);
        let status = if op == Op::Create { StatusCode::CREATED } else { StatusCode::OK };
        crud_response(b, &repo, &commit, Some(content), status).await
    })
    .await
}

/// repos/delete-file: `DELETE /repositories/{id}/contents/{*path}`. The
/// parameters may also come from the query string (`commit_params_from_query`).
pub async fn delete_file<B: ContentsBackend>(
    State(b): State<Arc<B>>,
    Path((id, path)): Path<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    common::respond(&cfg, async {
        let b = &*b;
        let p = common::principal(b, &auth, &headers)?;
        let repo = common::writable_repo(b, &p, &id).await?;
        common::ensure_writable(&repo)?;
        check_path(&path)?;
        let mut data = common::parse_object(&body, false)?;
        merge_query_params(&mut data, &query);

        let branch = branch_param(&data, &repo)?;
        let tip = branch_tip(b, &repo, &branch).await?;
        let present = match &tip {
            Some(t) => b.objects().entry_at(repo.id, t, &path).await?.is_some(),
            None => false,
        };
        validate_schema(&data, Op::Delete)?;
        let heads_empty = b.refs().list_refs(repo.id, "refs/heads/").await?.is_empty();
        if tip.is_none() && !heads_empty {
            return Err(Fail::not_found_branch(&branch));
        }
        if !present {
            return Err(Fail::not_found());
        }
        let (author, committer) = metadata(b, &p, &data)?;
        let tip = tip.ok_or_else(|| Fail::not_found_branch(&branch))?;
        existing_blob(b, &repo, &tip, &path, &data).await?;

        let change = TreeChange::Delete { path: path.clone() };
        let commit = append_commit(b, &p, &repo, &branch, Some(tip), change, &data, author, committer, Op::Delete).await?;
        crud_response(b, &repo, &commit, None, StatusCode::OK).await
    })
    .await
}

impl Fail {
    fn not_found_branch(branch: &str) -> Self {
        Fail::new(404, format!("Branch {branch} not found"))
    }
}

/// `validate_path`: 422 `path <problem>` with an `invalid` error on `Commit.path`.
fn check_path(path: &str) -> Result<()> {
    match common::validate_path(path) {
        Some(m) => Err(Fail::validation(format!("path {m}")).errors(Value::Array(vec![api_error("Commit", "path", "invalid")]))),
        None => Ok(()),
    }
}

/// `decode_content`: strict Base64 once newlines are removed; missing is empty.
fn decode_content(v: Option<&Value>) -> Result<Vec<u8>> {
    let raw = v.and_then(Value::as_str).unwrap_or("");
    STANDARD.decode(raw.replace('\n', "")).map_err(|_| Fail::validation("content is not valid Base64"))
}

/// `(attributes["branch"] || repo.default_branch).to_s`.
fn branch_param(data: &Map<String, Value>, repo: &RepoInfo) -> Result<String> {
    Ok(optional_string(data, "branch")?.unwrap_or_else(|| repo.default_branch.clone()))
}

async fn branch_tip<B: ContentsBackend>(b: &B, repo: &RepoInfo, branch: &str) -> Result<Option<Oid>> {
    match RefName::new(&format!("refs/heads/{branch}")) {
        Ok(name) => Ok(b.refs().current(repo.id, &name).await?),
        Err(_) => Ok(None),
    }
}

/// The `file` schema (`schemas/v3/schemas/file.json`): create and update
/// need `content` and `message`, update also `sha`; delete needs `message`
/// and `sha`. `author` and `committer` need `name` and `email`.
fn validate_schema(data: &Map<String, Value>, op: Op) -> Result<()> {
    let required: &[&str] = match op {
        Op::Create => &["content", "message"],
        Op::Update => &["content", "message", "sha"],
        Op::Delete => &["message", "sha"],
    };
    for key in required {
        required_string(data, key)?;
    }
    for key in ["branch", "content", "message", "sha"] {
        optional_string(data, key)?;
    }
    for key in ["author", "committer"] {
        match data.get(key) {
            None | Some(Value::Null) => {}
            Some(Value::Object(o)) => {
                for f in ["email", "name"] {
                    required_string(o, f)?;
                }
            }
            Some(_) => return Err(invalid_request(&format!("\"{key}\" must be an object."))),
        }
    }
    Ok(())
}

/// `set_commit_metadata`: author and committer default to the caller; a
/// given committer is also the author unless an author is given.
fn metadata<B: ContentsBackend>(b: &B, p: &Principal, data: &Map<String, Value>) -> Result<(Ident, Ident)> {
    let now = common::now(b);
    let me = common::ident(b.git_author(p), now.clone());
    let (mut author, mut committer) = (me.clone(), me);
    if data.get("committer").is_some_and(|v| !v.is_null()) {
        committer = common::git_actor(data, "committer", now.clone())?;
        author = committer.clone();
    }
    if data.get("author").is_some_and(|v| !v.is_null()) {
        author = common::git_actor(data, "author", now)?;
    }
    Ok((author, committer))
}

/// `Repository#valid_file_path?`: no proper prefix of `path` may be a
/// non-directory entry.
async fn valid_file_path<B: ContentsBackend>(b: &B, repo: &RepoInfo, tip: &Oid, path: &str) -> Result<bool> {
    let segments: Vec<&str> = path.split('/').collect();
    for i in 1..segments.len() {
        let prefix = segments[..i].join("/");
        if let Some(e) = b.objects().entry_at(repo.id, tip, &prefix).await? {
            if e.object_type != ObjectType::Tree {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// The blob being replaced or removed: `<path> is not a file` (422) when it
/// is not a blob, `<path> does not match <sha>` (409) when `sha` differs.
async fn existing_blob<B: ContentsBackend>(
    b: &B,
    repo: &RepoInfo,
    tip: &Oid,
    path: &str,
    data: &Map<String, Value>,
) -> Result<TreeEntry> {
    let entry = b.objects().entry_at(repo.id, tip, path).await?.ok_or_else(Fail::not_found)?;
    if entry.object_type != ObjectType::Blob {
        return Err(Fail::validation(format!("{path} is not a file")));
    }
    let sha = data.get("sha").and_then(Value::as_str).unwrap_or("");
    if sha != entry.oid.as_str() {
        return Err(Fail::new(409, format!("{path} does not match {sha}")));
    }
    Ok(entry)
}

fn merge_query_params(data: &mut Map<String, Value>, q: &HashMap<String, String>) {
    for key in ["message", "sha", "branch"] {
        if let Some(v) = q.get(key) {
            data.insert(key.into(), Value::String(v.clone()));
        }
    }
    for who in ["author", "committer"] {
        let name = q.get(&format!("{who}.name"));
        let email = q.get(&format!("{who}.email"));
        if name.is_some() || email.is_some() {
            let mut o = Map::new();
            o.insert("name".into(), name.map_or(Value::Null, |s| Value::String(s.clone())));
            o.insert("email".into(), email.map_or(Value::Null, |s| Value::String(s.clone())));
            data.insert(who.into(), Value::Object(o));
        }
    }
}

/// `Ref#append_commit`: one commit with `change` on top of `tip` (none for a
/// new branch), then the branch update through `UpdateRefService`.
#[allow(clippy::too_many_arguments)]
async fn append_commit<B: ContentsBackend>(
    b: &B,
    p: &Principal,
    repo: &RepoInfo,
    branch: &str,
    tip: Option<Oid>,
    change: TreeChange,
    data: &Map<String, Value>,
    author: Ident,
    committer: Ident,
    op: Op,
) -> Result<Oid> {
    let base_tree = match &tip {
        Some(t) => Some(b.objects().read_commit(repo.id, t).await?.found().ok_or_else(|| Fail::status(500))?.tree),
        None => None,
    };
    let tree = b.writer().write_tree(repo.id, base_tree.as_ref(), std::slice::from_ref(&change)).await?;
    let message = data.get("message").and_then(Value::as_str).unwrap_or("").to_owned();
    let commit = NewCommit { tree, parents: tip.iter().cloned().collect(), author, committer, message, signature: None };
    let new = b.writer().write_commit(repo.id, &commit).await?;

    let name = RefName::new(&format!("refs/heads/{branch}")).map_err(|_| Fail::validation(format!("Branch {branch} is not a valid name")))?;
    let before = tip.unwrap_or_else(common::zero_oid);
    let cmd = UpdateRef::new(repo.id, name.clone(), before.clone(), new.clone()).map_err(|_| Fail::status(422))?;
    match common::service(b).update_ref(p, cmd).await {
        Ok(_) => Ok(new),
        Err(e) => Err(write_error(b, op, &name, &before, e)),
    }
}

/// The rescues around `append_commit` (`repository_contents.rb:211-235`,
/// `:306-328`).
fn write_error<B: ContentsBackend>(b: &B, op: Op, name: &RefName, before: &Oid, e: ServiceError) -> Fail {
    let action = op.word();
    match e {
        ServiceError::Rejected(Rejection::HookFailed { output }) => {
            Fail::new(409, format!("Could not {action} file because a Git pre-receive hook failed.\n\n{output}"))
        }
        ServiceError::Rejected(Rejection::ProtectedBranch { message }) => {
            let url = format!(
                "{}/repositories/configuring-branches-and-merges-in-your-repository/managing-protected-branches/about-protected-branches",
                b.config().docs_base
            );
            Fail::new(409, format!("Could not {action} file: {}", message.replace(AUTHORIZATION_DOCS_PLACEHOLDER, &url)))
                .doc(PROTECTED_DOC)
        }
        // `deliver_rule_violation_error(e, 409)` (PUT) and `e.detailed_message` (DELETE).
        ServiceError::Rejected(Rejection::RulesetViolation { message }) => Fail::new(409, message),
        // `Git::Ref::WorkflowUpdatePolicyError`: 403 with its message (PUT only;
        // DELETE adds no files, so the policy never refuses it).
        ServiceError::Rejected(Rejection::WorkflowUpdate { path, kind }) => {
            Fail::new(403, kind.workflow_prohibited_message(&path))
        }
        // `Git::Ref::InvalidName`: rescued as 409 by DELETE only; PUT has no rescue.
        ServiceError::Rejected(Rejection::InvalidName(m)) if op == Op::Delete => Fail::new(409, m),
        ServiceError::Rejected(Rejection::InvalidName(_)) => Fail::status(500),
        // `Git::Ref::ComparisonMismatch` (`refs_dependency.rb:57`).
        ServiceError::Git(GitError::RefMoved { actual }) => Fail::new(
            409,
            match actual {
                Some(a) => format!("{} is at {} but expected {}", name.as_str(), a.as_str(), before.as_str()),
                None => format!("{} expected to be at {}", name.as_str(), before.as_str()),
            },
        ),
        ServiceError::Unauthorized => Fail::not_found(),
        // DGit errors: 503 "Could not create/delete file. Please try again later."
        ServiceError::Git(GitError::Unreachable | GitError::Locked) => Fail::new(
            503,
            if op == Op::Delete { "Could not delete file. Please try again later." } else { "Could not create file. Please try again later." },
        ),
        e => gitvault_api::response::ApiError::from_service(&e).into(),
    }
}

async fn crud_response<B: ContentsBackend>(
    b: &B,
    repo: &RepoInfo,
    commit: &Oid,
    content: Option<ContentBody>,
    status: StatusCode,
) -> Result<Response> {
    let c = b.objects().read_commit(repo.id, commit).await?.found().ok_or_else(|| Fail::status(500))?;
    let urls = common::urls(b, repo);
    Ok(json_response(status, &CrudBody { content, commit: serial::git_commit(&urls, &c) }))
}
