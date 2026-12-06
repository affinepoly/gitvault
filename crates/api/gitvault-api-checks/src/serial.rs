//! Response bodies, in legacy key order.

use serde::Serialize;
use serde_json::Value;

use gitvault_api::shared::node_id::repo_scoped_node_id;
use gitvault_checks::check::{CheckRun, CheckSuite};
use gitvault_checks::deployment::{Deployment, DeploymentStatus};
use gitvault_checks::status::CommitStatus;
use gitvault_core::ports::RepoInfo;
use gitvault_git::compare::CommitSummary;

use crate::common::{repo_api, repo_path, time};
use crate::ChecksBackend;

// ------------------------------------------------------------- statuses

/// `simple_status_hash` (`app/api/serializer/statuses_dependency.rb:16-31`).
/// Statuses are immutable, so `updated_at` is `created_at`.
#[derive(Serialize)]
pub struct SimpleStatus {
    url: String,
    avatar_url: Option<String>,
    id: u64,
    node_id: String,
    state: &'static str,
    description: Option<String>,
    target_url: Option<String>,
    context: String,
    created_at: String,
    updated_at: String,
}

/// `status_hash` (statuses_dependency.rb:39-46).
#[derive(Serialize)]
pub struct StatusBody {
    #[serde(flatten)]
    simple: SimpleStatus,
    creator: Value,
}

pub fn simple_status<B: ChecksBackend>(b: &B, repo: &RepoInfo, s: &CommitStatus) -> SimpleStatus {
    SimpleStatus {
        url: format!("{}/statuses/{}", repo_api(b, repo), s.sha.as_str()),
        avatar_url: b.avatar_url(s.creator_id, s.integration_id),
        id: s.id,
        // `StatusContext`, template `[rsc, repo_id, id]` (app/platform/objects/status_context.rb:36).
        node_id: repo_scoped_node_id("SC", repo.id, s.id),
        state: s.state.as_str(),
        description: s.description.clone(),
        target_url: s.target_url.clone(),
        context: s.context.clone(),
        created_at: time(s.created_at),
        updated_at: time(s.created_at),
    }
}

pub fn status<B: ChecksBackend>(b: &B, repo: &RepoInfo, s: &CommitStatus) -> StatusBody {
    StatusBody { simple: simple_status(b, repo, s), creator: b.user_json(s.creator_id) }
}

/// `combined_status_hash` (statuses_dependency.rb:54-71).
#[derive(Serialize)]
pub struct CombinedBody {
    pub state: &'static str,
    pub statuses: Vec<SimpleStatus>,
    pub sha: String,
    pub total_count: u64,
    pub repository: Value,
    pub commit_url: String,
    pub url: String,
}

// ------------------------------------------------------------- checks

/// `simple_commit_hash` (`app/api/serializer/commits_dependency.rb:8-24`).
#[derive(Serialize)]
pub struct SimpleCommit {
    id: String,
    tree_id: String,
    message: String,
    timestamp: String,
    author: NameEmail,
    committer: NameEmail,
}

#[derive(Serialize)]
struct NameEmail {
    name: String,
    email: String,
}

pub fn simple_commit(c: &CommitSummary) -> SimpleCommit {
    SimpleCommit {
        id: c.oid.as_str().to_owned(),
        tree_id: c.tree.as_str().to_owned(),
        message: c.message.clone(),
        timestamp: gitvault_api::shared::time::xmlschema(c.committer.time),
        author: NameEmail { name: c.author.name.clone(), email: c.author.email.clone() },
        committer: NameEmail { name: c.committer.name.clone(), email: c.committer.email.clone() },
    }
}

/// `check_suite_hash` (`app/api/serializer/checks_dependency.rb:15-55`).
/// Pushes, pull requests and suite external ids are not modelled: `head_branch`,
/// `before` and `after` are `null`, `pull_requests` is empty; `updated_at`
/// is the last state change.
#[derive(Serialize)]
pub struct SuiteBody {
    id: u64,
    node_id: String,
    head_branch: Option<String>,
    head_sha: String,
    status: &'static str,
    conclusion: Option<&'static str>,
    url: String,
    before: Option<String>,
    after: Option<String>,
    pull_requests: Vec<Value>,
    app: Value,
    created_at: String,
    updated_at: String,
    rerequestable: bool,
    runs_rerequestable: bool,
    latest_check_runs_count: usize,
    check_runs_url: String,
    head_commit: Option<SimpleCommit>,
    repository: Value,
}

pub fn suite<B: ChecksBackend>(
    b: &B,
    repo: &RepoInfo,
    s: &CheckSuite,
    latest_runs: usize,
    head: Option<&CommitSummary>,
) -> SuiteBody {
    let url = format!("{}/check-suites/{}", repo_api(b, repo), s.id);
    SuiteBody {
        id: s.id,
        // template `[rcs, repo_id, id]` (app/platform/objects/check_suite.rb:10).
        node_id: repo_scoped_node_id("CS", repo.id, s.id),
        head_branch: None,
        head_sha: s.head_sha.as_str().to_owned(),
        status: s.status.as_str(),
        conclusion: s.conclusion.map(|c| c.as_str()),
        check_runs_url: format!("{url}/check-runs"),
        url,
        before: None,
        after: None,
        pull_requests: Vec::new(),
        app: b.app_json(s.app_id),
        created_at: time(s.created_at),
        updated_at: time(s.completed_at.or(s.started_at).unwrap_or(s.created_at).max(s.created_at)),
        rerequestable: s.rerequestable,
        runs_rerequestable: s.check_runs_rerunnable,
        latest_check_runs_count: latest_runs,
        head_commit: head.map(simple_commit),
        repository: b.repository_json(repo),
    }
}

/// `check_suites_hash` (checks_dependency.rb:57-67).
#[derive(Serialize)]
pub struct SuitesBody {
    pub total_count: usize,
    pub check_suites: Vec<SuiteBody>,
}

#[derive(Serialize)]
struct OutputBody {
    title: Option<String>,
    summary: Option<String>,
    text: Option<String>,
    annotations_count: u64,
    annotations_url: String,
}

#[derive(Serialize)]
struct SuiteRef {
    id: u64,
}

/// `check_run_hash` (checks_dependency.rb:74-111). Annotations are not
/// stored yet, so `annotations_count` is 0; `deployment` is left out.
#[derive(Serialize)]
pub struct RunBody {
    id: u64,
    name: String,
    node_id: String,
    head_sha: String,
    external_id: String,
    url: String,
    html_url: String,
    details_url: Option<String>,
    status: &'static str,
    conclusion: Option<&'static str>,
    started_at: Option<String>,
    completed_at: Option<String>,
    output: OutputBody,
    check_suite: SuiteRef,
    app: Value,
    pull_requests: Vec<Value>,
}

pub fn run<B: ChecksBackend>(b: &B, repo: &RepoInfo, r: &CheckRun, suite: &CheckSuite) -> RunBody {
    let url = format!("{}/check-runs/{}", repo_api(b, repo), r.id);
    RunBody {
        id: r.id,
        name: r.visible_name().to_owned(),
        // template `[rcr, repo_id, id]` (app/platform/objects/check_run.rb:10).
        node_id: repo_scoped_node_id("CR", repo.id, r.id),
        head_sha: suite.head_sha.as_str().to_owned(),
        external_id: r.external_id.clone().unwrap_or_default(),
        // `permalink` (packages/checks/app/models/check_run.rb:436-466), non-Actions run.
        html_url: format!("{}/{}/runs/{}", b.web_base(), repo_path(repo), r.id),
        details_url: r.details_url.clone(),
        status: r.status.as_str(),
        conclusion: r.conclusion.map(|c| c.as_str()),
        started_at: r.started_at.map(time),
        completed_at: r.completed_at.map(time),
        output: OutputBody {
            title: r.output.title.clone(),
            summary: r.output.summary.clone(),
            text: r.output.text.clone(),
            annotations_count: 0,
            annotations_url: format!("{url}/annotations"),
        },
        url,
        check_suite: SuiteRef { id: r.check_suite_id },
        app: b.app_json(suite.app_id),
        pull_requests: Vec::new(),
    }
}

/// `check_runs_hash` (checks_dependency.rb:118-129).
#[derive(Serialize)]
pub struct RunsBody {
    pub total_count: usize,
    pub check_runs: Vec<RunBody>,
}

// ------------------------------------------------------------- deployments

/// `deployment_hash` (`app/api/serializer/deployments_dependency.rb:11-49`).
/// `updated_at` is `created_at` (the row's update time is not modelled).
#[derive(Serialize)]
pub struct DeploymentBody {
    url: String,
    id: u64,
    node_id: String,
    task: String,
    original_environment: Option<String>,
    environment: Option<String>,
    description: Option<String>,
    created_at: String,
    updated_at: String,
    statuses_url: String,
    repository_url: String,
    creator: Value,
    sha: String,
    #[serde(rename = "ref")]
    git_ref: String,
    payload: Value,
    transient_environment: bool,
    production_environment: bool,
    performed_via_gitvault_app: Value,
}

pub fn deployment<B: ChecksBackend>(b: &B, repo: &RepoInfo, d: &Deployment) -> DeploymentBody {
    let repository_url = repo_api(b, repo);
    let url = format!("{repository_url}/deployments/{}", d.id);
    DeploymentBody {
        statuses_url: format!("{url}/statuses"),
        url,
        id: d.id,
        // template `[rde, repo_id, id]` (app/platform/objects/deployment.rb:10).
        node_id: repo_scoped_node_id("DE", repo.id, d.id),
        task: d.task.clone(),
        original_environment: d.environment.clone(),
        environment: d.latest_environment.clone(),
        description: d.description.clone(),
        created_at: time(d.created_at),
        updated_at: time(d.created_at),
        repository_url,
        creator: b.user_json(d.creator_id),
        sha: d.sha.as_str().to_owned(),
        // `Deployment#ref` falls back to the default branch (deployment.rb:217-219).
        git_ref: d.git_ref.clone().unwrap_or_else(|| repo.default_branch.clone()),
        // `json_payload`: decoded payload, `{}` when missing or unparsable (deployment.rb:208-212).
        payload: d
            .payload
            .as_deref()
            .and_then(|p| serde_json::from_str(p).ok())
            .unwrap_or_else(|| Value::Object(Default::default())),
        transient_environment: d.transient_environment,
        production_environment: d.production_environment,
        performed_via_gitvault_app: d.integration_id.map_or(Value::Null, |i| b.app_json(i)),
    }
}

/// `deployment_status_hash` (`app/api/serializer/deployment_statuses_dependency.rb:11-40`).
#[derive(Serialize)]
pub struct DeploymentStatusBody {
    url: String,
    id: u64,
    node_id: String,
    state: &'static str,
    creator: Value,
    description: String,
    environment: Option<String>,
    target_url: String,
    created_at: String,
    updated_at: String,
    deployment_url: String,
    repository_url: String,
    environment_url: String,
    log_url: String,
    performed_via_gitvault_app: Value,
}

pub fn deployment_status<B: ChecksBackend>(b: &B, repo: &RepoInfo, s: &DeploymentStatus) -> DeploymentStatusBody {
    let repository_url = repo_api(b, repo);
    let deployment_url = format!("{repository_url}/deployments/{}", s.deployment_id);
    DeploymentStatusBody {
        url: format!("{deployment_url}/statuses/{}", s.id),
        id: s.id,
        // template `[rdes, repo_id, id]` (app/platform/objects/deployment_status.rb:10).
        node_id: repo_scoped_node_id("DES", repo.id, s.id),
        state: s.state.as_str(),
        creator: b.user_json(s.creator_id),
        description: s.description.clone().unwrap_or_default(),
        environment: s.environment.clone(),
        target_url: s.log_url.clone().unwrap_or_default(),
        created_at: time(s.created_at),
        updated_at: time(s.created_at),
        deployment_url,
        repository_url,
        environment_url: s.environment_url.clone().unwrap_or_default(),
        log_url: s.log_url.clone().unwrap_or_default(),
        performed_via_gitvault_app: s.integration_id.map_or(Value::Null, |i| b.app_json(i)),
    }
}
