//! A fake runner speaking the self-hosted runner protocol against the
//! endpoints: registration, OAuth, broker polling, job acquisition, log
//! upload, completion; and the safe behaviour around them (fork pull
//! request runs, job token scope and lifetime, OIDC tokens, environment
//! gates, runner group restrictions, single-purpose registration tokens).

use std::collections::{BTreeMap, BTreeSet};
use std::future::{ready, Future};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use gitvault_actions::run::{Conclusion, Status};
use gitvault_actions::runners::{GroupVisibility, RunnerGroup, RunnerOwner};
use gitvault_actions::ports::RunnerService;
use gitvault_actions_engine::engine::{EngineConfig, NeedsStatus};
use gitvault_actions_engine::logs::MemLogStore;
use gitvault_actions_engine::model::PullRequestFacts;
use gitvault_actions_engine::planner::{EventFacts, Planner, WorkflowConditions};
use gitvault_actions_engine::ports::{ActionsSettings, EngineHost, IssuedJobToken, JobTokenRequest, RepoFacts};
use gitvault_actions_engine::runs::Review;
use gitvault_actions_engine::store::{EngineStore, MemEngineStore};
use gitvault_actions_engine::{Engine, EngineError};
use gitvault_actions_service::{ActionsService, Service};
use gitvault_environments::{Environment, Gate, Reviewer, ReviewerKind, Rule};
use gitvault_workflows::TriggerEvent;
use http_body_util::BodyExt;
use ring::rand::SystemRandom;
use ring::signature::{RsaKeyPair, RsaPublicKeyComponents, RSA_PSS_SHA256};
use serde_json::{json, Value};
use tower::ServiceExt;

const BASE: &str = "http://gv.test";
const OWNER: u64 = 10;
const ORG: u64 = 50;
const REVIEWER: u64 = 77;

// ------------------------------------------------------------------ host

#[derive(Default)]
struct HostState {
    settings: BTreeMap<u64, ActionsSettings>,
    secrets: BTreeMap<String, String>,
    env_secrets: BTreeMap<String, String>,
    issued: Vec<JobTokenRequest>,
    revoked: BTreeSet<u64>,
    environments: BTreeMap<String, Environment>,
    writers: BTreeSet<u64>,
}

#[derive(Default)]
struct FakeHost {
    s: Mutex<HostState>,
}

impl FakeHost {
    fn repo(id: u64) -> Option<RepoFacts> {
        let (name, owner_login, owner_id, org, vis) = match id {
            1 => ("r", "o", OWNER, false, "public"),
            2 => ("r2", "org", ORG, true, "private"),
            3 => ("r3", "org", ORG, true, "private"),
            _ => return None,
        };
        Some(RepoFacts {
            id,
            name: name.into(),
            owner_login: owner_login.into(),
            owner_id,
            owner_is_org: org,
            visibility: vis.into(),
            default_branch: "main".into(),
        })
    }
}

impl EngineHost for FakeHost {
    fn repo_facts(&self, repo: u64) -> impl Future<Output = Option<RepoFacts>> + Send + '_ {
        ready(Self::repo(repo))
    }

    fn user_login(&self, user: u64) -> Option<String> {
        Some(format!("user{user}"))
    }

    fn user_can_write(&self, _repo: &RepoFacts, user: u64) -> impl Future<Output = bool> + Send + '_ {
        ready(user == OWNER || self.s.lock().unwrap().writers.contains(&user))
    }

    fn settings(&self, repo: &RepoFacts) -> impl Future<Output = ActionsSettings> + Send + '_ {
        ready(self.s.lock().unwrap().settings.get(&repo.id).cloned().unwrap_or_default())
    }

    fn job_secrets(&self, _repo: &RepoFacts, env: Option<u64>) -> impl Future<Output = Result<BTreeMap<String, String>, EngineError>> + Send + '_ {
        let s = self.s.lock().unwrap();
        let mut out = s.secrets.clone();
        if env.is_some() {
            out.extend(s.env_secrets.clone());
        }
        ready(Ok(out))
    }

    fn job_variables(&self, _repo: &RepoFacts, _env: Option<u64>) -> impl Future<Output = Result<BTreeMap<String, String>, EngineError>> + Send + '_ {
        ready(Ok(BTreeMap::from([("GREETING".to_string(), "hi".to_string())])))
    }

    fn issue_job_token(&self, request: JobTokenRequest) -> impl Future<Output = Result<IssuedJobToken, EngineError>> + Send + '_ {
        let mut s = self.s.lock().unwrap();
        s.issued.push(request);
        let handle = s.issued.len() as u64;
        ready(Ok(IssuedJobToken { token: format!("ghs_jobtoken{handle}"), handle }))
    }

    fn revoke_job_token(&self, handle: u64) -> impl Future<Output = ()> + Send + '_ {
        self.s.lock().unwrap().revoked.insert(handle);
        ready(())
    }

    fn environment(&self, repo: u64, name: String) -> impl Future<Output = Result<Environment, EngineError>> + Send + '_ {
        let mut s = self.s.lock().unwrap();
        let n = s.environments.len() as u64 + 1;
        let e = s.environments.entry(name.clone()).or_insert_with(|| Environment::new(100 + n, repo, name, 0)).clone();
        ready(Ok(e))
    }

    fn branch_protected(&self, _repo: u64, branch: String) -> impl Future<Output = bool> + Send + '_ {
        ready(branch == "main")
    }

    fn is_reviewer(&self, user: u64, reviewer: Reviewer) -> impl Future<Output = bool> + Send + '_ {
        ready(reviewer.kind == ReviewerKind::User && reviewer.id == user)
    }
}

// ------------------------------------------------------------------- app

struct App {
    engine: Engine<MemEngineStore, MemLogStore>,
    host: FakeHost,
    clock: Arc<AtomicI64>,
}

impl ActionsService for App {
    type Store = MemEngineStore;
    type Logs = MemLogStore;
    type Host = FakeHost;

    fn engine(&self) -> &Engine<MemEngineStore, MemLogStore> {
        &self.engine
    }

    fn host(&self) -> &FakeHost {
        &self.host
    }

    fn resolve_owner(&self, owner: String, repo: Option<String>) -> impl Future<Output = Option<RunnerOwner>> + Send + '_ {
        ready(match (owner.as_str(), repo.as_deref()) {
            ("o", Some("r")) => Some(RunnerOwner::Repository(1)),
            ("org", Some("r2")) => Some(RunnerOwner::Repository(2)),
            ("org", Some("r3")) => Some(RunnerOwner::Repository(3)),
            ("org", None) => Some(RunnerOwner::Organization(ORG)),
            _ => None,
        })
    }
}

fn app() -> (Arc<App>, Router) {
    let clock = Arc::new(AtomicI64::new(1_800_000_000));
    let c = clock.clone();
    let engine = Engine::new(
        MemEngineStore::default(),
        MemLogStore::default(),
        EngineConfig::new(BASE),
        Arc::new(gitvault_secrets::AeadCodec::ephemeral()),
        Box::new(WorkflowConditions::default()),
    )
    .unwrap()
    .with_clock(move || c.load(Ordering::SeqCst));
    let app = Arc::new(App { engine, host: FakeHost::default(), clock });
    let router = Service::<App>::routes().with_state(app.clone());
    (app, router)
}

async fn call(router: &Router, method: &str, uri: &str, auth: Option<String>, body: Value) -> (StatusCode, Value) {
    let uri = uri.strip_prefix(BASE).unwrap_or(uri).to_owned();
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(a) = auth {
        req = req.header("authorization", a);
    }
    let body = if body.is_null() { Body::empty() } else { Body::from(body.to_string()) };
    let res = router.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn raw(router: &Router, req: Request<Body>) -> StatusCode {
    router.clone().oneshot(req).await.unwrap().status()
}

// ---------------------------------------------------------------- runner

struct FakeRunner {
    key: RsaKeyPair,
    client_id: String,
    auth_url: String,
    broker: String,
    token: String,
    session: String,
    id: u64,
}

impl FakeRunner {
    fn public_key_xml(key: &RsaKeyPair) -> String {
        let c = RsaPublicKeyComponents::<Vec<u8>>::from(key.public());
        format!("<RSAKeyValue><Modulus>{}</Modulus><Exponent>{}</Exponent></RSAKeyValue>", STANDARD.encode(&c.n), STANDARD.encode(&c.e))
    }

    fn assertion(&self, now: i64, aud: &str) -> String {
        let h = URL_SAFE_NO_PAD.encode(json!({ "alg": "PS256", "typ": "JWT" }).to_string());
        let p = URL_SAFE_NO_PAD.encode(
            json!({ "sub": self.client_id, "iss": self.client_id, "aud": aud, "nbf": now - 10, "exp": now + 290, "jti": "x" }).to_string(),
        );
        let signed = format!("{h}.{p}");
        let mut sig = vec![0; self.key.public().modulus_len()];
        self.key.sign(&RSA_PSS_SHA256, &SystemRandom::new(), signed.as_bytes(), &mut sig).unwrap();
        format!("{signed}.{}", URL_SAFE_NO_PAD.encode(sig))
    }

    /// `config.sh` then `run.sh` up to an open session.
    async fn configure(app: &App, router: &Router, url: &str, owner: RunnerOwner, name: &str, labels: &[&str], group: Option<u64>) -> Self {
        let key = RsaKeyPair::from_der(include_bytes!("fixtures/test_runner_key.der")).unwrap();
        let now = app.engine.now();
        let reg = app.engine.issue_runner_token(owner, false, OWNER, now + 3600).await.unwrap();
        let remote = Some(format!("RemoteAuth {reg}"));
        let (st, v) = call(router, "POST", "/api/v3/actions/runner-registration", remote.clone(), json!({ "url": url, "runner_event": "register" })).await;
        assert_eq!(st, 200, "{v}");
        assert_eq!(v["use_v2_flow"], true);
        let path = url.strip_prefix(BASE).unwrap();
        let api = if path.matches('/').count() == 1 { format!("/api/v3/orgs{path}/actions") } else { format!("/api/v3/repos{path}/actions") };
        let (st, groups) = call(router, "GET", &format!("{api}/runner-groups"), remote.clone(), Value::Null).await;
        assert_eq!(st, 200, "{groups}");
        assert_eq!(groups["runner_groups"][0]["default"], true);
        let (st, list) = call(router, "GET", &format!("{api}/runners?name={name}"), remote.clone(), Value::Null).await;
        assert_eq!((st, list["total_count"].as_u64()), (StatusCode::OK, Some(0)));
        let mut lab: Vec<Value> = vec![json!({ "name": "self-hosted", "type": "system" }), json!({ "name": "Linux", "type": "system" }), json!({ "name": "X64", "type": "system" })];
        lab.extend(labels.iter().map(|l| json!({ "name": l, "type": "user" })));
        let (st, r) = call(
            router,
            "POST",
            "/api/v3/actions/runners/register",
            remote,
            json!({ "url": url, "group_id": group.unwrap_or(1), "name": name, "version": "2.338.2", "updates_disabled": true,
                    "ephemeral": false, "labels": lab, "public_key": Self::public_key_xml(&key) }),
        )
        .await;
        assert_eq!(st, 200, "{r}");
        let mut runner = FakeRunner {
            key,
            client_id: r["authorization"]["client_id"].as_str().unwrap().to_owned(),
            auth_url: r["authorization"]["authorization_url"].as_str().unwrap().to_owned(),
            broker: r["authorization"]["server_url"].as_str().unwrap().to_owned(),
            token: String::new(),
            session: String::new(),
            id: r["id"].as_u64().unwrap(),
        };
        runner.login(app, router).await;
        // The service client reads connection data from the tenant first.
        let (st, c) = call(router, "GET", "/_services/actions/pipelines/_apis/connectionData?connectOptions=1", runner.bearer(), Value::Null).await;
        assert_eq!(st, 200, "{c}");
        assert_eq!(c["locationServiceData"]["accessMappings"][0]["accessPoint"], format!("{BASE}/_services/actions/pipelines"));
        let req = Request::builder().uri("/_services/actions/pipelines/_apis/connectionData").body(Body::empty()).unwrap();
        let res = router.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), 401, "connection data needs a runner token");
        assert_eq!(res.headers()["www-authenticate"], "Bearer", "the client gets its token after a bearer challenge");
        let (st, s) = call(router, "POST", &format!("{}session", runner.broker), runner.bearer(), json!({ "ownerName": "host", "agent": { "id": runner.id } })).await;
        assert_eq!(st, 200, "{s}");
        runner.session = s["sessionId"].as_str().unwrap().to_owned();
        runner
    }

    async fn login(&mut self, app: &App, router: &Router) {
        let form = format!(
            "grant_type=client_credentials&client_assertion_type=urn%3Aietf%3Aparams%3Aoauth%3Aclient-assertion-type%3Ajwt-bearer&client_assertion={}",
            self.assertion(app.engine.now(), &self.auth_url)
        );
        let req = Request::builder().method("POST").uri(self.auth_url.strip_prefix(BASE).unwrap()).body(Body::from(form)).unwrap();
        let res = router.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), 200);
        let v: Value = serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
        self.token = v["access_token"].as_str().unwrap().to_owned();
    }

    fn bearer(&self) -> Option<String> {
        Some(format!("Bearer {}", self.token))
    }

    /// One poll; `None` when no message came (the test clock does not move,
    /// so the server returns after its wait; callers poll only when a job
    /// is expected or use [`Self::poll_empty`]).
    async fn poll(&self, router: &Router) -> Option<Value> {
        let (st, m) = call(router, "GET", &format!("{}message?sessionId={}&status=Online", self.broker, self.session), self.bearer(), Value::Null).await;
        assert!(st == 200 || st == 202, "{st} {m}");
        (st == 200).then_some(m)
    }

    async fn acquire(&self, router: &Router) -> Value {
        let m = tokio::time::timeout(std::time::Duration::from_secs(5), self.poll(router)).await.expect("a job is offered").expect("a message");
        assert_eq!(m["messageType"], "RunnerJobRequest");
        let body: Value = serde_json::from_str(m["body"].as_str().unwrap()).unwrap();
        let run_service = body["run_service_url"].as_str().unwrap().to_owned();
        let (st, job) = call(router, "POST", &format!("{run_service}acquirejob"), self.bearer(), json!({ "jobMessageId": body["runner_request_id"], "runnerOS": "Linux" })).await;
        assert_eq!(st, 200, "{job}");
        job
    }
}

/// Whether a poll returns nothing within a short time.
async fn no_offer(app: &App, r: &FakeRunner) -> bool {
    let runner = app.engine.authenticate_runner(&r.token, app.engine.now()).await.unwrap();
    app.engine.poll_message(&app.host, &runner, &r.session).await.unwrap().is_none()
}

fn push_facts(actor: u64) -> EventFacts {
    EventFacts {
        event: "push".into(),
        trigger: TriggerEvent::Push { ref_name: "refs/heads/main".into(), changed_paths: None },
        git_ref: "refs/heads/main".into(),
        head_sha: "a".repeat(40),
        head_branch: Some("main".into()),
        actor_id: actor,
        triggering_actor_id: actor,
        head_repository_id: 1,
        pull_request: None,
        payload: json!({ "ref": "refs/heads/main" }),
        inputs: Default::default(),
        workflow_sha: "a".repeat(40),
        title: "Initial commit".into(),
    }
}

async fn start_run(app: &App, repo: u64, src: &str, facts: EventFacts) -> u64 {
    let r = FakeHost::repo(repo).unwrap();
    let settings = app.host.settings(&r).await;
    let new = Planner::default().plan(&r, &settings, &BTreeMap::new(), ".github/workflows/ci.yml", src, &facts).unwrap().unwrap();
    app.engine.create_run(&app.host, new).await.unwrap().id
}

fn variables(job: &Value) -> &serde_json::Map<String, Value> {
    job["variables"].as_object().unwrap()
}

fn vars_context(job: &Value) -> Vec<String> {
    job["contextData"]["vars"]["d"].as_array().map(|a| a.iter().map(|e| e["k"].as_str().unwrap().to_owned()).collect()).unwrap_or_default()
}

fn runtime_token(job: &Value) -> String {
    job["resources"]["endpoints"][0]["authorization"]["parameters"]["AccessToken"].as_str().unwrap().to_owned()
}

const HELLO: &str = "name: Hello\non: [push, pull_request]\njobs:\n  hello:\n    runs-on: [self-hosted, linux]\n    steps:\n      - run: echo hello\n";

// ----------------------------------------------------------------- tests

#[tokio::test]
async fn runner_registers_runs_a_job_uploads_logs_and_completes() {
    let (app, router) = app();
    app.host.s.lock().unwrap().secrets.insert("DEPLOY_KEY".into(), "s3cr3t".into());
    let runner = FakeRunner::configure(&app, &router, &format!("{BASE}/o/r"), RunnerOwner::Repository(1), "box", &[], None).await;
    let run_id = start_run(&app, 1, HELLO, push_facts(OWNER)).await;
    let job = runner.acquire(&router).await;

    // The message carries the job token and secrets as secret variables.
    let vars = variables(&job);
    assert_eq!(vars["GITHUB_TOKEN"]["value"], "ghs_jobtoken1");
    assert_eq!(vars["GITHUB_TOKEN"]["isSecret"], true);
    assert_eq!(vars["DEPLOY_KEY"]["value"], "s3cr3t");
    assert_eq!(vars["DEPLOY_KEY"]["isSecret"], true);
    assert_eq!(vars_context(&job), vec!["GREETING".to_string()], "trusted runs see configuration variables");
    assert_eq!(job["steps"].as_array().unwrap().len(), 1);
    // The runner reads the runtime token's claims, so it is shaped as a JWT.
    let runtime = runtime_token(&job);
    let parts: Vec<&str> = runtime.split('.').collect();
    assert_eq!(parts.len(), 3);
    let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap();
    assert!(claims["orchid"].as_str().unwrap().ends_with(".hello"), "{claims}");
    assert!(job["resources"]["endpoints"][0]["data"].get("GenerateIdTokenUrl").is_none());
    let issued = app.host.s.lock().unwrap().issued[0].clone();
    assert_eq!(issued.permissions.get("contents").map(String::as_str), Some("read"));
    assert!(issued.expires_at <= app.engine.now() + 24 * 3600);

    // The run and job are in progress.
    let run = app.engine.store().run(run_id).await.unwrap().unwrap();
    assert_eq!(run.status, Status::InProgress);

    // Renew, then upload a step log through the results service.
    let plan = job["plan"]["planId"].as_str().unwrap().to_owned();
    let job_id = job["jobId"].as_str().unwrap().to_owned();
    let (st, _) = call(&router, "POST", "/_services/actions/run/renewjob", runner.bearer(), json!({ "planId": plan, "jobId": job_id })).await;
    assert_eq!(st, 200);
    let runtime = Some(format!("Bearer {}", runtime_token(&job)));
    // The listener renews with the job's own credentials, for that job only.
    let (st, _) = call(&router, "POST", "/_services/actions/run/renewjob", runtime.clone(), json!({ "planId": plan, "jobId": job_id })).await;
    assert_eq!(st, 200);
    let other = "00000000-0000-4000-8000-000000000001";
    let (st, _) = call(&router, "POST", "/_services/actions/run/renewjob", runtime.clone(), json!({ "planId": plan, "jobId": other })).await;
    assert_eq!(st, 401, "a job's credentials renew no other job");
    let results = vars["system.github.results_endpoint"]["value"].as_str().unwrap().to_owned();
    let step_id = job["steps"][0]["id"].as_str().unwrap().to_owned();
    let (st, url) = call(
        &router,
        "POST",
        &format!("{results}twirp/results.services.receiver.Receiver/GetStepLogsSignedBlobURL"),
        runtime.clone(),
        json!({ "workflow_run_backend_id": plan, "workflow_job_run_backend_id": job_id, "step_backend_id": step_id }),
    )
    .await;
    assert_eq!(st, 200, "{url}");
    let logs_url = url["logs_url"].as_str().unwrap().strip_prefix(BASE).unwrap().to_owned();
    let put = Request::builder().method("PUT").uri(&logs_url).header("x-ms-blob-type", "BlockBlob").body(Body::from("hello\n")).unwrap();
    assert_eq!(raw(&router, put).await, StatusCode::CREATED);
    // A tampered signature is refused.
    let bad = Request::builder().method("PUT").uri(logs_url.replace("sig=", "sig=x")).body(Body::from("evil")).unwrap();
    assert_eq!(raw(&router, bad).await, StatusCode::FORBIDDEN);

    // Complete.
    let (st, v) = call(
        &router,
        "POST",
        "/_services/actions/run/completejob",
        runner.bearer(),
        json!({ "planId": plan, "jobId": job_id, "conclusion": "succeeded", "outputs": { "o": { "value": "1" }, "s": { "value": "x", "isSecret": true } },
                "stepResults": [{ "external_id": step_id, "number": 1, "name": "Run echo hello", "status": "completed", "conclusion": "succeeded",
                                  "started_at": "2027-01-15T08:00:00Z", "completed_at": "2027-01-15T08:00:01.5Z" }] }),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    let run = app.engine.store().run(run_id).await.unwrap().unwrap();
    assert_eq!((run.status, run.conclusion), (Status::Completed, Some(Conclusion::Success)));
    let jobs = app.engine.current_jobs(&run).await.unwrap();
    assert_eq!(jobs[0].outputs, BTreeMap::from([("o".to_string(), "1".to_string())]));
    assert_eq!(jobs[0].steps[0].conclusion, Some(Conclusion::Success));
    assert_eq!(app.engine.job_log(&jobs[0]).await.unwrap().unwrap(), b"hello\n");
    assert!(!app.engine.run_logs_zip(&run).await.unwrap().is_empty());

    // The job token is revoked and the runtime token no longer works.
    assert!(app.host.s.lock().unwrap().revoked.contains(&1));
    let (st, _) = call(&router, "POST", &format!("{results}twirp/results.services.receiver.Receiver/GetJobLogsSignedBlobURL"), runtime, json!({})).await;
    assert_eq!(st, 401);
}

#[tokio::test]
async fn registration_tokens_are_single_purpose_and_expire() {
    let (app, router) = app();
    let now = app.engine.now();
    let owner = RunnerOwner::Repository(1);
    let reg = app.engine.issue_runner_token(owner, false, OWNER, now + 3600).await.unwrap();
    let rm = app.engine.issue_runner_token(owner, true, OWNER, now + 3600).await.unwrap();
    let body = |e: &str| json!({ "url": format!("{BASE}/o/r"), "runner_event": e });
    // A removal token does not register, a registration token does not remove.
    let (st, _) = call(&router, "POST", "/api/v3/actions/runner-registration", Some(format!("RemoteAuth {rm}")), body("register")).await;
    assert_eq!(st, 401);
    let (st, _) = call(&router, "POST", "/api/v3/actions/runner-registration", Some(format!("RemoteAuth {reg}")), body("remove")).await;
    assert_eq!(st, 401);
    // A token for one repository does not work for another.
    let (st, _) = call(&router, "POST", "/api/v3/actions/runner-registration", Some(format!("RemoteAuth {reg}")), json!({ "url": format!("{BASE}/org/r2"), "runner_event": "register" })).await;
    assert_eq!(st, 404);
    // Expired.
    app.clock.fetch_add(3601, Ordering::SeqCst);
    let (st, v) = call(&router, "POST", "/api/v3/actions/runner-registration", Some(format!("RemoteAuth {reg}")), body("register")).await;
    assert_eq!(st, 401);
    assert!(!v.to_string().contains(&reg), "errors never echo the token");
    // A runner access token is not a registration token.
    let (st, _) = call(&router, "GET", "/api/v3/repos/o/r/actions/runner-groups", Some("RemoteAuth R-not-a-token".into()), Value::Null).await;
    assert_eq!(st, 401);
}

#[tokio::test]
async fn oauth_refuses_assertions_not_signed_by_the_runner() {
    let (app, router) = app();
    let mut runner = FakeRunner::configure(&app, &router, &format!("{BASE}/o/r"), RunnerOwner::Repository(1), "box", &[], None).await;
    // Wrong audience.
    let bad = runner.assertion(app.engine.now(), "https://elsewhere/token");
    assert_eq!(app.engine.oauth_token(&bad).await.unwrap_err(), EngineError::Unauthorized);
    // Tampered claims.
    let good = runner.assertion(app.engine.now(), &runner.auth_url);
    let parts: Vec<&str> = good.split('.').collect();
    let forged = format!("{}.{}.{}", parts[0], URL_SAFE_NO_PAD.encode(json!({ "sub": runner.client_id, "iss": runner.client_id, "aud": runner.auth_url, "exp": app.engine.now() + 100_000 }).to_string()), parts[2]);
    assert_eq!(app.engine.oauth_token(&forged).await.unwrap_err(), EngineError::Unauthorized);
    // Deleting the runner revokes its access token.
    assert!(app.engine.remove_runner(RunnerOwner::Repository(1), runner.id).await.unwrap());
    let (st, v) = call(&router, "GET", &format!("{}message?sessionId={}", runner.broker, runner.session), runner.bearer(), Value::Null).await;
    assert_eq!(st, 401);
    assert_eq!(v["errorKind"], "RunnerNotFound");
    runner.token.clear();
}

#[tokio::test]
async fn fork_pull_requests_wait_for_approval_and_get_no_secrets_or_write_tokens() {
    let (app, router) = app();
    {
        let mut s = app.host.s.lock().unwrap();
        s.secrets.insert("DEPLOY_KEY".into(), "s3cr3t".into());
    }
    let runner = FakeRunner::configure(&app, &router, &format!("{BASE}/o/r"), RunnerOwner::Repository(1), "box", &[], None).await;
    let mut f = push_facts(999);
    f.event = "pull_request".into();
    f.trigger = TriggerEvent::PullRequest { target: false, action: "opened".into(), base_ref: "main".into(), changed_paths: None };
    f.git_ref = "refs/pull/1/merge".into();
    f.head_branch = Some("feature".into());
    f.head_repository_id = 9;
    f.pull_request = Some(PullRequestFacts { number: 1, head_ref: "feature".into(), base_ref: "main".into(), head_sha: "b".repeat(40), from_fork: true });
    let src = "on: pull_request\npermissions: write-all\njobs:\n  t:\n    runs-on: self-hosted\n    steps:\n      - run: echo ${{ secrets.DEPLOY_KEY }}\n";
    let run_id = start_run(&app, 1, src, f).await;
    let run = app.engine.store().run(run_id).await.unwrap().unwrap();
    assert_eq!(run.conclusion, Some(Conclusion::ActionRequired));
    assert!(no_offer(&app, &runner).await, "nothing runs before an approval");

    app.engine.approve_run(&app.host, run_id).await.unwrap();
    let job = runner.acquire(&router).await;
    let vars = variables(&job);
    assert!(!vars.contains_key("DEPLOY_KEY"), "fork runs get no secrets");
    assert!(vars_context(&job).is_empty(), "fork runs get no configuration variables");
    let issued = app.host.s.lock().unwrap().issued[0].clone();
    assert!(issued.permissions.values().all(|v| v == "read"), "{:?}", issued.permissions);
    assert!(!issued.permissions.contains_key("id-token"));
    assert_eq!(job["contextData"]["github"]["d"].as_array().unwrap().iter().find(|e| e["k"] == "secret_source").unwrap()["v"], "None");
}

#[tokio::test]
async fn collaborator_pull_requests_from_forks_run_without_approval_but_still_without_secrets() {
    let (app, router) = app();
    app.host.s.lock().unwrap().secrets.insert("DEPLOY_KEY".into(), "s3cr3t".into());
    app.host.s.lock().unwrap().writers.insert(55);
    let runner = FakeRunner::configure(&app, &router, &format!("{BASE}/o/r"), RunnerOwner::Repository(1), "box", &[], None).await;
    let mut f = push_facts(55);
    f.event = "pull_request".into();
    f.trigger = TriggerEvent::PullRequest { target: false, action: "opened".into(), base_ref: "main".into(), changed_paths: None };
    f.pull_request = Some(PullRequestFacts { number: 2, head_ref: "x".into(), base_ref: "main".into(), head_sha: "c".repeat(40), from_fork: true });
    start_run(&app, 1, HELLO, f).await;
    let job = runner.acquire(&router).await;
    assert!(!variables(&job).contains_key("DEPLOY_KEY"));
}

#[tokio::test]
async fn runners_only_get_jobs_their_group_allows() {
    let (app, router) = app();
    // An organization group visible to r3 only.
    let group = app
        .engine
        .create_group(
            RunnerOwner::Organization(ORG),
            RunnerGroup { visibility: GroupVisibility::Selected, selected_repository_ids: vec![3], name: "only-r3".into(), ..Engine::<MemEngineStore, MemLogStore>::default_group(RunnerOwner::Organization(ORG)) },
        )
        .await
        .unwrap();
    let org_runner = FakeRunner::configure(&app, &router, &format!("{BASE}/org"), RunnerOwner::Organization(ORG), "org-box", &[], Some(group.id)).await;
    let other_repo_runner = FakeRunner::configure(&app, &router, &format!("{BASE}/o/r"), RunnerOwner::Repository(1), "r1-box", &[], None).await;

    start_run(&app, 2, HELLO, push_facts(OWNER)).await;
    assert!(no_offer(&app, &org_runner).await, "r2 is not in the group");
    assert!(no_offer(&app, &other_repo_runner).await, "a repository runner serves only its repository");

    let run3 = start_run(&app, 3, HELLO, push_facts(OWNER)).await;
    let job = org_runner.acquire(&router).await;
    let run = app.engine.store().run(run3).await.unwrap().unwrap();
    assert_eq!(job["plan"]["planId"], run.plan_id.as_str());
}

#[tokio::test]
async fn labels_must_all_match() {
    let (app, router) = app();
    let runner = FakeRunner::configure(&app, &router, &format!("{BASE}/o/r"), RunnerOwner::Repository(1), "box", &["gpu"], None).await;
    start_run(&app, 1, "on: push\njobs:\n  a:\n    runs-on: [self-hosted, arm64]\n    steps:\n      - run: x\n", push_facts(OWNER)).await;
    assert!(no_offer(&app, &runner).await);
    start_run(&app, 1, "on: push\njobs:\n  a:\n    runs-on: [self-hosted, GPU]\n    steps:\n      - run: x\n", push_facts(OWNER)).await;
    runner.acquire(&router).await;
}

#[tokio::test]
async fn oidc_tokens_need_id_token_write_and_verify_with_the_published_key() {
    let (app, router) = app();
    let runner = FakeRunner::configure(&app, &router, &format!("{BASE}/o/r"), RunnerOwner::Repository(1), "box", &[], None).await;
    let src = "on: push\npermissions:\n  id-token: write\n  contents: read\njobs:\n  deploy:\n    runs-on: self-hosted\n    environment: prod\n    steps:\n      - run: x\n";
    start_run(&app, 1, src, push_facts(OWNER)).await;
    let job = runner.acquire(&router).await;
    let url = job["resources"]["endpoints"][0]["data"]["GenerateIdTokenUrl"].as_str().unwrap().strip_prefix(BASE).unwrap().to_owned();
    let auth = Some(format!("Bearer {}", runtime_token(&job)));
    let (st, v) = call(&router, "GET", &format!("{url}&audience=sts.example"), auth.clone(), Value::Null).await;
    assert_eq!(st, 200, "{v}");
    let jwt = v["value"].as_str().unwrap();

    // Verify with the JWKS the server publishes.
    let (_, jwks) = call(&router, "GET", "/_services/token/.well-known/jwks", None, Value::Null).await;
    let k = &jwks["keys"][0];
    let mut point = vec![4u8];
    point.extend(URL_SAFE_NO_PAD.decode(k["x"].as_str().unwrap()).unwrap());
    point.extend(URL_SAFE_NO_PAD.decode(k["y"].as_str().unwrap()).unwrap());
    let parts: Vec<&str> = jwt.split('.').collect();
    let key = ring::signature::UnparsedPublicKey::new(&ring::signature::ECDSA_P256_SHA256_FIXED, point);
    key.verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &URL_SAFE_NO_PAD.decode(parts[2]).unwrap()).unwrap();
    let header: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[0]).unwrap()).unwrap();
    assert_eq!(header["kid"], k["kid"]);
    let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap();
    assert_eq!(claims["aud"], "sts.example");
    assert_eq!(claims["sub"], "repo:o/r:environment:prod");
    assert_eq!(claims["iss"], format!("{BASE}/_services/token"));
    assert_eq!(claims["repository"], "o/r");
    assert_eq!(claims["ref"], "refs/heads/main");
    assert_eq!(claims["environment"], "prod");
    assert_eq!(claims["runner_environment"], "self-hosted");
    let (_, conf) = call(&router, "GET", "/_services/token/.well-known/openid-configuration", None, Value::Null).await;
    assert_eq!(conf["issuer"], claims["iss"]);

    // The runner access token is not a job credential.
    let (st, _) = call(&router, "GET", &url, runner.bearer(), Value::Null).await;
    assert_eq!(st, 401);

    // A job without id-token: write gets no URL and no token.
    let (app2, router2) = self::app();
    let runner2 = FakeRunner::configure(&app2, &router2, &format!("{BASE}/o/r"), RunnerOwner::Repository(1), "box", &[], None).await;
    start_run(&app2, 1, HELLO, push_facts(OWNER)).await;
    let job2 = runner2.acquire(&router2).await;
    let (st, _) = call(&router2, "GET", &format!("{url}&audience=x"), Some(format!("Bearer {}", runtime_token(&job2))), Value::Null).await;
    assert_eq!(st, 403);
}

#[tokio::test]
async fn environments_gate_jobs_on_reviewers_timers_and_branches() {
    let (app, router) = app();
    {
        let mut s = app.host.s.lock().unwrap();
        s.env_secrets.insert("PROD_KEY".into(), "p".into());
        let mut prod = Environment::new(201, 1, "prod".into(), 0);
        prod.gates.push(Gate { id: 1, rule: Rule::RequiredReviewers { reviewers: vec![Reviewer { kind: ReviewerKind::User, id: REVIEWER }], prevent_self_review: true } });
        prod.gates.push(Gate { id: 2, rule: Rule::WaitTimer { minutes: 5 } });
        s.environments.insert("prod".into(), prod);
        let mut locked = Environment::new(202, 1, "locked".into(), 0);
        locked.gates.push(Gate { id: 3, rule: Rule::BranchPolicy { protected_branches: false, policies: vec![] } });
        s.environments.insert("locked".into(), locked);
    }
    let runner = FakeRunner::configure(&app, &router, &format!("{BASE}/o/r"), RunnerOwner::Repository(1), "box", &[], None).await;

    // A branch policy that names no branch blocks the deployment.
    let blocked = start_run(&app, 1, "on: push\njobs:\n  d:\n    runs-on: self-hosted\n    environment: locked\n    steps:\n      - run: x\n", push_facts(OWNER)).await;
    let run = app.engine.store().run(blocked).await.unwrap().unwrap();
    assert_eq!(run.conclusion, Some(Conclusion::Failure));
    let jobs = app.engine.current_jobs(&run).await.unwrap();
    assert!(String::from_utf8(app.engine.job_log(&jobs[0]).await.unwrap().unwrap()).unwrap().contains("not allowed to deploy to locked"));

    let run_id = start_run(&app, 1, "on: push\njobs:\n  d:\n    runs-on: self-hosted\n    environment: prod\n    steps:\n      - run: x\n", push_facts(OWNER)).await;
    let waiting = app.engine.waiting_jobs(run_id).await.unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(app.engine.store().run(run_id).await.unwrap().unwrap().status, Status::Waiting);
    assert!(no_offer(&app, &runner).await);

    // Not a reviewer.
    let review = |approve| Review { environment_ids: vec![201], approve, comment: "ok".into() };
    assert!(matches!(app.engine.review_deployments(&app.host, run_id, OWNER, review(true)).await, Err(EngineError::Invalid(_))));
    // The reviewer approves; the wait timer still holds the job.
    app.engine.review_deployments(&app.host, run_id, REVIEWER, review(true)).await.unwrap();
    assert!(no_offer(&app, &runner).await);
    app.clock.fetch_add(301, Ordering::SeqCst);
    app.engine.sweep(&app.host).await.unwrap();
    let job = runner.acquire(&router).await;
    assert_eq!(variables(&job)["PROD_KEY"]["value"], "p", "environment secrets reach approved jobs");
    assert_eq!(job["actionsEnvironment"]["name"], "prod");
    assert_eq!(app.engine.approvals(run_id).await.unwrap()[0].state, "approved");
}

#[tokio::test]
async fn rejected_deployments_fail_the_job() {
    let (app, _router) = app();
    {
        let mut s = app.host.s.lock().unwrap();
        let mut prod = Environment::new(201, 1, "prod".into(), 0);
        prod.gates.push(Gate { id: 1, rule: Rule::RequiredReviewers { reviewers: vec![Reviewer { kind: ReviewerKind::User, id: REVIEWER }], prevent_self_review: false } });
        s.environments.insert("prod".into(), prod);
    }
    let run_id = start_run(&app, 1, "on: push\njobs:\n  d:\n    runs-on: self-hosted\n    environment: prod\n    steps:\n      - run: x\n", push_facts(OWNER)).await;
    app.engine.review_deployments(&app.host, run_id, REVIEWER, Review { environment_ids: vec![201], approve: false, comment: String::new() }).await.unwrap();
    let run = app.engine.store().run(run_id).await.unwrap().unwrap();
    assert_eq!((run.status, run.conclusion), (Status::Completed, Some(Conclusion::Failure)));
}

#[tokio::test]
async fn needs_and_conditions_order_jobs() {
    let (app, router) = app();
    let runner = FakeRunner::configure(&app, &router, &format!("{BASE}/o/r"), RunnerOwner::Repository(1), "box", &[], None).await;
    let src = "on: push\njobs:\n  a:\n    runs-on: self-hosted\n    steps:\n      - run: x\n  b:\n    needs: a\n    runs-on: self-hosted\n    steps:\n      - run: y\n  c:\n    needs: a\n    if: failure()\n    runs-on: self-hosted\n    steps:\n      - run: z\n";
    let run_id = start_run(&app, 1, src, push_facts(OWNER)).await;
    let a = runner.acquire(&router).await;
    assert!(no_offer(&app, &runner).await, "b waits for a (and the runner is busy)");
    let (st, _) = call(&router, "POST", "/_services/actions/run/completejob", runner.bearer(), json!({ "planId": a["plan"]["planId"], "jobId": a["jobId"], "conclusion": 2 })).await;
    assert_eq!(st, 200);
    let run = app.engine.store().run(run_id).await.unwrap().unwrap();
    let jobs = app.engine.current_jobs(&run).await.unwrap();
    let by = |k: &str| jobs.iter().find(|j| j.key == k).unwrap().clone();
    assert_eq!(by("a").conclusion, Some(Conclusion::Failure));
    assert_eq!(by("b").conclusion, Some(Conclusion::Skipped));
    assert_eq!(by("c").status, Status::Queued);
    let c = runner.acquire(&router).await;
    assert_eq!(c["jobName"], "c");
    let needs = &c["contextData"]["needs"]["d"][0];
    assert_eq!(needs["k"], "a");
}

#[tokio::test]
async fn cancel_tells_the_runner_and_force_cancel_ends_the_job() {
    let (app, router) = app();
    let runner = FakeRunner::configure(&app, &router, &format!("{BASE}/o/r"), RunnerOwner::Repository(1), "box", &[], None).await;
    let run_id = start_run(&app, 1, HELLO, push_facts(OWNER)).await;
    let job = runner.acquire(&router).await;
    app.engine.cancel_run(&app.host, run_id, false).await.unwrap();
    let m = runner.poll(&router).await.unwrap();
    assert_eq!(m["messageType"], "JobCancel");
    let body: Value = serde_json::from_str(m["body"].as_str().unwrap()).unwrap();
    assert_eq!(body["jobId"], job["jobId"]);
    // The runtime token keeps working until the job ends (the runner
    // uploads the cancelled steps' logs).
    let token = Some(format!("Bearer {}", runtime_token(&job)));
    let (st, _) = call(&router, "POST", "/_services/actions/results/twirp/results.services.receiver.Receiver/GetJobLogsSignedBlobURL", token.clone(), json!({})).await;
    assert_eq!(st, 200);
    app.engine.cancel_run(&app.host, run_id, true).await.unwrap();
    let run = app.engine.store().run(run_id).await.unwrap().unwrap();
    assert_eq!((run.status, run.conclusion), (Status::Completed, Some(Conclusion::Cancelled)));
    assert!(app.host.s.lock().unwrap().revoked.contains(&1));
    let (st, _) = call(&router, "POST", "/_services/actions/results/twirp/results.services.receiver.Receiver/GetJobLogsSignedBlobURL", token, json!({})).await;
    assert_eq!(st, 401);
    // The runner's late completion is accepted and frees it.
    let (st, _) = call(&router, "POST", "/_services/actions/run/completejob", runner.bearer(), json!({ "planId": job["plan"]["planId"], "jobId": job["jobId"], "conclusion": "canceled" })).await;
    assert_eq!(st, 200);
    let r = app.engine.store().runner(runner.id).await.unwrap().unwrap();
    assert_eq!(r.busy_job, None);
}

#[tokio::test]
async fn rerun_failed_jobs_keeps_successful_results() {
    let (app, router) = app();
    let runner = FakeRunner::configure(&app, &router, &format!("{BASE}/o/r"), RunnerOwner::Repository(1), "box", &[], None).await;
    let src = "on: push\njobs:\n  a:\n    runs-on: self-hosted\n    steps:\n      - run: x\n  b:\n    runs-on: self-hosted\n    steps:\n      - run: y\n";
    let run_id = start_run(&app, 1, src, push_facts(OWNER)).await;
    for result in ["succeeded", "failed"] {
        let j = runner.acquire(&router).await;
        call(&router, "POST", "/_services/actions/run/completejob", runner.bearer(), json!({ "planId": j["plan"]["planId"], "jobId": j["jobId"], "conclusion": result })).await;
    }
    let run = app.engine.store().run(run_id).await.unwrap().unwrap();
    assert_eq!(run.conclusion, Some(Conclusion::Failure));
    let failed: Vec<u64> = app.engine.current_jobs(&run).await.unwrap().iter().filter(|j| j.conclusion == Some(Conclusion::Failure)).map(|j| j.id).collect();
    let run = app.engine.rerun(&app.host, run_id, OWNER, Some(failed)).await.unwrap();
    assert_eq!((run.attempt, run.status), (2, Status::Queued));
    let jobs = app.engine.current_jobs(&run).await.unwrap();
    assert_eq!(jobs.iter().filter(|j| j.completed()).count(), 1);
    let j = runner.acquire(&router).await;
    call(&router, "POST", "/_services/actions/run/completejob", runner.bearer(), json!({ "planId": j["plan"]["planId"], "jobId": j["jobId"], "conclusion": "succeeded" })).await;
    let run = app.engine.store().run(run_id).await.unwrap().unwrap();
    assert_eq!(run.conclusion, Some(Conclusion::Success));
}

#[tokio::test]
async fn a_runner_that_stops_renewing_fails_its_job() {
    let (app, router) = app();
    let runner = FakeRunner::configure(&app, &router, &format!("{BASE}/o/r"), RunnerOwner::Repository(1), "box", &[], None).await;
    let run_id = start_run(&app, 1, HELLO, push_facts(OWNER)).await;
    runner.acquire(&router).await;
    app.clock.fetch_add(601, Ordering::SeqCst);
    app.engine.sweep(&app.host).await.unwrap();
    let run = app.engine.store().run(run_id).await.unwrap().unwrap();
    assert_eq!(run.conclusion, Some(Conclusion::Failure));
    assert!(app.host.s.lock().unwrap().revoked.contains(&1));
}

#[tokio::test]
async fn unsupported_jobs_fail_with_a_reason() {
    let (app, _router) = app();
    let run_id = start_run(&app, 1, "on: push\njobs:\n  a:\n    runs-on: self-hosted\n    steps:\n      - uses: actions/checkout@v4\n", push_facts(OWNER)).await;
    let run = app.engine.store().run(run_id).await.unwrap().unwrap();
    assert_eq!(run.conclusion, Some(Conclusion::Failure));
    let job = &app.engine.current_jobs(&run).await.unwrap()[0];
    assert!(job.failure.as_deref().unwrap().contains("not supported"));
    let _ = NeedsStatus { all_succeeded: true, any_failed: false, cancelled: false };
}

#[tokio::test]
async fn runner_service_lists_registered_runners() {
    let (app, router) = app();
    let runner = FakeRunner::configure(&app, &router, &format!("{BASE}/o/r"), RunnerOwner::Repository(1), "box", &["gpu"], None).await;
    let list = app.engine.list_runners(RunnerOwner::Repository(1)).await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, runner.id);
    assert_eq!(list[0].raw_status.as_str(), "online");
    assert!(list[0].labels.iter().any(|l| l.name == "gpu"));
    assert_eq!(list[0].os, "Linux");
}
