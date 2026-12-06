//! End to end: `UpdateRefService` over a real bare repository, with classic
//! branch protection fed by `ChecksStatusOracle` and a pull request merge
//! origin.

use std::collections::HashSet;
use std::path::Path;
use std::process::{Command, Stdio};

use gitvault_checks::memory::{MemChecks, MemStatuses};
use gitvault_checks::service::create_status;
use gitvault_checks::status::{NewStatus, PerShaLimit};
use gitvault_checks::ChecksStatusOracle;
use gitvault_core::auth::Principal;
use gitvault_core::error::{Rejection, ServiceError};
use gitvault_core::memory::{AllowAll, MemDb, MemHooks, MemProtections, MemReconcile, MemRulesets};
use gitvault_core::ports::RefStore;
use gitvault_core::protection::{BranchProtection, Enforcement, PullRequestRule};
use gitvault_core::refs::{Oid, PullRequestMerge, RefName, ReviewVerdict, UpdateRef, WriteOrigin};
use gitvault_core::{RepoId, UpdateRefService};
use gitvault_git::{FlatLocator, GitCli};

fn git(dir: &Path, args: &[&str], stdin: &str) -> String {
    use std::io::Write;
    let mut child = Command::new("git")
        .arg("--git-dir")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn git");
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "git {args:?} failed");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn rejected(message: &str) -> ServiceError {
    ServiceError::Rejected(Rejection::ProtectedBranch { message: message.into() })
}

#[tokio::test]
async fn status_checks_and_pull_request_merge_through_update_ref_service() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = RepoId::new(7).unwrap();
    let locator = FlatLocator::new(tmp.path());
    let dir = locator.path_for(repo);
    assert!(Command::new("git").args(["init", "--bare", "-q"]).arg(&dir).status().unwrap().success());

    // base <- feature (different tree); merge = (base, feature) with feature's tree.
    let blob = git(&dir, &["hash-object", "-w", "--stdin"], "hello\n");
    let empty_tree = git(&dir, &["mktree"], "");
    let tree = git(&dir, &["mktree"], &format!("100644 blob {blob}\ta.txt\n"));
    let base = git(&dir, &["commit-tree", &empty_tree, "-m", "base"], "");
    let feature = git(&dir, &["commit-tree", &tree, "-p", &base, "-m", "feature"], "");
    let merge = git(&dir, &["commit-tree", &tree, "-p", &base, "-p", &feature, "-m", "Merge pull request #1"], "");
    let (base, feature, merge) = (Oid::new(&base).unwrap(), Oid::new(&feature).unwrap(), Oid::new(&merge).unwrap());

    let store = GitCli::new(locator);
    let main = RefName::new("refs/heads/main").unwrap();
    git(&dir, &["update-ref", "refs/heads/main", base.as_str()], "");

    let prot = MemProtections::default();
    let mut bp = BranchProtection::new(1, "main");
    bp.required_status_checks = Some((Enforcement::Everyone, vec!["ci".into()]));
    bp.strict_required_status_checks = false;
    bp.pull_request = Some(PullRequestRule { enforcement: Enforcement::Everyone, allowances: HashSet::new() });
    prot.add(repo, bp);

    let (statuses, checks) = (MemStatuses::default(), MemChecks::default());
    let oracle = ChecksStatusOracle { statuses: &statuses, checks: &checks };
    let (db, rec, hooks, rules) = (MemDb::default(), MemReconcile::default(), MemHooks::default(), MemRulesets::default());
    let svc = UpdateRefService {
        refs: &store,
        tx: &db,
        reconcile: &rec,
        authz: &AllowAll,
        protections: &prot,
        hooks: &hooks,
        rulesets: &rules,
        status_checks: &oracle,
    };
    let actor = Principal::actor(5);
    let direct = || UpdateRef::new(repo, main.clone(), base.clone(), merge.clone()).unwrap();
    let pr_merge = |review: ReviewVerdict| {
        direct().with_origin(WriteOrigin::PullRequestMerge(PullRequestMerge {
            number: 1,
            head: feature.clone(),
            review,
            threads_resolved: true,
        }))
    };

    // A direct write: no pull request, no status.
    let err = svc.update_ref(&actor, direct()).await.unwrap_err();
    assert_eq!(err, rejected("Changes must be made through a pull request. Required status check \"ci\" is expected."));

    // The pull request merge with an approved review still needs "ci".
    let err = svc.update_ref(&actor, pr_merge(ReviewVerdict::Fulfilled)).await.unwrap_err();
    assert_eq!(err, rejected("Required status check \"ci\" is expected."));

    // "ci" fails on the head: legacy's per-check message.
    let status = |state: &str| NewStatus {
        repo,
        sha: feature.as_str().to_owned(),
        context: "ci".into(),
        state: state.into(),
        description: None,
        target_url: None,
        creator_id: 1,
        integration_id: None,
    };
    create_status(&statuses, status("failure"), PerShaLimit::Off, 1).await.unwrap();
    let err = svc.update_ref(&actor, pr_merge(ReviewVerdict::Fulfilled)).await.unwrap_err();
    assert_eq!(err, rejected("Required status check \"ci\" is failing."));

    // "ci" passes on the head, but the review requirement is not met.
    create_status(&statuses, status("success"), PerShaLimit::Off, 2).await.unwrap();
    let unmet = ReviewVerdict::NotFulfilled {
        message: "At least 1 approving review is required by reviewers with write access.".into(),
    };
    let err = svc.update_ref(&actor, pr_merge(unmet)).await.unwrap_err();
    assert_eq!(err, rejected("At least 1 approving review is required by reviewers with write access."));
    let suite = svc.evaluate_rules(&actor, &direct()).await.unwrap();
    assert_eq!(suite.failed_rule_types(), vec!["pull_request".to_owned()]);

    // Approved and green: the merge moves main in git and writes history.
    svc.update_ref(&actor, pr_merge(ReviewVerdict::Fulfilled)).await.unwrap();
    assert_eq!(store.current(repo, &main).await.unwrap(), Some(merge));
    assert_eq!(db.records().len(), 1);
}
