//! Push protection: what happens to a push once the token scanning service
//! has reported secrets in it. Detection is external
//! ([`crate::ports::SecretDetector`]); this module owns the bypass reasons,
//! the bypasser list semantics, delegated bypass requests and their review.
//!
//! Legacy sources:
//! * Bypass reasons: packages/secret_scanning/app/public/secret_scanning/models/bypass_reason.rb:4-18
//!   and the UI spelling in packages/secret_scanning/app/public/secret_scanning/services/delegated_bypass_service.rb:440-452.
//! * Bypassers: packages/secret_scanning/app/public/secret_scanning/models/bypasser.rb,
//!   `is_valid_bypasser?`, `can_review_bypass_request?`, `bypasser_has_exempt_mode?`,
//!   `user_is_bypasser?` (delegated_bypass_service.rb:454-620).
//! * Direct skip: `PushProtectionService.can_skip_push_protection?`
//!   (packages/secret_scanning/app/public/secret_scanning/services/push_protection_service.rb:790-840).
//! * Requests: `create_secret_scanning_request!` and the pending/rejected
//!   lookup (packages/secret_scanning/app/models/secret_scanning/bypass_delegation.rb:62-128),
//!   `Exemptions::ExemptionRequest` statuses (packages/branch_protections/app/models/exemptions/exemption_request.rb:119-127).
//! * Review messages: `validate_request_message`
//!   (packages/secret_scanning/app/public/secret_scanning/services/bypass_requests_service.rb:42-50).

/// A secret reported by the detection service for one push.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DetectedSecret {
    pub token_type: String,
    /// The service's signature for the secret value (64 hex chars).
    pub token_signature: String,
    /// The resource identifier a bypass request refers to.
    pub resource_id: String,
    pub label: Option<String>,
    pub path: String,
    pub commit_oid: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BypassReason {
    FalsePositive,
    UsedInTests,
    WillFixLater,
}

impl BypassReason {
    pub const ALL: &'static [Self] = &[Self::FalsePositive, Self::UsedInTests, Self::WillFixLater];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::FalsePositive => "false_positive",
            Self::UsedInTests => "used_in_tests",
            Self::WillFixLater => "will_fix_later",
        }
    }
    /// `BypassReason.to_proto_enum` (bypass_reason.rb:25-37): case-insensitive.
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|r| r.as_str().eq_ignore_ascii_case(s))
    }
    /// `ui_reason_to_enum` (delegated_bypass_service.rb:441-452); unknown maps to `None`
    /// (`BYPASS_REASON_UNKNOWN`).
    pub fn parse_ui(s: &str) -> Option<Self> {
        match s {
            "false_positive" => Some(Self::FalsePositive),
            "tests" => Some(Self::UsedInTests),
            "fixed_later" => Some(Self::WillFixLater),
            _ => None,
        }
    }
}

/// Who a bypasser entry names (`BypasserType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BypasserType {
    Team,
    Role,
    OrgAdmin,
    EnterpriseOwner,
    Integration,
    BusinessTeam,
    EnterpriseRole,
}

/// `BypasserMode`: `Exempt` entries may push without a request but may *not*
/// review requests; `Review` entries review requests.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BypasserMode {
    Review,
    Exempt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Bypasser {
    pub id: u64,
    pub reviewer_type: BypasserType,
    pub reviewer_id: u64,
    pub mode: BypasserMode,
}

/// The default repository roles valid as bypassers (`is_valid_bypasser?`, :462-471).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BypasserRole {
    /// A preset role: only admin and maintain are allowed.
    Preset { admin_or_maintain: bool },
    /// A custom role and the organization that owns it.
    Custom { owner_org: u64 },
}

/// Facts for validating a new bypasser entry for an organization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BypasserTarget {
    /// The team exists in the org and is visible (`privacy: :closed`).
    Team { visible_in_org: bool },
    Role(Option<BypasserRole>),
    OrgAdmin,
    EnterpriseOwner,
    Integration { exists: bool },
    BusinessTeam { exists: bool },
    EnterpriseRole { exists: bool },
}

/// `is_valid_bypasser?` (delegated_bypass_service.rb:454-484). ORG_ADMIN and
/// ENTERPRISE_OWNER use the fixed id 1.
pub fn is_valid_bypasser(reviewer_id: u64, target: BypasserTarget, org_id: u64) -> bool {
    match target {
        BypasserTarget::Team { visible_in_org } => visible_in_org,
        BypasserTarget::Role(Some(BypasserRole::Preset { admin_or_maintain })) => admin_or_maintain,
        BypasserTarget::Role(Some(BypasserRole::Custom { owner_org })) => owner_org == org_id,
        BypasserTarget::Role(None) => false,
        BypasserTarget::OrgAdmin | BypasserTarget::EnterpriseOwner => reviewer_id == 1,
        BypasserTarget::Integration { exists } | BypasserTarget::BusinessTeam { exists } | BypasserTarget::EnterpriseRole { exists } => exists,
    }
}

/// The pushing or reviewing actor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BypassActor {
    /// Apps/bots (`can_have_granular_permissions?`).
    pub programmatic: bool,
    /// For a programmatic actor: the integration it is the bot of.
    pub integration_id: Option<u64>,
    /// `has_repo_delegated_bypass_fgp?` / `has_org_delegated_bypass_fgp?`
    /// (security manager role carries these, config/system_roles.yml:369-370).
    pub has_bypass_review_fgp: bool,
    /// For a programmatic actor: write access to the bypass requests resource.
    pub has_bypass_requests_fgr_write: bool,
}

/// `can_skip_push_protection?` (push_protection_service.rb:790-840): only
/// `Exempt` entries the actor matches. `matches` resolves non-integration
/// entries (team/role/org admin/... membership, `user_is_bypasser?`).
pub fn can_skip_push_protection(actor: &BypassActor, bypassers: &[Bypasser], matches: impl Fn(&Bypasser) -> bool) -> bool {
    let exempt = bypassers.iter().filter(|b| b.mode == BypasserMode::Exempt);
    if actor.programmatic {
        return exempt
            .filter(|b| b.reviewer_type == BypasserType::Integration)
            .any(|b| Some(b.reviewer_id) == actor.integration_id);
    }
    exempt.filter(|b| b.reviewer_type != BypasserType::Integration).any(matches)
}

/// `can_review_bypass_request?` (delegated_bypass_service.rb:488-540).
/// Returns the decision and the legacy reason string.
pub fn can_review_bypass_request(
    actor: &BypassActor,
    org_owned: bool,
    bypassers: &[Bypasser],
    matches: impl Fn(&Bypasser) -> bool,
) -> (bool, &'static str) {
    if !org_owned {
        return (false, "repository is not org-owned");
    }
    if actor.programmatic {
        if actor.has_bypass_requests_fgr_write {
            return (true, "user has review delegated bypass FGR write access");
        }
        let is_bot = bypassers
            .iter()
            .any(|b| b.reviewer_type == BypasserType::Integration && Some(b.reviewer_id) == actor.integration_id);
        return if is_bot {
            (true, "user is the bot for the integration")
        } else {
            (false, "user is not an integration bypass reviewer and has neither org nor repo review delegated bypass FGR write access")
        };
    }
    if actor.has_bypass_review_fgp {
        return (true, "user has delegated bypass FGP");
    }
    let reviewer = bypassers
        .iter()
        .filter(|b| b.reviewer_type != BypasserType::Integration && b.mode != BypasserMode::Exempt)
        .any(matches);
    if reviewer { (true, "user is a bypass reviewer") } else { (false, "user is not a bypass reviewer") }
}

/// `Exemptions::ExemptionRequest` statuses (exemption_request.rb:119-126).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RequestStatus {
    Deleted,
    Pending,
    Completed,
    Rejected,
    Cancelled,
    Approved,
}

/// Requests expire one week after creation (bypass_delegation.rb:94).
pub const REQUEST_TTL_SECS: u64 = 7 * 24 * 60 * 60;
/// `MSG_LIMIT` (bypass_requests_service.rb:42).
pub const REVIEW_MESSAGE_LIMIT: usize = 2048;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BypassRequest {
    pub id: u64,
    pub repo: u64,
    pub requester: u64,
    pub resource_id: String,
    pub reason: BypassReason,
    pub requester_comment: Option<String>,
    pub status: RequestStatus,
    pub created_at: u64,
    pub expires_at: u64,
}

impl BypassRequest {
    pub fn expired(&self, now: u64) -> bool {
        self.expires_at <= now
    }
}

/// Creating a request first cancels the requester's own not-expired pending or
/// rejected requests for the same resource (bypass_delegation.rb:68-72, 104-125).
/// Returns the ids to cancel.
pub fn requests_to_cancel(existing: &[BypassRequest], repo: u64, requester: u64, resource_id: &str, now: u64) -> Vec<u64> {
    existing
        .iter()
        .filter(|r| r.repo == repo && r.requester == requester && r.resource_id == resource_id && !r.expired(now))
        .filter(|r| matches!(r.status, RequestStatus::Pending | RequestStatus::Rejected))
        .map(|r| r.id)
        .collect()
}

/// `validate_request_message` (bypass_requests_service.rb:43-50).
pub fn validate_review_message(message: Option<&str>) -> Result<String, &'static str> {
    let m = message.unwrap_or("").trim();
    if m.is_empty() {
        return Err("Message is required");
    }
    if m.chars().count() > REVIEW_MESSAGE_LIMIT {
        return Err("Message exceeds 2048 character limit");
    }
    Ok(m.to_owned())
}

/// A review decision (`review_exemption_request!`, bypass_requests_service.rb:16-38).
pub fn review_status(status: &str) -> Result<RequestStatus, String> {
    match status {
        "approve" => Ok(RequestStatus::Approved),
        "reject" => Ok(RequestStatus::Rejected),
        other => Err(format!("Invalid status: {other}")),
    }
}

/// Inputs for one push.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PushContext {
    pub push_protection_enabled: bool,
    pub delegated_bypass_enabled: bool,
    pub actor_can_skip: bool,
    /// Resource ids with an approved, unexpired request from this actor.
    pub approved_resources: Vec<String>,
    /// Secrets the actor already allowed with a reason (`allow_secret`), by signature.
    pub allowed_signatures: Vec<String>,
}

/// What the push gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PushDecision {
    Allow,
    /// Blocked. With delegated bypass the actor must request a bypass for each
    /// secret; otherwise they may bypass directly by giving a [`BypassReason`].
    Block { secrets: Vec<DetectedSecret>, must_request: bool },
}

/// Combines the rules above. The token scanning service makes the final call
/// in legacy (it receives `delegated_bypass_enabled` and the approved requests
/// in the scan request, push_protection_service.rb:315-386); this models that
/// contract so the decision is testable without the service.
pub fn decide_push(secrets: Vec<DetectedSecret>, ctx: &PushContext) -> PushDecision {
    if !ctx.push_protection_enabled || ctx.actor_can_skip {
        return PushDecision::Allow;
    }
    let blocking: Vec<_> = secrets
        .into_iter()
        .filter(|s| !ctx.approved_resources.contains(&s.resource_id))
        .filter(|s| ctx.delegated_bypass_enabled || !ctx.allowed_signatures.contains(&s.token_signature))
        .collect();
    if blocking.is_empty() {
        PushDecision::Allow
    } else {
        PushDecision::Block { secrets: blocking, must_request: ctx.delegated_bypass_enabled }
    }
}
