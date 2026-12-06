//! Every rewrite rule, one row per case, citing the legacy line it ports
//! (lib/github/routers/api.rb).

use std::collections::HashMap;

use gitvault_core::ids::RepoId;

use super::keys::{KeyAccount, KeyTeam, NaturalKeys};
use super::rules::{legacy_decode, routable_path, ruby_to_i};

/// Fixture: user `octo` (1), bot-free org `acme` (2), repository
/// `octo/hello` (10) with branches `main`, `wip/status`, `feature`,
/// `wip/check-runs`; team `core` (5) of `acme`, team `teams` (6) of `acme`;
/// app `my-app` (7); enterprise `ent` (8) with team `ops` (9); gist
/// `octo/abc` (11).
struct Fixture {
    accounts: HashMap<&'static str, KeyAccount>,
    repos: HashMap<(&'static str, &'static str), u64>,
    branches: HashMap<&'static str, &'static str>,
}

fn fixture() -> Fixture {
    Fixture {
        accounts: HashMap::from([
            ("octo", KeyAccount { id: 1, is_user: true }),
            ("acme", KeyAccount { id: 2, is_user: false }),
            ("dot.user", KeyAccount { id: 3, is_user: true }),
        ]),
        repos: HashMap::from([(("octo", "hello"), 10), (("acme", "widgets"), 12)]),
        branches: HashMap::from([
            ("main", "1111111111111111111111111111111111111111"),
            ("wip/status", "2222222222222222222222222222222222222222"),
            ("feature", "3333333333333333333333333333333333333333"),
            ("wip/check-runs", "4444444444444444444444444444444444444444"),
        ]),
    }
}

impl NaturalKeys for Fixture {
    async fn account(&self, login: &str) -> Option<KeyAccount> {
        self.accounts.iter().find(|(l, _)| l.eq_ignore_ascii_case(login)).map(|(_, a)| *a)
    }
    async fn organization(&self, login: &str) -> Option<u64> {
        self.account(login).await.filter(|a| !a.is_user).map(|a| a.id)
    }
    async fn repository(&self, owner: &str, name: &str) -> Option<RepoId> {
        self.repos
            .iter()
            .find(|((o, n), _)| o.eq_ignore_ascii_case(owner) && n.eq_ignore_ascii_case(name))
            .and_then(|(_, id)| RepoId::new(*id))
    }
    async fn repository_exists(&self, id: RepoId) -> bool {
        self.repos.values().any(|r| *r == id.get())
    }
    async fn branch_sha(&self, repo: RepoId, name: &str) -> Option<String> {
        (repo.get() == 10).then(|| self.branches.get(name).map(|s| s.to_string())).flatten()
    }
    async fn team_by_slug(&self, org: u64, slug: &str) -> Option<u64> {
        match (org, slug.to_ascii_lowercase().as_str()) {
            (2, "core") => Some(5),
            (2, "teams") => Some(6),
            _ => None,
        }
    }
    async fn team(&self, id: u64) -> Option<KeyTeam> {
        matches!(id, 5 | 6).then_some(KeyTeam { id, org: 2 })
    }
    async fn app_by_slug(&self, slug: &str) -> Option<u64> {
        slug.eq_ignore_ascii_case("my-app").then_some(7)
    }
    async fn enterprise(&self, slug_or_id: &str) -> Option<u64> {
        (slug_or_id == "ent" || slug_or_id == "8").then_some(8)
    }
    async fn enterprise_team(&self, ent: u64, slug_or_id: &str) -> Option<u64> {
        (ent == 8 && (slug_or_id == "ops" || slug_or_id == "9")).then_some(9)
    }
    async fn gist(&self, owner: &str, name: &str) -> Option<u64> {
        (owner == "octo" && name == "abc").then_some(11)
    }
    async fn gist_by_repo_name(&self, name: &str) -> Option<u64> {
        (name == "0123456789abcdef0123456789").then_some(11)
    }
}

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    // Every fixture lookup is ready immediately.
    let mut f = std::pin::pin!(f);
    match f.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
        std::task::Poll::Ready(v) => v,
        std::task::Poll::Pending => panic!("fixture lookups never wait"),
    }
}

fn rewrite(path: &str) -> String {
    block_on(routable_path(&fixture(), path)).path
}

/// (legacy line, public path, internal path)
const CASES: &[(&str, &str, &str)] = &[
    // convert_natural_keys_to_ids
    ("2116 repos", "/repos/octo/hello", "/repositories/10"),
    ("2116 repos", "/repos/octo/hello/git/refs/heads/main", "/repositories/10/git/refs/heads/main"),
    ("2116 repos, case-insensitive", "/repos/OCTO/Hello/issues", "/repositories/10/issues"),
    ("2116 repos, unknown -> 0", "/repos/octo/nope/issues", "/repositories/0/issues"),
    ("2116 repos, unknown owner -> 0", "/repos/ghost/hello", "/repositories/0"),
    ("2118 installations", "/installations/4/repos/octo/hello/x", "/installations/4/repositories/10/x"),
    ("2120 org team repos", "/orgs/acme/teams/core/repos/octo/hello", "/organizations/2/team/5/repositories/10"),
    ("2120 org team repos, unknown org", "/orgs/nope/teams/core/repos/octo/hello", "/organizations/0/team/0/repositories/0"),
    ("2122 org teams", "/orgs/acme/teams/core", "/organizations/2/team/5"),
    ("2122 org teams", "/orgs/acme/teams/core/members", "/organizations/2/team/5/members"),
    ("2122 org teams, case-insensitive", "/orgs/ACME/teams/Core", "/organizations/2/team/5"),
    ("2122 org teams, unknown team", "/orgs/acme/teams/nope", "/organizations/2/team/0"),
    ("2122 + 2397 team named 'teams'", "/orgs/acme/teams/teams/core", "/organizations/2/team/6/core"),
    ("2122 middle segment", "/orgs/acme/x/teams/core", "/organizations/2/x/team/5"),
    ("2124 team copilot usage", "/orgs/acme/team/core/copilot/usage/day", "/organizations/2/team/5/copilot/usage/day"),
    ("2126 org team id repos", "/orgs/acme/team/5/repos/octo/hello/x", "/organizations/2/team/5/repositories/10/x"),
    ("2126 org team id repos, foreign team", "/orgs/acme/team/99/repos/octo/hello", "/organizations/2/team/0/repositories/0"),
    ("2128 member codespaces", "/orgs/acme/members/octo/codespaces", "/organizations/2/members/1/codespaces"),
    ("2128 member codespace", "/orgs/acme/members/octo/codespaces/cs1/stop", "/organizations/2/members/1/codespaces/cs1/stop"),
    ("2130 member copilot", "/orgs/acme/members/octo/copilot", "/organizations/2/members/1/copilot"),
    ("2132 copilot spaces", "/orgs/acme/copilot-spaces/s1", "/organizations/2/copilot-spaces/s1"),
    ("2134 attestations, user", "/orgs/octo/attestations/sha256:1", "/user/1/attestations/sha256:1"),
    ("2134 attestations, org", "/orgs/acme/attestations/sha256:1", "/organizations/2/attestations/sha256:1"),
    ("2136 orgs", "/orgs/acme", "/organizations/2"),
    ("2136 orgs", "/orgs/acme/members?page=2", "/organizations/2/members?page=2"),
    ("2136 orgs, user login is not an org", "/orgs/octo", "/organizations/0"),
    ("2136 orgs, numeric login to_i", "/orgs/123abc/hooks", "/organizations/123/hooks"),
    ("2138 org id teams repos", "/organizations/2/teams/core/repos/octo/hello", "/organizations/2/team/5/repositories/10"),
    ("2140 org id teams", "/organizations/2/teams/core/x", "/organizations/2/team/5/x"),
    ("2142 org id team id repos", "/organizations/2/team/5/repos/octo/hello", "/organizations/2/team/5/repositories/10"),
    ("2144 enterprise team", "/enterprises/ent/team/ops/x", "/enterprises/8/team/9/x"),
    ("2146 enterprise teams", "/enterprises/ent/teams/ops", "/enterprises/8/teams/9"),
    ("2148 enterprise member copilot", "/enterprises/ent/members/octo/copilot", "/enterprises/8/members/1/copilot"),
    ("2150 enterprises", "/enterprises/ent/settings/billing", "/enterprises/8/settings/billing"),
    ("2150 enterprises, unknown", "/enterprises/nope", "/enterprises/0"),
    ("2152 legacy team repos", "/teams/5/repos/octo/hello", "/organizations/2/team/5/repositories/10"),
    ("2160 legacy teams", "/teams/5/members", "/organizations/2/team/5/members"),
    ("2160 legacy teams, unknown", "/teams/77", "/organizations/0/team/0"),
    ("2168 membership orgs", "/user/memberships/orgs/acme", "/user/memberships/organizations/2"),
    ("2170 users", "/users/octo", "/user/1"),
    ("2170 users, org login", "/users/acme/repos", "/user/2/repos"),
    ("2170 users, LegacyEncode.decode", "/users/dot%2Euser", "/user/3"),
    ("2170 users, unknown", "/users/ghost/repos", "/user/0/repos"),
    ("2172 internal repos", "/internal/repos/octo/hello/x", "/internal/repositories/10/x"),
    ("2174 internal pushes", "/internal/repositories/octo/hello/git/pushes", "/internal/repositories/10/git/pushes"),
    ("2176 internal repository", "/internal/repositories/octo/hello/", "/internal/repositories/10"),
    ("2178 internal gists", "/internal/gists/octo/abc/x", "/internal/gists/11/x"),
    ("2180 internal gist repo name", "/internal/gists/0123456789abcdef0123456789", "/internal/gists/11"),
    ("2178 shadows 2180 when a segment follows", "/internal/gists/0123456789abcdef0123456789/x", "/internal/gists/0"),
    ("2182 internal orgs", "/internal/orgs/acme/x", "/internal/organizations/2/x"),
    ("2184 internal users", "/internal/users/octo/x", "/internal/user/1/x"),
    ("2186 scim orgs", "/scim/v2/organizations/acme/Users", "/scim/v2/organizations/2/Users"),
    ("2188 scim enterprises", "/scim/v2/enterprises/ent/Groups", "/scim/v2/enterprises/8/Groups"),
    ("2190 scim base (enterprise only)", "/scim/v2/Users/1", "/scim/v2/Users/1"),
    ("2194 staff orgs", "/staff/orgs/acme", "/staff/organizations/2"),
    ("2196 staff users", "/staff/users/octo", "/staff/user/1"),
    ("2198 admin users", "/admin/users/octo", "/admin/user/1"),
    ("2200 admin organizations", "/admin/organizations/acme", "/admin/organization/2"),
    ("2202 admin ldap users", "/admin/ldap/users/octo/mapping", "/admin/ldap/user/1/mapping"),
    ("2204 apps", "/apps/my-app", "/app/7"),
    ("2204 apps, unknown", "/apps/nope", "/app/0"),
    ("2206 vscs user", "/vscs_internal/user/octo/x", "/vscs_internal/user/1/x"),
    ("2208 vscs repository", "/vscs_internal/repository/octo/hello", "/vscs_internal/repository/10"),
    ("2210 vscs codespaces repository", "/vscs_internal/codespaces/repository/octo/hello", "/vscs_internal/codespaces/repository/10"),
    ("2212 prebuilds repository", "/codespaces_internal/prebuilds/repository/octo/hello", "/codespaces_internal/prebuilds/repository/10"),
    ("2214 user settings", "/user/octo/settings/x", "/user/1/settings/x"),
    ("2216 organization settings", "/organizations/acme/settings/x", "/organizations/2/settings/x"),
    ("2220 org properties values", "/organizations/acme/org-properties/values", "/organizations/2/org-properties/values"),
    ("2222 elm exporter", "/organizations/acme/elm-exporter/x", "/organizations/2/elm-exporter/x"),
    ("2224 blackbird repos", "/internal/blackbird/repos/octo/hello/x", "/internal/blackbird/repositories/10/x"),
    ("2226 blackbird users", "/internal/blackbird/users/octo", "/internal/blackbird/user/1"),
    // Unconverted paths stay as they are (2228-2230).
    ("2229 internal path", "/repositories/10/git/refs", "/repositories/10/git/refs"),
    ("2229 internal path", "/user/1", "/user/1"),
    ("2229 internal path", "/organizations/2/hooks", "/organizations/2/hooks"),
    ("2229 other", "/search/repositories", "/search/repositories"),
    // convert_inline_refs_to_tailing_refs (2518-2537)
    ("2525 status", "/repos/octo/hello/commits/main/status", "/repositories/10/status/main"),
    ("2525 statuses", "/repos/octo/hello/commits/a/b/statuses", "/repositories/10/statuses/a/b"),
    ("2532 branch named <ref>/status", "/repos/octo/hello/commits/wip/status", "/repositories/10/commits/wip/status"),
    ("2532 unknown repository", "/repos/octo/nope/commits/main/status", "/repositories/0/commits/main/status"),
    // convert_ambiguous_commits_ref_to_sha (2561-2584)
    ("2576 whole path is a branch", "/repos/octo/hello/commits/wip/check-runs", "/repositories/10/commits/4444444444444444444444444444444444444444"),
    ("2579 ref is a branch", "/repos/octo/hello/commits/feature/check-suites", "/repositories/10/commits/3333333333333333333333333333333333333333/check-suites"),
    ("2581 not a branch", "/repos/octo/hello/commits/abc/check-runs", "/repositories/10/commits/abc/check-runs"),
    // convert_variant_analysis_repository_nwo_to_id (2590-2600)
    (
        "2599 variant analysis",
        "/repos/octo/hello/code-scanning/codeql/variant-analyses/5/repos/acme/widgets/status",
        "/repositories/10/code-scanning/codeql/variant-analyses/5/repositories/12/status",
    ),
    // convert_actions_back_compat_shims (2603-2629)
    ("2607 scale sets", "/repos/octo/hello/actions/runners/_shim/_apis/runtime/runnerscalesets", "/repositories/10/actions/runners/scalesets"),
    (
        "2610 scale set suffix",
        "/orgs/acme/actions/runners/_shim/_apis/runtime/runnerscalesets/3/generatejitconfig",
        "/organizations/2/actions/runners/scalesets/3/generate-jitconfig",
    ),
    ("2619 runners, group 0", "/orgs/acme/actions/runners/_shim/_apis/distributedtask/pools/0/agents", "/organizations/2/actions/runners"),
    ("2620 runners, group 0 suffix", "/orgs/acme/actions/runners/_shim/_apis/distributedtask/pools/0/agents/4", "/organizations/2/actions/runners/4"),
    ("2622 runners, group", "/orgs/acme/actions/runners/_shim/_apis/distributedtask/pools/3/agents/4", "/organizations/2/actions/runner-groups/3/runners"),
];

#[test]
fn every_rule() {
    for (cite, public, internal) in CASES {
        // The layer rewrites the path only; queries in the table stay put.
        let (path, query) = public.split_once('?').map_or((*public, None), |(p, q)| (p, Some(q)));
        let mut got = rewrite(path);
        if let Some(q) = query {
            got = format!("{got}?{q}");
        }
        assert_eq!(&got, internal, "api.rb:{cite}: {public}");
    }
}

#[test]
fn outcome_flags() {
    let f = fixture();
    let rw = block_on(routable_path(&f, "/repos/octo/hello/issues"));
    assert_eq!((rw.nwo.as_deref(), rw.repo_found, rw.unconverted), (Some("octo/hello"), true, false));
    let rw = block_on(routable_path(&f, "/repos/octo/old"));
    assert_eq!((rw.nwo.as_deref(), rw.repo_found), (Some("octo/old"), false));
    assert!(block_on(routable_path(&f, "/teams/5")).deprecated);
    assert!(!block_on(routable_path(&f, "/orgs/acme/teams/core")).deprecated);
    assert!(block_on(routable_path(&f, "/repositories/10")).unconverted);
}

#[test]
fn ruby_helpers() {
    assert_eq!(ruby_to_i("123abc"), 123);
    assert_eq!(ruby_to_i("abc"), 0);
    assert_eq!(ruby_to_i("-4"), -4);
    assert_eq!(legacy_decode("a%2Eb%20c").as_deref(), Some("a.b c"));
    assert_eq!(legacy_decode("a%2").as_deref(), Some("a%2"));
    assert_eq!(legacy_decode("%FF"), None);
}
