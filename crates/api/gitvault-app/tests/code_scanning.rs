//! Code scanning in the full application: SARIF uploads checked against
//! the repository's git data, processed by the worker, served as analyses
//! and alerts; pull request check runs; the credential layer for every
//! credential kind the application issues.

mod common;

use axum::http::StatusCode;
use serde_json::{json, Value};

use common::*;
use gitvault_auth::token::{PermissionLevel, Target};
use gitvault_authz::{RepoRole, RoleRef};
use gitvault_code_scanning::payload::SarifPayload;
use gitvault_core::RepoId;
use gitvault_jobs::Shutdown;
use gitvault_repos::model::Account;

const HUBOT: u64 = 2;
const READER: u64 = 3;
const SARIFS: &str = "/repos/octo/hello/code-scanning/sarifs";

fn result(rule: &str, hash: &str, line: u64) -> Value {
    json!({
        "ruleId": rule,
        "message": {"text": "Tainted data reaches a <script> sink"},
        "locations": [{"physicalLocation": {"artifactLocation": {"uri": "file:///work/src/app.js"}, "region": {"startLine": line}}}],
        "partialFingerprints": {"primaryLocationLineHash": hash}
    })
}

fn run(tool: &str, category: &str, results: Vec<Value>) -> Value {
    json!({
        "tool": {"driver": {"name": tool, "version": "1.0", "rules": [
            {"id": "js/xss", "name": "XSS", "help": {"markdown": "[docs](https://example.invalid/x)"},
             "defaultConfiguration": {"level": "error"}, "properties": {"security-severity": "8.1"}},
            {"id": "js/unused", "defaultConfiguration": {"level": "note"}}
        ]}},
        "automationDetails": {"id": format!("{category}/")},
        "results": results
    })
}

fn sarif(runs: Vec<Value>) -> String {
    SarifPayload::encode(json!({"version": "2.1.0", "runs": runs}).to_string().as_bytes())
}

fn body(commit: &str, ref_name: &str, runs: Vec<Value>) -> Value {
    json!({"commit_sha": commit, "ref": ref_name, "sarif": sarif(runs), "checkout_uri": "file:///work/"})
}

fn seeded() -> World {
    seeded_with(|full| full)
}

/// `octo/hello` with hubot (write) and reader (read), configured by
/// `configure` before it is shared.
fn seeded_with(configure: impl FnOnce(gitvault_app::Full) -> gitvault_app::Full) -> World {
    let seed = |full: &gitvault_app::Full| {
        full.core.accounts.insert(Account::user(HUBOT, "hubot"));
        full.core.accounts.insert(Account::user(READER, "reader"));
        let repo = RepoId::new(REPO).unwrap();
        full.core.abilities.grant_user(HUBOT, repo, RoleRef::Preset(RepoRole::Write));
        full.core.abilities.grant_user(READER, repo, RoleRef::Preset(RepoRole::Read));
    };
    world_at("https://gitvault.test", seed, configure)
}

async fn drain(w: &World) {
    w.full.code_scanning_worker("test").drain(&Shutdown::new()).await.unwrap();
}

async fn upload(w: &World, b: Value) -> String {
    let r = w.send("POST", SARIFS, Some(b)).await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.raw);
    r.body["id"].as_str().unwrap().to_owned()
}

fn states(r: &Res) -> Vec<(u64, String)> {
    r.body
        .as_array()
        .unwrap()
        .iter()
        .map(|a| (a["number"].as_u64().unwrap(), a["state"].as_str().unwrap_or("null").to_owned()))
        .collect()
}

#[tokio::test]
async fn upload_is_processed_into_analyses_and_alerts() {
    let w = seeded();
    let id = upload(&w, body(&w.main_sha, "refs/heads/main", vec![run("CodeQL", "js", vec![result("js/xss", "h1", 3), result("js/xss", "h2", 9)])])).await;
    assert_eq!(id.len(), 36);
    let status = format!("{SARIFS}/{id}");
    let r = w.send("GET", &status, None).await;
    assert_eq!(r.body, json!({"processing_status": "pending", "errors": null}), "{}", r.raw);
    drain(&w).await;
    let r = w.send("GET", &status, None).await;
    assert_eq!(r.body["processing_status"], "complete", "{}", r.raw);
    assert_eq!(r.body["analyses_url"], format!("{API}/repos/octo/hello/code-scanning/analyses?sarif_id={id}"));

    let r = w.send("GET", "/repos/octo/hello/code-scanning/analyses", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body[0]["commit_sha"], w.main_sha);
    assert_eq!(r.body[0]["category"], "js/");
    assert_eq!(r.body[0]["results_count"], 2);
    assert_eq!(r.body[0]["deletable"], true);

    let r = w.send("GET", "/repos/octo/hello/code-scanning/alerts", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(states(&r), vec![(2, "open".into()), (1, "open".into())]);
    // Paths are made relative to the checkout; nothing is read from them.
    assert_eq!(r.body[1]["most_recent_instance"]["location"]["path"], "src/app.js");
    // Markdown help and messages are returned as uploaded.
    assert_eq!(r.body[1]["rule"]["help"], "[docs](https://example.invalid/x)");
    assert_eq!(r.body[1]["most_recent_instance"]["message"]["text"], "Tainted data reaches a <script> sink");
    assert_eq!(r.body[1]["rule"]["security_severity_level"], "high");

    let r = w.send_as("GET", "/repos/octo/hello/code-scanning/analyses/1", Some(&w.token), None).await;
    assert_eq!(r.body["tool"]["name"], "CodeQL");

    // The SARIF download passes media type negotiation for this route only.
    let sarif_get = |path: &'static str| {
        let w = &w;
        async move {
            let req = axum::http::Request::get(path)
                .header("authorization", format!("token {}", w.token))
                .header("accept", "application/sarif+json")
                .body(axum::body::Body::empty())
                .unwrap();
            let res = tower::ServiceExt::oneshot(w.app.clone(), req).await.unwrap();
            let status = res.status();
            let ct = res.headers().get("content-type").map(|v| v.to_str().unwrap().to_owned());
            let bytes = http_body_util::BodyExt::collect(res.into_body()).await.unwrap().to_bytes();
            (status, ct, serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null))
        }
    };
    let (status, ct, doc) = sarif_get("/repos/octo/hello/code-scanning/analyses/1").await;
    assert_eq!(status, StatusCode::OK, "{doc}");
    assert_eq!(ct.as_deref(), Some("application/sarif+json"));
    assert_eq!(doc["runs"][0]["tool"]["driver"]["name"], "CodeQL", "{doc}");
    let (status, _, _) = sarif_get("/repos/octo/hello/code-scanning/alerts").await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
}

#[tokio::test]
async fn reanalysis_fixes_reopens_and_keeps_dismissals_and_configurations_apart() {
    let w = seeded();
    let main = w.main_sha.clone();
    let js = |results| run("CodeQL", "js", results);
    upload(&w, body(&main, "refs/heads/main", vec![js(vec![result("js/xss", "h1", 3), result("js/xss", "h2", 9)]), run("Semgrep", "js", vec![result("js/xss", "h1", 3)])])).await;
    drain(&w).await;
    // Three alerts: CodeQL h1, CodeQL h2 and Semgrep h1 (tools never share).
    let r = w.send("GET", "/repos/octo/hello/code-scanning/alerts?direction=asc", None).await;
    assert_eq!(states(&r), vec![(1, "open".into()), (2, "open".into()), (3, "open".into())]);
    assert_eq!(r.body[2]["tool"]["name"], "Semgrep");

    let r = w.send("PATCH", "/repos/octo/hello/code-scanning/alerts/2", Some(json!({"state": "dismissed", "dismissed_reason": "false positive"}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);

    // CodeQL no longer reports h1; Semgrep's run is untouched; a second
    // category reports h1 again without affecting the first.
    upload(&w, body(&main, "refs/heads/main", vec![js(vec![result("js/xss", "h2", 9)]), run("CodeQL", "py", vec![result("js/xss", "h1", 3)])])).await;
    drain(&w).await;
    let r = w.send("GET", "/repos/octo/hello/code-scanning/alerts?direction=asc", None).await;
    assert_eq!(states(&r), vec![(1, "open".into()), (2, "dismissed".into()), (3, "open".into())], "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/code-scanning/alerts/1/instances", None).await;
    let mut by_category: Vec<(String, String)> =
        r.body.as_array().unwrap().iter().map(|i| (i["category"].as_str().unwrap().to_owned(), i["state"].as_str().unwrap().to_owned())).collect();
    by_category.sort();
    assert_eq!(by_category, vec![("js/".into(), "fixed".into()), ("py/".into(), "open".into())]);

    // Without the py result as well, alert 1 is fixed; it reopens later.
    upload(&w, body(&main, "refs/heads/main", vec![run("CodeQL", "py", vec![])])).await;
    drain(&w).await;
    let r = w.send("GET", "/repos/octo/hello/code-scanning/alerts/1", None).await;
    assert_eq!(r.body["state"], "fixed", "{}", r.raw);
    assert!(r.body["fixed_at"].is_string());
    upload(&w, body(&main, "refs/heads/main", vec![js(vec![result("js/xss", "h1", 4), result("js/xss", "h2", 9)])])).await;
    drain(&w).await;
    let r = w.send("GET", "/repos/octo/hello/code-scanning/alerts?direction=asc", None).await;
    assert_eq!(states(&r), vec![(1, "open".into()), (2, "dismissed".into()), (3, "open".into())], "{}", r.raw);
    assert_eq!(r.body[0]["most_recent_instance"]["location"]["start_line"], 4);

    // Deleting the newest js analysis undoes it; the oldest needs confirmation.
    let r = w.send("GET", "/repos/octo/hello/code-scanning/analyses?tool_name=CodeQL&ref=main", None).await;
    let ids: Vec<u64> = r.body.as_array().unwrap().iter().filter(|a| a["category"] == "js/").map(|a| a["id"].as_u64().unwrap()).collect();
    assert_eq!(ids.len(), 3, "{}", r.raw);
    let r = w.send("DELETE", &format!("/repos/octo/hello/code-scanning/analyses/{}", ids[2]), None).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.raw);
    let r = w.send("DELETE", &format!("/repos/octo/hello/code-scanning/analyses/{}", ids[0]), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["next_analysis_url"], format!("{API}/repos/octo/hello/code-scanning/analyses/{}", ids[1]));
}

#[tokio::test]
async fn uploads_need_existing_commits_and_refs_and_bounded_documents() {
    // A 1 MB document limit keeps the decompression bomb small here.
    let w = seeded_with(|mut full| {
        full.repo.code_scanning.limits.max_sarif_bytes = 1 << 20;
        full
    });
    let ok = || vec![run("CodeQL", "js", vec![])];
    let r = w.send("POST", SARIFS, Some(body(&"f".repeat(40), "refs/heads/main", ok()))).await;
    assert_eq!((r.status, r.body["message"].clone()), (StatusCode::NOT_FOUND, json!("commit not found")), "{}", r.raw);
    let r = w.send("POST", SARIFS, Some(body(&w.main_sha, "refs/heads/nope", ok()))).await;
    assert_eq!(r.body["message"], "ref 'refs/heads/nope' not found in this repository", "{}", r.raw);
    let r = w.send("POST", SARIFS, Some(body(&w.main_sha, "refs/tags/v9", ok()))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
    let r = w.send("POST", SARIFS, Some(body(&w.main_sha, "refs/pull/5/head", ok()))).await;
    assert_eq!(r.body["message"], "ref is a pull request that could not be found", "{}", r.raw);
    // A document whose decompressed size passes the limit.
    let mut zeros = Vec::new();
    {
        use std::io::Write;
        let mut gz = flate2::write::GzEncoder::new(&mut zeros, flate2::Compression::best());
        let chunk = vec![b' '; 1 << 20];
        for _ in 0..64 {
            gz.write_all(&chunk).unwrap();
        }
        gz.finish().unwrap();
    }
    use base64::Engine;
    let field = base64::engine::general_purpose::STANDARD.encode(&zeros);
    let r = w.send("POST", SARIFS, Some(json!({"commit_sha": w.main_sha, "ref": "refs/heads/main", "sarif": field}))).await;
    assert_eq!((r.status, r.body.clone()), (StatusCode::PAYLOAD_TOO_LARGE, json!({"msg": "Invalid SARIF document: Decompressed document exceeds 1 MB."})));
    // A body larger than the gzip limit allows.
    let big = json!({"commit_sha": w.main_sha, "ref": "refs/heads/main", "sarif": "A".repeat(15 << 20)});
    let r = w.send("POST", SARIFS, Some(big)).await;
    assert_eq!((r.status, r.body.clone()), (StatusCode::PAYLOAD_TOO_LARGE, json!({"msg": "Gzipped SARIF file is too large"})));
    assert!(w.full.repo.code_scanning.store.pending_jobs().is_empty());
}

#[tokio::test]
async fn pull_request_uploads_complete_a_check_run() {
    let w = seeded();
    upload(&w, body(&w.main_sha, "refs/heads/main", vec![run("CodeQL command-line toolchain", "js", vec![result("js/xss", "h1", 3)])])).await;
    drain(&w).await;
    let r = w.send("POST", "/repos/octo/hello/pulls", Some(json!({"title": "Feature", "head": "feature", "base": "main"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let number = r.body["number"].as_u64().unwrap();
    let doc = vec![run("CodeQL command-line toolchain", "js", vec![result("js/xss", "h1", 3), result("js/xss", "h5", 20)])];
    upload(&w, body(&w.feature_sha, &format!("refs/pull/{number}/head"), doc)).await;
    let r = w.send("GET", &format!("/repos/octo/hello/commits/{}/check-runs", w.feature_sha), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["check_runs"][0]["name"], "CodeQL");
    assert_eq!(r.body["check_runs"][0]["status"], "in_progress");
    drain(&w).await;
    let r = w.send("GET", &format!("/repos/octo/hello/commits/{}/check-runs", w.feature_sha), None).await;
    let run = &r.body["check_runs"][0];
    assert_eq!((run["status"].clone(), run["conclusion"].clone()), (json!("completed"), json!("failure")), "{}", r.raw);
    assert_eq!(run["output"]["title"], "1 new alert");
    assert!(run["output"]["text"].as_str().unwrap().contains("src/app.js:20"), "{}", r.raw);
    // The pull request ref has both alerts; main still has one.
    let r = w.send("GET", &format!("/repos/octo/hello/code-scanning/alerts?pr={number}"), None).await;
    assert_eq!(r.body.as_array().map(Vec::len), Some(0), "pr= is the merge ref: {}", r.raw);
    let r = w.send("GET", &format!("/repos/octo/hello/code-scanning/alerts?ref=refs/pull/{number}/head"), None).await;
    assert_eq!(r.body.as_array().map(Vec::len), Some(2), "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/code-scanning/alerts", None).await;
    assert_eq!(r.body.as_array().map(Vec::len), Some(1), "{}", r.raw);
}

/// Who may read, upload, dismiss and delete, for sessions' stand-ins
/// (classic tokens with full scopes) and narrowed credentials.
#[tokio::test]
async fn credential_matrix() {
    let w = seeded();
    upload(&w, body(&w.main_sha, "refs/heads/main", vec![run("CodeQL", "js", vec![result("js/xss", "h1", 3)])])).await;
    drain(&w).await;
    use PermissionLevel::{Read, Write};
    let hubot_repo = classic_token(&w, 20, HUBOT, &["repo"]);
    let hubot_secev = classic_token(&w, 21, HUBOT, &["security_events"]);
    let hubot_public = classic_token(&w, 22, HUBOT, &["public_repo"]);
    let hubot_user = classic_token(&w, 23, HUBOT, &["read:user"]);
    let reader = classic_token(&w, 24, READER, &["repo"]);
    let octo_secev = classic_token(&w, 25, OCTO, &["security_events"]);
    let fg_write = fine_grained_token(&w, 30, HUBOT, Target::User(OCTO), None, &[("security_events", Write)]);
    let fg_read = fine_grained_token(&w, 31, HUBOT, Target::User(OCTO), None, &[("security_events", Read)]);
    let fg_contents = fine_grained_token(&w, 32, HUBOT, Target::User(OCTO), None, &[("contents", Write)]);
    let fg_octo_write = fine_grained_token(&w, 33, OCTO, Target::User(OCTO), None, &[("security_events", Write)]);
    let fg_other_repo = fine_grained_token(&w, 34, HUBOT, Target::User(OCTO), Some(&[99]), &[("security_events", Write)]);

    let read = |t: Option<String>| {
        let w = &w;
        async move { w.send_as("GET", "/repos/octo/hello/code-scanning/alerts", t.as_deref(), None).await.status.as_u16() }
    };
    let post = |t: String| {
        let w = &w;
        async move { w.send_as("POST", SARIFS, Some(&t), Some(body(&w.main_sha, "refs/heads/main", vec![run("CodeQL", "js", vec![])]))).await.status.as_u16() }
    };
    let patch = |t: String, state: &'static str| {
        let w = &w;
        let b = if state == "open" { json!({"state": "open"}) } else { json!({"state": "dismissed", "dismissed_reason": "won't fix"}) };
        async move { w.send_as("PATCH", "/repos/octo/hello/code-scanning/alerts/1", Some(&t), Some(b)).await.status.as_u16() }
    };

    for (name, token, status) in [
        ("anonymous", None, 403),
        ("reader", Some(reader.clone()), 403),
        ("hubot repo", Some(hubot_repo.clone()), 200),
        ("hubot security_events", Some(hubot_secev.clone()), 200),
        ("hubot public_repo on a public repository", Some(hubot_public.clone()), 200),
        ("hubot read:user", Some(hubot_user.clone()), 403),
        ("fine-grained write", Some(fg_write.clone()), 200),
        ("fine-grained read", Some(fg_read.clone()), 200),
        ("fine-grained contents", Some(fg_contents.clone()), 403),
        ("fine-grained other repository", Some(fg_other_repo.clone()), 403),
    ] {
        assert_eq!(read(token).await, status, "read: {name}");
    }
    for (name, token, status) in [
        ("reader", reader.clone(), 403),
        ("hubot read:user", hubot_user.clone(), 403),
        ("fine-grained read", fg_read.clone(), 403),
        ("fine-grained contents", fg_contents.clone(), 403),
        ("hubot repo", hubot_repo.clone(), 202),
        ("hubot security_events", hubot_secev.clone(), 202),
        ("hubot public_repo", hubot_public.clone(), 202),
        ("fine-grained write", fg_write.clone(), 202),
    ] {
        assert_eq!(post(token).await, status, "upload: {name}");
    }
    assert_eq!(patch(fg_read.clone(), "dismissed").await, 403);
    assert_eq!(patch(reader.clone(), "dismissed").await, 403);
    assert_eq!(patch(fg_write.clone(), "dismissed").await, 200);
    assert_eq!(patch(hubot_secev.clone(), "open").await, 200);

    // Deleting: writers may not (any credential of theirs); fine-grained
    // tokens need security_events write and the owner's... write role is
    // enough for them; classic tokens need the deleter role.
    drain(&w).await;
    let newest = |w: &World| {
        let r = w.full.clone();
        async move {
            use gitvault_code_scanning::ports::CodeScanningStore;
            let all = r.repo.code_scanning.store.analyses(RepoId::new(REPO).unwrap()).await.unwrap();
            all.iter().map(|a| a.id).max().unwrap()
        }
    };
    let delete = |t: String, id: u64| {
        let w = &w;
        async move { w.send_as("DELETE", &format!("/repos/octo/hello/code-scanning/analyses/{id}?confirm_delete"), Some(&t), None).await.status.as_u16() }
    };
    let id = newest(&w).await;
    assert_eq!(delete(hubot_repo.clone(), id).await, 403);
    assert_eq!(delete(hubot_secev.clone(), id).await, 403);
    assert_eq!(delete(fg_read.clone(), id).await, 403);
    assert_eq!(delete(fg_write.clone(), id).await, 200);
    let id = newest(&w).await;
    assert_eq!(delete(fg_octo_write.clone(), id).await, 200);
    let id = newest(&w).await;
    assert_eq!(delete(octo_secev.clone(), id).await, 200);

    // Default setup: administration.
    let r = w.send("GET", "/repos/octo/hello/code-scanning/default-setup", None).await;
    assert_eq!((r.status, r.body["state"].clone()), (StatusCode::OK, json!("not-configured")), "{}", r.raw);
    let r = w.send_as("GET", "/repos/octo/hello/code-scanning/default-setup", Some(&hubot_repo), None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.raw);
}
