//! Commits and their accounts: commits made through the API are authored
//! as the caller (`git_author_name` / `git_author_email`), and commit
//! bodies link author and committer emails to accounts (`User.find_by_email`),
//! noreply forms included.

mod common;

use axum::http::StatusCode;
use serde_json::{json, Value};

use common::*;
use gitvault_api_accounts::Profile;
use gitvault_app::Full;
use gitvault_users::{EmailId, EmailRole, UserEmail, UserId, UserStore};

const README_V2: &str = "aGVsbG8gYWdhaW4K"; // "hello again\n"

fn add_email(full: &Full, id: u64, user: u64, addr: &str, primary: bool, public: bool) {
    let mut e = UserEmail::new(EmailId(id), UserId(user), addr);
    if primary {
        e.roles.insert(EmailRole::Primary);
    }
    e.public = public;
    let store = &full.people.accounts.users.store;
    gitvault_app::mount::people::users::now_ready(store.add_email(&e)).unwrap().unwrap();
}

async fn put_readme(w: &World, branch: &str, message: &str) -> String {
    let sha = w.send("GET", &format!("/repos/octo/hello/contents/README?ref={branch}"), None).await.body["sha"]
        .as_str()
        .unwrap()
        .to_owned();
    let r = w
        .send(
            "PUT",
            "/repos/octo/hello/contents/README",
            Some(json!({"message": message, "content": README_V2, "sha": sha, "branch": branch})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    r.body["commit"]["sha"].as_str().unwrap().to_owned()
}

async fn commit(w: &World, sha: &str) -> Value {
    let r = w.send("GET", &format!("/repos/octo/hello/commits/{sha}"), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    r.body
}

/// No emails, no profile name: the login and the generated noreply address,
/// which links back to the user.
#[tokio::test]
async fn contents_commits_default_to_the_caller() {
    let w = world();
    let sha = put_readme(&w, "main", "Update README").await;
    let c = commit(&w, &sha).await;
    assert_eq!(c["commit"]["author"]["name"], "octo", "{c}");
    assert_eq!(c["commit"]["author"]["email"], "1+octo@users.noreply.gitvault.test", "{c}");
    assert_eq!(c["commit"]["committer"]["email"], "1+octo@users.noreply.gitvault.test", "{c}");
    assert_eq!(c["author"]["login"], "octo", "{c}");
    assert_eq!(c["committer"]["login"], "octo", "{c}");
    // The commits list and the branch carry the same.
    let r = w.send("GET", "/repos/octo/hello/commits?sha=main", None).await;
    assert_eq!(r.body[0]["author"]["login"], "octo", "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/branches/main", None).await;
    assert_eq!(r.body["commit"]["author"]["login"], "octo", "{}", r.raw);
    // The seeded commits use an address nobody added: no account.
    let r = w.send("GET", &format!("/repos/octo/hello/commits/{}", w.feature_sha), None).await;
    assert_eq!(r.body["author"], Value::Null, "{}", r.raw);
}

/// A profile name and a public primary email are the identity; a private
/// primary email gives way to the noreply address.
#[tokio::test]
async fn the_identity_follows_profile_and_email_privacy() {
    let w = world_with(|full| {
        full.people.accounts.details.0.put_profile(OCTO, Profile { name: Some("Octo Cat".into()), ..Profile::default() });
        add_email(full, 1, OCTO, "octo@example.com", true, true);
    });
    let sha = put_readme(&w, "main", "Public email").await;
    let c = commit(&w, &sha).await;
    assert_eq!(c["commit"]["author"]["name"], "Octo Cat", "{c}");
    assert_eq!(c["commit"]["author"]["email"], "octo@example.com", "{c}");
    assert_eq!(c["author"]["login"], "octo", "{c}");

    let w = world_with(|full| add_email(full, 1, OCTO, "octo@example.com", true, false));
    let sha = put_readme(&w, "main", "Private email").await;
    let c = commit(&w, &sha).await;
    assert_eq!(c["commit"]["author"]["email"], "1+octo@users.noreply.gitvault.test", "{c}");
    assert_eq!(c["author"]["login"], "octo", "{c}");
}

/// Any address a user added links (case-insensitively), and so does the old
/// `login@<noreply host>` form; other addresses do not.
#[tokio::test]
async fn commit_emails_link_to_accounts() {
    let w = world_with(|full| add_email(full, 1, OCTO, "Octo@Example.Invalid", false, false));
    let c = commit(&w, &w.feature_sha).await;
    assert_eq!(c["author"]["login"], "octo", "{c}");
    assert_eq!(c["committer"]["login"], "octo", "{c}");

    let w = world();
    let tree = commit(&w, &w.main_sha).await["commit"]["tree"]["sha"].as_str().unwrap().to_owned();
    let mut shas = Vec::new();
    for email in ["octo@users.noreply.gitvault.test", "1+renamed@users.noreply.gitvault.test", "someone@example.com"] {
        let r = w
            .send(
                "POST",
                "/repos/octo/hello/git/commits",
                Some(json!({"message": "m", "tree": tree, "parents": [w.main_sha],
                    "author": {"name": "x", "email": email, "date": "2026-01-01T00:00:00Z"}})),
            )
            .await;
        assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
        shas.push(r.body["sha"].as_str().unwrap().to_owned());
    }
    // Committed objects without a ref are still readable by sha.
    assert_eq!(commit(&w, &shas[0]).await["author"]["login"], "octo");
    // The id decides, whatever the login part says.
    assert_eq!(commit(&w, &shas[1]).await["author"]["login"], "octo");
    let c = commit(&w, &shas[2]).await;
    assert_eq!(c["author"], Value::Null, "{c}");
    // The committer defaults to the author when only an author is given.
    assert_eq!(c["committer"], Value::Null, "{c}");
}

/// The pull request commits list (the Commits tab and the timeline) and the
/// merge commit name the user, not the ghost.
#[tokio::test]
async fn pull_request_commits_and_merges_name_the_user() {
    let w = world();
    let head = put_readme(&w, "feature", "Edit on feature").await;
    let r = w
        .send("POST", "/repos/octo/hello/pulls", Some(json!({"title": "Feature", "head": "feature", "base": "main"})))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/pulls/1/commits", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let list = r.body.as_array().unwrap();
    let last = list.iter().find(|c| c["sha"] == head.as_str()).unwrap();
    assert_eq!(last["author"]["login"], "octo", "{}", r.raw);

    let r = w.send("PUT", "/repos/octo/hello/pulls/1/merge", Some(json!({}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let merge = commit(&w, r.body["sha"].as_str().unwrap()).await;
    assert_eq!(merge["commit"]["author"]["email"], "1+octo@users.noreply.gitvault.test", "{merge}");
    assert_eq!(merge["author"]["login"], "octo", "{merge}");
}
