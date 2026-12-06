//! Legacy enum values, discriminators and value formats, each with its
//! definition (paths relative to `/work/decoded`), plus the pure decoders.
//! Unknown integers are storage errors, never guesses.

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use gitvault_core::rulesets::{BypassMode, RulesetEnforcement, Target};
use gitvault_core::StorageError;

use crate::repos::bad_data;

/// `enum :target, { branch: 0, tag: 1, push: 2, repository: 3, actions: 4 }`
/// (packages/branch_protections/app/models/repository_ruleset.rb:33).
pub mod ruleset_target {
    pub const BRANCH: u8 = 0;
    pub const TAG: u8 = 1;
    pub const PUSH: u8 = 2;
    pub const REPOSITORY: u8 = 3;
    pub const ACTIONS: u8 = 4;
}

/// `enum :enforcement, { disabled: 0, enabled: 1, evaluate: 2 }`
/// (packages/branch_protections/app/models/repository_ruleset.rb:41).
pub mod enforcement {
    pub const DISABLED: u8 = 0;
    pub const ENABLED: u8 = 1;
    pub const EVALUATE: u8 = 2;
}

/// `enum :target, { ref_name: 0, repository_name: 1, repository_id: 2,
/// repository_property: 3, organization_name: 4, organization_id: 5,
/// organization_property: 6 }`
/// (packages/branch_protections/app/models/repository_rule_condition.rb:20).
pub mod condition_target {
    pub const REF_NAME: u8 = 0;
    pub const REPOSITORY_NAME: u8 = 1;
    pub const REPOSITORY_ID: u8 = 2;
    pub const REPOSITORY_PROPERTY: u8 = 3;
    pub const ORGANIZATION_NAME: u8 = 4;
    pub const ORGANIZATION_ID: u8 = 5;
    pub const ORGANIZATION_PROPERTY: u8 = 6;
}

/// `BYPASS_MODES = { any: 0, pull_request: 1, exempt: 2 }`
/// (packages/branch_protections/app/models/repository_ruleset_bypass_actor.rb:595-599).
pub mod bypass_mode {
    pub const ANY: u8 = 0;
    pub const PULL_REQUEST: u8 = 1;
    pub const EXEMPT: u8 = 2;
}

/// `repository_rulesets.source_type`: the polymorphic `source` stores the
/// base class, so organization rulesets are `"User"` (Organization < User;
/// see `ruleset.source_type == "User" # Organization`,
/// packages/branch_protections/app/models/rule_engine/conditions/repository_id_target.rb:63,
/// and packages/branch_protections/app/models/ruleset_definitions/ruleset_definition.rb:12,
/// which also accepts `"Organization"`).
pub mod source_type {
    pub const REPOSITORY: &str = "Repository";
    pub const USER: &str = "User";
    pub const ORGANIZATION: &str = "Organization";
    pub const BUSINESS: &str = "Business";
}

/// `repository_ruleset_bypass_actors.type` (STI) values
/// (`type_from_actor_type`, packages/branch_protections/app/models/repository_ruleset_bypass_actor.rb:34-58).
pub mod bypass_type {
    pub const USER: &str = "UserBypassActor";
    pub const REPOSITORY_ROLE: &str = "RepositoryRoleBypassActor";
    pub const ORGANIZATION_ADMIN: &str = "OrganizationAdminBypassActor";
    pub const TEAM: &str = "TeamBypassActor";
    pub const INTEGRATION: &str = "IntegrationBypassActor";
    pub const ENTERPRISE_TEAM: &str = "EnterpriseTeamBypassActor";
    pub const ENTERPRISE_OWNER: &str = "EnterpriseOwnerBypassActor";
    pub const DEPLOY_KEY: &str = "DeployKeyBypassActor";
    pub const REPOSITORY_MIGRATION: &str = "RepositoryMigrationBypassActor";
    pub const ENTERPRISE_ROLE: &str = "EnterpriseRoleBypassActor";
    pub const ORGANIZATION_ROLE: &str = "OrganizationRoleBypassActor";
}

/// `RepositoryRulesetBypassActor::ALLOWED_BASE_ROLES = %w(write maintain admin)`
/// (packages/branch_protections/app/models/repository_ruleset_bypass_actor.rb:11):
/// system roles (`roles.owner_id IS NULL`) a `RepositoryRoleBypassActor` may name
/// (packages/branch_protections/app/models/repository_role_bypass_actor.rb:46-47).
pub const ALLOWED_BASE_ROLES: [&str; 3] = ["write", "maintain", "admin"];

/// `RepositoryNetwork#set_initial_maintenance_status`: `"complete"`
/// (packages/repositories/app/models/repository_network.rb:142-144).
pub const NETWORK_INITIAL_MAINTENANCE_STATUS: &str = "complete";

/// Configuration keys (`configuration_entries.name`).
pub mod config_key {
    /// lib/configurable/members_can_create_repositories.rb:11
    pub const DISABLE_MEMBERS_CAN_CREATE_REPOSITORIES: &str = "disable_members_can_create_repositories";
    /// lib/configurable/members_can_delete_repositories.rb:10
    pub const DISABLE_MEMBERS_CAN_DELETE_REPOSITORIES: &str = "disable_members_can_delete_repositories";
    /// lib/configurable/default_new_repo_branch.rb:12
    pub const DEFAULT_NEW_REPO_BRANCH: &str = "default_new_repo_branch";
    /// lib/configurable/disable_repository_projects.rb:8
    pub const PROJECTS_DISABLE: &str = "projects.disable";
}

/// `Configuration::TRUE` (packages/substrate/app/models/configuration.rb:16);
/// `enabled?(name)` is `get(name) == TRUE` (:532-534).
pub const CONFIG_TRUE: &str = "true";

/// `MembersCanCreateRepositories::ALL_ALIASES = [ALL, "1", "true"]`
/// (lib/configurable/members_can_create_repositories.rb:13-16): values that
/// stop members creating any repository.
pub const MEMBERS_CREATE_ALL_ALIASES: [&str; 3] = ["all", "1", "true"];

/// `users.type` for organizations (STI).
pub const USERS_TYPE_ORGANIZATION: &str = "Organization";
pub const USERS_TYPE_USER: &str = "User";

/// Default for `owner_default_new_repo_branch` when nothing is configured
/// (lib/configurable/default_new_repo_branch.rb:90, used by `default_new_repo_branch` :96).
pub const FALLBACK_DEFAULT_BRANCH: &str = "main";

pub fn ruleset_target(v: u8) -> Result<Target, StorageError> {
    match v {
        ruleset_target::BRANCH => Ok(Target::Branch),
        ruleset_target::TAG => Ok(Target::Tag),
        ruleset_target::PUSH => Ok(Target::Push),
        // Not loaded by the ref provider (targets: %w(branch tag),
        // ref_ruleset_rule_provider.rb:20), so never seen here.
        other => Err(bad_data(format!("repository_rulesets.target: unsupported value {other}"))),
    }
}

pub fn ruleset_enforcement(v: u8) -> Result<RulesetEnforcement, StorageError> {
    match v {
        enforcement::DISABLED => Ok(RulesetEnforcement::Disabled),
        enforcement::ENABLED => Ok(RulesetEnforcement::Active),
        enforcement::EVALUATE => Ok(RulesetEnforcement::Evaluate),
        other => Err(bad_data(format!("repository_rulesets.enforcement: unknown value {other}"))),
    }
}

pub fn bypass_mode(v: u8) -> Result<BypassMode, StorageError> {
    match v {
        bypass_mode::ANY => Ok(BypassMode::Always),
        bypass_mode::PULL_REQUEST => Ok(BypassMode::PullRequest),
        bypass_mode::EXEMPT => Ok(BypassMode::Exempt),
        other => Err(bad_data(format!("repository_ruleset_bypass_actors.bypass_mode: unknown value {other}"))),
    }
}

/// `ActiveModel::Type::Boolean#cast` as used by `normalize_negate_param`
/// (packages/branch_protections/app/models/rule_engine/metadata_pattern_rule.rb:147-149):
/// `FALSE_VALUES` are false, `nil` and `""` are nil (falsy), anything else is true.
pub fn active_model_bool(v: Option<&serde_json::Value>) -> bool {
    use serde_json::Value;
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        Some(Value::String(s)) => !matches!(s.as_str(), "" | "0" | "f" | "F" | "false" | "FALSE" | "off" | "OFF"),
        Some(_) => true,
    }
}

/// Decodes a repository or organization global relay id to its database id.
///
/// Two formats exist (`Platform::Helpers::NodeIdentification.from_global_id`):
/// * legacy: base64 of `"<len>:<Type><id>"`, such as `MDEwOlJlcG9zaXRvcnkx`
///   (`010:Repository1`);
/// * current: `<prefix>_` + URL-safe base64 (no padding) of the MessagePack
///   array `[0, id]` (app/platform/objects/base/node.rb `async_global_id`;
///   prefixes `R` for Repository and `O` for Organization).
///
/// Returns `None` for anything else.
pub fn decode_global_id(id: &str, type_name: &str, prefix: &str) -> Option<u64> {
    if let Some(rest) = id.strip_prefix(prefix).and_then(|r| r.strip_prefix('_')) {
        let bytes = URL_SAFE_NO_PAD.decode(rest).ok()?;
        return decode_msgpack_template(&bytes);
    }
    let bytes = STANDARD.decode(id).ok()?;
    let s = std::str::from_utf8(&bytes).ok()?;
    let (len, rest) = s.split_once(':')?;
    let digits = rest.strip_prefix(type_name)?;
    if len.parse::<usize>().ok()? != type_name.len() || digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// `[0, id]` as MessagePack (fixarray of 2, template index 0, uint).
fn decode_msgpack_template(b: &[u8]) -> Option<u64> {
    let [0x92, 0x00, rest @ ..] = b else { return None };
    let (n, used) = match rest.first()? {
        v @ 0x00..=0x7f => (*v as u64, 1),
        0xcc => (*rest.get(1)? as u64, 2),
        0xcd => (u16::from_be_bytes(rest.get(1..3)?.try_into().ok()?) as u64, 3),
        0xce => (u32::from_be_bytes(rest.get(1..5)?.try_into().ok()?) as u64, 5),
        0xcf => (u64::from_be_bytes(rest.get(1..9)?.try_into().ok()?), 9),
        _ => return None,
    };
    (rest.len() == used).then_some(n)
}

/// Ruby `File.fnmatch?(pattern, name, File::FNM_PATHNAME | File::FNM_DOTMATCH)`
/// for a single path component (repository and organization names never
/// contain `/`), case-sensitive. Used by `RepositoryNameTarget` and
/// `OrganizationNameTarget` (packages/branch_protections/app/models/rule_engine/conditions/repository_name_target.rb,
/// organization_name_target.rb). `*` and `?` never match `/`; a leading dot
/// is matched by wildcards (DOTMATCH).
pub fn fnmatch_dotmatch(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let s: Vec<char> = name.chars().collect();
    fn class(p: &[char], mut i: usize, c: char) -> Option<(bool, usize)> {
        // p[i] == '['
        i += 1;
        let negate = matches!(p.get(i), Some('!') | Some('^'));
        if negate {
            i += 1;
        }
        let mut matched = false;
        let mut first = true;
        loop {
            let mut lo = *p.get(i)?;
            if lo == ']' && !first {
                return Some((matched != negate, i + 1));
            }
            first = false;
            if lo == '\\' {
                i += 1;
                lo = *p.get(i)?;
            }
            let mut hi = lo;
            if p.get(i + 1) == Some(&'-') && p.get(i + 2).is_some_and(|c| *c != ']') {
                hi = p[i + 2];
                if hi == '\\' {
                    hi = *p.get(i + 3)?;
                    i += 1;
                }
                i += 2;
            }
            if lo <= c && c <= hi {
                matched = true;
            }
            i += 1;
        }
    }
    fn go(p: &[char], s: &[char], pi: usize, si: usize) -> bool {
        if pi == p.len() {
            return si == s.len();
        }
        match p[pi] {
            '*' => {
                let mut i = si;
                loop {
                    if go(p, s, pi + 1, i) {
                        return true;
                    }
                    if i >= s.len() || s[i] == '/' {
                        return false;
                    }
                    i += 1;
                }
            }
            '?' => si < s.len() && s[si] != '/' && go(p, s, pi + 1, si + 1),
            '[' => {
                if si >= s.len() || s[si] == '/' {
                    return false;
                }
                match class(p, pi, s[si]) {
                    Some((m, next)) => m && go(p, s, next, si + 1),
                    None => false,
                }
            }
            '\\' if pi + 1 < p.len() => si < s.len() && s[si] == p[pi + 1] && go(p, s, pi + 2, si + 1),
            c => si < s.len() && s[si] == c && go(p, s, pi + 1, si + 1),
        }
    }
    go(&p, &s, 0, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn enums_map_and_reject_unknown() {
        assert_eq!(ruleset_target(0).unwrap(), Target::Branch);
        assert_eq!(ruleset_target(1).unwrap(), Target::Tag);
        assert_eq!(ruleset_target(2).unwrap(), Target::Push);
        assert!(ruleset_target(3).is_err());
        assert!(ruleset_target(9).is_err());
        assert_eq!(ruleset_enforcement(0).unwrap(), RulesetEnforcement::Disabled);
        assert_eq!(ruleset_enforcement(1).unwrap(), RulesetEnforcement::Active);
        assert_eq!(ruleset_enforcement(2).unwrap(), RulesetEnforcement::Evaluate);
        assert!(ruleset_enforcement(3).is_err());
        assert_eq!(bypass_mode(0).unwrap(), BypassMode::Always);
        assert_eq!(bypass_mode(1).unwrap(), BypassMode::PullRequest);
        assert_eq!(bypass_mode(2).unwrap(), BypassMode::Exempt);
        assert!(bypass_mode(3).is_err());
    }

    #[test]
    fn boolean_cast() {
        assert!(!active_model_bool(None));
        assert!(!active_model_bool(Some(&json!(null))));
        assert!(!active_model_bool(Some(&json!(false))));
        assert!(!active_model_bool(Some(&json!("false"))));
        assert!(!active_model_bool(Some(&json!("0"))));
        assert!(!active_model_bool(Some(&json!(""))));
        assert!(!active_model_bool(Some(&json!(0))));
        assert!(active_model_bool(Some(&json!(true))));
        assert!(active_model_bool(Some(&json!("true"))));
        assert!(active_model_bool(Some(&json!("yes"))));
        assert!(active_model_bool(Some(&json!(1))));
    }

    #[test]
    fn global_ids() {
        // base64("010:Repository1")
        assert_eq!(decode_global_id("MDEwOlJlcG9zaXRvcnkx", "Repository", "R"), Some(1));
        // base64("012:Organization42")
        let legacy_org = STANDARD.encode("012:Organization42");
        assert_eq!(decode_global_id(&legacy_org, "Organization", "O"), Some(42));
        assert_eq!(decode_global_id(&legacy_org, "Repository", "R"), None);
        let new = format!("R_{}", URL_SAFE_NO_PAD.encode([0x92, 0x00, 0xce, 0x00, 0x01, 0x00, 0x00]));
        assert_eq!(decode_global_id(&new, "Repository", "R"), Some(65536));
        let small = format!("R_{}", URL_SAFE_NO_PAD.encode([0x92, 0x00, 0x05]));
        assert_eq!(decode_global_id(&small, "Repository", "R"), Some(5));
        assert_eq!(decode_global_id(&small, "Organization", "O"), None);
        assert_eq!(decode_global_id("garbage!", "Repository", "R"), None);
        assert_eq!(decode_global_id("R_kgA", "Repository", "R"), None);
    }

    #[test]
    fn fnmatch_component() {
        assert!(fnmatch_dotmatch("*", "repo"));
        assert!(fnmatch_dotmatch("*", ".github"));
        assert!(fnmatch_dotmatch("re*", "repo"));
        assert!(!fnmatch_dotmatch("Re*", "repo"));
        assert!(fnmatch_dotmatch("r?po", "repo"));
        assert!(fnmatch_dotmatch("[a-r]epo", "repo"));
        assert!(!fnmatch_dotmatch("[!r]epo", "repo"));
        assert!(fnmatch_dotmatch("\\*", "*"));
        assert!(!fnmatch_dotmatch("a/*", "a"));
        assert!(!fnmatch_dotmatch("repo", "repo2"));
    }
}
