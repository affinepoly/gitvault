//! The `Hook` model.
//!
//! Legacy: `packages/webhooks/app/models/hook.rb`, `hook_config_attribute.rb`
//! and `hook_event_subscription.rb`. Persistence is not part of this unit; the
//! model and its validation are pure and take the sibling hooks as input.

use std::collections::BTreeMap;

use crate::events::{self, TargetKind, WILDCARD_EVENT};
use crate::url_rules::{self, UrlPolicy};

/// `VALID_CONFIG_ATTRIBUTE_NAMES` (`hook.rb:22`).
pub const VALID_CONFIG_ATTRIBUTE_NAMES: [&str; 5] = ["content_type", "url", "secret", "insecure_ssl", "address"];

/// `HookConfigAttribute` value cap (`hook_config_attribute.rb:7`).
pub const CONFIG_VALUE_MAX_LEN: usize = 1024;

/// `GitVault.hook_limit` (`lib/github/config.rb:6408`): 20, or 250 on enterprise.
pub const DEFAULT_HOOK_LIMIT: usize = 20;
pub const ENTERPRISE_HOOK_LIMIT: usize = 250;
/// `Webhooks::Domain::INCREASED_HOOK_LIMIT` (`webhooks/domain.rb:7`), behind the
/// `increased_webhook_limit` feature flag on the repository or its owner.
pub const INCREASED_HOOK_LIMIT: usize = 30;

/// Where a hook is installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HookTarget {
    pub kind: TargetKind,
    pub id: u64,
}

impl HookTarget {
    /// `Hook#hookshot_parent_id` (`hook.rb:379`), e.g. `repository-42`.
    pub fn parent_id(&self) -> String {
        format!("{}-{}", self.kind.parent_prefix(), self.id)
    }
}

/// `VALID_NAMES` (`hook.rb:24`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HookName {
    Web,
    Email,
    Cli,
}

impl HookName {
    /// `Hook#name=` strips whitespace and dashes (`hook.rb:355`).
    pub fn parse(raw: &str) -> Option<Self> {
        let short: String = raw.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
        match short.as_str() {
            "web" => Some(Self::Web),
            "email" => Some(Self::Email),
            "cli" => Some(Self::Cli),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Web => "web",
            Self::Email => "email",
            Self::Cli => "cli",
        }
    }
}

/// Payload encoding (`hook.rb:351`: defaults to `form`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentType {
    Json,
    Form,
}

/// A hook. `config` holds raw config attributes as legacy stores them
/// (string keys and values, blanks dropped, booleans as `"1"` / `"0"`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hook {
    /// `None` for a hook that is not saved yet.
    pub id: Option<u64>,
    pub target: HookTarget,
    /// Raw name as given; see [`HookName::parse`].
    pub name: String,
    pub active: bool,
    pub events: Vec<String>,
    pub config: BTreeMap<String, String>,
}

impl Hook {
    pub fn new_web(target: HookTarget, url: &str, events: &[&str]) -> Self {
        let mut config = BTreeMap::new();
        config.insert("url".to_string(), url.to_string());
        Self {
            id: None,
            target,
            name: "web".into(),
            active: true,
            events: events.iter().map(|e| e.to_string()).collect(),
            config,
        }
    }

    pub fn kind(&self) -> Option<HookName> {
        HookName::parse(&self.name)
    }
    pub fn is_webhook(&self) -> bool {
        self.kind() == Some(HookName::Web)
    }
    pub fn is_repo_hook(&self) -> bool {
        self.target.kind == TargetKind::Repository
    }
    pub fn is_integration_hook(&self) -> bool {
        self.target.kind == TargetKind::Integration
    }
    fn is_listing_hook(&self) -> bool {
        matches!(self.target.kind, TargetKind::MarketplaceListing | TargetKind::SponsorsListing)
    }

    /// Sets a config value the way `HookConfigAttribute::AssociationExtension`
    /// does (`hook_config_attribute.rb:76-116`): blank values remove the key.
    pub fn set_config(&mut self, key: &str, value: &str) {
        if value.trim().is_empty() {
            self.config.remove(key);
        } else {
            self.config.insert(key.to_string(), value.to_string());
        }
    }
    pub fn set_config_bool(&mut self, key: &str, value: bool) {
        self.set_config(key, if value { "1" } else { "0" });
    }

    pub fn url(&self) -> Option<&str> {
        self.config.get("url").map(String::as_str)
    }
    pub fn secret(&self) -> Option<&str> {
        self.config.get("secret").map(String::as_str)
    }
    /// `Hook#insecure_ssl` (`hook.rb:347`): defaults to `"0"`.
    pub fn insecure_ssl(&self) -> bool {
        self.config.get("insecure_ssl").is_some_and(|v| v != "0")
    }
    /// `Hook#content_type` (`hook.rb:351`): `json`, else `form`.
    pub fn content_type(&self) -> ContentType {
        match self.config.get("content_type").map(String::as_str) {
            Some("json") => ContentType::Json,
            _ => ContentType::Form,
        }
    }

    /// `Hook#normalize_events` (`hook.rb:507`): drop unknown events, collapse to
    /// `["*"]` when the wildcard is present, deduplicate keeping order.
    pub fn normalize_events(&mut self) {
        let mut out: Vec<String> = Vec::new();
        for e in &self.events {
            if events::valid_event_type(e) && !out.contains(e) {
                out.push(e.clone());
            }
        }
        if out.iter().any(|e| e == WILDCARD_EVENT) {
            out = vec![WILDCARD_EVENT.to_string()];
        }
        self.events = out;
    }

    /// `Hook#check_events` (`hook.rb:488`, `before_validation`): normalize, and
    /// deactivate an eventless hook unless it belongs to an app.
    pub fn check_events(&mut self) {
        self.normalize_events();
        if !self.is_integration_hook() && self.events.is_empty() {
            self.active = false;
        }
    }

    /// `Hook#fires_for_event?` (`hook.rb:670`).
    pub fn fires_for_event(&self, event_type: &str) -> bool {
        let Some(spec) = events::for_event_type(event_type) else { return false };
        if !spec.supports_target(self.target.kind) {
            return false;
        }
        if self.events.iter().any(|e| e == WILDCARD_EVENT) {
            // Feature-flagged events need an explicit subscription. Flagged
            // actions (`flagged_actions`) are not modelled.
            !spec.feature_flagged
        } else {
            spec.auto_subscribed || self.events.iter().any(|e| e == event_type)
        }
    }

    /// `Hook#call?` (`hook.rb:388`).
    pub fn call(&self, event_type: &str) -> bool {
        self.active && self.fires_for_event(event_type)
    }

    /// Whether this hook is in the sibling set legacy compares against: for
    /// repositories only `web` and `cli` hooks (`Hook.hooks_for_target`,
    /// `hook.rb:72`); for other targets all of the target's hooks.
    fn counts_as_sibling_of(&self, other: &Hook) -> bool {
        self.target == other.target
            && (self.id.is_none() || self.id != other.id)
            && (!other.is_repo_hook() || matches!(self.kind(), Some(HookName::Web | HookName::Cli)))
    }
}

/// A validation error. `field` is `"base"`, `"url"` or `"name"`; `message` is
/// the legacy text. Rails' full message for `url` errors is `"Url " + message`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookError {
    pub field: &'static str,
    pub message: String,
}

impl HookError {
    fn base(m: impl Into<String>) -> Self {
        Self { field: "base", message: m.into() }
    }
}

/// What changed on an update; legacy reads this from ActiveModel dirty tracking.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub is_new: bool,
    pub active_changed: bool,
    pub events_changed: bool,
    /// The update only flips `active` from true to false
    /// (`hook_is_being_disabled?`, `hook.rb:787`): most validations are skipped.
    pub only_disabling: bool,
    /// Number of changed attributes, for `when_disabling_and_changing_values`.
    pub changed_attribute_count: usize,
    /// Config keys that existed before this update; unknown ones are stripped
    /// silently (`strip_invalid_existing_config_attributes`, `hook.rb:943`).
    pub previous_config_keys: &'static [&'static str],
}

/// Inputs legacy pulls from the database and global config.
#[derive(Clone, Copy, Debug)]
pub struct ValidationContext<'a> {
    /// All hooks on the same target (the hook itself is ignored by id).
    pub siblings: &'a [Hook],
    pub hook_limit: usize,
    pub url_policy: UrlPolicy,
    pub changes: Changes,
}

/// `Hook#hook_limit` (`hook.rb:534`).
///
/// - repository hooks: 30 with the `increased_webhook_limit` flag, else the default;
/// - other targets: the target's own `hook_limit` if it has one, else the default;
/// - default: 20, or 250 on enterprise.
pub fn hook_limit(target: TargetKind, increased_flag: bool, target_override: Option<usize>, enterprise: bool) -> usize {
    let specific = if target == TargetKind::Repository {
        increased_flag.then_some(INCREASED_HOOK_LIMIT)
    } else {
        target_override
    };
    specific.unwrap_or(if enterprise { ENTERPRISE_HOOK_LIMIT } else { DEFAULT_HOOK_LIMIT })
}

/// Runs `check_events` and the validations of `hook.rb:84-96` in order.
/// Mutates the hook as legacy's `before_validation` callbacks do (event
/// normalization, URL whitespace stripping, stripping of pre-existing unknown
/// config keys). Returns the errors; empty means valid.
pub fn validate(hook: &mut Hook, ctx: &ValidationContext<'_>) -> Vec<HookError> {
    let ch = ctx.changes;
    if !ch.is_new && hook.is_webhook() {
        hook.config
            .retain(|k, _| VALID_CONFIG_ATTRIBUTE_NAMES.contains(&k.as_str()) || !ch.previous_config_keys.contains(&k.as_str()));
    }
    hook.check_events();

    let mut errors = Vec::new();
    if !ch.only_disabling {
        if hook.name.trim().is_empty() {
            errors.push(HookError { field: "name", message: "can't be blank".into() });
        }
        if hook.kind().is_none() {
            errors.push(HookError::base("Name can only be set to 'web' or 'email'."));
        }
        hook_within_limit(hook, ctx, &mut errors);
        if hook.active && hook_is_duplicate(hook, ctx.siblings) {
            let on = if hook.is_repo_hook() { "repository" } else { "organization" };
            errors.push(HookError::base(format!("Hook already exists on this {on}")));
        }
        if hook.kind() == Some(HookName::Email) && !hook.is_repo_hook() {
            errors.push(HookError::base("Email hooks are only supported on repositories."));
        }
        if hook.is_webhook() {
            if let Some(url) = hook.url().map(|u| u.trim().to_string()) {
                hook.config.insert("url".into(), url);
            }
            let policy = UrlPolicy { listing_hook: hook.is_listing_hook(), ..ctx.url_policy };
            let insecure = hook.config.get("insecure_ssl").cloned();
            for e in url_rules::validate_url(hook.url(), insecure.as_deref(), policy) {
                errors.push(HookError { field: e.field, message: e.message });
            }
        }
        let allowed = events::allowed_event_types(hook.target.kind);
        let invalid: Vec<&str> =
            hook.events.iter().map(String::as_str).filter(|e| !allowed.contains(e)).collect();
        if !invalid.is_empty() {
            errors.push(HookError::base(format!(
                "These events are not allowed for this hook: {}",
                invalid.join(", ")
            )));
        }
        email_address_is_valid(hook, &mut errors);
        if ch.changed_attribute_count > 1 && ch.active_changed && !hook.active && !errors.is_empty() {
            errors.push(HookError::base(
                "To mark this hook as inactive only send the active field or fix the invalid fields",
            ));
        }
    }
    if hook.is_webhook() {
        for key in hook.config.keys() {
            if !VALID_CONFIG_ATTRIBUTE_NAMES.contains(&key.as_str()) {
                errors.push(HookError::base(format!("Invalid config attribute: {key}")));
            }
        }
    }
    for value in hook.config.values() {
        if value.chars().count() > CONFIG_VALUE_MAX_LEN {
            errors.push(HookError::base(format!(
                "Config attribute records value is too long (maximum is {CONFIG_VALUE_MAX_LEN} characters)"
            )));
        }
    }
    errors
}

/// `hook_within_limit` (`hook.rb:524`), re-checked only for active hooks that
/// are new, toggled, or changed events (`revalidate_hook_limit?`, `hook.rb:514`).
/// Sibling counts include inactive hooks, as legacy's `sibling_hooks` does.
fn hook_within_limit(hook: &Hook, ctx: &ValidationContext<'_>, errors: &mut Vec<HookError>) {
    let ch = ctx.changes;
    if !hook.active || !(ch.is_new || ch.active_changed || ch.events_changed) {
        return;
    }
    for e in &hook.events {
        let count = ctx
            .siblings
            .iter()
            .filter(|s| s.counts_as_sibling_of(hook) && s.events.contains(e))
            .count();
        if count >= ctx.hook_limit {
            errors.push(HookError::base(format!(
                "The {e:?} event cannot have more than {} hooks",
                ctx.hook_limit
            )));
        }
    }
}

/// `hook_is_unique` (`hook.rb:807`) via `similar_to?` (`hook.rb:468`): same
/// target, same name, same config, and at least one shared event.
fn hook_is_duplicate(hook: &Hook, siblings: &[Hook]) -> bool {
    siblings.iter().any(|s| {
        s.counts_as_sibling_of(hook)
            && s.name == hook.name
            && s.config == hook.config
            && s.events.iter().any(|e| hook.events.contains(e))
    })
}

/// `email_address_is_valid` (`hook.rb:921`) with `User::EMAIL_REGEX`
/// (`packages/users/app/models/user.rb:95`).
fn email_address_is_valid(hook: &Hook, errors: &mut Vec<HookError>) {
    if hook.kind() != Some(HookName::Email) {
        return;
    }
    let Some(address) = hook.config.get("address").filter(|a| !a.trim().is_empty()) else {
        errors.push(HookError::base("Address is required"));
        return;
    };
    let emails: Vec<&str> = address.split_whitespace().collect();
    if emails.len() > 2 {
        errors.push(HookError::base("You may only add a maximum of two email addresses."));
        return;
    }
    if !emails.iter().all(|e| user_email_regex(e)) {
        errors.push(HookError::base("Address must be up to 2 valid email addresses separated by whitespace."));
    }
}

/// `/\A[^@\s.\0][^@\s\0]*@\[?[a-z0-9.-]+\]?\z/i`.
fn user_email_regex(s: &str) -> bool {
    let Some((local, domain)) = s.split_once('@') else { return false };
    let bad = |c: char| c == '@' || c.is_whitespace() || c == '\0';
    let mut lc = local.chars();
    let Some(first) = lc.next() else { return false };
    if bad(first) || first == '.' || lc.any(bad) {
        return false;
    }
    let d = domain.strip_prefix('[').unwrap_or(domain);
    let d = d.strip_suffix(']').unwrap_or(d);
    !d.is_empty() && d.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

/// Rails `Array#to_sentence`.
pub fn to_sentence(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [a] => a.to_string(),
        [a, b] => format!("{a} and {b}"),
        [init @ .., last] => format!("{}, and {last}", init.join(", ")),
    }
}

/// `valid_event_names` (`hook.rb:168`, `before_save`) for web hooks. Runs after
/// normalization in legacy, so it only fires for events added after validation.
pub fn check_event_names(hook: &Hook) -> Result<(), HookError> {
    if !hook.is_webhook() {
        return Ok(());
    }
    let invalid: Vec<&str> =
        hook.events.iter().map(String::as_str).filter(|e| !events::valid_event_type(e)).collect();
    match invalid.len() {
        0 => Ok(()),
        1 => Err(HookError::base(format!("{} is not a valid event name", invalid[0]))),
        _ => Err(HookError::base(format!("{} are not valid event names", to_sentence(&invalid)))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPO: HookTarget = HookTarget { kind: TargetKind::Repository, id: 7 };

    fn ctx(siblings: &[Hook], limit: usize) -> ValidationContext<'_> {
        ValidationContext {
            siblings,
            hook_limit: limit,
            url_policy: UrlPolicy::default(),
            changes: Changes { is_new: true, ..Changes::default() },
        }
    }

    fn saved(id: u64, url: &str, events: &[&str]) -> Hook {
        Hook { id: Some(id), ..Hook::new_web(REPO, url, events) }
    }

    #[test]
    fn normalizes_events_and_wildcard() {
        let mut h = Hook::new_web(REPO, "https://e.com", &["push", "bogus", "push", "*", "create"]);
        h.normalize_events();
        assert_eq!(h.events, ["*"]);
        let mut h = Hook::new_web(REPO, "https://e.com", &["push", "bogus", "push"]);
        h.check_events();
        assert_eq!(h.events, ["push"]);
        let mut h = Hook::new_web(REPO, "https://e.com", &["bogus"]);
        h.check_events();
        assert!(h.events.is_empty());
        assert!(!h.active);
        let mut app = Hook::new_web(HookTarget { kind: TargetKind::Integration, id: 1 }, "https://e.com", &[]);
        app.check_events();
        assert!(app.active);
    }

    #[test]
    fn normalize_keeps_issue_events() {
        let mut h = Hook::new_web(REPO, "https://e.com", &["push", "issues", "issue_comment", "label", "milestone"]);
        h.normalize_events();
        assert_eq!(h.events, ["push", "issues", "issue_comment", "label", "milestone"]);
    }

    #[test]
    fn fires_for_event_rules() {
        let star = Hook::new_web(REPO, "https://e.com", &["*"]);
        assert!(star.fires_for_event("push"));
        assert!(!star.fires_for_event("reaction"), "flagged events need explicit subscription");
        assert!(!star.fires_for_event("installation"), "not supported on repositories");
        let push = Hook::new_web(REPO, "https://e.com", &["push"]);
        assert!(push.fires_for_event("push"));
        assert!(!push.fires_for_event("create"));
        assert!(push.fires_for_event("ping"), "ping is auto-subscribed");
        let mut off = push.clone();
        off.active = false;
        assert!(!off.call("push"));
    }

    #[test]
    fn valid_new_hook() {
        let mut h = Hook::new_web(REPO, " https://example.com/h ", &["push"]);
        assert_eq!(validate(&mut h, &ctx(&[], 20)), []);
        assert_eq!(h.url(), Some("https://example.com/h"));
    }

    #[test]
    fn hook_limit_per_event() {
        let siblings: Vec<Hook> = (1..=2).map(|i| saved(i, &format!("https://e{i}.com"), &["push"])).collect();
        let mut h = Hook::new_web(REPO, "https://new.com", &["push", "create"]);
        let errs = validate(&mut h, &ctx(&siblings, 2));
        assert_eq!(errs, [HookError::base("The \"push\" event cannot have more than 2 hooks")]);
        assert!(validate(&mut h.clone(), &ctx(&siblings, 3)).is_empty());
        assert_eq!(hook_limit(TargetKind::Repository, true, None, false), 30);
        assert_eq!(hook_limit(TargetKind::Repository, false, Some(5), false), 20);
        assert_eq!(hook_limit(TargetKind::Organization, false, Some(5), false), 5);
        assert_eq!(hook_limit(TargetKind::Organization, false, None, true), 250);
    }

    #[test]
    fn duplicate_hook() {
        let siblings = [saved(1, "https://e.com", &["push", "create"])];
        let mut h = Hook::new_web(REPO, "https://e.com", &["create"]);
        assert_eq!(validate(&mut h, &ctx(&siblings, 20)), [HookError::base("Hook already exists on this repository")]);
        let mut other = Hook::new_web(REPO, "https://e.com", &["delete"]);
        assert!(validate(&mut other, &ctx(&siblings, 20)).is_empty());
    }

    #[test]
    fn name_events_config_messages() {
        let mut h = Hook::new_web(REPO, "https://e.com", &["push", "installation"]);
        h.name = "jenkins".into();
        h.config.insert("foo".into(), "bar".into());
        let errs: Vec<String> = validate(&mut h, &ctx(&[], 20)).into_iter().map(|e| e.message).collect();
        assert_eq!(
            errs,
            [
                "Name can only be set to 'web' or 'email'.",
                "These events are not allowed for this hook: installation",
            ]
        );
        let mut w = Hook::new_web(REPO, "https://e.com", &["push"]);
        w.config.insert("foo".into(), "bar".into());
        assert_eq!(validate(&mut w, &ctx(&[], 20)), [HookError::base("Invalid config attribute: foo")]);
    }

    #[test]
    fn existing_unknown_config_keys_are_stripped_on_update() {
        let mut w = saved(3, "https://e.com", &["push"]);
        w.config.insert("old".into(), "x".into());
        let c = ValidationContext {
            changes: Changes { previous_config_keys: &["url", "old"], ..Changes::default() },
            ..ctx(&[], 20)
        };
        assert!(validate(&mut w, &c).is_empty());
        assert!(!w.config.contains_key("old"));
    }

    #[test]
    fn email_hooks() {
        let mut e = Hook { name: "email".into(), config: BTreeMap::new(), ..Hook::new_web(REPO, "", &["push"]) };
        assert_eq!(validate(&mut e, &ctx(&[], 20)), [HookError::base("Address is required")]);
        e.set_config("address", "a@b.com c@d.com e@f.com");
        assert_eq!(
            validate(&mut e, &ctx(&[], 20)),
            [HookError::base("You may only add a maximum of two email addresses.")]
        );
        e.set_config("address", "a@b.com nope");
        assert_eq!(
            validate(&mut e, &ctx(&[], 20)),
            [HookError::base("Address must be up to 2 valid email addresses separated by whitespace.")]
        );
        e.set_config("address", "a@b.com c@d.com");
        assert!(validate(&mut e, &ctx(&[], 20)).is_empty());
        e.target = HookTarget { kind: TargetKind::Organization, id: 1 };
        assert_eq!(
            validate(&mut e, &ctx(&[], 20)),
            [HookError::base("Email hooks are only supported on repositories.")]
        );
    }

    #[test]
    fn disabling_skips_validations() {
        let mut h = saved(1, "http://localhost/", &["push"]);
        h.active = false;
        let c = ValidationContext {
            changes: Changes { only_disabling: true, active_changed: true, changed_attribute_count: 1, ..Changes::default() },
            ..ctx(&[], 20)
        };
        assert!(validate(&mut h, &c).is_empty());
        let c = ValidationContext {
            changes: Changes { active_changed: true, changed_attribute_count: 2, ..Changes::default() },
            ..ctx(&[], 20)
        };
        let errs = validate(&mut h, &c);
        assert_eq!(
            errs.last().unwrap().message,
            "To mark this hook as inactive only send the active field or fix the invalid fields"
        );
    }

    #[test]
    fn event_name_sentences() {
        let mut h = Hook::new_web(REPO, "https://e.com", &["a", "b", "c"]);
        assert_eq!(check_event_names(&h).unwrap_err().message, "a, b, and c are not valid event names");
        h.events = vec!["a".into()];
        assert_eq!(check_event_names(&h).unwrap_err().message, "a is not a valid event name");
        assert_eq!(HookName::parse(" w-eb "), Some(HookName::Web));
        assert_eq!(REPO.parent_id(), "repository-7");
    }
}
