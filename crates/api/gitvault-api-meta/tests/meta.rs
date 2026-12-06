use std::sync::atomic::Ordering;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, Response, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::platform::{self, ApiVersions, InMemoryRateLimiter, Platform, RateLimitConfig};
use gitvault_api::ApiConfig;
use gitvault_api_meta::memory::MemMeta;
use gitvault_api_meta::{routes, IssueRef, MetaSettings, SshPublicKeys};

const ED25519: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";

fn api() -> ApiConfig {
    ApiConfig { api_base: "https://api.example.com".into(), docs_base: "https://docs.example.com".into() }
}

fn backend() -> MemMeta {
    let settings = MetaSettings {
        web_base: "https://example.com".into(),
        verifiable_password_authentication: true,
        ssh_keys: SshPublicKeys { ed25519: Some(format!("{ED25519} host")), ..Default::default() },
        hooks: vec!["192.0.2.0/24".into()],
        git: vec!["198.51.100.0/24".into()],
        domains: vec![("website".into(), json!(["*.example.com"])), ("storage".into(), json!([]))],
        ..Default::default()
    };
    let b = MemMeta::new(api(), settings);
    b.world.users.lock().unwrap().insert("mona".into(), "mona".into());
    b.world.repositories.lock().unwrap().insert("octo/app".into(), "octo/app".into());
    b.world.issues.lock().unwrap().insert(
        ("octo/app".into(), 7),
        IssueRef {
            id: 70,
            number: 7,
            name_with_owner: "octo/app".into(),
            owner: "octo".into(),
            pull_request: true,
            html_url: "https://example.com/octo/app/pull/7".into(),
            repo_url: "https://example.com/octo/app".into(),
        },
    );
    b
}

fn app(b: MemMeta) -> Router {
    routes::<MemMeta>().with_state(Arc::new(b))
}

async fn send(app: &Router, req: Request<Body>) -> (Response<Body>, Vec<u8>) {
    let res = app.clone().oneshot(req).await.unwrap();
    let (parts, body) = res.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes().to_vec();
    (Response::from_parts(parts, Body::empty()), bytes)
}

async fn get(app: &Router, uri: &str) -> (Response<Body>, Vec<u8>) {
    send(app, Request::get(uri).body(Body::empty()).unwrap()).await
}

fn js(b: &[u8]) -> Value {
    serde_json::from_slice(b).unwrap()
}

fn text(b: &[u8]) -> String {
    String::from_utf8(b.to_vec()).unwrap()
}

fn ctype(r: &Response<Body>) -> &str {
    r.headers().get("content-type").unwrap().to_str().unwrap()
}

#[tokio::test]
async fn root_lists_hypermedia_in_legacy_order() {
    let a = app(backend());
    let (r, b) = get(&a, "/").await;
    assert_eq!(r.status(), 200);
    let s = text(&b);
    assert!(s.starts_with(r#"{"current_user_url":"https://api.example.com/user","current_user_authorizations_html_url":"https://example.com/settings/connections/applications{/client_id}","authorizations_url":"https://api.example.com/authorizations","code_search_url""#));
    assert!(s.ends_with(r#""user_search_url":"https://api.example.com/search/users?q={query}{&page,per_page,sort,order}"}"#));
    let v = js(&b);
    assert_eq!(v.as_object().unwrap().len(), 33);
    assert_eq!(v["hub_url"], "https://api.example.com/hub");
}

#[tokio::test]
async fn root_drops_removed_urls_in_2026_03_10() {
    let b = backend();
    let p = b.platform.clone();
    let a = platform::apply(app(b), p);
    let req = Request::get("/").header("x-gitvault-api-version", "2026-03-10").body(Body::empty()).unwrap();
    let (r, body) = send(&a, req).await;
    assert_eq!(r.status(), 200);
    let v = js(&body);
    assert!(v.get("hub_url").is_none() && v.get("authorizations_url").is_none());
    assert_eq!(v.as_object().unwrap().len(), 31);
}

#[tokio::test]
async fn emojis_are_sorted_urls() {
    let a = app(backend());
    let (r, b) = get(&a, "/emojis").await;
    assert_eq!(r.status(), 200);
    let s = text(&b);
    assert!(s.starts_with(r#"{"+1":"https://example.com/images/icons/emoji/unicode/1f44d.png?v8","-1":"#));
    let v = js(&b);
    assert_eq!(v["octocat"], "https://example.com/images/icons/emoji/octocat.png?v8");
    assert_eq!(v["tm"], "https://example.com/images/icons/emoji/unicode/2122.png?v8");
}

#[tokio::test]
async fn meta_payload_from_settings() {
    let a = app(backend());
    let (r, b) = get(&a, "/meta").await;
    assert_eq!(r.status(), 200);
    assert_eq!(
        text(&b),
        format!(
            r#"{{"verifiable_password_authentication":true,"ssh_key_fingerprints":{{"SHA256_ED25519":"+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU"}},"ssh_keys":["{ED25519}"],"hooks":["192.0.2.0/24"],"git":["198.51.100.0/24"],"domains":{{"website":["*.example.com"]}}}}"#
        )
    );
    let mut be = backend();
    be.settings.enterprise_version = Some("3.20.0".into());
    let (_, b) = get(&app(be), "/meta").await;
    assert_eq!(text(&b), r#"{"verifiable_password_authentication":true,"installed_version":"3.20.0"}"#);
}

fn platform_with(enabled: bool, skipped: bool) -> Arc<Platform> {
    let mut p = Platform::new(api(), ApiVersions::default(), Arc::new(InMemoryRateLimiter::new()));
    p.clock = Arc::new(platform::clock::ManualClock::new(1_000_000));
    p.rate_limits = RateLimitConfig {
        enabled,
        skipped_paths: if skipped { vec!["/rate_limit".into()] } else { vec![] },
        ..RateLimitConfig::default()
    };
    Arc::new(p)
}

#[tokio::test]
async fn rate_limit_reports_families_without_charging() {
    let mut b = backend();
    let p = platform_with(true, true);
    b.platform = p.clone();
    let a = platform::apply(app(b), p);
    let req = |uri: &str| Request::get(uri).header("x-client-ip", "203.0.113.9").body(Body::empty()).unwrap();
    // One charged request first.
    let (r, _) = send(&a, req("/zen")).await;
    assert_eq!(r.headers()["x-ratelimit-used"], "1");
    for _ in 0..2 {
        let (r, body) = send(&a, req("/rate_limit")).await;
        assert_eq!(r.status(), 200);
        assert_eq!(r.headers()["cache-control"], "no-cache");
        assert_eq!(r.headers()["x-ratelimit-used"], "1");
        let v = js(&body);
        let core = json!({"limit": 60, "used": 1, "remaining": 59, "reset": 1_003_600});
        assert_eq!(v["resources"]["core"], core);
        assert_eq!(v["rate"], core);
        assert_eq!(v["resources"]["search"], json!({"limit": 10, "used": 0, "remaining": 10, "reset": 1_000_060}));
        assert_eq!(v["resources"]["graphql"]["limit"], 0);
        let keys: Vec<&String> = v["resources"].as_object().unwrap().keys().collect();
        assert_eq!(keys.len(), 14);
        let s = text(&body);
        assert!(s.starts_with(r#"{"resources":{"core":"#) && s.contains(r#""enterprise_token_inventory":{"limit":60"#));
    }
}

#[tokio::test]
async fn rate_limit_disabled_is_404() {
    let mut b = backend();
    b.platform = platform_with(false, true);
    let a = app(b);
    let (r, body) = get(&a, "/rate_limit").await;
    assert_eq!(r.status(), 404);
    assert_eq!(
        text(&body),
        r#"{"message":"Rate limiting is not enabled.","documentation_url":"https://docs.example.com/rest/rate-limit/rate-limit#get-rate-limit-status-for-the-authenticated-user","status":"404"}"#
    );
}

#[tokio::test]
async fn zen_and_octocat() {
    let b = backend();
    b.next_random.store(3, Ordering::SeqCst);
    let a = app(b);
    let (r, body) = get(&a, "/zen").await;
    assert_eq!((r.status(), ctype(&r)), (StatusCode::OK, "text/plain;charset=utf-8"));
    assert_eq!(text(&body), "Anything added dilutes everything else.");
    let (r, body) = get(&a, "/octocat?s=Hello+GitVault").await;
    assert_eq!(ctype(&r), "application/octocat-stream");
    assert!(text(&body).contains("| Hello GitVault |"));
    let req = Request::get("/octocat?s=%3Cb%3E").header("user-agent", "Mozilla/5.0").body(Body::empty()).unwrap();
    let (r, body) = send(&a, req).await;
    assert_eq!(ctype(&r), "text/plain;charset=utf-8");
    assert!(text(&body).contains("| Anything added dilutes everything else. |"));
}

#[tokio::test]
async fn versions() {
    let a = app(backend());
    let (_, b) = get(&a, "/versions").await;
    assert_eq!(js(&b), json!(["2026-03-10", "2022-11-28"]));
    let (_, b) = get(&a, "/versions/latest").await;
    assert_eq!(text(&b), r#"{"version":"2026-03-10","released_at":"2026-03-10","retired_at":null}"#);
    let (_, b) = get(&a, "/versions/2022-11-28").await;
    assert_eq!(js(&b), json!({"version": "2022-11-28", "released_at": "2022-11-28", "retired_at": "2027-02-01"}));
    let (r, b) = get(&a, "/versions/2099-01-01").await;
    assert_eq!(r.status(), 404);
    assert_eq!(js(&b)["documentation_url"], "https://docs.example.com/rest/meta/meta#get-an-api-version");
}

#[tokio::test]
async fn versions_as_objects_under_next() {
    let b = backend();
    let mut p = Platform::new(api(), ApiVersions::default(), Arc::new(InMemoryRateLimiter::new()));
    p.versions.allow_next = true;
    let p = Arc::new(p);
    let a = platform::apply(app(b), p);
    let req = Request::get("/versions").header("x-gitvault-api-version", "next").body(Body::empty()).unwrap();
    let (r, body) = send(&a, req).await;
    assert_eq!(r.status(), 200);
    assert_eq!(js(&body)[1], json!({"version": "2022-11-28", "released_at": "2022-11-28", "retired_at": "2027-02-01"}));
}

#[tokio::test]
async fn gitignore_templates() {
    let a = app(backend());
    let (_, b) = get(&a, "/gitignore/templates").await;
    let v = js(&b);
    assert_eq!(v.as_array().unwrap().len(), 161);
    assert_eq!(v[0], "AL");
    let (r, b) = get(&a, "/gitignore/templates/Rust").await;
    assert_eq!(r.status(), 200);
    let v = js(&b);
    assert_eq!(v["name"], "Rust");
    assert!(v["source"].as_str().unwrap().contains("target"));
    assert!(text(&b).starts_with(r#"{"name":"Rust","source":"#));
    let req = Request::get("/gitignore/templates/Rust").header("accept", "application/vnd.gitvault.raw").body(Body::empty()).unwrap();
    let (r, b) = send(&a, req).await;
    assert_eq!(ctype(&r), "application/vnd.gitvault.raw; charset=utf-8");
    assert_eq!(text(&b), v["source"].as_str().unwrap());
    let (r, b) = get(&a, "/gitignore/templates/rust").await;
    assert_eq!(r.status(), 404);
    assert_eq!(text(&b), r#"{"message":"Not Found","documentation_url":"https://docs.example.com/v3/gitignore","status":"404"}"#);
}

#[tokio::test]
async fn licenses() {
    let a = app(backend());
    let (r, b) = get(&a, "/licenses").await;
    assert_eq!(r.status(), 200);
    let v = js(&b);
    assert_eq!(v.as_array().unwrap().len(), 13);
    assert_eq!(
        text(&b).split("},").nth(10).unwrap(),
        r#"{"key":"mit","name":"MIT License","spdx_id":"MIT","url":"https://api.example.com/licenses/mit","node_id":"L_kgCjbWl0""#
    );
    let (r, b) = get(&a, "/licenses?featured=true&per_page=2").await;
    assert_eq!(js(&b), json!([
        {"key": "apache-2.0", "name": "Apache License 2.0", "spdx_id": "Apache-2.0", "url": "https://api.example.com/licenses/apache-2.0", "node_id": "L_kgCqYXBhY2hlLTIuMA"},
        {"key": "gpl-3.0", "name": "GNU General Public License v3.0", "spdx_id": "GPL-3.0", "url": "https://api.example.com/licenses/gpl-3.0", "node_id": "L_kgCnZ3BsLTMuMA"}
    ]));
    assert_eq!(
        r.headers()["link"],
        "<https://api.example.com/licenses?featured=true&per_page=2&page=2>; rel=\"next\", <https://api.example.com/licenses?featured=true&per_page=2&page=2>; rel=\"last\""
    );
    let (_, b) = get(&a, "/licenses?featured=0").await;
    assert_eq!(js(&b).as_array().unwrap().len(), 10);

    let (r, b) = get(&a, "/licenses/MIT").await;
    assert_eq!(r.status(), 200);
    let s = text(&b);
    assert!(s.starts_with(r#"{"key":"mit","name":"MIT License","spdx_id":"MIT","url":"https://api.example.com/licenses/mit","node_id":"L_kgCjbWl0","html_url":"http://choosealicense.com/licenses/mit/","description":"A short and simple permissive license"#));
    let v = js(&b);
    assert_eq!(v["permissions"], json!(["commercial-use", "modifications", "distribution", "private-use"]));
    assert_eq!(v["conditions"], json!(["include-copyright"]));
    assert_eq!(v["limitations"], json!(["liability", "warranty"]));
    assert_eq!(v["featured"], true);
    assert!(v["implementation"].as_str().unwrap().starts_with("Create a text file"));
    assert!(s.ends_with(r#","featured":true}"#));
    let (r, _) = get(&a, "/licenses/0bsd").await;
    assert_eq!(r.status(), 200, "hidden licenses are served by key");
    let (r, b) = get(&a, "/licenses/other").await;
    assert_eq!(r.status(), 404);
    assert_eq!(js(&b)["documentation_url"], "https://docs.example.com/rest/licenses/licenses#get-a-license");
}

#[tokio::test]
async fn codes_of_conduct() {
    let a = app(backend());
    let (_, b) = get(&a, "/codes_of_conduct").await;
    assert_eq!(
        text(&b),
        r#"[{"key":"django","name":"Django","html_url":null,"url":"https://api.example.com/codes_of_conduct/django"},{"key":"contributor_covenant","name":"Contributor Covenant","html_url":null,"url":"https://api.example.com/codes_of_conduct/contributor_covenant"}]"#
    );
    let (r, b) = get(&a, "/codes_of_conduct/citizen_code_of_conduct").await;
    assert_eq!(r.status(), 200);
    let v = js(&b);
    assert_eq!(v["name"], "Citizen Code Of Conduct");
    assert!(v["body"].as_str().unwrap().len() > 100);
    let (_, b) = get(&a, "/codes_of_conduct/none").await;
    assert_eq!(text(&b), r#"{"key":"none","name":"None","html_url":null,"url":"https://api.example.com/codes_of_conduct/none","body":null}"#);
    let (r, b) = get(&a, "/codes_of_conduct/nope").await;
    assert_eq!(r.status(), 404);
    assert_eq!(js(&b)["documentation_url"], "https://docs.example.com/rest/codes-of-conduct/codes-of-conduct#get-a-code-of-conduct");
}

fn post(uri: &str, ctype: &str, body: impl Into<Body>) -> Request<Body> {
    Request::post(uri).header("content-type", ctype).body(body.into()).unwrap()
}

#[tokio::test]
async fn markdown_render() {
    let a = app(backend());
    let (r, b) = send(&a, post("/markdown", "application/json", r#"{"text":"Hello **you**"}"#)).await;
    assert_eq!(r.status(), 200);
    assert_eq!(ctype(&r), "text/html;charset=utf-8");
    assert_eq!(r.headers()["x-commonmarker-version"], "0.23.13");
    assert_eq!(text(&b), "<p>Hello <strong>you</strong></p>");

    let body = json!({"text": "Hi @mona, see #7\n- [x] ok", "mode": "gfm", "context": "octo/app"}).to_string();
    let (r, b) = send(&a, post("/markdown", "application/json", body)).await;
    assert_eq!(r.status(), 200);
    let s = text(&b);
    assert!(s.contains(r#"<a class="user-mention notranslate" data-hovercard-type="user" data-hovercard-url="/users/mona/hovercard" data-octo-click="hovercard-link-click" data-octo-dimensions="link_type:self" href="https://example.com/mona">@mona</a>"#), "{s}");
    assert!(s.contains(r#"data-hovercard-type="pull_request" data-hovercard-url="/octo/app/pull/7/hovercard" href="https://example.com/octo/app/pull/7">#7</a>"#), "{s}");
    assert!(s.contains(r#"<li class="task-list-item"><input type="checkbox""#), "{s}");

    // Without a readable context, bare references stay text.
    let body = json!({"text": "see #7", "mode": "gfm", "context": "octo/secret"}).to_string();
    let (_, b) = send(&a, post("/markdown", "application/json", body)).await;
    assert_eq!(text(&b), "<p>see #7</p>");
}

#[tokio::test]
async fn markdown_errors() {
    let a = app(backend());
    let doc = "https://docs.example.com/rest/markdown/markdown#render-a-markdown-document";
    let (r, b) = send(&a, post("/markdown", "application/json", "{nope")).await;
    assert_eq!(r.status(), 400);
    assert_eq!(text(&b), format!(r#"{{"message":"Problems parsing JSON","documentation_url":"{doc}","status":"400"}}"#));
    let (r, b) = send(&a, post("/markdown", "application/json", "[]")).await;
    assert_eq!((r.status(), js(&b)["message"].clone()), (StatusCode::BAD_REQUEST, json!("Body should be a JSON object")));
    let (r, b) = send(&a, post("/markdown", "application/json", r#"{"text":1}"#)).await;
    assert_eq!(r.status(), 422);
    assert_eq!(text(&b), format!(r#"{{"message":"Missing or invalid 'text' attribute in JSON request","documentation_url":"{doc}","status":"422"}}"#));
    let (r, b) = send(&a, post("/markdown", "application/json", r#"{"text":"x","mode":"rst"}"#)).await;
    assert_eq!(r.status(), 400);
    assert_eq!(text(&b), r#"{"message":"Invalid rendering mode","documentation_url":"https://docs.example.com/v3/markdown/","status":"400"}"#);
    let too_large = r#"{"message":"This API renders Markdown text up to 400 KB in size. The requested text is too large to render via the API.","errors":[{"resource":"Markdown","field":"data","code":"too_large"}],"documentation_url":"https://docs.example.com/v3/markdown/","status":"403"}"#;
    let (r, b) = send(&a, post("/markdown", "application/json", r#"{"text":"x","context":{"a":1}}"#)).await;
    assert_eq!((r.status(), text(&b)), (StatusCode::FORBIDDEN, too_large.to_owned()));
    let big = json!({ "text": "a".repeat(400 * 1024 + 1) }).to_string();
    let (r, b) = send(&a, post("/markdown", "application/json", big)).await;
    assert_eq!((r.status(), text(&b)), (StatusCode::FORBIDDEN, too_large.to_owned()));
}

#[tokio::test]
async fn markdown_raw() {
    let a = app(backend());
    let (r, b) = send(&a, post("/markdown/raw", "text/plain; charset=utf-8", "| a |\n|---|\n| b |")).await;
    assert_eq!(r.status(), 200);
    assert_eq!(text(&b), "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>b</td>\n</tr>\n</tbody>\n</table>");
    let (r, b) = send(&a, post("/markdown/raw", "application/json", "x")).await;
    assert_eq!(r.status(), 415);
    assert_eq!(
        text(&b),
        r#"{"message":"Invalid request media type (expecting 'text/plain')","documentation_url":"https://docs.example.com/rest/markdown/markdown#render-a-markdown-document-in-raw-mode","status":"415"}"#
    );
    let (r, _) = send(&a, post("/markdown/raw", "text/x-markdown", "a".repeat(400 * 1024 + 1))).await;
    assert_eq!(r.status(), 403);
}
