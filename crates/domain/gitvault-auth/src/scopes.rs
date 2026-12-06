//! Classic OAuth / personal access token scopes.
//!
//! Legacy sources:
//! - Scope catalogue and parents: `app/api/access_control.rb:31-317`.
//! - `normalize_scopes`, `public_scopes`: egress gem `lib/egress/dsl.rb:68-123`.
//! - `has_scopes?`, `accepted_scopes`, `grantable?`, `public?`: egress gem
//!   `lib/egress/scope.rb:64-93`.
//! - `access_level_from` (drops `offline_access`, keeps known scopes):
//!   `packages/oauth_access_tokens/app/models/oauth_access.rb:748-758`.
//! - `filter_public_scopes`: `oauth_access.rb:139-145`.
//!
//! A scope satisfies a requirement if it is the required scope or one of its
//! ancestors: holding `repo` satisfies `public_repo`, holding `admin:org`
//! satisfies `read:org` (via `write:org`).

/// Where a scope may be shown or granted (`Egress::Scope#visibility`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    /// Users may grant it and it is shown publicly.
    Grantable,
    /// Shown publicly (in `X-Accepted-OAuth-Scopes`) but not grantable.
    Public,
    /// Accepted but never shown or granted.
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScopeDef {
    pub name: &'static str,
    pub parent: Option<&'static str>,
    pub visibility: Visibility,
}

const fn s(name: &'static str, parent: Option<&'static str>, visibility: Visibility) -> ScopeDef {
    ScopeDef { name, parent, visibility }
}

use Visibility::{Grantable as G, Hidden as H, Public as P};

/// `OauthAccessTokens::Domain::OFFLINE_ACCESS_SCOPE`: a lifecycle scope that
/// never satisfies a check and never appears in `X-OAuth-Scopes`.
pub const OFFLINE_ACCESS: &str = "offline_access";

/// The catalogue, with visibility as on gitvault.com (not Enterprise, not
/// multi-tenant, packages shown). Enterprise differences are noted inline.
pub const SCOPES: &[ScopeDef] = &[
    s("repo", None, G),
    s("repo:status", Some("repo"), G),
    s("repo_deployment", Some("repo"), G),
    s("public_repo", Some("repo"), G), // hidden on multi-tenant enterprise
    s("repo:invite", Some("repo"), G),
    s("delete_repo", None, G),
    s("user", None, G),
    s("read:user", Some("user"), G),
    s("user:email", Some("user"), G),
    s("user:follow", Some("user"), G),
    s("admin:org", None, G),
    s("write:org", Some("admin:org"), G),
    s("read:org", Some("write:org"), G),
    s("manage_runners:org", Some("admin:org"), G),
    s("write:network_configurations", None, G), // hidden on enterprise
    s("read:network_configurations", Some("write:network_configurations"), G),
    s("write:plugin_gateway_connections", None, G), // hidden on enterprise
    s("read:plugin_gateway_connections", Some("write:plugin_gateway_connections"), G),
    s("write:discussion", None, G),
    s("read:discussion", Some("write:discussion"), G),
    s("admin:public_key", None, G),
    s("write:public_key", Some("admin:public_key"), G),
    s("read:public_key", Some("write:public_key"), G),
    s("admin:gpg_key", None, G),
    s("write:gpg_key", Some("admin:gpg_key"), G),
    s("read:gpg_key", Some("write:gpg_key"), G),
    s("admin:ssh_signing_key", None, G),
    s("write:ssh_signing_key", Some("admin:ssh_signing_key"), G),
    s("read:ssh_signing_key", Some("write:ssh_signing_key"), G),
    s("admin:repo_hook", None, G),
    s("write:repo_hook", Some("admin:repo_hook"), G),
    s("read:repo_hook", Some("write:repo_hook"), G),
    s("write:packages", None, G), // hidden unless packages are shown
    s("read:packages", Some("write:packages"), G),
    s("delete:packages", None, G),
    s("admin:org_hook", None, G),
    s("admin:pre_receive_hook", None, G),
    s("gist", None, G),
    s("notifications", None, G),
    s("site_admin", None, P), // grantable on enterprise
    s("devtools", Some("site_admin"), G), // hidden on enterprise
    s("biztools", Some("site_admin"), G), // hidden on enterprise
    s(OFFLINE_ACCESS, None, G),
    s("admin:enterprise", None, G),
    s("manage_runners:enterprise", Some("admin:enterprise"), G),
    s("manage_billing:enterprise", Some("admin:enterprise"), G),
    s("scim:enterprise", Some("admin:enterprise"), G),
    s("read:enterprise", Some("manage_billing:enterprise"), G),
    s("codespace", None, G),
    s("codespace:secrets", Some("codespace"), G),
    s("copilot", None, G), // hidden on enterprise
    s("manage_billing:copilot", Some("copilot"), G),
    s("project", None, G),
    s("read:project", Some("project"), G),
    s("audit_log", None, G),
    s("read:audit_log", Some("audit_log"), G),
    s("user:assets", None, H), // no visibility in legacy: neither grantable nor public
    s("user:assets:read", Some("user:assets"), H),
    s("workflow", None, G),
    s("security_events", Some("repo"), G),
];

/// Looks up a scope by exact name.
pub fn find(name: &str) -> Option<&'static ScopeDef> {
    SCOPES.iter().find(|d| d.name == name)
}

/// `Scope#accepted_scopes`: the scope and all its ancestors, nearest first.
/// Empty for an unknown scope.
pub fn accepted_scopes(name: &str) -> Vec<&'static str> {
    let mut out = Vec::new();
    let mut cur = find(name);
    while let Some(d) = cur {
        out.push(d.name);
        cur = d.parent.and_then(find);
    }
    out
}

/// `Scope#has_scopes?`: does any granted scope satisfy `required`? Lifecycle
/// scopes (`offline_access`) are stripped first, as `access_level_from` does.
pub fn satisfies(granted: &[String], required: &str) -> bool {
    let level = access_level_from(granted);
    accepted_scopes(required).iter().any(|a| level.iter().any(|g| g == a))
}

/// Does the token satisfy at least one of `accepted` (an endpoint's
/// `@accepted_scopes`)? An empty list means no scope is needed.
pub fn satisfies_any(granted: &[String], accepted: &[&str]) -> bool {
    accepted.is_empty() || accepted.iter().any(|r| satisfies(granted, r))
}

/// `OauthAccess.access_level_from`: known scopes in stored order, without
/// `offline_access`. This is what `X-OAuth-Scopes` shows.
pub fn access_level_from(scopes: &[String]) -> Vec<String> {
    scopes
        .iter()
        .filter(|s| s.as_str() != OFFLINE_ACCESS && find(s).is_some())
        .cloned()
        .collect()
}

/// Which visibility `normalize` filters to (`options[:visibility]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NormalizeTo {
    Grantable,
    Public,
    All,
}

/// `Egress::DSL#normalize_scopes`: split on commas and whitespace, trim,
/// lowercase, drop unknown or not-allowed names, dedupe, sort, then drop any
/// scope already covered by an ancestor in the list.
pub fn normalize(input: &str, to: NormalizeTo) -> Vec<String> {
    let allowed = |d: &ScopeDef| match to {
        NormalizeTo::All => true,
        NormalizeTo::Public => d.visibility != Visibility::Hidden,
        NormalizeTo::Grantable => d.visibility == Visibility::Grantable,
    };
    let mut names: Vec<String> = input
        .split(|c: char| c == ',' || c.is_whitespace())
        .map(|n| n.trim().to_lowercase())
        .filter(|n| !n.is_empty() && find(n).is_some_and(allowed))
        .collect();
    names.sort();
    names.dedup();
    let snapshot = names.clone();
    names.retain(|name| {
        !accepted_scopes(name)
            .iter()
            .any(|a| *a != name && snapshot.iter().any(|o| o == a))
    });
    names
}

/// `OauthAccess.filter_public_scopes`: keep public (grantable or public)
/// scopes, dedupe, sort. Used for `X-Accepted-OAuth-Scopes`.
pub fn filter_public<S: AsRef<str>>(scopes: &[S]) -> Vec<String> {
    let mut out: Vec<String> = scopes
        .iter()
        .map(|s| s.as_ref())
        .filter(|s| find(s).is_some_and(|d| d.visibility != Visibility::Hidden))
        .map(str::to_owned)
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Grantable scopes that a user cannot normally tick on the token form:
/// the lifecycle scope and the staff tools under `site_admin` (which is not
/// grantable on gitvault.com).
const NOT_ON_THE_TOKEN_FORM: &[&str] = &[OFFLINE_ACCESS, "devtools", "biztools"];

/// The scopes of a classic personal access token with every scope granted
/// (every box ticked on the token form): the grantable scopes, normalized
/// (`normalize_scopes` keeps only the top of each family, so `repo` stands
/// for `public_repo`, `user` for `read:user`, ...), without the lifecycle
/// and staff-only scopes.
pub fn all_classic_pat_scopes() -> Vec<String> {
    let all: Vec<&str> = SCOPES
        .iter()
        .filter(|d| d.visibility == Visibility::Grantable && !NOT_ON_THE_TOKEN_FORM.contains(&d.name))
        .map(|d| d.name)
        .collect();
    normalize(&all.join(","), NormalizeTo::Grantable)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(xs: &[&str]) -> Vec<String> {
        xs.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn every_parent_exists() {
        for d in SCOPES {
            if let Some(p) = d.parent {
                assert!(find(p).is_some(), "{} -> {}", d.name, p);
            }
        }
    }

    #[test]
    fn hierarchy() {
        assert!(satisfies(&v(&["repo"]), "public_repo"));
        assert!(satisfies(&v(&["repo"]), "security_events"));
        assert!(!satisfies(&v(&["public_repo"]), "repo"));
        assert!(satisfies(&v(&["admin:org"]), "read:org"));
        assert!(satisfies(&v(&["manage_billing:enterprise"]), "read:enterprise"));
        assert!(!satisfies(&v(&["read:org"]), "write:org"));
        assert!(!satisfies(&v(&["offline_access"]), "offline_access"));
        assert!(!satisfies(&v(&["bogus"]), "bogus"));
        assert!(satisfies_any(&v(&[]), &[]));
        assert!(satisfies_any(&v(&["public_repo"]), &["public_repo", "repo"]));
    }

    #[test]
    fn normalize_like_egress() {
        assert_eq!(normalize("Repo, public_repo user:email,,bogus", NormalizeTo::Grantable), v(&["repo", "user:email"]));
        assert_eq!(normalize("read:org write:org", NormalizeTo::Grantable), v(&["write:org"]));
        assert_eq!(normalize("site_admin", NormalizeTo::Grantable), v(&[]));
        assert_eq!(normalize("site_admin", NormalizeTo::Public), v(&["site_admin"]));
        assert_eq!(normalize("user:assets", NormalizeTo::All), v(&["user:assets"]));
    }

    #[test]
    fn access_level_and_public_filter() {
        assert_eq!(access_level_from(&v(&["repo", "offline_access", "nope", "gist"])), v(&["repo", "gist"]));
        assert_eq!(filter_public(&["repo", "public_repo", "user:assets", "repo"]), v(&["public_repo", "repo"]));
    }

    #[test]
    fn a_full_classic_pat_has_every_family() {
        let all = all_classic_pat_scopes();
        for top in ["repo", "user", "admin:org", "gist", "notifications", "workflow", "delete_repo", "write:packages"] {
            assert!(all.iter().any(|s| s == top), "{top}");
        }
        // Children are covered by their parents.
        for child in ["public_repo", "read:user", "read:org", "read:packages"] {
            assert!(!all.iter().any(|s| s == child), "{child}");
            assert!(satisfies(&all, child), "{child}");
        }
        for not in [OFFLINE_ACCESS, "devtools", "site_admin"] {
            assert!(!all.iter().any(|s| s == not), "{not}");
        }
    }
}
