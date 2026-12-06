//! Issue search fed by the outbox: writes through the API record outbox
//! events, the in-process relay indexes them before the response returns,
//! and `GET /search/issues` sees every state transition at once.

mod common;

use axum::http::StatusCode;
use serde_json::{json, Value};

use common::*;
use gitvault_api_search::SearchApiBackend;
use gitvault_app::Full;
use gitvault_auth::format::{generate_oauth, TokenKind};
use gitvault_auth::token::{StoredToken, TokenAccess};
use gitvault_auth::TokenStore;
use gitvault_authz::{RepoRole, RoleRef};
use gitvault_core::auth::Principal;
use gitvault_core::ids::RepoId;
use gitvault_repos::model::{Account, NetworkId, Repository, Visibility};

const HUBOT: u64 = 2;
const STRANGER: u64 = 3;
const SECRET: u64 = 2;

fn token_for(full: &Full, id: u64, actor: u64, scopes: &[&str]) -> String {
    let t = generate_oauth(TokenKind::ClassicPat);
    full.core
        .tokens
        .store()
        .insert(StoredToken {
            id,
            actor_id: actor,
            kind: TokenKind::ClassicPat,
            hashed_token: t.hashed.clone(),
            token_last_eight: t.last_eight.clone(),
            access: TokenAccess::Scopes(scopes.iter().map(|s| s.to_string()).collect()),
            expires_at: None,
            accessed_at: None,
            created_at: 1_600_000_000,
            app_token_expiration_enabled: false,
        })
        .unwrap();
    t.raw
}

struct Tokens {
    hubot: String,
    stranger: String,
    /// octo's token without `repo`.
    octo_public: String,
}

/// [`world`] plus `hubot` (write access to octo/hello), `stranger` (no
/// access), and `octo/secret` (id 2, private).
fn search_world() -> (World, Tokens) {
    let mut tokens = None;
    let w = world_with(|full| {
        full.core.accounts.insert(Account::user(HUBOT, "hubot"));
        full.core.accounts.insert(Account::user(STRANGER, "stranger"));
        full.core.abilities.grant_user(HUBOT, RepoId::new(REPO).unwrap(), RoleRef::Preset(RepoRole::Write));
        full.core.repos.put(Repository {
            id: RepoId::new(SECRET).unwrap(),
            owner_id: OCTO,
            owner_login: "octo".into(),
            owner_kind: gitvault_repos::model::AccountKind::User,
            name: "secret".into(),
            description: None,
            homepage: None,
            visibility: Visibility::Private,
            archived: false,
            locked: false,
            default_branch: "main".into(),
            parent_id: None,
            network_id: NetworkId(SECRET),
            active: true,
            is_template: false,
            has_issues: true,
            has_projects: true,
            has_wiki: true,
            created_at: 1_600_000_000,
            updated_at: 1_600_000_000,
            pushed_at: None,
        });
        tokens = Some(Tokens {
            hubot: token_for(full, 2, HUBOT, &["repo"]),
            stranger: token_for(full, 3, STRANGER, &["repo"]),
            octo_public: token_for(full, 4, OCTO, &["public_repo"]),
        });
    });
    (w, tokens.unwrap())
}

/// Form encoding of a query parameter value.
fn enc(q: &str) -> String {
    q.bytes()
        .map(|b| match b {
            b' ' => "+".to_owned(),
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            other => format!("%{other:02X}"),
        })
        .collect()
}

/// `GET /search/issues?q=...` as `token` (`None`: anonymous).
async fn search(w: &World, token: Option<&str>, q: &str) -> Value {
    let uri = format!("/search/issues?q={}", enc(q));
    let r = w.send_as("GET", &uri, token, None).await;
    assert_eq!(r.status, StatusCode::OK, "{q}: {}", r.raw);
    r.body
}

/// The issue numbers a search returns.
async fn numbers(w: &World, token: Option<&str>, q: &str) -> Vec<u64> {
    let body = search(w, token, q).await;
    let items = body["items"].as_array().cloned().unwrap_or_default();
    assert_eq!(body["total_count"].as_u64(), Some(items.len() as u64), "{q}: {body}");
    items.iter().map(|i| i["number"].as_u64().unwrap()).collect()
}

#[tokio::test]
async fn pull_request_lifecycle_is_searchable() {
    let (w, t) = search_world();
    let octo = w.token.clone();
    let octo = Some(octo.as_str());
    let hubot = Some(t.hubot.as_str());

    // hubot opens a pull request.
    let r = w
        .send_as("POST", "/repos/octo/hello/pulls", hubot, Some(json!({"title": "Feature", "head": "feature", "base": "main"})))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    assert!(w.full.collab.outbox.unpublished().is_empty(), "relayed before the response");
    assert!(w.full.collab.outbox.dead_letters().is_empty());

    let body = search(&w, hubot, "is:pr is:open author:hubot").await;
    assert_eq!(body["total_count"], 1, "{body}");
    assert_eq!(body["incomplete_results"], false);
    let item = &body["items"][0];
    assert_eq!(item["number"], 1);
    assert_eq!(item["title"], "Feature");
    assert_eq!(item["state"], "open");
    assert_eq!(item["user"]["login"], "hubot");
    assert_eq!(item["url"], format!("{API}/repos/octo/hello/issues/1"));
    assert_eq!(item["pull_request"]["url"], format!("{API}/repos/octo/hello/pulls/1"));
    assert_eq!(item["pull_request"]["html_url"], "https://gitvault.test/octo/hello/pull/1");
    assert_eq!(item["draft"], false);
    assert_eq!(item["score"], 1.0);
    assert!(item.get("repository").is_none(), "{item}");
    // Public repository: anyone finds it; is:issue does not.
    assert_eq!(numbers(&w, None, "is:pr is:open author:hubot").await, vec![1]);
    assert!(numbers(&w, octo, "is:issue author:hubot").await.is_empty());
    assert!(numbers(&w, octo, "is:pr is:closed author:hubot").await.is_empty());
    assert!(numbers(&w, octo, "is:pr is:open author:octo").await.is_empty());

    // Close, then reopen.
    let r = w.send_as("PATCH", "/repos/octo/hello/pulls/1", hubot, Some(json!({"state": "closed"}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert!(numbers(&w, octo, "is:pr is:open author:hubot").await.is_empty());
    assert_eq!(numbers(&w, octo, "is:pr is:closed author:hubot").await, vec![1]);
    assert_eq!(numbers(&w, octo, "is:pr state:closed is:unmerged").await, vec![1]);
    let r = w.send_as("PATCH", "/repos/octo/hello/pulls/1", hubot, Some(json!({"state": "open"}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(numbers(&w, octo, "is:pr is:open author:hubot").await, vec![1]);

    // Labels, assignees, review requests, comments with a mention.
    let r = w.send("POST", "/repos/octo/hello/issues/1/labels", Some(json!({"labels": ["bug"]}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(numbers(&w, octo, "is:pr label:bug").await, vec![1]);
    let r = w.send("POST", "/repos/octo/hello/issues/1/assignees", Some(json!({"assignees": ["octo"]}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    assert_eq!(numbers(&w, octo, "is:open assignee:@me").await, vec![1]);
    let r = w.send_as("POST", "/repos/octo/hello/pulls/1/requested_reviewers", hubot, Some(json!({"reviewers": ["octo"]}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    assert_eq!(numbers(&w, octo, "is:pr is:open review-requested:octo").await, vec![1]);
    assert!(numbers(&w, octo, "comments:>0 author:hubot").await.is_empty());
    let r = w.send_as("POST", "/repos/octo/hello/issues/1/comments", hubot, Some(json!({"body": "ready, @octo?"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    assert_eq!(numbers(&w, octo, "is:pr mentions:octo").await, vec![1]);
    assert_eq!(numbers(&w, octo, "comments:1 commenter:hubot").await, vec![1]);
    assert_eq!(numbers(&w, octo, "is:pr involves:octo").await, vec![1]);

    // Merge.
    let r = w.send("PUT", "/repos/octo/hello/pulls/1/merge", Some(json!({}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert!(numbers(&w, octo, "is:pr is:open author:hubot").await.is_empty());
    assert_eq!(numbers(&w, octo, "is:pr is:merged author:hubot").await, vec![1]);
    assert!(numbers(&w, octo, "is:pr is:unmerged author:hubot").await.is_empty());
    let body = search(&w, octo, "is:pr is:merged").await;
    assert_eq!(body["items"][0]["state"], "closed", "{body}");
    assert!(w.full.collab.outbox.dead_letters().is_empty());
}

#[tokio::test]
async fn issues_sort_and_private_repositories_stay_private() {
    let (w, t) = search_world();
    let octo = w.token.clone();
    let octo = Some(octo.as_str());
    for title in ["First", "Second"] {
        let r = w.send("POST", "/repos/octo/hello/issues", Some(json!({"title": title}))).await;
        assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    }
    let r = w.send("POST", "/repos/octo/secret/issues", Some(json!({"title": "Hidden plans"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);

    // Ties on created_at keep index order; `sort`/`order` and `sort:` work.
    let asc = numbers(&w, octo, "is:issue repo:octo/hello sort:created-asc").await;
    assert_eq!(asc.len(), 2);
    let r = w.send_as("GET", "/search/issues?q=is%3Aissue+is%3Aopen+author%3Aocto&sort=comments&order=desc", octo, None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    // octo's `repo` token also finds the private repository's issue.
    assert_eq!(r.body["total_count"], 3, "{}", r.raw);
    let r = w.send("POST", "/repos/octo/hello/issues/2/comments", Some(json!({"body": "bump"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w.send_as("GET", "/search/issues?q=repo%3Aocto%2Fhello+is%3Aissue&sort=comments&order=desc", octo, None).await;
    assert_eq!(r.body["items"][0]["number"], 2, "{}", r.raw);
    assert_eq!(r.body["items"][0]["pull_request"], Value::Null, "{}", r.raw);
    assert!(r.body["items"][0].get("pull_request").is_none(), "{}", r.raw);

    // The private issue: its owner finds it with a session or a `repo`
    // token (`scope?(current_user, "repo")`); a `public_repo` token searches
    // public data only, and nobody else finds it.
    assert_eq!(owner_titles(&w.full, "is:issue is:private author:octo"), vec!["Hidden plans"]);
    assert_eq!(owner_titles(&w.full, "Hidden is:issue").len(), 1);
    assert_eq!(numbers(&w, octo, "Hidden is:issue").await.len(), 1);
    assert!(numbers(&w, Some(&t.stranger), "Hidden is:issue").await.is_empty());
    assert!(numbers(&w, Some(&t.hubot), "is:issue is:private").await.is_empty());
    assert!(numbers(&w, None, "Hidden is:issue").await.is_empty());
    assert!(numbers(&w, Some(&t.octo_public), "Hidden is:issue").await.is_empty());
    assert_eq!(numbers(&w, Some(&t.octo_public), "is:issue author:octo").await.len(), 2);
    // Naming the private repository does not help a stranger.
    let r = w.send_as("GET", "/search/issues?q=repo%3Aocto%2Fsecret", Some(&t.stranger), None).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);

    // octo/hello goes private: its documents are rebuilt (repository.changed).
    let r = w.send("PATCH", "/repos/octo/hello", Some(json!({"private": true}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert!(numbers(&w, None, "is:issue author:octo").await.is_empty());
    assert_eq!(numbers(&w, octo, "is:issue author:octo").await.len(), 3);
    assert!(numbers(&w, Some(&t.octo_public), "is:issue author:octo").await.is_empty());
    assert_eq!(owner_titles(&w.full, "is:issue is:private author:octo").len(), 3);
    assert!(owner_titles(&w.full, "is:issue is:public").is_empty());
}

/// Titles of the issue hits for `q` as octo with an unnarrowed credential
/// (through the application's search backend: permission filter, index
/// and renderer).
fn owner_titles(full: &Full, q: &str) -> Vec<String> {
    let viewer = full.viewer(&Principal::actor(OCTO)).expect("octo");
    assert!(viewer.can_search_private);
    let input = gitvault_search::SearchInput {
        phrase: q,
        viewer: Some(&viewer),
        sort: None,
        pagination: gitvault_search::Pagination::default(),
        directory: full,
        access: full,
        scope: gitvault_search::ScopeOptions::default(),
    };
    let r = gitvault_search::search(full.engine(), gitvault_search::SearchType::Issues, &input, |d| {
        full.render(gitvault_search::SearchType::Issues, d, Some(&viewer))
    })
    .expect("search");
    r.items
        .iter()
        .map(|i| serde_json::from_str::<Value>(&i.item).unwrap()["title"].as_str().unwrap().to_owned())
        .collect()
}
