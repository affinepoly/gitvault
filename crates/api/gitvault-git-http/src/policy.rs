//! Push policy and per-ref rejection messages.
//!
//! Legacy `RefUpdatesPolicy` (`packages/branch_protections/app/models/
//! ref_updates_policy.rb`) decides each ref of a push in two steps: a
//! few name-based policies (`check_normal_repo`), then the rule engine
//! (`check_rules`). Here the first step is [`precheck`]; the second is
//! gitvault-core's `UpdateRefService`, whose rejections [`rejection`] turns
//! into legacy's short reason (the `ng` line) and long message (shown as
//! `remote:` lines).
//!
//! Not ported: the private email policy (`GH007`, needs user emails), the
//! branch-rename-in-progress policy, the `svn` (slumlord) policy and fork
//! maintainer access (`check_maintainer_ref_access`).

use gitvault_core::error::{Rejection, ServiceError};
use gitvault_core::refs::{Oid, RefName, UpdateRef};
use gitvault_core::ports::RepoInfo;
use gitvault_core::protection::AUTHORIZATION_DOCS_PLACEHOLDER;

use crate::GitHttpSettings;

/// `RefUpdatesPolicy::ATOMIC_FAILURE_REASON`.
pub const ATOMIC_FAILURE_REASON: &str = "atomic transaction failed";
/// `GitAuth::CommitRefs::PERMISSION_DENIED`.
pub const PERMISSION_DENIED: &str = "permission denied";
/// `GitAuth::CommitRefs::HOOK_DECLINED`.
pub const HOOK_DECLINED: &str = "pre-receive hook declined";
/// `GitAuth::Ref#failed!`: the git write did not happen.
pub const FAILED: &str = "failed";
/// git receive-pack's reasons for objects that did not arrive.
pub const MISSING_OBJECTS: &str = "missing necessary objects";
pub const UNPACKER_ERROR: &str = "unpacker error";
pub const SHALLOW_UPDATE: &str = "shallow update not allowed";
/// `MergeQueue::READ_ONLY_REF_PREFIX`.
pub const MERGE_QUEUE_PREFIX: &str = "refs/gh/queue/";
/// `RefUpdatesPolicy::HIDDEN_REFS` / `HIDDEN_REF_PREFIXES`.
const HIDDEN_REFS: &[&str] = &["refs/pull", "refs/__gh__"];
const HIDDEN_REF_PREFIXES: &[&str] = &["refs/pull/", "refs/__gh__/"];

/// A ref update the push refuses: the `ng` reason and an optional message
/// for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Denied {
    pub reason: String,
    pub message: Option<String>,
}

impl Denied {
    pub fn short(reason: impl Into<String>) -> Self {
        Self { reason: reason.into(), message: None }
    }

    fn with_message(reason: impl Into<String>, message: String) -> Self {
        Self { reason: reason.into(), message: Some(message) }
    }
}

/// `RefUpdatesPolicy#check_normal_repo` for a normal repository, then the
/// `UpdateRef` the write path will check. A no-op command (old equals new)
/// yields `Ok(None)`: there is nothing to write.
pub fn precheck(repo: &RepoInfo, name: &str, old: &Oid, new: &Oid) -> Result<Option<UpdateRef>, Denied> {
    let funny = || Denied::with_message("funny refname", format!("refusing to create funny ref '{name}' remotely\n"));
    // `top_level_ref?` and `invalid_ref?`.
    if !name.starts_with("refs/") {
        return Err(funny());
    }
    let Ok(ref_name) = RefName::new(name) else { return Err(funny()) };
    let deletion = new.is_zero();
    if HIDDEN_REFS.contains(&name) || HIDDEN_REF_PREFIXES.iter().any(|p| name.starts_with(p)) {
        return Err(Denied::short("deny updating a hidden ref"));
    }
    if name.strip_prefix("refs/heads/") == Some(repo.default_branch.as_str()) {
        if deletion {
            return Err(Denied::short(format!("refusing to delete the current branch: {name}")));
        }
    } else if name.starts_with(MERGE_QUEUE_PREFIX) && repo.merge_queue_enabled {
        return Err(Denied::short("refusing to update a read-only ref"));
    }
    Ok(UpdateRef::new(repo.id, ref_name, old.clone(), new.clone()).ok())
}

/// The docs page the classic `authorization` rule links to (the same URL
/// the ref API substitutes for the placeholder).
pub fn about_protected_branches_url(settings: &GitHttpSettings) -> String {
    format!(
        "{}/repositories/configuring-branches-and-merges-in-your-repository/managing-protected-branches/about-protected-branches",
        settings.docs_base
    )
}

/// `Git::Ref::Update#ref_type` as legacy messages spell it.
fn ref_type(name: &str) -> &'static str {
    if name.starts_with("refs/tags/") {
        "tag"
    } else {
        "branch"
    }
}

/// The legacy rulesets page, `view_repository_rulesets_url(owner, repo, ref:)`.
pub fn rulesets_url(web_base: &str, repo: &RepoInfo, name: &str) -> String {
    format!("{web_base}/{}/{}/rules?ref={}", repo.owner_login, repo.name, query_escape(name))
}

fn query_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The legacy reason and message for an error from `UpdateRefService`.
pub fn rejection(err: &ServiceError, name: &str, repo: &RepoInfo, settings: &GitHttpSettings) -> Denied {
    let web_base = settings.web_base.as_str();
    match err {
        ServiceError::Unauthorized => Denied::short(PERMISSION_DENIED),
        ServiceError::Rejected(r) => match r {
            // `check_rules`, classic protections only: GH006.
            Rejection::ProtectedBranch { message } => {
                let kind = ref_type(name);
                let message = message.replace(AUTHORIZATION_DOCS_PLACEHOLDER, &about_protected_branches_url(settings));
                Denied::with_message(
                    format!("protected {kind} hook declined"),
                    format!("error: GH006: Protected {kind} update failed for {name}.\nerror: {message}\n"),
                )
            }
            // `check_rules`, a ruleset rule failed: GH013.
            Rejection::RulesetViolation { message } => {
                let details = message.strip_prefix("Repository rule violations found").unwrap_or(message).trim();
                let mut long = format!(
                    "error: GH013: Repository rule violations found for {name}.\nReview all repository rules at {}\n",
                    rulesets_url(web_base, repo, name)
                );
                if !details.is_empty() {
                    long.push_str(&format!("\n{details}\n\n"));
                }
                Denied::with_message("push declined due to repository rule violations", long)
            }
            // The `workflow_updates` run's message is the short reason.
            Rejection::WorkflowUpdate { path, kind } => Denied::short(kind.workflow_prohibited_message(path)),
            Rejection::HookFailed { output } => {
                let message = if output.is_empty() { None } else { Some(output.clone()) };
                Denied { reason: HOOK_DECLINED.into(), message }
            }
            Rejection::InvalidName(message) => Denied::short(message.clone()),
        },
        ServiceError::Domain(_)
        | ServiceError::Storage(_)
        | ServiceError::Git(_)
        | ServiceError::NotFound => Denied::short(FAILED),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitvault_core::auth::CredentialKind;
    use gitvault_core::ids::RepoId;

    const A: &str = "1111111111111111111111111111111111111111";
    const Z: &str = "0000000000000000000000000000000000000000";

    fn info() -> RepoInfo {
        RepoInfo {
            id: RepoId::new(3).unwrap(),
            owner_login: "acme".into(),
            name: "widgets".into(),
            default_branch: "main".into(),
            archived: false,
            locked: false,
            merge_queue_enabled: true,
        }
    }

    fn pre(name: &str, old: &str, new: &str) -> Result<Option<UpdateRef>, Denied> {
        precheck(&info(), name, &Oid::new(old).unwrap(), &Oid::new(new).unwrap())
    }

    #[test]
    fn name_policies() {
        let funny = pre("HEAD", Z, A).unwrap_err();
        assert_eq!(funny.reason, "funny refname");
        assert_eq!(funny.message.unwrap(), "refusing to create funny ref 'HEAD' remotely\n");
        assert_eq!(pre("refs/heads/a..b", Z, A).unwrap_err().reason, "funny refname");
        assert_eq!(pre("refs/pull/1/head", Z, A).unwrap_err().reason, "deny updating a hidden ref");
        assert_eq!(pre("refs/__gh__/x", Z, A).unwrap_err().reason, "deny updating a hidden ref");
        assert_eq!(
            pre("refs/heads/main", A, Z).unwrap_err().reason,
            "refusing to delete the current branch: refs/heads/main"
        );
        assert!(pre("refs/heads/main", Z, A).unwrap().is_some());
        assert_eq!(pre("refs/gh/queue/main/x", Z, A).unwrap_err().reason, "refusing to update a read-only ref");
        assert!(pre("refs/heads/topic", A, A).unwrap().is_none());
    }

    #[test]
    fn rejection_messages() {
        let i = info();
        let w = &GitHttpSettings {
            web_base: "https://gitvault.example".into(),
            docs_base: "https://docs.example".into(),
            ..GitHttpSettings::default()
        };
        let pb = ServiceError::Rejected(Rejection::ProtectedBranch { message: "Cannot force-push to this branch".into() });
        let d = rejection(&pb, "refs/heads/main", &i, w);
        assert_eq!(d.reason, "protected branch hook declined");
        assert_eq!(
            d.message.unwrap(),
            "error: GH006: Protected branch update failed for refs/heads/main.\nerror: Cannot force-push to this branch\n"
        );
        let rs = ServiceError::Rejected(Rejection::RulesetViolation {
            message: "Repository rule violations found\n\nCannot update this protected ref.".into(),
        });
        let d = rejection(&rs, "refs/heads/main", &i, w);
        assert_eq!(d.reason, "push declined due to repository rule violations");
        let m = d.message.unwrap();
        assert!(m.starts_with("error: GH013: Repository rule violations found for refs/heads/main.\n"));
        assert!(m.contains("https://gitvault.example/acme/widgets/rules?ref=refs%2Fheads%2Fmain"));
        assert!(m.contains("Cannot update this protected ref."));
        let wf = ServiceError::Rejected(Rejection::WorkflowUpdate {
            path: ".gitvault/workflows/ci.yml".into(),
            kind: CredentialKind::PersonalAccessToken,
        });
        assert_eq!(
            rejection(&wf, "refs/heads/x", &i, w).reason,
            "refusing to allow a Personal Access Token to create or update workflow `.gitvault/workflows/ci.yml` without `workflow` scope"
        );
        assert_eq!(rejection(&ServiceError::Unauthorized, "refs/heads/x", &i, w).reason, "permission denied");
        assert_eq!(rejection(&ServiceError::NotFound, "refs/heads/x", &i, w).reason, "failed");
        assert_eq!(rejection(&pb, "refs/tags/v1", &i, w).reason, "protected tag hook declined");
        let auth = ServiceError::Rejected(Rejection::ProtectedBranch {
            message: format!("You're not authorized to push to this branch. Visit {AUTHORIZATION_DOCS_PLACEHOLDER} for more information."),
        });
        let m = rejection(&auth, "refs/heads/main", &i, w).message.unwrap();
        assert!(m.contains("Visit https://docs.example/repositories/"), "{m}");
    }
}
