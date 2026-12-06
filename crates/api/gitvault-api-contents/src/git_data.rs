//! Git data writes: create blob (`app/api/git_blobs.rb:44`), tree
//! (`git_trees.rb:130`), commit (`git_commits.rb:28`) and tag
//! (`git_tags.rb:27`). These write objects only; no ref moves.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde::Serialize;
use serde_json::{Map, Value};

use gitvault_api::git_objects::serial;
use gitvault_api::response::json_response;
use gitvault_api::shared::request::Authed;
use gitvault_core::ports::{HookOutcome, PreReceiveHooks, RefReader, RepoInfo};
use gitvault_core::refs::{ObjectType, Oid, RefName, UpdateRef};
use gitvault_git::objects::{Lookup, ObjectReader};
use gitvault_git_write::{NewCommit, NewTag, ObjectWriter, TreeChange};

use crate::common::{self, api_error, required_string, Fail, Result};
use crate::ContentsBackend;

const BLOB_DOC: &str = "/rest/git/blobs#create-a-blob";
const TREE_DOC: &str = "/rest/git/trees#create-a-tree";

/// `VALID_TREE_MODES` (`git_trees.rb:30`).
const VALID_TREE_MODES: &[&str] = &["100644", "100755", "040000", "160000", "120000"];

/// The steps every git data write starts with: the caller, `find_repo!` +
/// `control_access`, `ensure_repo_content!`, `ensure_repo_writable!`.
async fn prologue<B: ContentsBackend>(
    b: &B,
    auth: &Authed,
    headers: &HeaderMap,
    id: &str,
) -> Result<(gitvault_core::auth::Principal, RepoInfo)> {
    let p = common::principal(b, auth, headers)?;
    let repo = common::writable_repo(b, &p, id).await?;
    common::ensure_content(b, &repo).await?;
    common::ensure_writable(&repo)?;
    Ok((p, repo))
}

// ---------------------------------------------------------------- blobs

#[derive(Serialize)]
struct NewBlobBody {
    sha: String,
    url: String,
}

/// git/create-blob: `POST /repositories/{id}/git/blobs` with `content` and
/// `encoding` (`utf-8`, the default, or `base64`).
pub async fn create_blob<B: ContentsBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    common::respond(&cfg, async {
        let b = &*b;
        let (_, repo) = prologue(b, &auth, &headers, &id).await?;
        // receive_with_schema("git-blob", "create", skip_validation: true)
        let data = common::parse_object(&body, true)?;
        let content = match data.get("content") {
            None | Some(Value::Null) => {
                return Err(Fail::status(422)
                    .errors(Value::Array(vec![api_error("Blob", "content", "missing_field")]))
                    .doc(BLOB_DOC))
            }
            Some(Value::String(s)) => s.clone(),
            Some(_) => {
                return Err(Fail::validation("content must be a string")
                    .errors(Value::Array(vec![api_error("Blob", "content", "invalid")]))
                    .doc(BLOB_DOC))
            }
        };
        let bytes = if data.get("encoding").and_then(Value::as_str) == Some("base64") {
            ruby_decode64(&content)
        } else {
            content.into_bytes()
        };
        let sha = b.writer().write_blob(repo.id, &bytes).await?;
        let urls = common::urls(b, &repo);
        let body = NewBlobBody {
            url: urls.url(&format!("/repos/{}/git/blobs/{}", urls.repo_path, sha.as_str())),
            sha: sha.as_str().to_owned(),
        };
        Ok(json_response(StatusCode::CREATED, &body))
    })
    .await
}

/// Ruby `Base64.decode64`: lenient, skips characters outside the alphabet
/// and stops at padding.
fn ruby_decode64(s: &str) -> Vec<u8> {
    let mut clean: String = s.chars().take_while(|c| *c != '=').filter(|c| c.is_ascii_alphanumeric() || *c == '+' || *c == '/').collect();
    // A dangling single character cannot decode; Ruby drops it.
    if clean.len() % 4 == 1 {
        clean.pop();
    }
    let padded = match clean.len() % 4 {
        2 => format!("{clean}=="),
        3 => format!("{clean}="),
        _ => clean,
    };
    STANDARD.decode(padded).unwrap_or_default()
}

// ---------------------------------------------------------------- trees

/// git/create-tree: `POST /repositories/{id}/git/trees` with `tree` entries
/// (`path`, `mode`, `type`, and `sha` or `content`; `sha: null` deletes) and
/// an optional `base_tree`.
pub async fn create_tree<B: ContentsBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    common::respond(&cfg, async {
        let b = &*b;
        let (p, repo) = prologue(b, &auth, &headers, &id).await?;
        let data = common::parse_object(&body, true)?;
        // Array(data["tree"])
        let entries: Vec<Value> = match data.get("tree") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(a)) => a.clone(),
            Some(other) => vec![other.clone()],
        };
        if entries.is_empty() {
            return Err(Fail::validation("Invalid tree info").doc(TREE_DOC));
        }
        let mut changes = Vec::with_capacity(entries.len());
        for entry in entries {
            let Value::Object(mut e) = entry else {
                return Err(Fail::validation("Invalid tree info"));
            };
            validate_tree_entry(b, &repo, &mut e).await?;
            let path = e.get("path").and_then(Value::as_str).unwrap_or("").to_owned();
            let sha = e.get("sha").and_then(Value::as_str).and_then(Oid::new);
            let content = e.get("content").filter(|v| !v.is_null()).map(content_bytes);
            let mode = e.get("mode").and_then(Value::as_str).unwrap_or("").to_owned();
            match (sha, content) {
                (None, None) => changes.push(TreeChange::Delete { path }),
                (sha, content) => {
                    let oid = match (&sha, &content) {
                        (Some(s), _) => s.clone(),
                        (None, Some(c)) => b.writer().hash_blob(repo.id, c).await?,
                        (None, None) => unreachable!(),
                    };
                    if common::is_workflow_file(&path) {
                        common::ensure_file_writable(b, &p, &repo, &path, &oid).await?;
                    }
                    changes.push(match (sha, content) {
                        (Some(oid), _) => TreeChange::Object { path, mode, oid },
                        (None, Some(data)) => TreeChange::Content { path, mode, data },
                        (None, None) => unreachable!(),
                    });
                }
            }
        }
        let base = match data.get("base_tree").filter(|v| !v.is_null()) {
            None => None,
            Some(v) => Some(
                resolve_treeish(b, &repo, v.as_str().unwrap_or(""))
                    .await?
                    .ok_or_else(|| Fail::validation("base_tree is not a valid tree oid").doc(TREE_DOC))?,
            ),
        };
        let sha = b.writer().write_tree(repo.id, base.as_ref(), &changes).await.map_err(|e| match e {
            gitvault_core::error::GitError::Protocol(m) => Fail::validation(m).doc(TREE_DOC),
            e => Fail::git(e),
        })?;
        let listing = b.objects().list_tree(repo.id, &sha, false).await?.found().ok_or_else(|| Fail::status(500))?;
        if listing.entries.is_empty() {
            return Err(Fail::not_found());
        }
        let urls = common::urls(b, &repo);
        Ok(json_response(StatusCode::CREATED, &serial::tree(&urls, sha.as_str(), &listing.entries, listing.truncated)))
    })
    .await
}

/// Tree entry `content` is stored as given (a string; other JSON as text).
fn content_bytes(v: &Value) -> Vec<u8> {
    match v {
        Value::String(s) => s.clone().into_bytes(),
        other => other.to_string().into_bytes(),
    }
}

/// `validate_tree_entry` (`git_trees.rb:283`), in the legacy order.
async fn validate_tree_entry<B: ContentsBackend>(b: &B, repo: &RepoInfo, e: &mut Map<String, Value>) -> Result<()> {
    let path = match e.get("path") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.replace('\0', ""),
        Some(other) => other.to_string(),
    };
    e.insert("path".into(), Value::String(path.clone()));
    if e.get("sha").and_then(Value::as_str).is_some_and(|s| s.trim().is_empty()) {
        e.insert("sha".into(), Value::Null);
    }
    // validate_tree_path
    if let Some(m) = common::validate_path(&path) {
        return Err(Fail::validation(format!("tree.path {m}")));
    }
    // validate_tree_has_sha_or_content
    let has_sha = e.contains_key("sha");
    let has_content = e.get("content").is_some_and(|v| !v.is_null());
    if has_sha == has_content {
        return Err(Fail::validation("Must supply either tree.sha or tree.content. Request will be rejected if both are present."));
    }
    // validate_tree_has_valid_sha
    if let Some(sha) = e.get("sha").filter(|v| !v.is_null()) {
        let ty = e.get("type").and_then(Value::as_str).unwrap_or("");
        let raw = sha.as_str().map(str::to_owned).unwrap_or_else(|| sha.to_string());
        let invalid = match Oid::new(&raw).filter(|o| o.as_str().len() == 40) {
            None => true,
            // Only the format is checked for submodule entries.
            Some(_) if ty == "commit" => false,
            Some(oid) => match b.refs().object_type(repo.id, &oid).await? {
                None => true,
                Some(actual) => !ty.is_empty() && actual.as_str() != ty,
            },
        };
        if invalid {
            return Err(Fail::validation(format!("tree.sha {raw} is not a valid {ty}")));
        }
    }
    // validate_tree_mode
    let mode = e.get("mode").and_then(Value::as_str);
    if !mode.is_some_and(|m| VALID_TREE_MODES.contains(&m)) {
        return Err(Fail::validation("Must supply a valid tree.mode"));
    }
    if mode == Some("040000") && e.contains_key("content") {
        return Err(Fail::validation("A subdirectory may not have content"));
    }
    Ok(())
}

/// `resolve_treeish`: a tree, or a commit's tree; anything else is `None`.
async fn resolve_treeish<B: ContentsBackend>(b: &B, repo: &RepoInfo, rev: &str) -> Result<Option<Oid>> {
    let Some(oid) = b.objects().resolve(repo.id, rev).await? else { return Ok(None) };
    Ok(match b.objects().object_info(repo.id, &oid).await? {
        Some((ObjectType::Tree, _)) => Some(oid),
        Some((ObjectType::Commit, _)) => b.objects().read_commit(repo.id, &oid).await?.found().map(|c| c.tree),
        _ => None,
    })
}

// ---------------------------------------------------------------- commits

/// git/create-commit: `POST /repositories/{id}/git/commits` with `message`,
/// `tree`, `parents`, `author`, `committer` and `signature`.
pub async fn create_commit<B: ContentsBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    common::respond(&cfg, async {
        let b = &*b;
        let (p, repo) = prologue(b, &auth, &headers, &id).await?;
        // receive_with_schema("git-commit", "create-legacy")
        let data = common::parse_object(&body, true)?;
        let message = required_string(&data, "message")?;
        required_string(&data, "tree")?;
        let signature = common::optional_string(&data, "signature")?;
        let tree = common::sha_param(&data, "tree")?;
        match b.objects().object_info(repo.id, &tree).await? {
            None => return Err(Fail::validation("Tree SHA does not exist")),
            Some((ObjectType::Tree, _)) => {}
            Some(_) => return Err(Fail::validation("Tree SHA is not a tree object")),
        }

        // Array(data["parents"])
        let raw_parents: Vec<Value> = match data.get("parents") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(a)) => a.clone(),
            Some(v) => vec![v.clone()],
        };
        let mut parents = Vec::with_capacity(raw_parents.len());
        for v in &raw_parents {
            let oid = v.as_str().filter(|s| s.len() == 40).and_then(Oid::new).ok_or_else(|| {
                Fail::validation("Each SHA in the 'parents' parameter must be exactly 40 characters and contain only [0-9a-f].")
            })?;
            parents.push(oid);
        }
        for oid in &parents {
            if b.refs().object_type(repo.id, oid).await? != Some(ObjectType::Commit) {
                return Err(Fail::validation("Parent SHA does not exist or is not a commit object"));
            }
        }

        let now = common::now(b);
        let me = common::ident(b.git_author(&p), now.clone());
        let author = if data.get("author").is_some_and(|v| !v.is_null()) {
            common::git_actor(&data, "author", now.clone())?
        } else {
            me
        };
        // Bot web-commit signing (`sign_commit`) is not ported: the committer
        // is the given one or the author.
        let committer = if data.get("committer").is_some_and(|v| !v.is_null()) {
            common::git_actor(&data, "committer", now)?
        } else {
            author.clone()
        };
        let new = NewCommit { tree, parents, author, committer, message, signature };
        let oid = b.writer().write_commit(repo.id, &new).await.map_err(|e| match e {
            gitvault_core::error::GitError::Protocol(_) => Fail::not_found(),
            e => Fail::git(e),
        })?;
        let commit = b.objects().read_commit(repo.id, &oid).await?.found().ok_or_else(|| Fail::status(500))?;
        let urls = common::urls(b, &repo);
        Ok(json_response(StatusCode::CREATED, &serial::git_commit(&urls, &commit)))
    })
    .await
}

// ---------------------------------------------------------------- tags

/// git/create-tag: `POST /repositories/{id}/git/tags` with `tag`, `message`,
/// `object`, `type` and an optional `tagger`.
pub async fn create_tag<B: ContentsBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    common::respond(&cfg, async {
        let b = &*b;
        let (p, repo) = prologue(b, &auth, &headers, &id).await?;
        // receive_with_schema("git-tag", "create-legacy")
        let data = common::parse_object(&body, true)?;
        let message = required_string(&data, "message")?;
        required_string(&data, "object")?;
        let tag = required_string(&data, "tag")?;
        required_string(&data, "type")?;
        let object = common::sha_param(&data, "object")?;
        let now = common::now(b);
        let tagger = if data.get("tagger").is_some_and(|v| !v.is_null()) {
            common::git_actor(&data, "tagger", now)?
        } else {
            common::ident(b.git_author(&p), now)
        };
        // `Git::Ref.well_formed?(data[:tag])`
        let name = RefName::new(&format!("refs/tags/{tag}")).map_err(|_| Fail::validation("Could not verify tag name"))?;

        // `check_custom_hooks(null_oid, object, "refs/tags/<tag>")`: the
        // pre-receive hooks see a tag creation; no ref is written.
        let cmd = UpdateRef::new(repo.id, name, common::zero_oid(), object.clone()).map_err(|_| Fail::status(422))?;
        if let HookOutcome::Rejected { output } = b.hooks().run(&cmd, &p).await? {
            return Err(Fail::validation(format!("Could not create tag because a Git pre-receive hook failed.\n\n{output}")));
        }

        let verify = || Fail::validation("Could not verify object");
        let target_type = b.refs().object_type(repo.id, &object).await?.ok_or_else(verify)?;
        // `sanitize_tagger`: the time is clamped to 0..=4102444799 (local time).
        let mut tagger = tagger;
        tagger.time = tagger.time.clamp(0, 4_102_444_799);
        let new = NewTag { name: tag, target: object, target_type, tagger, message };
        let oid = b.writer().write_tag(repo.id, &new).await.map_err(|_| verify())?;
        let tag = match b.objects().read_tag(repo.id, &oid).await? {
            Lookup::Found(t) => t,
            _ => return Err(Fail::status(500)),
        };
        let urls = common::urls(b, &repo);
        Ok(json_response(StatusCode::CREATED, &serial::tag(&urls, &tag)))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode64_is_lenient() {
        assert_eq!(ruby_decode64("aGk="), b"hi");
        assert_eq!(ruby_decode64("aG\nk"), b"hi");
        assert_eq!(ruby_decode64("aGk*"), b"hi");
    }
}
