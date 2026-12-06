//! Scope handling specific to the OAuth flows, on top of
//! `gitvault_auth::scopes`.
//!
//! Legacy sources:
//! - `OauthController#validate_requested_scopes` (`app/controllers/oauth_controller.rb:429-432`):
//!   `normalize_scopes(params[:scope])` (grantable visibility, the egress
//!   default, `vendor/.../egress/dsl.rb:68-98`) then `filter_offline_access`.
//! - `OauthAccessTokens::Domain.filter_offline_access` /
//!   `offline_access_eligible?` (`packages/oauth_access_tokens/app/public/oauth_access_tokens/domain.rb:126-160`):
//!   both OAuth apps and GitVault Apps are eligible, so nothing is removed.
//! - `lifecycle_scopes_only` (`domain.rb:162-173`).
//! - `OauthAuthorization#safely_less_permissive?` (`packages/app_security/app/models/oauth_authorization.rb:293-306`).
//! - `DeviceAuthorizationRequest#invalid_scopes` and `#scopes`
//!   (`packages/apps/app/models/device_authorization_request.rb:214-266`).

use gitvault_auth::scopes::{self, NormalizeTo, OFFLINE_ACCESS};

/// `normalize_scopes(params[:scope])` + `filter_offline_access`.
pub fn requested(scope_param: Option<&str>) -> Vec<String> {
    scopes::normalize(scope_param.unwrap_or(""), NormalizeTo::Grantable)
}

/// `normalize_scopes(scopes, visibility: :all)`.
pub fn normalize_all(input: &str) -> Vec<String> {
    scopes::normalize(input, NormalizeTo::All)
}

/// `lifecycle_scopes_only`: only `offline_access` survives.
pub fn lifecycle_only(list: &[String]) -> Vec<String> {
    normalize_all(&list.join(",")).into_iter().filter(|s| s == OFFLINE_ACCESS).collect()
}

/// The scopes stored on an access (`OauthAccess#grant`, oauth_access.rb:511-556):
/// GitVault Apps keep only lifecycle scopes; OAuth apps keep all known scopes.
pub fn for_access(github_app: bool, list: &[String]) -> Vec<String> {
    if github_app {
        lifecycle_only(list)
    } else {
        normalize_all(&list.join(","))
    }
}

/// `safely_less_permissive?(requested)`: no scope requested, or every
/// newly requested scope is held or covered by a held scope.
pub fn safely_less_permissive(current: &[String], requested: &[String]) -> bool {
    if requested.is_empty() {
        return true;
    }
    let req = scopes::access_level_from(&normalize_all(&requested.join(",")));
    let cur = scopes::access_level_from(&normalize_all(&current.join(",")));
    req.iter().filter(|s| !cur.contains(s)).all(|s| scopes::satisfies(&cur, s))
}

/// Device flow `invalid_scopes`: the cleaned names that are not known scopes.
/// Only for OAuth apps and only when `scope` was sent.
pub fn device_invalid(scope_param: &str) -> Vec<String> {
    let mut names: Vec<String> = scope_param
        .split(|c: char| c == ',' || c.is_whitespace())
        .map(|n| n.trim().to_lowercase())
        .filter(|n| !n.is_empty())
        .collect();
    names.sort();
    names.dedup();
    names.into_iter().filter(|n| scopes::find(n).is_none()).collect()
}

/// `valid_hidden_scopes(nil)` on gitvault.com: every hidden admin scope is
/// rejected when requested through the device flow.
pub const DEVICE_REJECTED_HIDDEN_SCOPES: &[&str] = &["site_admin", "devtools", "biztools"];

/// Device flow `scopes`: normalized, hidden admin scopes dropped. GitVault
/// Apps keep only lifecycle scopes, and none becomes `None`
/// (`DeviceAuthorizationGrant#scopes=`, device_authorization_grant.rb:110-119).
pub fn device(scope_param: Option<&str>, github_app: bool) -> Option<Vec<String>> {
    let list: Vec<String> =
        requested(scope_param).into_iter().filter(|s| !DEVICE_REJECTED_HIDDEN_SCOPES.contains(&s.as_str())).collect();
    let list = normalize_all(&list.join(","));
    if github_app {
        let l = lifecycle_only(&list);
        (!l.is_empty()).then_some(l)
    } else {
        Some(list)
    }
}

/// `Array#to_sentence`.
pub fn to_sentence(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [init @ .., last] => format!("{}, and {last}", init.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(xs: &[&str]) -> Vec<String> {
        xs.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn requested_scopes() {
        assert_eq!(requested(Some("repo user:email,bogus site_admin")), v(&["repo", "user:email"]));
        assert_eq!(requested(None), Vec::<String>::new());
        assert_eq!(requested(Some("offline_access repo")), v(&["offline_access", "repo"]));
    }

    #[test]
    fn less_permissive() {
        assert!(safely_less_permissive(&v(&["repo"]), &v(&[])));
        assert!(safely_less_permissive(&v(&["repo"]), &v(&["public_repo"])));
        assert!(safely_less_permissive(&v(&["repo", "user"]), &v(&["repo"])));
        assert!(!safely_less_permissive(&v(&["public_repo"]), &v(&["repo"])));
        assert!(!safely_less_permissive(&v(&[]), &v(&["gist"])));
    }

    #[test]
    fn device_scopes() {
        assert_eq!(device_invalid("repo, Bogus nope"), v(&["bogus", "nope"]));
        assert_eq!(to_sentence(&v(&["a", "b", "c"])), "a, b, and c");
        assert_eq!(to_sentence(&v(&["a", "b"])), "a and b");
        assert_eq!(device(Some("repo site_admin"), false), Some(v(&["repo"])));
        assert_eq!(device(Some("repo"), true), None);
        assert_eq!(device(Some("repo offline_access"), true), Some(v(&["offline_access"])));
        assert_eq!(for_access(true, &v(&["repo", "offline_access"])), v(&["offline_access"]));
    }
}
