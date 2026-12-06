//! Request handlers. File:line citations are into the legacy `app/api/`.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::request::Parts;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;

use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::platform::clock::iso_date;
use gitvault_api::platform::{AcceptedMediaTypes, SelectedVersion};
use gitvault_api::response::ApiError;
use gitvault_api::shared::request::Authed;

use crate::catalog::{self, CodeOfConduct, License};
use crate::json::{error_with_errors, json, with_type, Obj};
use crate::{markdown, rate_limits, settings, MetaBackend};

const HTML_TYPE: &str = "text/html;charset=utf-8";
const TEXT_TYPE: &str = "text/plain;charset=utf-8";

/// `GitVault::OCTOCAT_CONTENT_TYPE` (`lib/github/config/octocat.rb:67`).
pub const OCTOCAT_CONTENT_TYPE: &str = "application/octocat-stream";

/// `CommonMarker::VERSION` of the legacy bundle (`Gemfile.lock`), sent as
/// `x-commonmarker-version` for compatibility (`markdown.rb:180`).
pub const COMMONMARKER_VERSION: &str = "0.23.13";

/// `Api::Markdown::MAX_CONTENT_SIZE` / `MAX_BODY_BYTE_SIZE` (`markdown.rb:5-6`).
pub const MAX_CONTENT_SIZE: usize = 400 * 1024;
pub const MAX_BODY_BYTE_SIZE: usize = 401 * 1024;

/// `Api::Markdown::TOO_LARGE_MESSAGE` (`markdown.rb:8-9`).
pub const TOO_LARGE_MESSAGE: &str =
    "This API renders Markdown text up to 400 KB in size. The requested text is too large to render via the API.";

fn render_err<B: MetaBackend>(b: &B, e: ApiError) -> Response {
    e.render(b.api_config())
}

fn not_found(doc: &'static str) -> ApiError {
    let mut e = ApiError::not_found();
    e.documentation_path = Some(doc);
    e
}

/// Rack query decoding; the last value of a repeated key wins.
fn param(raw: Option<&str>, key: &str) -> Option<String> {
    let mut found = None;
    for pair in raw.unwrap_or("").split('&').filter(|s| !s.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        if form_decode(k) == key {
            found = Some(form_decode(v));
        }
    }
    found
}

fn form_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                let hex = |c: u8| (c as char).to_digit(16);
                match (hex(b[i + 1]), hex(b[i + 2])) {
                    (Some(h), Some(l)) => {
                        out.push((h * 16 + l) as u8);
                        i += 2;
                    }
                    _ => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `changeset_active?`: the selected version is at or after the version
/// that released the changeset, or `next`.
fn changeset_active(parts: &Parts, released_in: Option<&str>) -> bool {
    let Some(v) = parts.extensions.get::<SelectedVersion>().and_then(|s| s.version.clone()) else { return false };
    v == "next" || released_in.is_some_and(|r| v.as_str() >= r)
}

// ------------------------------------------------------------ root

/// meta/root (`root.rb:6-60`).
pub async fn root<B: MetaBackend>(State(b): State<Arc<B>>, parts: Parts) -> Response {
    let api = |p: &str| format!("{}{p}", b.api_config().api_base);
    let html = |p: &str| format!("{}{p}", b.settings().web_base);
    let mut o = Obj::new();
    let pairs: Vec<(&str, String)> = vec![
        ("current_user_url", api("/user")),
        ("current_user_authorizations_html_url", html("/settings/connections/applications{/client_id}")),
        ("authorizations_url", api("/authorizations")),
        ("code_search_url", api("/search/code?q={query}{&page,per_page,sort,order}")),
        ("commit_search_url", api("/search/commits?q={query}{&page,per_page,sort,order}")),
        ("emails_url", api("/user/emails")),
        ("emojis_url", api("/emojis")),
        ("events_url", api("/events")),
        ("feeds_url", api("/feeds")),
        ("followers_url", api("/user/followers")),
        ("following_url", api("/user/following{/target}")),
        ("gists_url", api("/gists{/gist_id}")),
        ("hub_url", api("/hub")),
        ("issue_search_url", api("/search/issues?q={query}{&page,per_page,sort,order}")),
        ("issues_url", api("/issues")),
        ("keys_url", api("/user/keys")),
        ("label_search_url", api("/search/labels?q={query}&repository_id={repository_id}{&page,per_page}")),
        ("notifications_url", api("/notifications")),
        ("organization_url", api("/orgs/{org}")),
        ("organization_repositories_url", api("/orgs/{org}/repos{?type,page,per_page,sort}")),
        ("organization_teams_url", api("/orgs/{org}/teams")),
        ("public_gists_url", api("/gists/public")),
        ("rate_limit_url", api("/rate_limit")),
        ("repository_url", api("/repos/{owner}/{repo}")),
        ("repository_search_url", api("/search/repositories?q={query}{&page,per_page,sort,order}")),
        ("current_user_repositories_url", api("/user/repos{?type,page,per_page,sort}")),
        ("starred_url", api("/user/starred{/owner}{/repo}")),
        ("starred_gists_url", api("/gists/starred")),
        ("topic_search_url", api("/search/topics?q={query}{&page,per_page}")),
        ("user_url", api("/users/{user}")),
        ("user_organizations_url", api("/user/orgs")),
        ("user_repositories_url", api("/users/{user}/repos{?type,page,per_page,sort}")),
        ("user_search_url", api("/search/users?q={query}{&page,per_page,sort,order}")),
    ];
    for (k, v) in pairs {
        o.push(k, &v);
    }
    // Both changesets shipped in 2026-03-10 (description/changesets/20220812092946_*, 20240312205609_*).
    if changeset_active(&parts, Some("2026-03-10")) {
        o.remove("authorizations_url");
        o.remove("hub_url");
    }
    json(StatusCode::OK, &o)
}

// ------------------------------------------------------------ emojis

/// emojis/get (`root.rb:62-75`).
pub async fn emojis<B: MetaBackend>(State(b): State<Arc<B>>) -> Response {
    let s = b.settings();
    let prefix = s.asset_base.as_deref().filter(|a| !a.trim().is_empty()).unwrap_or(&s.web_base);
    let mut o = Obj::new();
    for (name, file) in catalog::emojis() {
        o.push(name.clone(), &format!("{prefix}/images/icons/emoji/{file}?v8"));
    }
    json(StatusCode::OK, &o)
}

// ------------------------------------------------------------ rate_limit

/// rate-limit/get (`root.rb:77-89`). Declared `skip_rate_limit: true`: the
/// platform must list `/rate_limit` in `RateLimitConfig::skipped_paths`.
pub async fn rate_limit<B: MetaBackend>(State(b): State<Arc<B>>, parts: Parts) -> Response {
    let p = b.platform();
    let mut res = if !p.rate_limits.enabled {
        render_err(
            &*b,
            {
                let mut e = ApiError::new(404, "Rate limiting is not enabled.");
                e.documentation_path = Some("/rest/rate-limit/rate-limit#get-rate-limit-status-for-the-authenticated-user");
                e
            },
        )
    } else {
        let actor = rate_limits::actor(&parts);
        // remove_rate_limit_rate shipped in 2026-03-10.
        let include_rate = !changeset_active(&parts, Some("2026-03-10"));
        json(StatusCode::OK, &rate_limits::statuses(p, &actor, include_rate))
    };
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    res
}

// ------------------------------------------------------------ meta

/// meta/get (`meta.rb:11-56`).
pub async fn meta<B: MetaBackend>(State(b): State<Arc<B>>) -> Response {
    json(StatusCode::OK, &settings::meta_payload(b.settings()))
}

// ------------------------------------------------------------ octocat / zen

/// `user_agent.browser?`, approximated by the `Mozilla/` token every browser
/// sends.
fn is_browser(h: &HeaderMap) -> bool {
    h.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).is_some_and(|ua| ua.starts_with("Mozilla/"))
}

/// meta/get-octocat (`mona_lisa_octocat.rb:4-15`).
pub async fn octocat<B: MetaBackend>(State(b): State<Arc<B>>, RawQuery(q): RawQuery, h: HeaderMap) -> Response {
    let s = param(q.as_deref(), "s").unwrap_or_default();
    // `params[:s] =~ /\A[\w\- ,\/]*\z/`, and a blank text means a zen phrase.
    let valid = s.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ' ' | ',' | '/'));
    let text = if valid && !s.trim().is_empty() {
        s
    } else {
        catalog::ZEN_PHRASES[b.random_index(catalog::ZEN_PHRASES.len())].to_owned()
    };
    let ctype = if is_browser(&h) { TEXT_TYPE } else { OCTOCAT_CONTENT_TYPE };
    with_type(StatusCode::OK, ctype, catalog::octocat(&text))
}

/// meta/get-zen (`mona_lisa_octocat.rb:17-25`).
pub async fn zen<B: MetaBackend>(State(b): State<Arc<B>>) -> Response {
    let phrase = catalog::ZEN_PHRASES[b.random_index(catalog::ZEN_PHRASES.len())];
    with_type(StatusCode::OK, TEXT_TYPE, phrase.to_owned())
}

// ------------------------------------------------------------ versions

/// `serialize_version` (`versions.rb:41-47`): the ship date is the name.
fn version_obj(name: &str, retired: Option<&str>) -> Obj {
    Obj::new().set("version", name).set("released_at", name).set("retired_at", &retired)
}

/// Shipped versions, newest first (`api_version_objects.select(&:shipped?)`).
fn shipped<B: MetaBackend>(b: &B) -> Vec<(String, Option<String>)> {
    let today = iso_date(b.platform().clock.now_unix());
    let mut v: Vec<(String, Option<String>)> = b
        .version_definitions()
        .into_iter()
        .filter(|d| d.name.as_str() <= today.as_str())
        .map(|d| (d.name, d.retirement_date))
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v
}

/// meta/get-all-versions (`versions.rb:5-17`). The object form is the
/// `change_versions_response_to_objects` changeset, released in `next`.
pub async fn versions<B: MetaBackend>(State(b): State<Arc<B>>, parts: Parts) -> Response {
    if changeset_active(&parts, None) {
        let list: Vec<Obj> = shipped(&*b).iter().map(|(n, r)| version_obj(n, r.as_deref())).collect();
        return json(StatusCode::OK, &list);
    }
    let names: Vec<&str> = b.platform().versions.versions().into_iter().filter(|v| *v != "next").collect();
    json(StatusCode::OK, &names)
}

/// meta/get-latest-version (`versions.rb:20-27`).
pub async fn latest_version<B: MetaBackend>(State(b): State<Arc<B>>) -> Response {
    match shipped(&*b).first() {
        Some((n, r)) => json(StatusCode::OK, &version_obj(n, r.as_deref())),
        None => render_err(&*b, not_found("/rest/meta/meta#get-the-latest-api-version")),
    }
}

/// meta/get-version (`versions.rb:30-37`).
pub async fn version<B: MetaBackend>(State(b): State<Arc<B>>, Path(name): Path<String>) -> Response {
    match shipped(&*b).iter().find(|(n, _)| *n == name) {
        Some((n, r)) => json(StatusCode::OK, &version_obj(n, r.as_deref())),
        None => render_err(&*b, not_found("/rest/meta/meta#get-an-api-version")),
    }
}

// ------------------------------------------------------------ gitignore

/// gitignore/get-all-templates (`gitignore_templates.rb:4-8`).
pub async fn gitignore_templates<B: MetaBackend>() -> Response {
    json(StatusCode::OK, &catalog::gitignore_names())
}

/// gitignore/get-template (`gitignore_templates.rb:10-22`): the `raw`
/// media type returns the template itself, typed with the `Accept` value.
pub async fn gitignore_template<B: MetaBackend>(State(b): State<Arc<B>>, Path(name): Path<String>, parts: Parts) -> Response {
    let Some(source) = catalog::gitignore_template(&name) else {
        return render_err(&*b, not_found("/v3/gitignore"));
    };
    let medias = parts.extensions.get::<AcceptedMediaTypes>().cloned().unwrap_or_else(|| {
        let accept = parts.headers.get_all(header::ACCEPT).iter().filter_map(|v| v.to_str().ok()).collect::<Vec<_>>().join(",");
        AcceptedMediaTypes::parse(&accept, parts.uri.path())
    });
    if medias.api_param("raw") {
        return with_type(StatusCode::OK, &format!("{}; charset=utf-8", medias.raw.join(",")), source.to_owned());
    }
    json(StatusCode::OK, &Obj::new().set("name", &name).set("source", source))
}

// ------------------------------------------------------------ licenses

/// `license_hash` (`serializer/licenses_dependency.rb:13-38`).
fn license_hash(api_base: &str, l: &License, full: bool) -> Obj {
    let mut o = Obj::new()
        .set("key", &l.key)
        .set("name", &l.name())
        .set("spdx_id", &l.spdx_id)
        .set("url", &format!("{api_base}/licenses/{}", l.key))
        .set("node_id", &catalog::license_node_id(&l.key));
    if full {
        o.push("html_url", &l.html_url());
        o.push("description", &l.description);
        o.push("implementation", &l.how);
        o.push("permissions", &l.permissions);
        o.push("conditions", &l.conditions);
        o.push("limitations", &l.limitations);
        o.push("body", &l.body);
        o.push("featured", &l.featured);
    }
    o
}

/// `ActiveRecord::Type::Boolean#deserialize` for a present value.
fn parse_bool(v: &str) -> bool {
    !matches!(v, "0" | "f" | "F" | "false" | "FALSE" | "off" | "OFF")
}

/// licenses/get-all-commonly-used (`licenses.rb:12-19`).
pub async fn licenses<B: MetaBackend>(State(b): State<Arc<B>>, RawQuery(q): RawQuery) -> Response {
    let q = q.as_deref();
    let featured = param(q, "featured").filter(|v| !v.trim().is_empty()).map(|v| parse_bool(&v));
    let all = catalog::all_licenses(featured);
    let mut pager = Paginator::new(param(q, "page").as_deref(), param(q, "per_page").as_deref());
    pager.collection_size = Some(all.len() as u64);
    let api_base = &b.api_config().api_base;
    let page: Vec<Obj> = all
        .iter()
        .skip(pager.offset() as usize)
        .take(pager.per_page as usize)
        .map(|l| license_hash(api_base, l, false))
        .collect();
    let mut res = json(StatusCode::OK, &page);
    let mut links = LinkCollection::new(format!("{api_base}/licenses"), q);
    pager.add_links(&mut links, false);
    if let Some(v) = links.to_header() {
        res.headers_mut().insert(header::LINK, v);
    }
    res
}

/// licenses/get (`licenses.rb:21-27`).
pub async fn license<B: MetaBackend>(State(b): State<Arc<B>>, Path(key): Path<String>) -> Response {
    match catalog::find_license(&key) {
        Some(l) => json(StatusCode::OK, &license_hash(&b.api_config().api_base, l, true)),
        None => render_err(&*b, not_found("/rest/licenses/licenses#get-a-license")),
    }
}

// ------------------------------------------------------------ codes of conduct

/// `graphql_code_of_conduct_hash` (`serializer/codes_of_conduct_dependency.rb:49-73`).
/// The built-in codes have no `url`, so `html_url` is null.
fn coc_hash(api_base: &str, c: &CodeOfConduct, full: bool) -> Obj {
    let mut o = Obj::new()
        .set("key", &c.key)
        .set("name", &c.name)
        .set("html_url", &None::<String>)
        .set("url", &format!("{api_base}/codes_of_conduct/{}", c.key));
    if full {
        o.push("body", &c.body);
    }
    o
}

/// codes-of-conduct/get-all-codes-of-conduct (`codes_of_conduct.rb:10-19`).
pub async fn codes_of_conduct<B: MetaBackend>(State(b): State<Arc<B>>) -> Response {
    let api_base = &b.api_config().api_base;
    let list: Vec<Obj> = catalog::recommended_codes_of_conduct().iter().map(|c| coc_hash(api_base, c, false)).collect();
    json(StatusCode::OK, &list)
}

/// codes-of-conduct/get-conduct-code (`codes_of_conduct.rb:29-41`).
pub async fn code_of_conduct<B: MetaBackend>(State(b): State<Arc<B>>, Path(key): Path<String>) -> Response {
    match catalog::find_code_of_conduct(&key) {
        Some(c) => json(StatusCode::OK, &coc_hash(&b.api_config().api_base, &c, true)),
        None => render_err(&*b, not_found("/rest/codes-of-conduct/codes-of-conduct#get-a-code-of-conduct")),
    }
}

// ------------------------------------------------------------ markdown

fn too_large<B: MetaBackend>(b: &B) -> Response {
    let err = Obj::new().set("resource", "Markdown").set("field", "data").set("code", "too_large");
    error_with_errors(403, TOO_LARGE_MESSAGE, &[err], &format!("{}/v3/markdown/", b.api_config().docs_base))
}

fn html_response(body: String) -> Response {
    let mut res = with_type(StatusCode::OK, HTML_TYPE, body);
    res.headers_mut().insert("x-commonmarker-version", HeaderValue::from_static(COMMONMARKER_VERSION));
    res
}

/// `json_exceeds_depth?` (`app/input_dependency.rb:463-503`).
fn json_exceeds_depth(json: &[u8], max: usize) -> bool {
    let (mut depth, mut in_string, mut escape) = (0usize, false, false);
    for &b in json {
        if escape {
            escape = false;
            continue;
        }
        match b {
            b'\\' => escape = in_string,
            b'"' => in_string = !in_string,
            b'{' | b'[' if !in_string => {
                depth += 1;
                if depth > max {
                    return true;
                }
            }
            b'}' | b']' if !in_string => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    false
}

/// `request.media_type`: the Content-Type without parameters, lowercased.
fn media_type(h: &HeaderMap) -> String {
    h.get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .map(|v| v.trim().to_ascii_lowercase())
        .unwrap_or_default()
}

/// markdown/render-raw (`markdown.rb:12-31`).
pub async fn markdown_raw<B: MetaBackend>(State(b): State<Arc<B>>, h: HeaderMap, body: Bytes) -> Response {
    let mt = media_type(&h);
    if mt != "text/plain" && mt != "text/x-markdown" {
        let mut e = ApiError::new(415, "Invalid request media type (expecting 'text/plain')");
        e.documentation_path = Some("/rest/markdown/markdown#render-a-markdown-document-in-raw-mode");
        return render_err(&*b, e);
    }
    if body.len() > MAX_CONTENT_SIZE {
        return too_large(&*b);
    }
    let text = String::from_utf8_lossy(&body);
    html_response(markdown::render_markdown(&text, &b.settings().web_base))
}

/// markdown/render (`markdown.rb:33-64`).
pub async fn markdown<B: MetaBackend>(State(b): State<Arc<B>>, authed: Authed, body: Bytes) -> Response {
    let doc = "/rest/markdown/markdown#render-a-markdown-document";
    if body.len() > MAX_BODY_BYTE_SIZE || json_exceeds_depth(&body, 1) {
        return too_large(&*b);
    }
    let bad = |m: &str| {
        let mut e = ApiError::new(400, m);
        e.documentation_path = Some(doc);
        e
    };
    // `receive_json` (`app/input_dependency.rb:161-179`).
    let data: serde_json::Value = if body.iter().all(u8::is_ascii_whitespace) {
        serde_json::Value::Null
    } else {
        match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(_) => return render_err(&*b, bad("Problems parsing JSON")),
        }
    };
    let Some(obj) = data.as_object() else {
        return render_err(&*b, bad("Body should be a JSON object"));
    };
    let Some(text) = obj.get("text").and_then(|t| t.as_str()) else {
        let mut e = ApiError::new(422, "Missing or invalid 'text' attribute in JSON request");
        e.documentation_path = Some(doc);
        return render_err(&*b, e);
    };
    let mode = match obj.get("mode") {
        None | Some(serde_json::Value::Null) => Some("markdown"),
        Some(m) => m.as_str(),
    };
    let context = obj.get("context").and_then(|c| c.as_str()).filter(|c| is_name_with_owner(c));
    let repo = context.and_then(|c| b.markdown_repository(&authed, c));
    if text.chars().count() > MAX_CONTENT_SIZE {
        return too_large(&*b);
    }
    let web = &b.settings().web_base;
    let html = match mode {
        Some("gfm") => {
            let lookups = b.markdown_lookups(&authed);
            markdown::render_gfm(text, web, repo.as_deref(), &*lookups)
        }
        Some("markdown") => markdown::render_markdown(text, web),
        _ => {
            let mut e = ApiError::new(400, "Invalid rendering mode");
            e.documentation_path = Some("/v3/markdown/");
            let mut res = render_err(&*b, e);
            res.headers_mut().insert("x-commonmarker-version", HeaderValue::from_static(COMMONMARKER_VERSION));
            return res;
        }
    };
    html_response(html)
}

/// `Repository::NAME_WITH_OWNER_PATTERN`: `owner/name`.
fn is_name_with_owner(s: &str) -> bool {
    let Some((o, n)) = s.split_once('/') else { return false };
    !o.is_empty()
        && !n.is_empty()
        && o.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        && n.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(param(Some("s=a+b&s=c%2Fd"), "s").as_deref(), Some("c/d"));
        assert!(json_exceeds_depth(br#"{"a":{"b":1}}"#, 1));
        assert!(!json_exceeds_depth(br#"{"a":"{["}"#, 1));
        assert!(is_name_with_owner("octo/app.js"));
        assert!(!is_name_with_owner("octo"));
        assert!(parse_bool("1") && !parse_bool("false"));
    }
}
