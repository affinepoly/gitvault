//! `GitVault::Routers::Api#routable_path` (lib/github/routers/api.rb:2070-2084)
//! and the conversions it chains, in its order:
//!
//! 1. `convert_actions_org_names` (:2095): enterprise only, not ported (this
//!    service runs as dotcom, where it returns the path unchanged).
//! 2. [`convert_natural_keys_to_ids`] (:2114-2232)
//! 3. [`convert_inline_refs_to_tailing_refs`] (:2518-2537)
//! 4. [`convert_ambiguous_commits_ref_to_sha`] (:2561-2584)
//! 5. [`convert_variant_analysis_repository_nwo_to_id`] (:2590-2600)
//! 6. [`convert_actions_back_compat_shims`] (:2603-2629), whose feature flag
//!    defaults to on outside enterprise.
//!
//! Lookups that find nothing put `0` in the path (`nil.to_i`), so the request
//! reaches the internal route and gets that route's 404, as in legacy.

use gitvault_core::ids::RepoId;

use super::keys::{KeyTeam, NaturalKeys};
use super::pattern::{anchored, search, Caps, Pattern, Tok::*};

/// The outcome of [`routable_path`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rewrite {
    /// The internal path.
    pub path: String,
    /// `ThisRepositoryNameWithOwnerKey`: the `owner/name` a repository
    /// conversion looked up (found or not).
    pub nwo: Option<String>,
    /// `ThisRepositoryKey` was set: a conversion found the repository.
    pub repo_found: bool,
    /// `deprecated_route!` for the `/teams/:id` paths (api.rb:2152-2167).
    pub deprecated: bool,
    /// `UnconvertedPathKey`: no natural-key rule matched.
    pub unconverted: bool,
}

/// `Date.new(2020, 02, 01).httpdate` and `Date.new(2021, 02, 01).httpdate`.
pub const TEAMS_DEPRECATION_DATE: &str = "Sat, 01 Feb 2020 00:00:00 GMT";
pub const TEAMS_SUNSET_DATE: &str = "Mon, 01 Feb 2021 00:00:00 GMT";
/// `"#{GitVault.developer_blog_url}/2020-01-21-moving-the-team-api-endpoints/"`.
pub const TEAMS_DEPRECATION_INFO: &str = "https://developer.gitvault.com/changes/2020-01-21-moving-the-team-api-endpoints/";

/// Runs every conversion on a raw (still percent-encoded) request path.
pub async fn routable_path<K: NaturalKeys>(keys: &K, path: &str) -> Rewrite {
    let mut rw = Rewrite::default();
    rw.path = convert_natural_keys_to_ids(keys, path, &mut rw).await;
    rw.path = convert_inline_refs_to_tailing_refs(keys, &rw.path).await;
    rw.path = convert_ambiguous_commits_ref_to_sha(keys, &rw.path).await;
    rw.path = convert_variant_analysis_repository_nwo_to_id(keys, &rw.path).await;
    rw.path = convert_actions_back_compat_shims(&rw.path);
    rw
}

/// Ruby's `String#to_i`: optional sign and leading digits, else `0`.
pub fn ruby_to_i(s: &str) -> i64 {
    let t = s.trim_start();
    let (neg, digits) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let mut n: i64 = 0;
    for b in digits.bytes() {
        match b {
            b'0'..=b'9' => n = n.saturating_mul(10).saturating_add(i64::from(b - b'0')),
            b'_' => {}
            _ => break,
        }
    }
    if neg {
        -n
    } else {
        n
    }
}

fn id(v: Option<u64>) -> u64 {
    v.unwrap_or(0)
}

/// `Api::LegacyEncode.decode` (app/api/legacy_encode.rb:23-29): runs of
/// `%XX` become bytes. A login that is not UTF-8 afterwards matches nothing.
pub fn legacy_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).ok()
}

struct Rules {
    natural: Vec<(Pattern, Rule)>,
    tailing_status: Pattern,
    ambiguous_commits: Pattern,
    variant_analysis: Pattern,
    scale_set_shim: Pattern,
    runners_shim: Pattern,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rule {
    Repos,
    InstallationRepos,
    OrgTeamRepos,
    OrgTeams,
    OrgTeamCopilotUsage,
    OrgTeamIdRepos,
    OrgMemberCodespaces,
    OrgMemberCopilot,
    OrgCopilotSpaces,
    OrgAttestations,
    Orgs,
    OrgIdTeamRepos,
    OrgIdTeams,
    OrgIdTeamIdRepos,
    EnterpriseTeam,
    EnterpriseTeams,
    EnterpriseMemberCopilot,
    Enterprises,
    LegacyTeamRepos,
    LegacyTeams,
    UserMembershipOrgs,
    Users,
    InternalRepos,
    InternalRepositoryPushes,
    InternalRepository,
    InternalGists,
    InternalGistRepoName,
    InternalOrgs,
    InternalUsers,
    ScimOrganizations,
    ScimEnterprises,
    ScimBase,
    StaffOrgs,
    StaffUsers,
    AdminUsers,
    AdminOrganizations,
    AdminLdapUsers,
    Apps,
    VscsUser,
    VscsRepository,
    VscsCodespacesRepository,
    CodespacesPrebuildsRepository,
    UserSettings,
    OrganizationSettings,
    EnterpriseSettings,
    OrganizationOrgPropertiesValues,
    OrganizationElmExporter,
    BlackbirdRepos,
    BlackbirdUser,
}

fn rules() -> &'static Rules {
    static RULES: std::sync::OnceLock<Rules> = std::sync::OnceLock::new();
    RULES.get_or_init(|| {
        use Rule::*;
        // One row per `when` of convert_natural_keys_to_ids, in order
        // (api.rb:2116-2228). The Ruby regex is in the comment.
        let natural = vec![
            // %r{^/repos/([^/]+)/([^/]+)(.*)}
            (anchored(vec![Lit("/repos/"), Seg, Lit("/"), Seg, Rest]), Repos),
            // %r{^/installations/(\d+)/repos/([^/]+)/([^/]+)(.*)}
            (anchored(vec![Lit("/installations/"), Digits, Lit("/repos/"), Seg, Lit("/"), Seg, Rest]), InstallationRepos),
            // %r{^/orgs/([^/]+)/teams/([^/]+)/repos/([^/]+)/([^/]+)(.*)}
            (anchored(vec![Lit("/orgs/"), Seg, Lit("/teams/"), Seg, Lit("/repos/"), Seg, Lit("/"), Seg, Rest]), OrgTeamRepos),
            // %r{^/orgs/([^/]+)(/[^/]+)?/teams/([^/]+)(.*)}
            (anchored(vec![Lit("/orgs/"), Seg, Opt(vec![Lit("/"), Seg]), Lit("/teams/"), Seg, Rest]), OrgTeams),
            // %r{^/orgs/([^/]+)/team/([^/]+)/copilot/usage(.*)}
            (anchored(vec![Lit("/orgs/"), Seg, Lit("/team/"), Seg, Lit("/copilot/usage"), Rest]), OrgTeamCopilotUsage),
            // %r{^/orgs/([^/]+)/team/(\d+)/repos/([^/]+)/([^/]+)(.*)}
            (anchored(vec![Lit("/orgs/"), Seg, Lit("/team/"), Digits, Lit("/repos/"), Seg, Lit("/"), Seg, Rest]), OrgTeamIdRepos),
            // %r{^/orgs/([^/]+)/members/([^/]+)/codespaces/?([^/]+)?(.*)}
            (
                anchored(vec![Lit("/orgs/"), Seg, Lit("/members/"), Seg, Lit("/codespaces"), OptChar(b'/'), Opt(vec![Seg]), Rest]),
                OrgMemberCodespaces,
            ),
            // %r{^/orgs/([^/]+)/members/([^/]+)/copilot/?([^/]+)?(.*)}
            (
                anchored(vec![Lit("/orgs/"), Seg, Lit("/members/"), Seg, Lit("/copilot"), OptChar(b'/'), Opt(vec![Seg]), Rest]),
                OrgMemberCopilot,
            ),
            // %r{^/orgs/([^/]+)/copilot-spaces/(.*)}
            (anchored(vec![Lit("/orgs/"), Seg, Lit("/copilot-spaces/"), Rest]), OrgCopilotSpaces),
            // %r{^/orgs/([^/]+)/attestations/(.*)}
            (anchored(vec![Lit("/orgs/"), Seg, Lit("/attestations/"), Rest]), OrgAttestations),
            // %r{^/orgs/([^/]+)(.*)}
            (anchored(vec![Lit("/orgs/"), Seg, Rest]), Orgs),
            // %r{^/organizations/(\d+)/teams/([^/]+)/repos/([^/]+)/([^/]+)(.*)}
            (
                anchored(vec![Lit("/organizations/"), Digits, Lit("/teams/"), Seg, Lit("/repos/"), Seg, Lit("/"), Seg, Rest]),
                OrgIdTeamRepos,
            ),
            // %r{^/organizations/(\d+)/teams/([^/]+)(.*)}
            (anchored(vec![Lit("/organizations/"), Digits, Lit("/teams/"), Seg, Rest]), OrgIdTeams),
            // %r{^/organizations/(\d+)/team/(\d+)/repos/([^/]+)/([^/]+)(.*)}
            (
                anchored(vec![Lit("/organizations/"), Digits, Lit("/team/"), Digits, Lit("/repos/"), Seg, Lit("/"), Seg, Rest]),
                OrgIdTeamIdRepos,
            ),
            // %r{^/enterprises/([^/]+)/team/([^/]+)(.*)}
            (anchored(vec![Lit("/enterprises/"), Seg, Lit("/team/"), Seg, Rest]), EnterpriseTeam),
            // %r{^/enterprises/([^/]+)/teams/([^/]+)(.*)}
            (anchored(vec![Lit("/enterprises/"), Seg, Lit("/teams/"), Seg, Rest]), EnterpriseTeams),
            // %r{^/enterprises/([^/]+)/members/([^/]+)/copilot/?([^/]+)?(.*)}
            (
                anchored(vec![Lit("/enterprises/"), Seg, Lit("/members/"), Seg, Lit("/copilot"), OptChar(b'/'), Opt(vec![Seg]), Rest]),
                EnterpriseMemberCopilot,
            ),
            // %r{^/enterprises/([^/]+)(.*)}
            (anchored(vec![Lit("/enterprises/"), Seg, Rest]), Enterprises),
            // %r{^/teams/(\d+)/repos/([^/]+)/([^/]+)(.*)}
            (anchored(vec![Lit("/teams/"), Digits, Lit("/repos/"), Seg, Lit("/"), Seg, Rest]), LegacyTeamRepos),
            // %r{^/teams/(\d+)(.*)}
            (anchored(vec![Lit("/teams/"), Digits, Rest]), LegacyTeams),
            // %r{^/user/memberships/orgs/([^/]+)(.*)}
            (anchored(vec![Lit("/user/memberships/orgs/"), Seg, Rest]), UserMembershipOrgs),
            // %r{^/users/([^/]+)(.*)}
            (anchored(vec![Lit("/users/"), Seg, Rest]), Users),
            // %r{^/internal/repos/([^/]+)/([^/]+)(.*)}
            (anchored(vec![Lit("/internal/repos/"), Seg, Lit("/"), Seg, Rest]), InternalRepos),
            // %r{^/internal/repositories/([^/]+)/([^/]+)(.*)/git/pushes\z}
            (
                anchored(vec![Lit("/internal/repositories/"), Seg, Lit("/"), Seg, Rest, Lit("/git/pushes"), End]),
                InternalRepositoryPushes,
            ),
            // %r{^/internal/repositories/([^/]+)/([^/]+)/?\z}
            (anchored(vec![Lit("/internal/repositories/"), Seg, Lit("/"), Seg, OptChar(b'/'), End]), InternalRepository),
            // %r{^/internal/gists/([^/]+)/([^/]+)(.*)\z}
            (anchored(vec![Lit("/internal/gists/"), Seg, Lit("/"), Seg, Rest, End]), InternalGists),
            // %r{^/internal/gists/([0-9a-f]{20,})(.*)\z}
            (anchored(vec![Lit("/internal/gists/"), Hex20, Rest, End]), InternalGistRepoName),
            // %r{^/internal/orgs/([^/]+)(.*)}
            (anchored(vec![Lit("/internal/orgs/"), Seg, Rest]), InternalOrgs),
            // %r{^/internal/users/([^/]+)(.*)}
            (anchored(vec![Lit("/internal/users/"), Seg, Rest]), InternalUsers),
            // %r{^/scim/v2/organizations/([^/]+)(.*)}
            (anchored(vec![Lit("/scim/v2/organizations/"), Seg, Rest]), ScimOrganizations),
            // %r{^/scim/v2/enterprises/([^/]+)(.*)}
            (anchored(vec![Lit("/scim/v2/enterprises/"), Seg, Rest]), ScimEnterprises),
            // %r{^/scim/v2/(Users)(.*)} and %r{^/scim/v2/(Groups)(.*)}
            (anchored(vec![Lit("/scim/v2/"), Alt(&["Users"]), Rest]), ScimBase),
            (anchored(vec![Lit("/scim/v2/"), Alt(&["Groups"]), Rest]), ScimBase),
            // %r{^/staff/orgs/([^/]+)(.*)}
            (anchored(vec![Lit("/staff/orgs/"), Seg, Rest]), StaffOrgs),
            // %r{^/staff/users/([^/]+)(.*)}
            (anchored(vec![Lit("/staff/users/"), Seg, Rest]), StaffUsers),
            // %r{^/admin/users/([^/]+)(.*)}
            (anchored(vec![Lit("/admin/users/"), Seg, Rest]), AdminUsers),
            // %r{^/admin/organizations/([^/]+)(.*)}
            (anchored(vec![Lit("/admin/organizations/"), Seg, Rest]), AdminOrganizations),
            // %r{^/admin/ldap/users/([^/]+)(.*)}
            (anchored(vec![Lit("/admin/ldap/users/"), Seg, Rest]), AdminLdapUsers),
            // %r{^/apps/([^/]+)(.*)}
            (anchored(vec![Lit("/apps/"), Seg, Rest]), Apps),
            // %r{^/vscs_internal/user/([^/]+)(.*)}
            (anchored(vec![Lit("/vscs_internal/user/"), Seg, Rest]), VscsUser),
            // %r{^/vscs_internal/repository/([^/]+)/([^/]+)(.*)}
            (anchored(vec![Lit("/vscs_internal/repository/"), Seg, Lit("/"), Seg, Rest]), VscsRepository),
            // %r{^/vscs_internal/codespaces/repository/([^/]+)/([^/]+)(.*)}
            (anchored(vec![Lit("/vscs_internal/codespaces/repository/"), Seg, Lit("/"), Seg, Rest]), VscsCodespacesRepository),
            // %r{^/codespaces_internal/prebuilds/repository/([^/]+)/([^/]+)(.*)}
            (
                anchored(vec![Lit("/codespaces_internal/prebuilds/repository/"), Seg, Lit("/"), Seg, Rest]),
                CodespacesPrebuildsRepository,
            ),
            // %r{^/user/([^/]+)/settings/(.*)}
            (anchored(vec![Lit("/user/"), Seg, Lit("/settings/"), Rest]), UserSettings),
            // %r{^/organizations/([^/]+)/settings/(.*)}
            (anchored(vec![Lit("/organizations/"), Seg, Lit("/settings/"), Rest]), OrganizationSettings),
            // %r{^/enterprises/([^/]+)/settings/(.*)} (shadowed by /enterprises/ above)
            (anchored(vec![Lit("/enterprises/"), Seg, Lit("/settings/"), Rest]), EnterpriseSettings),
            // %r{^/organizations/([^/]+)/org-properties/values}
            (anchored(vec![Lit("/organizations/"), Seg, Lit("/org-properties/values")]), OrganizationOrgPropertiesValues),
            // %r{^/organizations/([^/]+)/elm-exporter/(.*)}
            (anchored(vec![Lit("/organizations/"), Seg, Lit("/elm-exporter/"), Rest]), OrganizationElmExporter),
            // %r{^/internal/blackbird/repos/([^/]+)/([^/]+)(.*)}
            (anchored(vec![Lit("/internal/blackbird/repos/"), Seg, Lit("/"), Seg, Rest]), BlackbirdRepos),
            // %r{^/internal/blackbird/users/([^/]+)\z}
            (anchored(vec![Lit("/internal/blackbird/users/"), Seg, End]), BlackbirdUser),
        ];
        Rules {
            natural,
            // TailingStatusRegex (api.rb:300), unanchored:
            // %r{/repositories/(?<repo_id>\d+)/commits/(?<ref>.*)/(?<status>status(es)?)$}
            tailing_status: search(vec![
                Lit("/repositories/"),
                Digits,
                Lit("/commits/"),
                Rest,
                Lit("/"),
                Alt(&["statuses", "status"]),
                End,
            ]),
            // AmbiguousCommitsAPIRefRegex (api.rb:304), unanchored:
            // %r{/repositories/(?<repo_id>\d+)/commits/(?<ref>.*)/(?<resource>(check-suites|check-runs))(/$|$)}
            ambiguous_commits: search(vec![
                Lit("/repositories/"),
                Digits,
                Lit("/commits/"),
                Rest,
                Lit("/"),
                Alt(&["check-suites", "check-runs"]),
                OptChar(b'/'),
                End,
            ]),
            // VariantAnalysisRegex (api.rb:305):
            // %r{^(?<prefix>/repositories/\d+/code-scanning/codeql/variant-analyses/\d+)/repos/(?<owner>[^/]+)/(?<name>[^/]+)(?<resource>/.*|$)}
            variant_analysis: anchored(vec![
                Lit("/repositories/"),
                Digits,
                Lit("/code-scanning/codeql/variant-analyses/"),
                Digits,
                Lit("/repos/"),
                Seg,
                Lit("/"),
                Seg,
                Rest,
            ]),
            // ActionsScaleSetBackCompatShimRegex (api.rb:332):
            // %r{^(?<prefix>.*)/actions/runners/_shim/_apis/runtime/runnerscalesets(/(?<suffix>.*))?$}
            scale_set_shim: anchored(vec![
                Rest,
                Lit("/actions/runners/_shim/_apis/runtime/runnerscalesets"),
                Opt(vec![Lit("/"), Rest]),
                End,
            ]),
            // ActionsRunnersBackCompatShimRegex (api.rb:334):
            // %r{^(?<prefix>.*)/actions/runners/_shim/_apis/distributedtask/pools/(?<group_id>\d+)/agents(/(?<suffix>.*))?$}
            runners_shim: anchored(vec![
                Rest,
                Lit("/actions/runners/_shim/_apis/distributedtask/pools/"),
                Digits,
                Lit("/agents"),
                Opt(vec![Lit("/"), Rest]),
                End,
            ]),
        }
    })
}

/// `convert_natural_keys_to_ids` (api.rb:2114-2232).
pub async fn convert_natural_keys_to_ids<K: NaturalKeys>(keys: &K, path: &str, rw: &mut Rewrite) -> String {
    use Rule::*;
    let Some((c, rule)) = rules().natural.iter().find_map(|(p, r)| p.captures(path).map(|c| (c, *r))) else {
        rw.unconverted = true;
        return path.to_owned();
    };
    let s = |i| c.str(i);
    match rule {
        Repos => repository(keys, rw, s(1), s(2), s(3), "/repositories").await,
        InstallationRepos => repository(keys, rw, s(2), s(3), s(4), &format!("/installations/{}/repositories", s(1))).await,
        OrgTeamRepos => org_team_repos(keys, rw, &c).await,
        OrgTeams => org_team(keys, s(1), s(3), s(4), "/organizations", &format!("{}/team", s(2))).await,
        OrgTeamCopilotUsage => {
            org_team(keys, s(1), s(2), &format!("/copilot/usage{}", s(3)), "/organizations", "/team").await
        }
        OrgTeamIdRepos => org_team_id_repos(keys, rw, &c).await,
        OrgMemberCodespaces => {
            let org_id = org_or_to_i(keys, s(1)).await;
            let user_id = user_or_to_i(keys, s(2)).await;
            match c.get(3).filter(|n| !n.is_empty()) {
                Some(name) => format!("/organizations/{org_id}/members/{user_id}/codespaces/{name}{}", s(4)),
                None => format!("/organizations/{org_id}/members/{user_id}/codespaces{}", s(4)),
            }
        }
        // The optional segment is passed as `extra` and the rest is dropped
        // (api.rb:2128, :2304-2318).
        OrgMemberCopilot => {
            let org_id = org_or_to_i(keys, s(1)).await;
            let user_id = user_or_to_i(keys, s(2)).await;
            format!("/organizations/{org_id}/members/{user_id}/copilot{}", s(3))
        }
        OrgCopilotSpaces => organization(keys, s(1), &format!("/copilot-spaces/{}", s(2)), "/organizations").await,
        // convert_organization_and_username_key_to_id_attestations (api.rb:2325-2330).
        OrgAttestations => {
            let extra = format!("/attestations/{}", s(2));
            match user(keys, s(1)).await {
                Some(a) if a.is_user => format!("/user/{}{extra}", a.id),
                _ => organization(keys, s(1), &extra, "/organizations").await,
            }
        }
        Orgs => organization(keys, s(1), s(2), "/organizations").await,
        OrgIdTeamRepos => {
            // convert_team_and_repos_key_to_id (api.rb:2352-2358).
            let org: u64 = s(1).parse().unwrap_or(0);
            let team = id(keys.team_by_slug(org, s(2)).await);
            let repo = keys.repository(s(3), s(4)).await;
            rw.repo_found = repo.is_some();
            format!("/organizations/{}/team/{team}/repositories/{}{}", s(1), repo_id(repo), s(5))
        }
        OrgIdTeams => {
            // convert_team_key_to_id (api.rb:2360-2365).
            let org: u64 = s(1).parse().unwrap_or(0);
            let team = id(keys.team_by_slug(org, s(2)).await);
            format!("/organizations/{}/team/{team}{}", s(1), s(3))
        }
        OrgIdTeamIdRepos => {
            repository(keys, rw, s(3), s(4), s(5), &format!("/organizations/{}/team/{}/repositories", s(1), s(2))).await
        }
        EnterpriseTeam | EnterpriseTeams => {
            // convert_enterprise_and_team_key_to_id (api.rb:2444-2460).
            let prefix = if rule == EnterpriseTeam { "/team" } else { "/teams" };
            let ent = keys.enterprise(s(1)).await;
            let team = match ent {
                Some(e) => id(keys.enterprise_team(e, s(2)).await),
                None => 0,
            };
            format!("/enterprises/{}{prefix}/{team}{}", id(ent), s(3))
        }
        EnterpriseMemberCopilot => {
            let ent = id(keys.enterprise(s(1)).await);
            let user_id = user_or_to_i(keys, s(2)).await;
            format!("/enterprises/{ent}/members/{user_id}/copilot{}", s(3))
        }
        Enterprises => enterprise(keys, s(1), s(2), "/enterprises").await,
        LegacyTeamRepos => {
            // convert_legacy_team_and_repository_key_to_id (api.rb:2426-2433).
            rw.deprecated = true;
            rw.nwo = Some(format!("{}/{}", s(2), s(3)));
            let team = legacy_team(keys, s(1)).await;
            let repo = keys.repository(s(2), s(3)).await;
            rw.repo_found = repo.is_some();
            format!("/organizations/{}/team/{}/repositories/{}{}", team.org, s(1), repo_id(repo), s(4))
        }
        LegacyTeams => {
            // convert_legacy_team_key_to_id (api.rb:2419-2424).
            rw.deprecated = true;
            let team = legacy_team(keys, s(1)).await;
            format!("/organizations/{}/team/{}{}", team.org, team.id, s(2))
        }
        UserMembershipOrgs => organization(keys, s(1), s(2), "/user/memberships/organizations").await,
        Users => user_path(keys, s(1), s(2), "/user").await,
        InternalRepos => repository(keys, rw, s(1), s(2), s(3), "/internal/repositories").await,
        InternalRepositoryPushes => {
            repository(keys, rw, s(1), s(2), &format!("{}/git/pushes", s(3)), "/internal/repositories").await
        }
        InternalRepository => repository(keys, rw, s(1), s(2), "", "/internal/repositories").await,
        InternalGists => format!("/internal/gists/{}{}", id(keys.gist(s(1), s(2)).await), s(3)),
        InternalGistRepoName => format!("/internal/gists/{}{}", id(keys.gist_by_repo_name(s(1)).await), s(2)),
        InternalOrgs => organization(keys, s(1), s(2), "/internal/organizations").await,
        InternalUsers => user_path(keys, s(1), s(2), "/internal/user").await,
        ScimOrganizations => organization(keys, s(1), s(2), "/scim/v2/organizations").await,
        ScimEnterprises => enterprise(keys, s(1), s(2), "/scim/v2/enterprises").await,
        // convert_base_scim_path_to_enterprise: `return path unless GitVault.enterprise?`.
        ScimBase => path.to_owned(),
        StaffOrgs => organization(keys, s(1), s(2), "/staff/organizations").await,
        StaffUsers => user_path(keys, s(1), s(2), "/staff/user").await,
        AdminUsers => user_path(keys, s(1), s(2), "/admin/user").await,
        AdminOrganizations => organization(keys, s(1), s(2), "/admin/organization").await,
        AdminLdapUsers => user_path(keys, s(1), s(2), "/admin/ldap/user").await,
        // convert_app_slug_to_id with `owner_scoped_gitvault_apps` off (its default).
        Apps => format!("/app/{}{}", id(keys.app_by_slug(s(1)).await), s(2)),
        VscsUser => user_path(keys, s(1), s(2), "/vscs_internal/user").await,
        VscsRepository => repository(keys, rw, s(1), s(2), s(3), "/vscs_internal/repository").await,
        VscsCodespacesRepository => repository(keys, rw, s(1), s(2), s(3), "/vscs_internal/codespaces/repository").await,
        CodespacesPrebuildsRepository => {
            repository(keys, rw, s(1), s(2), s(3), "/codespaces_internal/prebuilds/repository").await
        }
        UserSettings => user_path(keys, s(1), &format!("/settings/{}", s(2)), "/user").await,
        OrganizationSettings => organization(keys, s(1), &format!("/settings/{}", s(2)), "/organizations").await,
        EnterpriseSettings => enterprise(keys, s(1), &format!("/settings/{}", s(2)), "/enterprises").await,
        OrganizationOrgPropertiesValues => organization(keys, s(1), "/org-properties/values", "/organizations").await,
        OrganizationElmExporter => organization(keys, s(1), &format!("/elm-exporter/{}", s(2)), "/organizations").await,
        BlackbirdRepos => repository(keys, rw, s(1), s(2), s(3), "/internal/blackbird/repositories").await,
        BlackbirdUser => user_path(keys, s(1), "", "/internal/blackbird/user").await,
    }
}

fn repo_id(r: Option<RepoId>) -> u64 {
    r.map_or(0, RepoId::get)
}

/// `convert_repository_key_to_id` (api.rb:2260-2270).
async fn repository<K: NaturalKeys>(keys: &K, rw: &mut Rewrite, login: &str, name: &str, extra: &str, prefix: &str) -> String {
    rw.nwo = Some(format!("{login}/{name}"));
    let repo = keys.repository(login, name).await;
    rw.repo_found = repo.is_some();
    format!("{prefix}/{}{extra}", repo_id(repo))
}

/// The user lookup of `convert_user_key_to_id` (api.rb:2238-2258).
async fn user<K: NaturalKeys>(keys: &K, login: &str) -> Option<super::keys::KeyAccount> {
    let login = legacy_decode(login)?;
    keys.account(&login).await
}

/// `convert_user_key_to_id`: `"#{prefix}/#{user.try(:id).to_i}#{extra}"`.
async fn user_path<K: NaturalKeys>(keys: &K, login: &str, extra: &str, prefix: &str) -> String {
    format!("{prefix}/{}{extra}", user(keys, login).await.map_or(0, |a| a.id))
}

/// `(user.try(:id) || user_login).to_i` (api.rb:2314, :2343).
async fn user_or_to_i<K: NaturalKeys>(keys: &K, login: &str) -> i64 {
    match user(keys, login).await {
        Some(a) => a.id as i64,
        None => ruby_to_i(&legacy_decode(login).unwrap_or_default()),
    }
}

/// `(org.try(:id) || login).to_i` (api.rb:2299).
async fn org_or_to_i<K: NaturalKeys>(keys: &K, login: &str) -> i64 {
    match keys.organization(login).await {
        Some(id) => id as i64,
        None => ruby_to_i(login),
    }
}

/// `convert_organization_key_to_id` (api.rb:2292-2302).
async fn organization<K: NaturalKeys>(keys: &K, login: &str, extra: &str, prefix: &str) -> String {
    format!("{prefix}/{}{extra}", org_or_to_i(keys, login).await)
}

/// `convert_enterprise_key_to_id` (api.rb:2435-2442).
async fn enterprise<K: NaturalKeys>(keys: &K, slug: &str, extra: &str, prefix: &str) -> String {
    format!("{prefix}/{}{extra}", id(keys.enterprise(slug).await))
}

/// `Team.find_by(id:)`, or zeros.
async fn legacy_team<K: NaturalKeys>(keys: &K, team_id: &str) -> KeyTeam {
    match team_id.parse::<u64>() {
        Ok(t) => keys.team(t).await.unwrap_or(KeyTeam { id: 0, org: 0 }),
        Err(_) => KeyTeam { id: 0, org: 0 },
    }
}

/// `Orgs.domain.teams.find_team_with_organization_context(org, team_slug:)`
/// (packages/orgs/app/public/orgs/domain/teams.rb:275-304) for regular
/// teams: nothing for a blank slug; a slug with `/` is a combined
/// `org/team` slug that must name this organization. Enterprise teams are
/// not modelled.
async fn team_in_org<K: NaturalKeys>(keys: &K, org: u64, org_login: &str, slug: &str) -> Option<u64> {
    if slug.trim().is_empty() {
        return None;
    }
    match slug.split_once('/') {
        Some((o, t)) if o.eq_ignore_ascii_case(org_login) => keys.team_by_slug(org, t).await,
        Some(_) => None,
        None => keys.team_by_slug(org, slug).await,
    }
}

/// `convert_organization_and_team_key_to_id` (api.rb:2396-2417).
async fn org_team<K: NaturalKeys>(keys: &K, login: &str, slug: &str, extra: &str, org_prefix: &str, team_prefix: &str) -> String {
    // Fix for teams named 'teams'.
    let (slug, extra, team_prefix) = if team_prefix == "/teams/team" && extra.trim().is_empty() {
        ("teams".to_owned(), format!("/{slug}"), "/team")
    } else {
        (slug.to_owned(), extra.to_owned(), team_prefix)
    };
    let org = keys.organization(login).await;
    let team = match org {
        Some(o) => team_in_org(keys, o, login, &slug).await,
        None => None,
    };
    format!("{org_prefix}/{}{team_prefix}/{}{extra}", id(org), id(team))
}

/// `convert_organization_and_team_and_repos_key_to_id` (api.rb:2367-2382).
async fn org_team_repos<K: NaturalKeys>(keys: &K, rw: &mut Rewrite, c: &Caps<'_>) -> String {
    let (login, slug, repo_login, name, extra) = (c.str(1), c.str(2), c.str(3), c.str(4), c.str(5));
    let org = keys.organization(login).await;
    let (team, repo) = match org {
        Some(o) => (team_in_org(keys, o, login, slug).await, keys.repository(repo_login, name).await),
        None => (None, None),
    };
    rw.repo_found = repo.is_some();
    format!("/organizations/{}/team/{}/repositories/{}{extra}", id(org), id(team), repo_id(repo))
}

/// `convert_organization_and_repos_key_to_id` (api.rb:2384-2394): the repository
/// is looked up only when the team belongs to the organization.
async fn org_team_id_repos<K: NaturalKeys>(keys: &K, rw: &mut Rewrite, c: &Caps<'_>) -> String {
    let (login, team_id, repo_login, name, extra) = (c.str(1), c.str(2), c.str(3), c.str(4), c.str(5));
    let org = keys.organization(login).await;
    let mut team = None;
    let mut repo = None;
    if let (Some(o), Ok(t)) = (org, team_id.parse::<u64>()) {
        if let Some(found) = keys.team(t).await.filter(|found| found.org == o) {
            team = Some(found.id);
            repo = keys.repository(repo_login, name).await;
        }
    }
    rw.repo_found = repo.is_some();
    format!("/organizations/{}/team/{}/repositories/{}{extra}", id(org), id(team), repo_id(repo))
}

/// `convert_inline_refs_to_tailing_refs` (api.rb:2518-2537): `commits/<ref>/status`
/// becomes `status/<ref>` unless `<ref>/status` is itself a branch.
pub async fn convert_inline_refs_to_tailing_refs<K: NaturalKeys>(keys: &K, path: &str) -> String {
    let Some(c) = rules().tailing_status.captures(path) else {
        return path.to_owned();
    };
    let (repo, git_ref, status) = (c.str(1), c.str(2), c.str(3));
    let Some(repo_id) = repo.parse::<u64>().ok().and_then(RepoId::new) else {
        return path.to_owned();
    };
    if !keys.repository_exists(repo_id).await {
        return path.to_owned();
    }
    if keys.branch_sha(repo_id, &format!("{git_ref}/{status}")).await.is_none() {
        format!("/repositories/{repo}/{status}/{git_ref}")
    } else {
        path.to_owned()
    }
}

/// `convert_ambiguous_commits_ref_to_sha` (api.rb:2561-2584).
pub async fn convert_ambiguous_commits_ref_to_sha<K: NaturalKeys>(keys: &K, path: &str) -> String {
    let Some(c) = rules().ambiguous_commits.captures(path) else {
        return path.to_owned();
    };
    let (repo, git_ref, resource) = (c.str(1), c.str(2), c.str(3));
    let Some(repo_id) = repo.parse::<u64>().ok().and_then(RepoId::new) else {
        return path.to_owned();
    };
    if !keys.repository_exists(repo_id).await {
        return path.to_owned();
    }
    if let Some(sha) = keys.branch_sha(repo_id, &format!("{git_ref}/{resource}")).await {
        format!("/repositories/{repo}/commits/{sha}")
    } else if let Some(sha) = keys.branch_sha(repo_id, git_ref).await {
        format!("/repositories/{repo}/commits/{sha}/{resource}")
    } else {
        path.to_owned()
    }
}

/// `convert_variant_analysis_repository_nwo_to_id` (api.rb:2590-2600).
pub async fn convert_variant_analysis_repository_nwo_to_id<K: NaturalKeys>(keys: &K, path: &str) -> String {
    let Some(c) = rules().variant_analysis.captures(path) else {
        return path.to_owned();
    };
    let Some(repo) = keys.repository(c.str(3), c.str(4)).await else {
        return path.to_owned();
    };
    format!(
        "/repositories/{}/code-scanning/codeql/variant-analyses/{}/repositories/{}{}",
        c.str(1),
        c.str(2),
        repo.get(),
        c.str(5)
    )
}

/// `convert_actions_back_compat_shims` (api.rb:2603-2629).
pub fn convert_actions_back_compat_shims(path: &str) -> String {
    let r = rules();
    if let Some(c) = r.scale_set_shim.captures(path) {
        let prefix = c.str(1);
        return match c.get(2) {
            None => format!("{prefix}/actions/runners/scalesets"),
            Some(group) => {
                let suffix = group[1..].replace("generatejitconfig", "generate-jitconfig");
                format!("{prefix}/actions/runners/scalesets/{suffix}")
            }
        };
    }
    if let Some(c) = r.runners_shim.captures(path) {
        let (prefix, group_id) = (c.str(1), c.str(2));
        return match (group_id, c.get(3)) {
            ("0", None) => format!("{prefix}/actions/runners"),
            ("0", Some(group)) => format!("{prefix}/actions/runners/{}", &group[1..]),
            _ => format!("{prefix}/actions/runner-groups/{group_id}/runners"),
        };
    }
    path.to_owned()
}
