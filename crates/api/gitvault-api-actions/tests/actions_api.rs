use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_actions::run::{Conclusion, Execution, Job, Status, WorkflowRun};
use gitvault_actions::runners::{Label, LabelType, Runner, RunnerOwner, RunnerStatus};
use gitvault_actions::storage::Artifact;
use gitvault_actions::workflow::{Workflow, WorkflowState};
use gitvault_api::ApiConfig;
use gitvault_api_actions::ports::{JobDetails, RunDetails, WorkflowRow};
use gitvault_api_actions::{routes, MemActionsBackend};
use gitvault_core::auth::Action;
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RepoInfo;

const API: &str = "https://api.gitvault.test";
const NOW: i64 = 1_700_000_000;
const REPO: u64 = 7;

fn repo_id() -> RepoId {
    RepoId::new(REPO).unwrap()
}

fn run(id: u64, status: Status, conclusion: Option<Conclusion>) -> WorkflowRun {
    WorkflowRun {
        id,
        repository_id: REPO,
        workflow_id: 50,
        run_number: id,
        status,
        conclusion,
        created_at: NOW - 3_600,
        updated_at: NOW - 3_600,
        cancelled_at: None,
        rerequestable: true,
        head_repository_id: REPO,
        triggered_by_pull_request: false,
        actor_is_actions_bot: false,
        workflow_disabled: false,
        workflow_run_missing: false,
        workflow_file_path: ".gitvault/workflows/ci.yml".into(),
        imposer_repository_id: 0,
        action_required_reason: None,
        logs_expired: false,
        latest_execution: Some(Execution {
            attempt: 1,
            external_id: format!("plan-{id}"),
            completed: status == Status::Completed,
            run_stamp_url: Some("stamp".into()),
        }),
        jobs: vec![Job {
            check_run_id: 900 + id,
            external_id: Some("job".into()),
            number: Some(1),
            status,
            conclusion,
        }],
    }
}

fn details(id: u64, branch: &str) -> RunDetails {
    RunDetails {
        id,
        workflow_id: 50,
        name: "CI".into(),
        head_branch: Some(branch.into()),
        head_sha: "a".repeat(40),
        event: "push".into(),
        display_title: format!("Run {id}"),
        check_suite_id: 400 + id,
        actor_id: Some(1),
        triggering_actor_id: Some(1),
    }
}

fn world() -> (Router, Arc<MemActionsBackend>) {
    let b = MemActionsBackend::new(ApiConfig { api_base: API.into(), docs_base: "https://docs.gitvault.test".into() }, NOW);
    b.directory.insert(RepoInfo {
        id: repo_id(),
        owner_login: "octo".into(),
        name: "hello".into(),
        default_branch: "main".into(),
        archived: false,
        locked: false,
        merge_queue_enabled: false,
    });
    b.grants.grant(1, Action::AdminRepo, repo_id());
    b.grants.grant(2, Action::WriteRef, repo_id());
    b.grants.grant(3, Action::ReadRefs, repo_id());
    b.tokens.insert("admin", 1);
    b.tokens.insert("writer", 2);
    b.tokens.insert("reader", 3);
    b.tokens.insert("stranger", 9);

    for (id, path, state) in [(50, ".gitvault/workflows/ci.yml", WorkflowState::Active), (51, ".gitvault/workflows/nightly.yml", WorkflowState::DisabledManually)] {
        b.store.add_workflow(WorkflowRow {
            workflow: Workflow {
                id,
                repository_id: REPO,
                path: path.into(),
                name: if id == 50 { "CI".into() } else { "Nightly".into() },
                state,
                imposer_repository_id: 0,
                present_in_default_branch: true,
                enabled_at: None,
                disabled_at: None,
            },
            created_at: NOW - 86_400,
            updated_at: NOW - 86_400,
        });
    }
    b.runs.insert(run(1, Status::Completed, Some(Conclusion::Failure)));
    b.store.add_run(REPO, details(1, "main"));
    b.runs.insert(run(2, Status::InProgress, None));
    b.store.add_run(REPO, details(2, "feature"));
    b.store.add_job(
        REPO,
        JobDetails {
            id: 901,
            run_id: 1,
            run_attempt: 1,
            name: "build".into(),
            head_sha: "a".repeat(40),
            status: Status::Completed,
            conclusion: Some(Conclusion::Failure),
            created_at: NOW - 3_600,
            started_at: Some(NOW - 3_500),
            completed_at: Some(NOW - 3_400),
            labels: vec!["ubuntu-latest".into()],
            runner_id: Some(3),
            runner_name: Some("r".into()),
            runner_group_id: Some(1),
            runner_group_name: Some("Default".into()),
            steps: vec![],
        },
    );
    b.store.add_artifact(Artifact {
        id: 70,
        repository_id: REPO,
        check_suite_id: 401,
        workflow_run_id: Some(1),
        name: "dist".into(),
        size: 1024,
        source_url: "https://results/blob".into(),
        digest: Some("sha256:abc".into()),
        created_at: NOW - 3_600,
        expires_at: Some(NOW + 86_400),
    });
    b.store.add_environment(REPO, "prod", 5);
    b.runners.add_runner(Runner {
        id: 3,
        name: "box".into(),
        os: "linux".into(),
        arch: None,
        raw_status: RunnerStatus::Online,
        current_parallelism: 0,
        labels: vec![
            Label { id: 1, name: "self-hosted".into(), label_type: LabelType::System },
            Label { id: 2, name: "gpu".into(), label_type: LabelType::Custom },
        ],
        runner_group_id: Some(1),
        inherited: false,
        version: None,
        owner: RunnerOwner::Repository(REPO),
    });
    let b = Arc::new(b);
    (routes::<MemActionsBackend>().with_state(Arc::clone(&b)), b)
}

struct Res {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    text: String,
}

impl Res {
    fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap()
    }
}

async fn call(app: &Router, method: &str, path: &str, token: Option<&str>, body: Option<Value>) -> Res {
    let mut req = Request::builder().method(method).uri(format!("/repositories/{REPO}{path}"));
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let body = body.map_or(Body::empty(), |v| Body::from(v.to_string()));
    let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    Res { status, headers, text: String::from_utf8(bytes.to_vec()).unwrap() }
}

#[tokio::test]
async fn auth_failures() {
    let (app, b) = world();
    let r = call(&app, "GET", "/actions/workflows", Some("bogus"), None).await;
    assert_eq!(r.status, 401);
    assert_eq!(r.json()["message"], "Bad credentials");
    // Cannot see the private repository: 404.
    assert_eq!(call(&app, "GET", "/actions/runs", Some("stranger"), None).await.status, 404);
    assert_eq!(call(&app, "GET", "/actions/runs", None, None).await.status, 404);
    // Reader may read but not write; private repository hides the denial.
    assert_eq!(call(&app, "GET", "/actions/runs", Some("reader"), None).await.status, 200);
    assert_eq!(call(&app, "POST", "/actions/runs/1/rerun", Some("reader"), None).await.status, 404);
    // Public repository: 403 with the forbid message.
    b.make_public(repo_id());
    let r = call(&app, "POST", "/actions/runs/1/rerun", Some("reader"), None).await;
    assert_eq!(r.status, 403);
    assert_eq!(r.json()["message"], "Must have admin rights to Repository.");
    let r = call(&app, "GET", "/actions/secrets", Some("reader"), None).await;
    assert_eq!(r.status, 403);
    assert_eq!(
        r.json()["message"],
        "You must have repository read permissions or have the repository secrets fine-grained permission."
    );
    assert_eq!(call(&app, "GET", "/actions/runners", Some("writer"), None).await.status, 403);
}

#[tokio::test]
async fn workflows() {
    let (app, b) = world();
    let r = call(&app, "GET", "/actions/workflows?per_page=1", Some("reader"), None).await;
    assert_eq!(r.status, 200);
    assert!(r.text.starts_with(r#"{"total_count":2,"workflows":[{"id":50,"node_id":"#), "{}", r.text);
    let w = &r.json()["workflows"][0];
    assert_eq!(w["state"], "active");
    assert_eq!(w["created_at"], "2023-11-13T22:13:20.000Z");
    assert_eq!(w["url"], format!("{API}/repos/octo/hello/actions/workflows/50"));
    assert_eq!(w["html_url"], "https://gitvault.test/octo/hello/blob/main/.gitvault/workflows/ci.yml");
    assert_eq!(w["badge_url"], "https://gitvault.test/octo/hello/workflows/CI/badge.svg");
    let link = r.headers["link"].to_str().unwrap();
    assert!(link.contains("page=2") && link.contains(r#"rel="next""#), "{link}");

    let r = call(&app, "GET", "/actions/workflows/nightly.yml", Some("reader"), None).await;
    assert_eq!(r.json()["id"], 51);
    assert_eq!(call(&app, "GET", "/actions/workflows/nope.yml", Some("reader"), None).await.status, 404);

    assert_eq!(call(&app, "PUT", "/actions/workflows/51/enable", Some("writer"), None).await.status, 204);
    assert_eq!(b.store.workflow(REPO, 51).unwrap().workflow.state, WorkflowState::Active);
    assert_eq!(call(&app, "PUT", "/actions/workflows/ci.yml/disable", Some("writer"), None).await.status, 204);
    let r = call(&app, "PUT", "/actions/workflows/ci.yml/disable", Some("writer"), None).await;
    assert_eq!(r.status, 403);
    assert_eq!(r.json()["message"], "Unable to disable a workflow that is not active.");
}

#[tokio::test]
async fn dispatch() {
    let (app, b) = world();
    b.dispatcher.refs.lock().unwrap().insert("main".into());
    let r = call(&app, "POST", "/actions/workflows/ci.yml/dispatches", Some("writer"), Some(json!({}))).await;
    assert_eq!(r.status, 422);
    assert_eq!(r.json()["message"], "Invalid request.\n\n\"ref\" wasn't supplied.");
    let r = call(&app, "POST", "/actions/workflows/ci.yml/dispatches", Some("writer"), Some(json!({"ref": "nope"}))).await;
    assert_eq!(r.json()["message"], "No ref found for: nope");
    let r = call(&app, "POST", "/actions/workflows/ci.yml/dispatches", Some("writer"), Some(json!({"ref": "main"}))).await;
    assert_eq!(r.json()["message"], "Workflow does not have 'workflow_dispatch' trigger");
    let r = call(&app, "POST", "/actions/workflows/nightly.yml/dispatches", Some("writer"), Some(json!({"ref": "main"}))).await;
    assert_eq!(r.json()["message"], "Cannot trigger a 'workflow_dispatch' on a disabled workflow");

    b.dispatcher.dispatchable.lock().unwrap().insert(".gitvault/workflows/ci.yml".into());
    let r = call(&app, "POST", "/actions/workflows/ci.yml/dispatches", Some("writer"), Some(json!({"ref": "main", "inputs": {"a": "1"}}))).await;
    assert_eq!(r.status, 204);
    let r = call(&app, "POST", "/actions/workflows/50/dispatches", Some("writer"), Some(json!({"ref": "main", "return_run_details": true}))).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.text, format!(r#"{{"workflow_run_id":10002,"run_url":"{API}/repos/octo/hello/actions/runs/10002","html_url":"https://gitvault.test/octo/hello/actions/runs/10002"}}"#));
    assert_eq!(b.dispatcher.dispatched.lock().unwrap()[0].2, "refs/heads/main");
}

#[tokio::test]
async fn runs() {
    let (app, b) = world();
    let r = call(&app, "GET", "/actions/runs", Some("reader"), None).await;
    assert_eq!(r.status, 200);
    let v = r.json();
    assert_eq!(v["total_count"], 2);
    assert_eq!(v["workflow_runs"][0]["id"], 2);
    assert!(r.text.contains(r#""id":2,"name":"CI","node_id":"#));
    let r = call(&app, "GET", "/actions/runs?status=failure", Some("reader"), None).await;
    assert_eq!(r.json()["total_count"], 1);
    let r = call(&app, "GET", "/actions/workflows/ci.yml/runs?branch=feature", Some("reader"), None).await;
    assert_eq!(r.json()["workflow_runs"][0]["id"], 2);

    let r = call(&app, "GET", "/actions/runs/1", Some("reader"), None).await;
    let v = r.json();
    assert_eq!(v["status"], "completed");
    assert_eq!(v["conclusion"], "failure");
    assert_eq!(v["jobs_url"], format!("{API}/repos/octo/hello/actions/runs/1/jobs"));
    assert_eq!(v["previous_attempt_url"], Value::Null);
    assert_eq!(call(&app, "GET", "/actions/runs/99", Some("reader"), None).await.status, 404);

    // Cancel
    let r = call(&app, "POST", "/actions/runs/1/cancel", Some("writer"), None).await;
    assert_eq!(r.status, 409);
    assert_eq!(r.json()["message"], "Cannot cancel a workflow run that is completed.");
    assert_eq!(call(&app, "POST", "/actions/runs/2/force-cancel", Some("writer"), None).await.status, 202);
    assert_eq!(b.run_service.cancels.lock().unwrap().as_slice(), &[(2, true)]);

    // Rerun failed jobs, then rerun again refuses.
    assert_eq!(call(&app, "POST", "/actions/runs/1/rerun-failed-jobs", Some("writer"), Some(json!({}))).await.status, 201);
    let r = call(&app, "POST", "/actions/runs/1/rerun", Some("writer"), None).await;
    assert_eq!(r.status, 403);
    assert_eq!(r.json()["message"], "This workflow is already running");

    // Approve refuses a run that is not waiting.
    let r = call(&app, "POST", "/actions/runs/1/approve", Some("writer"), None).await;
    assert_eq!(r.status, 403);

    // Logs: no URL yet is a 404, then a redirect.
    assert_eq!(call(&app, "GET", "/actions/runs/1/logs", Some("reader"), None).await.status, 404);
    b.store.set_logs_url(REPO, 1, "https://results/logs.zip");
    let r = call(&app, "GET", "/actions/runs/1/logs", Some("reader"), None).await;
    assert_eq!(r.status, 302);
    assert_eq!(r.headers["location"], "https://results/logs.zip");

    // Delete
    assert_eq!(call(&app, "DELETE", "/actions/runs/2", Some("writer"), None).await.status, 403);
}

#[tokio::test]
async fn jobs_and_artifacts() {
    let (app, b) = world();
    let r = call(&app, "GET", "/actions/runs/1/jobs", Some("reader"), None).await;
    assert_eq!(r.status, 200);
    assert!(r.text.starts_with(r#"{"total_count":1,"jobs":[{"id":901,"run_id":1,"workflow_name":"CI","head_branch":"main","#), "{}", r.text);
    let r = call(&app, "GET", "/actions/jobs/901", Some("reader"), None).await;
    assert_eq!(r.json()["runner_group_name"], "Default");
    assert_eq!(call(&app, "GET", "/actions/jobs/1", Some("reader"), None).await.status, 404);

    let r = call(&app, "GET", "/actions/artifacts", Some("reader"), None).await;
    let v = r.json();
    assert_eq!(v["total_count"], 1);
    assert_eq!(v["artifacts"][0]["node_id"], "MDg6QXJ0aWZhY3Q3MA==");
    assert_eq!(v["artifacts"][0]["workflow_run"]["head_branch"], "main");
    assert_eq!(call(&app, "GET", "/actions/runs/1/artifacts?name=other", Some("reader"), None).await.json()["total_count"], 0);
    assert_eq!(call(&app, "GET", "/actions/artifacts/70", Some("reader"), None).await.json()["expired"], false);
    assert_eq!(call(&app, "DELETE", "/actions/artifacts/70", Some("reader"), None).await.status, 404);
    // Public repository: delete-artifact's own forbid message (artifacts.rb:230).
    b.make_public(repo_id());
    let r = call(&app, "DELETE", "/actions/artifacts/70", Some("reader"), None).await;
    assert_eq!(r.status, 403);
    assert_eq!(r.json()["message"], "You must have push access to this repository.");
    assert_eq!(call(&app, "DELETE", "/actions/artifacts/70", Some("writer"), None).await.status, 204);
    assert_eq!(call(&app, "GET", "/actions/artifacts/70", Some("reader"), None).await.status, 404);
}

/// `store_routes` leaves out what needs Launch, the token signer, the
/// results service; environment credentials are store routes.
#[tokio::test]
async fn store_routes_hold_back_external_services() {
    let (_, b) = world();
    let app = gitvault_api_actions::store_routes::<MemActionsBackend>().with_state(Arc::clone(&b));
    for (method, path) in [
        ("POST", "/actions/workflows/50/dispatches"),
        ("POST", "/actions/runs/1/rerun"),
        ("POST", "/actions/runs/1/approve"),
        ("POST", "/actions/runs/2/cancel"),
        ("POST", "/actions/runs/2/force-cancel"),
        ("POST", "/actions/runs/1/retry"),
        ("POST", "/actions/runs/1/rerun-failed-jobs"),
        ("GET", "/actions/runs/1/logs"),
        ("GET", "/actions/runs/1/attempts/1/logs"),
        ("POST", "/actions/runners/registration-token"),
        ("POST", "/actions/runners/remove-token"),
    ] {
        let r = call(&app, method, path, Some("admin"), None).await;
        assert!(r.status == 404 || r.status == 405, "{method} {path}: {}", r.status);
        assert!(r.text.is_empty(), "{method} {path}: {}", r.text);
    }
    assert_eq!(call(&app, "GET", "/actions/workflows", Some("reader"), None).await.status, 200);
    assert_eq!(call(&app, "GET", "/actions/runners", Some("admin"), None).await.status, 200);
    assert_eq!(call(&app, "DELETE", "/actions/runs/1/logs", Some("writer"), None).await.status, 204);
    // Environment secrets and variables are served (an unknown environment
    // is a 404 with a body).
    let r = call(&app, "GET", "/environments/nope/secrets", Some("admin"), None).await;
    assert_eq!(r.status, 404);
    assert!(!r.text.is_empty());
}

#[tokio::test]
async fn secrets() {
    let (app, _b) = world();
    let r = call(&app, "GET", "/actions/secrets/public-key", Some("writer"), None).await;
    assert!(r.text.starts_with(r#"{"key_id":"1","key":""#));

    let put = |v: Value| call(&app, "PUT", "/actions/secrets/TOKEN", Some("writer"), Some(v));
    assert_eq!(put(json!({"encrypted_value": "Zm9v", "key_id": "1"})).await.status, 201);
    assert_eq!(put(json!({"encrypted_value": "YmFy", "key_id": "1"})).await.status, 204);
    let r = put(json!({"encrypted_value": "not base64!", "key_id": "1"})).await;
    assert_eq!(r.status, 422);
    assert_eq!(r.json()["message"], "Provided value is not a valid base64 value.");
    assert_eq!(put(json!({"encrypted_value": "Zm9v"})).await.json()["message"], "Invalid request.\n\n\"key_id\" wasn't supplied.");
    let r = call(&app, "PUT", "/actions/secrets/GITVAULT_X", Some("writer"), Some(json!({"encrypted_value": "Zm9v", "key_id": "1"}))).await;
    assert_eq!(r.json()["message"], "Secret names must not start with GITVAULT_.");

    let r = call(&app, "GET", "/actions/secrets", Some("writer"), None).await;
    assert_eq!(r.text, r#"{"total_count":1,"secrets":[{"name":"TOKEN","created_at":"2023-11-14T22:13:20Z","updated_at":"2023-11-14T22:13:20Z"}]}"#);
    let r = call(&app, "GET", "/actions/secrets/TOKEN", Some("writer"), None).await;
    assert!(!r.text.contains("value"));
    assert_eq!(call(&app, "DELETE", "/actions/secrets/TOKEN", Some("writer"), None).await.status, 204);
    assert_eq!(call(&app, "GET", "/actions/secrets/TOKEN", Some("writer"), None).await.status, 404);

    // Environment secrets
    assert_eq!(call(&app, "GET", "/environments/staging/secrets", Some("writer"), None).await.status, 404);
    let r = call(&app, "PUT", "/environments/prod/secrets/DEPLOY", Some("writer"), Some(json!({"encrypted_value": "Zm9v", "key_id": "1"}))).await;
    assert_eq!(r.status, 201);
    assert_eq!(call(&app, "GET", "/environments/prod/secrets", Some("writer"), None).await.json()["total_count"], 1);
    assert_eq!(call(&app, "GET", "/actions/secrets", Some("writer"), None).await.json()["total_count"], 0);
}

#[tokio::test]
async fn variables() {
    let (app, _b) = world();
    let r = call(&app, "POST", "/actions/variables", Some("writer"), Some(json!({"name": "COLOR", "value": "blue"}))).await;
    assert_eq!(r.status, 201);
    let r = call(&app, "POST", "/actions/variables", Some("writer"), Some(json!({"name": "COLOR", "value": ""}))).await;
    assert_eq!(r.json()["message"], "Variable value cannot be empty.");
    let r = call(&app, "GET", "/actions/variables/COLOR", Some("writer"), None).await;
    assert_eq!(r.text, r#"{"name":"COLOR","value":"blue","created_at":"2023-11-14T22:13:20Z","updated_at":"2023-11-14T22:13:20Z"}"#);
    let r = call(&app, "GET", "/actions/variables", Some("writer"), None).await;
    assert!(r.text.starts_with(r#"{"variables":[{"name":"COLOR""#) && r.text.ends_with(r#""total_count":1}"#));

    let r = call(&app, "PATCH", "/actions/variables/COLOR", Some("writer"), Some(json!({}))).await;
    assert_eq!(r.json()["message"], "Failed to add variable. The variable key and value are empty.");
    assert_eq!(call(&app, "PATCH", "/actions/variables/COLOR", Some("writer"), Some(json!({"name": "HUE"}))).await.status, 204);
    assert_eq!(call(&app, "GET", "/actions/variables/COLOR", Some("writer"), None).await.status, 404);
    assert_eq!(call(&app, "GET", "/actions/variables/HUE", Some("writer"), None).await.json()["value"], "blue");
    assert_eq!(call(&app, "DELETE", "/actions/variables/HUE", Some("writer"), None).await.status, 204);

    assert_eq!(call(&app, "POST", "/environments/prod/variables", Some("writer"), Some(json!({"name": "A", "value": "1"}))).await.status, 201);
    assert_eq!(call(&app, "GET", "/environments/prod/variables/A", Some("writer"), None).await.json()["value"], "1");
}

#[tokio::test]
async fn runners() {
    let (app, b) = world();
    assert_eq!(call(&app, "GET", "/actions/runners", Some("writer"), None).await.status, 404);
    let r = call(&app, "GET", "/actions/runners", Some("admin"), None).await;
    assert_eq!(
        r.text,
        r#"{"total_count":1,"runners":[{"id":3,"name":"box","os":"linux","status":"idle","busy":false,"labels":[{"id":0,"name":"self-hosted","type":"read-only"},{"id":0,"name":"gpu","type":"custom"}]}]}"#
    );
    let r = call(&app, "POST", "/actions/runners/registration-token", Some("admin"), None).await;
    assert_eq!(r.status, 201);
    assert_eq!(r.json()["expires_at"], "2023-11-14T23:13:20.000Z");
    assert_eq!(call(&app, "POST", "/actions/runners/remove-token", Some("admin"), None).await.status, 201);

    let r = call(&app, "POST", "/actions/runners/3/labels", Some("admin"), Some(json!({"labels": [" big ", "BIG"]}))).await;
    assert_eq!(r.json()["total_count"], 3);
    let r = call(&app, "DELETE", "/actions/runners/3/labels/self-hosted", Some("admin"), None).await;
    assert_eq!(r.status, 422);
    assert_eq!(r.json()["message"], "Cannot remove read-only label");
    assert_eq!(call(&app, "DELETE", "/actions/runners/3/labels/nope", Some("admin"), None).await.status, 404);
    let r = call(&app, "PUT", "/actions/runners/3/labels", Some("admin"), Some(json!({"labels": ["x"]}))).await;
    let names: Vec<_> = r.json()["labels"].as_array().unwrap().iter().map(|l| l["name"].as_str().unwrap().to_owned()).collect();
    assert_eq!(names, ["self-hosted", "x"]);
    assert_eq!(call(&app, "DELETE", "/actions/runners/3/labels", Some("admin"), None).await.json()["total_count"], 1);
    assert_eq!(call(&app, "GET", "/actions/runners/4", Some("admin"), None).await.status, 404);
    assert_eq!(call(&app, "DELETE", "/actions/runners/3", Some("admin"), None).await.status, 204);
    assert_eq!(call(&app, "GET", "/actions/runners/3", Some("admin"), None).await.status, 404);
    let _ = b;
}

#[tokio::test]
async fn settings() {
    let (app, b) = world();
    let r = call(&app, "GET", "/actions/permissions", Some("admin"), None).await;
    assert_eq!(r.text, r#"{"enabled":true,"allowed_actions":"all","sha_pinning_required":false}"#);
    let r = call(&app, "GET", "/actions/permissions/artifact-and-log-retention", Some("admin"), None).await;
    assert_eq!(r.text, r#"{"days":90,"maximum_allowed_days":400}"#);
    assert_eq!(
        call(&app, "PUT", "/actions/permissions/artifact-and-log-retention", Some("admin"), Some(json!({"days": 30}))).await.status,
        204
    );
    assert_eq!(call(&app, "GET", "/actions/permissions/artifact-and-log-retention", Some("admin"), None).await.json()["days"], 30);
    let r = call(&app, "PUT", "/actions/permissions/artifact-and-log-retention", Some("admin"), Some(json!({"days": 500}))).await;
    assert_eq!(r.status, 422);
    assert_eq!(r.json()["errors"], "Retention value must be between 1 and 400.");
    b.make_public(repo_id());
    let r = call(&app, "PUT", "/actions/permissions/artifact-and-log-retention", Some("admin"), Some(json!({"days": 91}))).await;
    assert_eq!(r.status, 409);
    assert!(r.text.starts_with(r#"{"message":"Conflict","errors":"Public repositories are limited to 90 days"#));

    let r = call(&app, "GET", "/actions/cache/usage", Some("reader"), None).await;
    assert_eq!(r.text, r#"{"full_name":"octo/hello","active_caches_size_in_bytes":0,"active_caches_count":0}"#);
}
