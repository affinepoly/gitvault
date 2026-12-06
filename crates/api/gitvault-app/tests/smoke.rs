//! Smoke test: one request per mounted crate, through the public URLs
//! (`/repos/{owner}/{repo}/...`, `/users/{login}`, `/orgs/{org}`), as the
//! deployed server receives them. Each answer must be the crate's: the
//! expected status, and never the router's fallback body. Probes that
//! would answer a bare 404 are set up (or sent anonymously) so the crate
//! gives a status of its own.

mod common;

use serde_json::{json, Value};

use common::*;

fn now_ready<F: std::future::Future>(f: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    match std::pin::pin!(f).as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => unreachable!("in-memory stores are always ready"),
    }
}

/// `acme` (id 2, owned by octo) on the enterprise plan (audit log) and with
/// a SAML provider (scim).
fn seed(full: &gitvault_app::Full) {
    use gitvault_orgs::{OrgId, OrgStore, Organization, UserId};
    use gitvault_sso::provider::SamlProvider;
    use gitvault_sso::store::{OrgFacts, SsoStore};
    use gitvault_sso::ProviderTarget;
    full.core.accounts.insert(gitvault_repos::model::Account::org(2, "acme"));
    now_ready(full.core.orgs.create_org(&Organization::new(OrgId(2), "acme", UserId(OCTO)))).unwrap();
    full.people.audit.enterprise_plan_orgs.lock().unwrap().insert(2);
    let sso = &full.people.sso;
    sso.facts.set_org(gitvault_sso::OrgId(2), OrgFacts { business_plus: true, soft_deleted: false });
    let target = ProviderTarget::Org(gitvault_sso::OrgId(2));
    let provider = SamlProvider::new(gitvault_sso::ProviderId(1), target, "https://idp.test/sso", "cert", 0);
    now_ready(sso.sso.save_provider(provider)).unwrap();
}

/// As octo (with the token) or anonymous.
#[derive(Clone, Copy)]
enum As {
    Octo,
    Anon,
}

struct Probe {
    krate: &'static str,
    who: As,
    method: &'static str,
    path: &'static str,
    body: Option<Value>,
    want: u16,
}

fn p(krate: &'static str, method: &'static str, path: &'static str, want: u16) -> Probe {
    Probe { krate, who: As::Octo, method, path, body: None, want }
}

fn probes() -> Vec<Probe> {
    vec![
        p("gitvault-api (repos)", "GET", "/repos/octo/hello", 200),
        p("gitvault-api (refs)", "GET", "/repos/octo/hello/git/refs/heads/main", 200),
        p("gitvault-api (branches)", "GET", "/repos/octo/hello/branches/main", 200),
        p("gitvault-api (commits)", "GET", "/repos/octo/hello/commits/main", 200),
        p("gitvault-api (releases)", "GET", "/repos/octo/hello/releases", 200),
        p("gitvault-api-protection", "GET", "/repos/octo/hello/rulesets", 200),
        p("gitvault-api-accounts", "GET", "/users/octo", 200),
        p("gitvault-api-actions", "GET", "/repos/octo/hello/actions/secrets", 200),
        p("gitvault-api-accounts (collaborators)", "GET", "/repos/octo/hello/collaborators", 200),
        p("gitvault-api-accounts (permission)", "GET", "/repos/octo/hello/collaborators/octo/permission", 200),
        p("gitvault-api-accounts (teams)", "GET", "/repos/octo/hello/teams", 200),
        p("gitvault-api-activity", "GET", "/users/octo/events/public", 200),
        p("gitvault-api-apps", "GET", "/app", 401),
        p("gitvault-api-archives", "GET", "/repos/octo/hello/readme", 200),
        p("gitvault-api-audit", "GET", "/orgs/acme/audit-log", 200),
        Probe { who: As::Anon, ..p("gitvault-api-billing", "GET", "/orgs/acme/settings/billing/budgets", 401) },
        p("gitvault-api-checks", "GET", "/repos/octo/hello/commits/main/check-runs", 200),
        p("gitvault-api-commit-comments", "GET", "/repos/octo/hello/comments", 200),
        Probe {
            body: Some(json!({"content": "hi", "encoding": "utf-8"})),
            ..p("gitvault-api-contents", "POST", "/repos/octo/hello/git/blobs", 201)
        },
        p("gitvault-api-dependency-graph", "GET", "/repos/octo/hello/dependency-graph/sbom", 200),
        // has_discussions is off for octo/hello.
        p("gitvault-api-discussions", "GET", "/repos/octo/hello/discussions", 410),
        p("gitvault-api-gists", "GET", "/gists/public", 200),
        p("gitvault-api-issues", "GET", "/repos/octo/hello/issues", 200),
        p("gitvault-api-keys", "GET", "/users/octo/keys", 200),
        p("gitvault-api-meta", "GET", "/meta", 200),
        Probe { body: Some(json!({"text": "**hi**"})), ..p("gitvault-api-meta (markdown)", "POST", "/markdown", 200) },
        p("gitvault-api-migrations", "GET", "/user/migrations", 200),
        p("gitvault-api-moderation", "GET", "/repos/octo/hello/interaction-limits", 200),
        p("gitvault-api-notify", "GET", "/notifications", 200),
        // The web flow's plain-text 404 for an unknown client (not the
        // fallback's JSON).
        Probe {
            who: As::Anon,
            body: Some(json!({"client_id": "nope", "code": "x"})),
            ..p("gitvault-api-oauth", "POST", "/login/oauth/access_token", 404)
        },
        p("gitvault-api-packages", "GET", "/users/octo/packages?package_type=npm", 403),
        // The branch must exist: the crate's own 422.
        Probe {
            body: Some(json!({"source": {"branch": "nope"}})),
            ..p("gitvault-api-pages", "POST", "/repos/octo/hello/pages", 422)
        },
        p("gitvault-api-projects", "GET", "/users/octo/projectsV2", 200),
        p("gitvault-api-pulls", "GET", "/repos/octo/hello/pulls", 200),
        p("gitvault-api-release-assets", "GET", "/repos/octo/hello/releases/1/assets", 200),
        p("gitvault-api-repo-admin", "GET", "/repos/octo/hello/invitations", 200),
        // octo's own repository is its own fork: 202, nothing created.
        p("gitvault-api-repo-admin (create-fork)", "POST", "/repos/octo/hello/forks", 202),
        // An unknown new owner: the crate's 422, nothing moves.
        Probe {
            body: Some(json!({"new_owner": "nobody"})),
            ..p("gitvault-api-repo-admin (transfer)", "POST", "/repos/octo/hello/transfer", 422)
        },
        p("gitvault-api-review-comments", "GET", "/repos/octo/hello/pulls/comments", 200),
        p("gitvault-api-scim", "GET", "/scim/v2/organizations/acme/Users", 200),
        p("gitvault-api-search", "GET", "/search/issues?q=hello", 200),
        p("gitvault-api-sso", "GET", "/orgs/acme/credential-authorizations", 200),
        p("gitvault-api-timeline", "GET", "/repos/octo/hello/issues/1/timeline", 200),
        // octo's `repo` token on his own repository: repo_admin.
        p("gitvault-api-webhooks", "GET", "/repos/octo/hello/hooks", 200),
    ]
}

#[tokio::test]
async fn one_request_per_mounted_crate() {
    let w = world_with(seed);
    // An issue for the timeline probe, a release for the assets probe.
    let r = w.send("POST", "/repos/octo/hello/issues", Some(json!({"title": "smoke"}))).await;
    assert_eq!(r.status.as_u16(), 201, "{}", r.raw);
    let r = w.send("POST", "/repos/octo/hello/releases", Some(json!({"tag_name": "v1", "target_commitish": "main"}))).await;
    assert_eq!(r.status.as_u16(), 201, "{}", r.raw);
    assert_eq!(r.body["id"], 1, "{}", r.raw);

    let fallback = json!({"message": "Not Found", "documentation_url": format!("{DOCS}/rest"), "status": "404"});
    let mut failures = Vec::new();
    for probe in probes() {
        let token = match probe.who {
            As::Octo => Some(w.token.clone()),
            As::Anon => None,
        };
        let r = w.send_as(probe.method, probe.path, token.as_deref(), probe.body).await;
        let short: String = r.raw.chars().take(160).collect();
        let oauth_plain = probe.krate == "gitvault-api-oauth" && r.raw != "Not Found";
        if r.status.as_u16() != probe.want || r.body == fallback || oauth_plain {
            failures.push(format!(
                "{} {} {}: {} (want {}) {short}",
                probe.krate,
                probe.method,
                probe.path,
                r.status.as_u16(),
                probe.want
            ));
        }
    }
    assert!(failures.is_empty(), "smoke failures:\n{}", failures.join("\n"));
}
