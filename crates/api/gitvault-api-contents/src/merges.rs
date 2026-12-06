//! repos/merge: `POST /repositories/{id}/merges`
//! (`app/api/repository_branches.rb:102-176`, `Git::Ref#merge` in
//! `packages/refs/app/models/git/ref.rb:840`).

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};

use gitvault_api::git_objects::serial;
use gitvault_api::response::{json_response, ApiError};
use gitvault_api::shared::request::Authed;
use gitvault_core::error::{GitError, Rejection, ServiceError};
use gitvault_core::ports::{RefReader, RefStore};
use gitvault_core::protection::AUTHORIZATION_DOCS_PLACEHOLDER;
use gitvault_core::refs::{ObjectType, RefName, UpdateRef};
use gitvault_git::merge::{MergeRequest, MergeResult, Method};
use gitvault_git::objects::ObjectReader;
use gitvault_git_write::ObjectWriter;

use crate::common::{self, optional_string, required_string, Fail};
use crate::ContentsBackend;

const MERGE_DOC: &str = "/rest/branches/branches#merge-a-branch";

/// `Ref#merge` retries a moved base (`retrying`, 10 attempts).
const ATTEMPTS: usize = 10;

pub async fn merge<B: ContentsBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    common::respond(&cfg, async {
        let b = &*b;
        let p = common::principal(b, &auth, &headers)?;
        // find_repo!, control_access :merge_branch, ensure_repo_writable!
        let repo = common::writable_repo(b, &p, &id).await?;
        common::ensure_writable(&repo)?;
        // receive_with_schema("merge", "create-legacy")
        let data = common::parse_object(&body, true)?;
        let base = required_string(&data, "base")?;
        let head = required_string(&data, "head")?;
        let message = optional_string(&data, "commit_message")?;

        let not_found = |m: &str| Fail::new(404, m).doc(MERGE_DOC);
        // repo.heads.find(base)
        let base_name = RefName::new(&format!("refs/heads/{base}")).map_err(|_| not_found("Base does not exist"))?;
        if b.refs().current(repo.id, &base_name).await?.is_none() {
            return Err(not_found("Base does not exist"));
        }
        // repo.ref_to_sha(head), then `object_exists?(sha, "commit")` in Ref#merge.
        let head_oid = b.objects().resolve(repo.id, &head).await?.ok_or_else(|| not_found("Head does not exist"))?;
        if b.refs().object_type(repo.id, &head_oid).await? != Some(ObjectType::Commit) {
            return Err(not_found("Head does not exist"));
        }
        let message = message.unwrap_or_else(|| format!("Merge {head} into {base}"));

        for _ in 0..ATTEMPTS {
            let base_oid = b.refs().current(repo.id, &base_name).await?.ok_or_else(|| not_found("Base does not exist"))?;
            // `create_merge_commit` reports :already_merged when head is in base.
            if b.refs().is_ancestor(repo.id, &head_oid, &base_oid).await? {
                return Ok(StatusCode::NO_CONTENT.into_response());
            }
            let now = common::now(b);
            let req = MergeRequest {
                repo: repo.id,
                method: Method::Merge,
                base: base_oid.clone(),
                head: head_oid.clone(),
                message: message.clone(),
                author: common::ident(b.git_author(&p), now.clone()),
                committer: common::ident(b.web_committer(), now),
            };
            let merged = match b.writer().merge(&req).await? {
                MergeResult::Created(oid) => oid,
                MergeResult::Conflict { .. } => return Err(Fail::new(409, "Merge conflict").doc(MERGE_DOC)),
            };
            let cmd = UpdateRef::new(repo.id, base_name.clone(), base_oid, merged.clone()).map_err(|_| Fail::status(422))?;
            match common::service(b).update_ref(&p, cmd).await {
                Ok(_) => {
                    let c = b.objects().read_commit(repo.id, &merged).await?.found().ok_or_else(|| Fail::status(500))?;
                    let urls = common::urls(b, &repo);
                    let mut body = serial::repo_commit(&urls, &c);
                    gitvault_api::shared::commit::link_users(b, &mut body);
                    return Ok(json_response(StatusCode::CREATED, &body));
                }
                Err(ServiceError::Git(GitError::RefMoved { .. })) => continue,
                Err(e) => return Err(merge_error(b, e)),
            }
        }
        Err(Fail::new(500, "There was a problem performing the merge").doc(MERGE_DOC))
    })
    .await
}

/// The `Ref#merge` rescues and the endpoint's `case error`.
fn merge_error<B: ContentsBackend>(b: &B, e: ServiceError) -> Fail {
    let conflict = |m: String| Fail::new(409, m).doc(MERGE_DOC);
    match e {
        ServiceError::Rejected(Rejection::ProtectedBranch { message }) => {
            let url = format!(
                "{}/repositories/configuring-branches-and-merges-in-your-repository/managing-protected-branches/about-protected-branches",
                b.config().docs_base
            );
            conflict(message.replace(AUTHORIZATION_DOCS_PLACEHOLDER, &url))
        }
        ServiceError::Rejected(Rejection::RulesetViolation { message }) => conflict(message),
        ServiceError::Rejected(Rejection::WorkflowUpdate { path, kind }) => conflict(kind.workflow_prohibited_message(&path)),
        ServiceError::Rejected(Rejection::HookFailed { output }) => {
            Fail::validation(format!("Could not merge because a Git pre-receive hook failed.\n\n{output}")).doc(MERGE_DOC)
        }
        ServiceError::Unauthorized => Fail::not_found(),
        e @ ServiceError::Storage(_) => ApiError::from_service(&e).into(),
        _ => Fail::new(500, "There was a problem performing the merge").doc(MERGE_DOC),
    }
}
