//! Response bodies in the legacy shapes and key order.

use gitvault_api::encode::legacy_encode;
use gitvault_api::shared::node_id::{msgpack_str, msgpack_uint, node_id};
use gitvault_api::shared::time::xmlschema;
use gitvault_api::ApiConfig;

use crate::model::ProtectionRecord;
use crate::ruleset::{RuleConfig, RulesetRecord, RulesetSource};
use crate::serial::{Json, Obj};
use crate::{AppSummary, ProtectionSettings, RuleEvaluation, RuleSuite, TeamSummary, UserSummary};

/// `simple_user_hash`.
pub fn user_hash(cfg: &ApiConfig, s: &ProtectionSettings, u: &UserSummary) -> Obj {
    let base = format!("{}{}", cfg.api_base, legacy_encode(&format!("/users/{}", u.login)));
    let prefix = match u.kind.as_str() {
        "Organization" => "O",
        "Bot" => "BOT",
        _ => "U",
    };
    Obj::default()
        .put("login", u.login.as_str())
        .put("id", u.id)
        .put("node_id", node_id(prefix, u.id))
        .put("avatar_url", format!("{}/u/{}?v=4", s.avatars_base, u.id))
        .put("gravatar_id", "")
        .put("url", base.clone())
        .put("html_url", format!("{}/{}", s.web_base, u.login))
        .put("followers_url", format!("{base}/followers"))
        .put("following_url", format!("{base}/following{{/other_user}}"))
        .put("gists_url", format!("{base}/gists{{/gist_id}}"))
        .put("starred_url", format!("{base}/starred{{/owner}}{{/repo}}"))
        .put("subscriptions_url", format!("{base}/subscriptions"))
        .put("organizations_url", format!("{base}/orgs"))
        .put("repos_url", format!("{base}/repos"))
        .put("events_url", format!("{base}/events{{/privacy}}"))
        .put("received_events_url", format!("{base}/received_events"))
        .put("type", u.kind.as_str())
        .put("user_view_type", "public")
        .put("site_admin", u.site_admin)
}

/// `team_simple_hash` (`teams_dependency.rb:15-62`).
fn team_simple(cfg: &ApiConfig, s: &ProtectionSettings, t: &TeamSummary) -> Obj {
    let path = format!("/organizations/{}/team/{}", t.organization_id, t.id);
    Obj::default()
        .put("name", t.name.as_str())
        .put("id", t.id)
        .put("node_id", t.node_id.as_str())
        .put("slug", t.slug.as_str())
        .put("description", t.description.clone())
        .put("privacy", t.privacy.as_str())
        .put("notification_setting", t.notification_setting.as_str())
        .put("url", format!("{}{path}", cfg.api_base))
        .put("html_url", format!("{}/orgs/{}/teams/{}", s.web_base, t.org_login, t.slug))
        .put("members_url", format!("{}{path}/members{{/member}}", cfg.api_base))
        .put("repositories_url", format!("{}{path}/repos", cfg.api_base))
        .put("type", "organization")
        .put("organization_id", t.organization_id)
        .put("permission", if t.permission.is_empty() { "pull" } else { t.permission.as_str() })
}

/// `team_hash` (`organizations_dependency.rb:205-232`).
pub fn team_hash(cfg: &ApiConfig, s: &ProtectionSettings, t: &TeamSummary) -> Obj {
    let parent: Json = match &t.parent {
        Some(p) => team_simple(cfg, s, p).into(),
        None => Json::V(serde_json::Value::Null),
    };
    team_simple(cfg, s, t).put("parent", parent)
}

/// `integration_hash` (`integrations_dependency.rb:143-180`).
pub fn app_hash(cfg: &ApiConfig, s: &ProtectionSettings, a: &AppSummary) -> Obj {
    let mut perms = Obj::default();
    for (k, v) in &a.permissions {
        perms.set(k, v.as_str());
    }
    Obj::default()
        .put("id", a.id)
        .put("client_id", a.client_id.as_str())
        .put("slug", a.slug.as_str())
        .put("node_id", a.node_id.as_str())
        .put("owner", user_hash(cfg, s, &a.owner))
        .put("name", a.name.as_str())
        .put("description", a.description.as_str())
        .put("external_url", a.external_url.as_str())
        .put("html_url", a.html_url.as_str())
        .put("created_at", xmlschema(a.created_at))
        .put("updated_at", xmlschema(a.updated_at))
        .put("permissions", perms)
        .put("events", a.events.clone())
}

/// Users, teams and apps of one actor set, looked up.
#[derive(Clone, Debug, Default)]
pub struct Resolved {
    pub users: Vec<UserSummary>,
    pub teams: Vec<TeamSummary>,
    pub apps: Vec<AppSummary>,
}

impl Resolved {
    fn users(&self, cfg: &ApiConfig, s: &ProtectionSettings) -> Json {
        Json::arr(self.users.iter().map(|u| user_hash(cfg, s, u)))
    }
    fn teams(&self, cfg: &ApiConfig, s: &ProtectionSettings) -> Json {
        Json::arr(self.teams.iter().map(|t| team_hash(cfg, s, t)))
    }
    fn apps(&self, cfg: &ApiConfig, s: &ProtectionSettings) -> Json {
        Json::arr(self.apps.iter().map(|a| app_hash(cfg, s, a)))
    }
}

/// Everything the protection serializers need besides the record.
pub struct ProtectionView<'a> {
    pub cfg: &'a ApiConfig,
    pub settings: &'a ProtectionSettings,
    /// `protected_branch_base_path` (`git_data_dependency.rb:643`), e.g.
    /// `/repos/octo/hello/branches/main/protection`.
    pub base: String,
    pub rec: &'a ProtectionRecord,
    pub in_org: bool,
    pub codeowners: bool,
    pub restrictions: Resolved,
    pub dismissal: Resolved,
    pub bypass: Resolved,
}

impl ProtectionView<'_> {
    fn url(&self, suffix: &str) -> String {
        format!("{}{}{suffix}", self.cfg.api_base, self.base)
    }

    /// `protected_branch_hash` (`git_data_dependency.rb:451-481`).
    pub fn protection(&self) -> Obj {
        let r = self.rec;
        let mut h = Obj::default().put("url", self.url(""));
        if r.required_status_checks_level.enabled() {
            h.set("required_status_checks", self.status_checks());
        }
        if self.in_org && r.authorized_actors_only {
            h.set("restrictions", self.restrictions());
        }
        if r.pull_request_reviews_level.enabled() {
            h.set("required_pull_request_reviews", self.reviews());
        }
        h.set("required_signatures", self.signatures());
        h.set("enforce_admins", self.enforce_admins());
        h.set("required_linear_history", enabled(r.linear_history_level.enabled()));
        h.set(
            "allow_force_pushes",
            enabled(!r.block_force_pushes_level.enabled() || !r.force_push_allowances.is_empty()),
        );
        h.set("allow_deletions", enabled(!r.block_deletions_level.enabled()));
        h.set("block_creations", enabled(r.create_protected));
        h.set("required_conversation_resolution", enabled(r.review_thread_resolution_level.enabled()));
        h.set("lock_branch", enabled(r.lock_branch_level.enabled()));
        h.set("allow_fork_syncing", enabled(r.lock_branch_level.enabled() && r.lock_allows_fetch_and_merge));
        h
    }

    /// `protected_branch_required_status_checks_hash` (`:483`).
    pub fn status_checks(&self) -> Obj {
        let r = self.rec;
        Obj::default()
            .put("url", self.url("/required_status_checks"))
            .put("strict", r.strict)
            .put("contexts", r.status_checks.iter().map(|c| c.context.clone()).collect::<Vec<_>>())
            .put("contexts_url", self.url("/required_status_checks/contexts"))
            .put(
                "checks",
                Json::arr(r.status_checks.iter().map(|c| Obj::default().put("context", c.context.as_str()).put("app_id", c.app_id))),
            )
    }

    /// `protected_branch_restrictions_hash` (`:497`).
    pub fn restrictions(&self) -> Obj {
        Obj::default()
            .put("url", self.url("/restrictions"))
            .put("users_url", self.url("/restrictions/users"))
            .put("teams_url", self.url("/restrictions/teams"))
            .put("apps_url", self.url("/restrictions/apps"))
            .put("users", self.restrictions.users(self.cfg, self.settings))
            .put("teams", self.restrictions.teams(self.cfg, self.settings))
            .put("apps", self.restrictions.apps(self.cfg, self.settings))
    }

    pub fn restriction_users(&self) -> Json {
        self.restrictions.users(self.cfg, self.settings)
    }
    pub fn restriction_teams(&self) -> Json {
        self.restrictions.teams(self.cfg, self.settings)
    }
    pub fn restriction_apps(&self) -> Json {
        self.restrictions.apps(self.cfg, self.settings)
    }

    /// `protected_branch_pull_request_reviews_hash` (`:543-566`).
    pub fn reviews(&self) -> Obj {
        let r = self.rec;
        let mut h = Obj::default()
            .put("url", self.url("/required_pull_request_reviews"))
            .put("dismiss_stale_reviews", r.dismiss_stale_reviews_on_push)
            .put("require_code_owner_reviews", self.codeowners && r.require_code_owner_review)
            .put("require_last_push_approval", r.require_last_push_approval)
            .put("required_approving_review_count", r.required_approving_review_count);
        if r.restricted_dismissed_reviews(self.in_org) {
            h.set(
                "dismissal_restrictions",
                Obj::default()
                    .put("url", self.url("/dismissal_restrictions"))
                    .put("users_url", self.url("/dismissal_restrictions/users"))
                    .put("teams_url", self.url("/dismissal_restrictions/teams"))
                    .put("users", self.dismissal.users(self.cfg, self.settings))
                    .put("teams", self.dismissal.teams(self.cfg, self.settings))
                    .put("apps", self.dismissal.apps(self.cfg, self.settings)),
            );
        }
        if !r.pull_request_allowances.is_empty() {
            h.set(
                "bypass_pull_request_allowances",
                Obj::default()
                    .put("users", self.bypass.users(self.cfg, self.settings))
                    .put("teams", self.bypass.teams(self.cfg, self.settings))
                    .put("apps", self.bypass.apps(self.cfg, self.settings)),
            );
        }
        h
    }

    /// `protected_branch_required_signatures_hash` (`:568`).
    pub fn signatures(&self) -> Obj {
        Obj::default().put("url", self.url("/required_signatures")).put("enabled", self.rec.signature_level.enabled())
    }

    /// `protected_branch_admin_enforced_hash` (`:617`).
    pub fn enforce_admins(&self) -> Obj {
        Obj::default().put("url", self.url("/enforce_admins")).put("enabled", self.rec.admin_enforced())
    }
}

fn enabled(b: bool) -> Obj {
    Obj::default().put("enabled", b)
}

// ------------------------------------------------------------------ rulesets

/// `RRS` node id: template `[0, source_type, source_id, id]`
/// (`app/platform/objects/repository_ruleset.rb:47`).
pub fn ruleset_node_id(source: RulesetSource, id: u64) -> String {
    let mut buf = vec![0x94, 0x00];
    msgpack_str(&mut buf, source.type_name().as_bytes());
    msgpack_uint(&mut buf, source.id());
    msgpack_uint(&mut buf, id);
    format!("RRS_{}", base64_url(&buf))
}

fn base64_url(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        let chars = chunk.len() + 1;
        for i in 0..chars {
            out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

/// Where the request came from, for URLs and display (`request_source`).
pub enum RequestSource<'a> {
    Repo { full_name: &'a str },
    Org { login: &'a str },
}

pub struct RulesetView<'a> {
    pub cfg: &'a ApiConfig,
    pub settings: &'a ProtectionSettings,
    pub request: RequestSource<'a>,
    pub source_name: String,
}

impl RulesetView<'_> {
    /// `ruleset_api_url` (`hash_builder.rb:157-162`).
    fn api_url(&self, id: u64) -> String {
        match self.request {
            RequestSource::Repo { full_name } => format!("{}/repos/{full_name}/rulesets/{id}", self.cfg.api_base),
            RequestSource::Org { login } => format!("{}/orgs/{login}/rulesets/{id}", self.cfg.api_base),
        }
    }

    /// `ruleset_html_url` (`hash_builder.rb:342-363`): the repository view
    /// for a repository request; the organization edit page for an
    /// organization request by someone who manages rulesets.
    fn html_url(&self, r: &RulesetRecord, can_manage_org: bool) -> Option<String> {
        match self.request {
            RequestSource::Repo { full_name } => Some(format!("{}/{full_name}/rules/{}", self.settings.web_base, r.id)),
            RequestSource::Org { login } if can_manage_org && matches!(r.source, RulesetSource::Organization(_)) => {
                Some(format!("{}/organizations/{login}/settings/rules/{}", self.settings.web_base, r.id))
            }
            RequestSource::Org { .. } => None,
        }
    }

    fn links(&self, r: &RulesetRecord, can_manage_org: bool) -> Obj {
        let mut l = Obj::default().put("self", Obj::default().put("href", self.api_url(r.id)));
        if let Some(h) = self.html_url(r, can_manage_org) {
            l.set("html", Obj::default().put("href", h));
        }
        l
    }

    /// `simple_repository_ruleset_hash` (`hash_builder.rb:78-101`).
    pub fn simple(&self, r: &RulesetRecord, can_manage_org: bool) -> Obj {
        Obj::default()
            .put("id", r.id)
            .put("name", r.name.as_str())
            .put("target", r.target.as_str())
            .put("source_type", r.source.type_name())
            .put("source", self.source_name.as_str())
            .put("enforcement", r.enforcement.display())
            .put("node_id", ruleset_node_id(r.source, r.id))
            .put("_links", self.links(r, can_manage_org))
            .put("created_at", xmlschema(r.created_at))
            .put("updated_at", xmlschema(r.updated_at))
    }

    /// `repository_ruleset_hash` (`hash_builder.rb:9-62`). `bypass` is the
    /// bypass actor list when the caller may edit the ruleset's source;
    /// `current_user_can_bypass` only for repository requests.
    pub fn full(&self, r: &RulesetRecord, show_bypass: bool, can_bypass: Option<&str>, can_manage_org: bool) -> Obj {
        let mut conditions = Obj::default();
        for c in &r.conditions {
            conditions.set(&c.target, c.parameters.clone());
        }
        let conditions: Json = if r.target == "push" && matches!(r.source, RulesetSource::Repository(_)) {
            Json::V(serde_json::Value::Null)
        } else {
            conditions.into()
        };
        let mut h = Obj::default()
            .put("id", r.id)
            .put("name", r.name.as_str())
            .put("target", r.target.as_str())
            .put("source_type", r.source.type_name())
            .put("source", self.source_name.as_str())
            .put("enforcement", r.enforcement.display())
            .put("conditions", conditions)
            .put("rules", Json::arr(r.rules.iter().map(rule_hash)))
            .put("node_id", ruleset_node_id(r.source, r.id))
            .put("created_at", xmlschema(r.created_at))
            .put("updated_at", xmlschema(r.updated_at));
        if show_bypass {
            h.set(
                "bypass_actors",
                Json::arr(r.bypass_actors.iter().map(|b| {
                    Obj::default()
                        .put("actor_id", b.actor_id)
                        .put("actor_type", b.actor_type.as_str())
                        .put("bypass_mode", b.bypass_mode.as_str())
                })),
            );
        }
        if let Some(c) = can_bypass {
            h.set("current_user_can_bypass", c);
        }
        h.set("_links", self.links(r, can_manage_org));
        h
    }
}

/// `repository_rule_hash` (`hash_builder.rb:64-70`): `parameters` only when
/// there are any.
pub fn rule_hash(rule: &RuleConfig) -> Obj {
    let h = Obj::default().put("type", rule.rule_type.as_str());
    match &rule.parameters {
        Json::O(o) if o.0.is_empty() => h,
        p => h.put("parameters", p.clone()),
    }
}

/// `repository_rule_with_ruleset_source_hash` (`hash_builder.rb:103-111`).
pub fn rule_with_source(rule: &RuleConfig, r: &RulesetRecord, source_name: &str) -> Obj {
    rule_hash(rule)
        .put("ruleset_source_type", r.source.type_name())
        .put("ruleset_source", source_name)
        .put("ruleset_id", r.id)
}

/// `simple_rule_suite_hash` (`hash_builder.rb:239-263`).
pub fn simple_suite(s: &RuleSuite) -> Obj {
    let mut h = Obj::default()
        .put("id", s.id)
        .put("actor_id", s.actor_id)
        .put("actor_name", s.actor_name.clone())
        .put("before_sha", s.before_sha.as_str())
        .put("after_sha", s.after_sha.as_str())
        .put("ref", s.ref_name.as_str())
        .put("repository_id", s.repository_id)
        .put("repository_name", s.repository_name.as_str())
        .put("pushed_at", xmlschema(s.pushed_at))
        .put("result", s.result.as_str());
    if let Some(e) = &s.evaluation_result {
        h.set("evaluation_result", e.as_str());
    }
    h
}

/// `rule_suite_hash` and `rule_run_hash` (`hash_builder.rb:265-325`).
pub fn suite(s: &RuleSuite) -> Obj {
    simple_suite(s).put("rule_evaluations", Json::arr(s.rule_evaluations.iter().map(evaluation)))
}

fn evaluation(e: &RuleEvaluation) -> Obj {
    let mut src = Obj::default().put("type", e.source_type.as_str());
    if e.source_type == "ruleset" {
        if let Some(id) = e.source_id {
            src.set("id", id);
        }
        if let Some(n) = &e.source_name {
            src.set("name", n.as_str());
        }
    }
    let mut h = Obj::default()
        .put("rule_source", src)
        .put("enforcement", e.enforcement.as_str())
        .put("result", e.result.as_str())
        .put("rule_type", e.rule_type.as_str());
    if let Some(d) = &e.details {
        h.set("details", d.as_str());
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitvault_core::ids::RepoId;

    #[test]
    fn ruleset_node_id_packs_source() {
        // [0, "Repository", 1, 2] -> 94 00 aa "Repository" 01 02
        let id = ruleset_node_id(RulesetSource::Repository(RepoId::new(1).unwrap()), 2);
        assert_eq!(id, "RRS_lACqUmVwb3NpdG9yeQEC");
    }
}
