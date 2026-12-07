//! Response bodies (`environments_dependency.rb`), in legacy key order.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde::Serialize;
use serde_json::value::RawValue;

use gitvault_api::shared::node_id::repo_scoped_node_id;
use gitvault_api::shared::time::xmlschema;
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RepoInfo;
use gitvault_environments::{BranchPolicy, Environment, Gate, Rule};

use crate::{EnvironmentsBackend, RuleApp};

/// `{type, reviewer}` (`gate_reviewer_hash`).
#[derive(Serialize)]
pub struct ReviewerBody {
    #[serde(rename = "type")]
    kind: &'static str,
    reviewer: Box<RawValue>,
}

/// `gate_hash`: `wait_timer` for wait timers, `prevent_self_review` and
/// `reviewers` for required reviewers, nothing more for branch policies.
#[derive(Serialize)]
pub struct GateBody {
    id: u64,
    node_id: String,
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    wait_timer: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    prevent_self_review: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reviewers: Option<Vec<ReviewerBody>>,
}

/// `deployment_branch_policy`.
#[derive(Serialize)]
pub struct BranchPolicySetting {
    protected_branches: bool,
    custom_branch_policies: bool,
}

/// `environment_hash_with_built_in_gates`.
#[derive(Serialize)]
pub struct EnvironmentBody {
    id: u64,
    node_id: String,
    name: String,
    url: String,
    html_url: String,
    created_at: String,
    updated_at: String,
    can_admins_bypass: bool,
    protection_rules: Vec<GateBody>,
    deployment_branch_policy: Option<BranchPolicySetting>,
}

/// `deployment_branch_policy_hash`.
#[derive(Serialize, Clone)]
pub struct PolicyBody {
    id: u64,
    node_id: String,
    name: String,
    #[serde(rename = "type")]
    kind: &'static str,
}

/// `custom_deployment_rule_integration_hash`: `{}` for a deleted app.
#[derive(Serialize, Clone)]
#[serde(untagged)]
pub enum AppBody {
    App { id: u64, node_id: String, slug: String, integration_url: String },
    Gone {},
}

/// `custom_rule_hash`.
#[derive(Serialize)]
pub struct RuleBody {
    id: u64,
    node_id: String,
    app: AppBody,
    enabled: bool,
}

/// The serializers.
pub struct Serial;

impl Serial {
    /// `environment_hash_with_built_in_gates` (custom gates left out).
    ///
    /// # Parameters:
    /// - `b`: the backend (URLs, reviewer bodies).
    /// - `repo`: the environment's repository.
    /// - `env`: the environment.
    ///
    /// # Returns
    /// The body.
    pub fn environment<B: EnvironmentsBackend>(b: &B, repo: &RepoInfo, env: &Environment) -> EnvironmentBody {
        let cfg = b.config();
        let nwo = format!("{}/{}", repo.owner_login, repo.name);
        let web = gitvault_api::shared::web_base_from_api(&cfg.api_base);
        EnvironmentBody {
            id: env.id,
            node_id: repo_scoped_node_id("EN", repo.id, env.id),
            name: env.name.clone(),
            url: format!("{}/repos/{nwo}/environments/{}", cfg.api_base, env.name),
            html_url: format!("{web}/{nwo}/deployments/activity_log?environments_filter={}", Self::form_encode(&env.name)),
            created_at: xmlschema(env.created_at),
            updated_at: xmlschema(env.updated_at),
            can_admins_bypass: env.can_admins_bypass(),
            protection_rules: env.built_in_gates().map(|g| Self::gate(b, repo.id, g)).collect(),
            deployment_branch_policy: env
                .branch_policy_protected()
                .map(|p| BranchPolicySetting { protected_branches: p, custom_branch_policies: !p }),
        }
    }

    fn gate<B: EnvironmentsBackend>(b: &B, repo: RepoId, g: &Gate) -> GateBody {
        let mut body = GateBody {
            id: g.id,
            node_id: repo_scoped_node_id("GA", repo, g.id),
            kind: g.rule.api_type(),
            wait_timer: None,
            prevent_self_review: None,
            reviewers: None,
        };
        match &g.rule {
            Rule::WaitTimer { minutes } => body.wait_timer = Some(*minutes),
            Rule::RequiredReviewers { reviewers, prevent_self_review } => {
                body.prevent_self_review = Some(*prevent_self_review);
                body.reviewers = Some(
                    reviewers
                        .iter()
                        .map(|r| ReviewerBody {
                            kind: r.kind.as_str(),
                            reviewer: b
                                .reviewer_json(*r)
                                .and_then(|s| RawValue::from_string(s).ok())
                                .unwrap_or_else(|| RawValue::from_string("null".into()).expect("valid JSON")),
                        })
                        .collect(),
                );
            }
            Rule::BranchPolicy { .. } | Rule::Custom { .. } => {}
        }
        body
    }

    /// `deployment_branch_policy_hash`. Policies have no GraphQL node, so
    /// the legacy (v1) global id.
    ///
    /// # Parameters:
    /// - `p`: the policy.
    ///
    /// # Returns
    /// The body.
    pub fn policy(p: &BranchPolicy) -> PolicyBody {
        PolicyBody {
            id: p.id,
            node_id: STANDARD.encode(format!("0{}:GateBranchPolicy{}", "GateBranchPolicy".len(), p.id)),
            name: p.name().to_owned(),
            kind: p.kind(),
        }
    }

    /// `custom_deployment_rule_integration_hash`.
    ///
    /// # Parameters:
    /// - `api_base`: the API URL.
    /// - `app`: the app, `None` when deleted.
    ///
    /// # Returns
    /// The body.
    pub fn app(api_base: &str, app: Option<&RuleApp>) -> AppBody {
        match app {
            Some(a) => AppBody::App {
                id: a.id,
                node_id: a.node_id.clone(),
                slug: a.slug.clone(),
                integration_url: format!("{api_base}/apps/{}", a.slug),
            },
            None => AppBody::Gone {},
        }
    }

    /// `custom_rule_hash`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `repo`: the repository.
    /// - `gate_id`: the custom gate.
    /// - `integration_id`: its app.
    ///
    /// # Returns
    /// The body.
    pub fn rule<B: EnvironmentsBackend>(b: &B, repo: RepoId, gate_id: u64, integration_id: u64) -> RuleBody {
        RuleBody {
            id: gate_id,
            node_id: repo_scoped_node_id("GA", repo, gate_id),
            app: Self::app(&b.config().api_base, b.rule_app(integration_id).as_ref()),
            enabled: true,
        }
    }

    /// `application/x-www-form-urlencoded` for a query value (Rails url
    /// helpers).
    fn form_encode(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        for byte in s.bytes() {
            match byte {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => out.push(byte as char),
                b' ' => out.push('+'),
                _ => out.push_str(&format!("%{byte:02X}")),
            }
        }
        out
    }
}
