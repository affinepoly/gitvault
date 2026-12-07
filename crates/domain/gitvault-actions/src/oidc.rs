//! OIDC subject claim customization: which claims make up the `sub` of the
//! tokens Actions jobs request (`Api::App::OIDCTemplateHelper`,
//! `RepositoryActionsOIDCConfig`, `OrganizationOIDCSubClaimTemplate`).
//!
//! Only the templates are kept here; token issuance belongs to the
//! execution engine.

use crate::config::{OrgActionsConfig, RepoOidcConfig};

/// `CLAIM_KEYS_SIZE_LIMIT` (oidc_template_helper.rb:7): the JSON text of the
/// key list.
pub const CLAIM_KEYS_SIZE_LIMIT: usize = 512;

/// `SUPPORTED_CLAIM_KEYS` (oidc_template_helper.rb:10).
pub const SUPPORTED_CLAIM_KEYS: [&str; 28] = [
    "actor",
    "actor_id",
    "aud",
    "base_ref",
    "check_run_id",
    "context",
    "environment",
    "environment_node_id",
    "event_name",
    "head_ref",
    "iss",
    "job_workflow_ref",
    "job_workflow_sha",
    "ref",
    "ref_type",
    "repo",
    "repository",
    "repository_id",
    "repository_owner",
    "repository_owner_id",
    "repository_visibility",
    "runner_environment",
    "run_attempt",
    "run_id",
    "run_number",
    "workflow",
    "workflow_ref",
    "workflow_sha",
];

/// A claim key template.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimTemplate {
    keys: Vec<String>,
}

impl ClaimTemplate {
    /// `validate_and_veto_sub_customization_template` (oidc_template_helper.rb:32-72),
    /// checks in legacy order, then the scrub of `format_claim_keys_for_template`
    /// (strip, drop blanks).
    ///
    /// # Parameters:
    /// - `keys`: the requested claim keys.
    ///
    /// # Returns
    /// The template to store.
    ///
    /// # Errors
    /// The legacy message (a 400 at the API).
    pub fn validate(keys: &[String]) -> Result<Self, String> {
        if keys.is_empty() {
            return Err("Expected a string array of claim keys, got an empty array".into());
        }
        let mut seen = std::collections::HashSet::new();
        if !keys.iter().all(|k| seen.insert(k.to_lowercase())) {
            return Err("The template has one or more duplicate claim keys".into());
        }
        let json_len = Self::json_len(keys);
        if json_len > CLAIM_KEYS_SIZE_LIMIT {
            return Err(format!("The template is too large, the maximum size is {CLAIM_KEYS_SIZE_LIMIT} characters"));
        }
        if keys.iter().any(|k| !SUPPORTED_CLAIM_KEYS.contains(&k.trim())) {
            return Err("The template has one or more unsupported claim keys.".into());
        }
        Ok(Self { keys: keys.iter().map(|k| k.trim().to_owned()).filter(|k| !k.is_empty()).collect() })
    }

    /// The keys.
    ///
    /// # Returns
    /// The stored keys, in order.
    pub fn keys(&self) -> &[String] {
        &self.keys
    }

    /// Moves the keys out.
    ///
    /// # Returns
    /// The stored keys.
    pub fn into_keys(self) -> Vec<String> {
        self.keys
    }

    /// The length in characters of `keys.to_json` (no spaces, `"` and `\`
    /// escaped, control characters as `\uXXXX` or short escapes).
    fn json_len(keys: &[String]) -> usize {
        let mut n = 2 + keys.len().saturating_sub(1);
        for k in keys {
            n += 2;
            for c in k.chars() {
                n += match c {
                    '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
                    c if (c as u32) < 0x20 => 6,
                    _ => 1,
                };
            }
        }
        n
    }
}

/// What `GET /repositories/:id/actions/oidc/customization/sub` reports
/// (repository_oidc_custom_sub_claim_template.rb:9-47).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoSubjectClaim {
    /// `use_default`: true unless the repository saved `false`.
    pub use_default: bool,
    /// The claim keys; empty when there are none to show.
    pub include_claim_keys: Vec<String>,
}

impl RepoSubjectClaim {
    /// The repository's view: its own keys; when it opted out of the
    /// default without keys of its own, its organization's template.
    ///
    /// # Parameters:
    /// - `repo`: the repository's saved customization.
    /// - `org`: its organization's values, if it has one.
    ///
    /// # Returns
    /// The view.
    pub fn resolve(repo: &RepoOidcConfig, org: Option<&OrgActionsConfig>) -> Self {
        let mut keys = repo.include_claim_keys.clone();
        if keys.is_empty() && repo.use_default == Some(false) {
            keys = org.and_then(|o| o.oidc_sub_template.clone()).unwrap_or_default();
        }
        Self { use_default: repo.use_default != Some(false), include_claim_keys: keys }
    }

    /// `construct_configuration_from_inputs` (oidc_template_helper.rb:12-25):
    /// what a `PUT` stores.
    ///
    /// # Parameters:
    /// - `use_default`: the request's `use_default`.
    /// - `keys`: the request's `include_claim_keys`, if any.
    ///
    /// # Returns
    /// The customization to save.
    ///
    /// # Errors
    /// The template's validation message.
    pub fn configure(use_default: bool, keys: Option<&[String]>) -> Result<RepoOidcConfig, String> {
        let mut out = RepoOidcConfig { use_default: Some(use_default), include_claim_keys: Vec::new() };
        if let Some(keys) = keys.filter(|k| !use_default && !k.is_empty()) {
            out.include_claim_keys = ClaimTemplate::validate(keys)?.into_keys();
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(keys: &[&str]) -> Vec<String> {
        keys.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn templates_are_validated_in_legacy_order() {
        assert_eq!(ClaimTemplate::validate(&[]).unwrap_err(), "Expected a string array of claim keys, got an empty array");
        assert_eq!(ClaimTemplate::validate(&v(&["repo", "REPO"])).unwrap_err(), "The template has one or more duplicate claim keys");
        assert_eq!(ClaimTemplate::validate(&v(&["repo", "sub"])).unwrap_err(), "The template has one or more unsupported claim keys.");
        let long: Vec<String> = (0..80).map(|i| format!("key{i}")).collect();
        assert_eq!(
            ClaimTemplate::validate(&long).unwrap_err(),
            "The template is too large, the maximum size is 512 characters"
        );
        assert_eq!(ClaimTemplate::validate(&v(&[" repo ", "context"])).unwrap().keys(), ["repo", "context"]);
        // `["a","b\""]`
        assert_eq!(ClaimTemplate::json_len(&v(&["a", "b\""])), 11);
    }

    #[test]
    fn a_repository_falls_back_to_the_organization_template() {
        let org = OrgActionsConfig { oidc_sub_template: Some(v(&["repo"])), ..Default::default() };
        let never = RepoOidcConfig::default();
        assert_eq!(RepoSubjectClaim::resolve(&never, Some(&org)), RepoSubjectClaim { use_default: true, include_claim_keys: vec![] });
        let opted_out = RepoSubjectClaim::configure(false, None).unwrap();
        assert_eq!(RepoSubjectClaim::resolve(&opted_out, Some(&org)).include_claim_keys, ["repo"]);
        let own = RepoSubjectClaim::configure(false, Some(&v(&["context"]))).unwrap();
        assert_eq!(RepoSubjectClaim::resolve(&own, Some(&org)).include_claim_keys, ["context"]);
        let default = RepoSubjectClaim::configure(true, Some(&v(&["nope"]))).unwrap();
        assert_eq!(default, RepoOidcConfig { use_default: Some(true), include_claim_keys: vec![] });
    }
}
