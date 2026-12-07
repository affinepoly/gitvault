//! The Actions run engine in the assembled application: a pushed workflow
//! starts a run that the REST endpoints list, cancel and serve logs for;
//! a registration token from the REST API registers a self-hosted runner
//! through the runner's own endpoints, which then runs the job with a job
//! token scoped to the repository and revoked at the job's end.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use http_body_util::BodyExt;
use ring::rand::SystemRandom;
use ring::signature::{RsaKeyPair, RsaPublicKeyComponents, RSA_PSS_SHA256};
use serde_json::{json, Value};
use tower::ServiceExt;

use common::*;
use gitvault_actions_engine::model::LogKey;
use gitvault_actions_engine::ports::LogStore;

const WEB: &str = "https://gitvault.test";
const WORKFLOW: &str = "name: CI\non: push\njobs:\n  build:\n    runs-on: self-hosted\n    steps:\n      - run: echo hi\n";

/// A self-hosted runner speaking to the assembled application.
struct Runner {
    key: RsaKeyPair,
    client_id: String,
    auth_url: String,
    broker: String,
    token: String,
    session: String,
}

impl Runner {
    /// A request with an optional `Authorization` value and JSON or form
    /// body, through the whole application.
    async fn call(w: &World, method: &str, uri: &str, auth: Option<String>, body: Option<String>) -> (StatusCode, Value, String) {
        let uri = uri.strip_prefix(WEB).unwrap_or(uri);
        let mut req = Request::builder().method(method).uri(uri).header("x-client-ip", "10.0.0.1");
        if let Some(a) = auth {
            req = req.header("authorization", a);
        }
        let req = req.body(body.map_or_else(Body::empty, Body::from)).unwrap();
        let res = w.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let raw = String::from_utf8_lossy(&res.into_body().collect().await.unwrap().to_bytes()).into_owned();
        (status, serde_json::from_str(&raw).unwrap_or(Value::Null), raw)
    }

    fn public_key_xml(key: &RsaKeyPair) -> String {
        let c = RsaPublicKeyComponents::<Vec<u8>>::from(key.public());
        format!("<RSAKeyValue><Modulus>{}</Modulus><Exponent>{}</Exponent></RSAKeyValue>", STANDARD.encode(&c.n), STANDARD.encode(&c.e))
    }

    fn assertion(&self) -> String {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        let h = URL_SAFE_NO_PAD.encode(json!({ "alg": "PS256", "typ": "JWT" }).to_string());
        let p = URL_SAFE_NO_PAD.encode(
            json!({ "sub": self.client_id, "iss": self.client_id, "aud": self.auth_url, "nbf": now - 10, "exp": now + 290, "jti": "x" })
                .to_string(),
        );
        let signed = format!("{h}.{p}");
        let mut sig = vec![0; self.key.public().modulus_len()];
        self.key.sign(&RSA_PSS_SHA256, &SystemRandom::new(), signed.as_bytes(), &mut sig).unwrap();
        format!("{signed}.{}", URL_SAFE_NO_PAD.encode(sig))
    }

    fn bearer(&self) -> Option<String> {
        Some(format!("Bearer {}", self.token))
    }

    /// `config.sh` with a registration token, then `run.sh` up to an open
    /// broker session.
    async fn configure(w: &World, registration_token: &str) -> Self {
        let remote = Some(format!("RemoteAuth {registration_token}"));
        let url = format!("{WEB}/octo/hello");
        let body = json!({ "url": url, "runner_event": "register" }).to_string();
        let (st, v, _) = Self::call(w, "POST", "/api/v3/actions/runner-registration", remote.clone(), Some(body)).await;
        assert_eq!(st, 200, "{v}");
        let (st, v, _) = Self::call(w, "GET", "/api/v3/repos/octo/hello/actions/runner-groups", remote.clone(), None).await;
        assert_eq!(st, 200, "{v}");
        let key = RsaKeyPair::from_der(include_bytes!("../../gitvault-actions-service/tests/fixtures/test_runner_key.der")).unwrap();
        let labels = json!([{ "name": "self-hosted", "type": "system" }, { "name": "Linux", "type": "system" }, { "name": "X64", "type": "system" }]);
        let body = json!({ "url": url, "group_id": 1, "name": "box", "version": "2.338.2", "updates_disabled": true, "ephemeral": false,
                           "labels": labels, "public_key": Self::public_key_xml(&key) });
        let (st, r, _) = Self::call(w, "POST", "/api/v3/actions/runners/register", remote, Some(body.to_string())).await;
        assert_eq!(st, 200, "{r}");
        let mut runner = Runner {
            key,
            client_id: r["authorization"]["client_id"].as_str().unwrap().to_owned(),
            auth_url: r["authorization"]["authorization_url"].as_str().unwrap().to_owned(),
            broker: r["authorization"]["server_url"].as_str().unwrap().to_owned(),
            token: String::new(),
            session: String::new(),
        };
        assert!(runner.auth_url.starts_with(WEB), "URLs come from the configured service URL");
        let form = format!(
            "grant_type=client_credentials&client_assertion_type=urn%3Aietf%3Aparams%3Aoauth%3Aclient-assertion-type%3Ajwt-bearer&client_assertion={}",
            runner.assertion()
        );
        let (st, v, _) = Self::call(w, "POST", &runner.auth_url.clone(), None, Some(form)).await;
        assert_eq!(st, 200, "{v}");
        runner.token = v["access_token"].as_str().unwrap().to_owned();
        let body = json!({ "ownerName": "host", "agent": { "id": r["id"] } }).to_string();
        let (st, s, _) = Self::call(w, "POST", &format!("{}session", runner.broker), runner.bearer(), Some(body)).await;
        assert_eq!(st, 200, "{s}");
        runner.session = s["sessionId"].as_str().unwrap().to_owned();
        runner
    }

    /// Polls for the job offer and acquires the job.
    async fn acquire(&self, w: &World) -> Value {
        let uri = format!("{}message?sessionId={}&status=Online", self.broker, self.session);
        let (st, m, _) = tokio::time::timeout(std::time::Duration::from_secs(10), Self::call(w, "GET", &uri, self.bearer(), None)).await.unwrap();
        assert_eq!(st, 200, "{m}");
        assert_eq!(m["messageType"], "RunnerJobRequest");
        let body: Value = serde_json::from_str(m["body"].as_str().unwrap()).unwrap();
        let run_service = body["run_service_url"].as_str().unwrap().to_owned();
        let req = json!({ "jobMessageId": body["runner_request_id"], "runnerOS": "Linux" }).to_string();
        let (st, job, _) = Self::call(w, "POST", &format!("{run_service}acquirejob"), self.bearer(), Some(req)).await;
        assert_eq!(st, 200, "{job}");
        job
    }
}

/// Commits the workflow file to `main` through the contents API (a push
/// by octo).
async fn push_workflow(w: &World) {
    let body = json!({ "message": "add CI", "content": STANDARD.encode(WORKFLOW), "branch": "main" });
    let r = w.send("PUT", "/repos/octo/hello/contents/.github/workflows/ci.yml", Some(body)).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
}

#[tokio::test]
async fn a_pushed_workflow_runs_and_the_rest_api_lists_cancels_and_serves_logs() {
    let w = world();
    push_workflow(&w).await;

    let r = w.send("GET", "/repos/octo/hello/actions/runs", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["total_count"], 1, "{}", r.raw);
    let run = &r.body["workflow_runs"][0];
    assert_eq!((run["name"].as_str(), run["event"].as_str(), run["status"].as_str()), (Some("CI"), Some("push"), Some("queued")));
    assert_eq!(run["path"], ".github/workflows/ci.yml");
    assert_eq!(run["display_title"], "add CI");
    let run_id = run["id"].as_u64().unwrap();

    let r = w.send("GET", "/repos/octo/hello/actions/workflows", None).await;
    assert_eq!((r.status, r.body["total_count"].as_u64()), (StatusCode::OK, Some(1)), "{}", r.raw);

    let r = w.send("GET", &format!("/repos/octo/hello/actions/runs/{run_id}/jobs"), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["total_count"], 1);
    let job = &r.body["jobs"][0];
    assert_eq!((job["name"].as_str(), job["status"].as_str()), (Some("build"), Some("queued")));
    assert_eq!(job["labels"], json!(["self-hosted"]));
    let job_id = job["id"].as_u64().unwrap();
    let r = w.send("GET", &format!("/repos/octo/hello/actions/jobs/{job_id}"), None).await;
    assert_eq!((r.status, r.body["run_id"].as_u64()), (StatusCode::OK, Some(run_id)));

    // Cancel through the REST API reaches the engine.
    let r = w.send("POST", &format!("/repos/octo/hello/actions/runs/{run_id}/cancel"), None).await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.raw);
    let r = w.send("GET", &format!("/repos/octo/hello/actions/runs/{run_id}"), None).await;
    assert_eq!((r.body["status"].as_str(), r.body["conclusion"].as_str()), (Some("completed"), Some("cancelled")), "{}", r.raw);
    let r = w.send("POST", &format!("/repos/octo/hello/actions/runs/{run_id}/cancel"), None).await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.raw);

    // The job log is served as text; the run's logs as a ZIP archive.
    w.full.repo.actions.engine.logs().write(&LogKey::Job { job_id }, b"hello from the job\n".to_vec(), false).await.unwrap();
    let r = w.send("GET", &format!("/repos/octo/hello/actions/jobs/{job_id}/logs"), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert!(r.headers["content-type"].to_str().unwrap().starts_with("text/plain"));
    assert_eq!(r.raw, "hello from the job\n");
    let r = w.send_as("GET", &format!("/repos/octo/hello/actions/jobs/{job_id}/logs"), None, None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "anonymous callers get no logs");
    let r = w.send("GET", &format!("/repos/octo/hello/actions/runs/{run_id}/logs"), None).await;
    assert_eq!((r.status, r.headers["content-type"].to_str().unwrap()), (StatusCode::OK, "application/zip"));

    // A re-run starts a second attempt; then the completed run can be deleted.
    let r = w.send("POST", &format!("/repos/octo/hello/actions/runs/{run_id}/rerun"), None).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w.send("GET", &format!("/repos/octo/hello/actions/runs/{run_id}"), None).await;
    assert_eq!((r.body["run_attempt"].as_u64(), r.body["status"].as_str()), (Some(2), Some("queued")), "{}", r.raw);
    let r = w.send("POST", &format!("/repos/octo/hello/actions/runs/{run_id}/force-cancel"), None).await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.raw);
    let r = w.send("DELETE", &format!("/repos/octo/hello/actions/runs/{run_id}"), None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/actions/runs", None).await;
    assert_eq!(r.body["total_count"], 0);
}

#[tokio::test]
async fn a_rest_registration_token_registers_a_runner_that_runs_the_job() {
    let w = world();
    let r = w.send("POST", "/repos/octo/hello/actions/runners/registration-token", None).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let reg = r.body["token"].as_str().unwrap().to_owned();
    let runner = Runner::configure(&w, &reg).await;
    let r = w.send("GET", "/repos/octo/hello/actions/runners", None).await;
    assert_eq!((r.body["total_count"].as_u64(), r.body["runners"][0]["name"].as_str()), (Some(1), Some("box")), "{}", r.raw);

    push_workflow(&w).await;
    let job = runner.acquire(&w).await;
    let token = job["variables"]["GITHUB_TOKEN"]["value"].as_str().unwrap().to_owned();
    assert_eq!(job["variables"]["GITHUB_TOKEN"]["isSecret"], true);

    // The job token works against the REST API for this repository only,
    // within its permissions.
    let r = w.send_as("GET", "/repos/octo/hello/actions/runs", Some(&token), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["workflow_runs"][0]["status"], "in_progress");
    let r = w.send_as("GET", "/repos/octo/hello/actions/permissions", Some(&token), None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "no administration permission: {}", r.raw);

    // Step updates through the results service show in the REST job.
    let plan = job["plan"]["planId"].as_str().unwrap();
    let job_id = job["jobId"].as_str().unwrap();
    let runtime = job["resources"]["endpoints"][0]["authorization"]["parameters"]["AccessToken"].as_str().unwrap();
    let step = job["steps"][0]["id"].as_str().unwrap();
    let body = json!({ "workflow_run_backend_id": plan, "workflow_job_run_backend_id": job_id, "change_order": 1,
        "steps": [{ "external_id": step, "number": 1, "name": "Run echo hi", "status": "STATUS_COMPLETED", "conclusion": "CONCLUSION_SUCCESS" }] }).to_string();
    let uri = "/_services/actions/results/twirp/github.actions.results.api.v1.WorkflowStepUpdateService/WorkflowStepsUpdate";
    let (st, v, _) = Runner::call(&w, "POST", uri, Some(format!("Bearer {runtime}")), Some(body)).await;
    assert_eq!(st, 200, "{v}");
    let r = w.send("GET", "/repos/octo/hello/actions/runs", None).await;
    let run_id = r.body["workflow_runs"][0]["id"].as_u64().unwrap();
    let r = w.send("GET", &format!("/repos/octo/hello/actions/runs/{run_id}/jobs"), None).await;
    let steps = &r.body["jobs"][0]["steps"];
    assert_eq!((steps[0]["name"].as_str(), steps[0]["conclusion"].as_str(), steps[0]["number"].as_u64()), (Some("Run echo hi"), Some("success"), Some(1)), "{}", r.raw);

    // Completing the job completes the run and revokes the job token.
    let body = json!({ "planId": plan, "jobId": job_id, "conclusion": "succeeded" }).to_string();
    let (st, v, _) = Runner::call(&w, "POST", "/_services/actions/run/completejob", runner.bearer(), Some(body)).await;
    assert_eq!(st, 200, "{v}");
    let r = w.send("GET", "/repos/octo/hello/actions/runs", None).await;
    let run = &r.body["workflow_runs"][0];
    assert_eq!((run["status"].as_str(), run["conclusion"].as_str()), (Some("completed"), Some("success")), "{}", r.raw);
    let r = w.send_as("GET", "/repos/octo/hello/actions/runs", Some(&token), None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "the job token is revoked: {}", r.raw);

    // A removal token removes the runner; the registration token cannot.
    let r = w.send("POST", "/repos/octo/hello/actions/runners/remove-token", None).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let rm = r.body["token"].as_str().unwrap().to_owned();
    let runners = w.send("GET", "/repos/octo/hello/actions/runners", None).await;
    let id = runners.body["runners"][0]["id"].as_u64().unwrap();
    let uri = format!("/api/v3/repos/octo/hello/actions/runners/{id}");
    let (st, _, _) = Runner::call(&w, "DELETE", &uri, Some(format!("RemoteAuth {reg}")), None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    let (st, _, raw) = Runner::call(&w, "DELETE", &uri, Some(format!("RemoteAuth {rm}")), None).await;
    assert!(st.is_success(), "{st} {raw}");
    let r = w.send("GET", "/repos/octo/hello/actions/runners", None).await;
    assert_eq!(r.body["total_count"], 0);
}
