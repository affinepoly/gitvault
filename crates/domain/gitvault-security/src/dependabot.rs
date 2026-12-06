//! Dependabot (dependency) alerts: `RepositoryVulnerabilityAlert`
//! (packages/security_products/app/models/repository_vulnerability_alert.rb)
//! and the REST validation in app/api/app/dependabot_alerts_helpers.rb:68-104
//! and app/api/repository_dependabot_alerts.rb:93-95.
//!
//! Which alerts exist (matching manifests against advisories) is the
//! dependency graph and advisory database's job; see [`crate::ports`].

use crate::error::{ApiError, SecurityError};
use crate::severity::{str_enum, AdvisorySeverity};

/// `STATE_CHANGE_COMMENT_MAX_LENGTH` (repository_vulnerability_alert.rb:21).
pub const STATE_CHANGE_COMMENT_MAX_LENGTH: usize = 280;

str_enum!(
    /// `enum :state` (repository_vulnerability_alert.rb:99). Discriminants in
    /// legacy: open 0, dismissed 1, fixed 2, auto_dismissed 3, withdrawn 10, archived 11.
    AlertState { Open => "open", Dismissed => "dismissed", Fixed => "fixed", AutoDismissed => "auto_dismissed", Withdrawn => "withdrawn", Archived => "archived" }
);

impl AlertState {
    /// `alert_state` (rb:811-813): only open is "open", everything else "closed".
    pub fn open_or_closed(self) -> &'static str {
        if self == Self::Open { "open" } else { "closed" }
    }
}

str_enum!(
    /// `DISMISS_REASONS` keys (rb:190-196).
    DismissReason { FixStarted => "fix_started", NoBandwidth => "no_bandwidth", TolerableRisk => "tolerable_risk", Inaccurate => "inaccurate", NotUsed => "not_used" }
);

impl DismissReason {
    /// The legacy description, also accepted as input (rb:924-934).
    pub fn label(self) -> &'static str {
        match self {
            Self::FixStarted => "A fix has already been started",
            Self::NoBandwidth => "No bandwidth to fix this",
            Self::TolerableRisk => "Risk is tolerable to this project",
            Self::Inaccurate => "This alert is inaccurate or incorrect",
            Self::NotUsed => "Vulnerable code is not actually used",
        }
    }

    /// Accepts the key or the full label (rb:924-934).
    pub fn parse_key_or_label(s: &str) -> Result<Self, SecurityError> {
        Self::parse(s)
            .or_else(|| Self::ALL.iter().copied().find(|r| r.label() == s))
            .ok_or_else(|| SecurityError::InvalidReason(s.to_owned()))
    }
}

str_enum!(
    /// `FIX_REASONS` (rb:202-206).
    FixReason { DependencyChanged => "dependency_changed", ManifestDeleted => "manifest_deleted", ManifestSuperseded => "manifest_superseded" }
);

impl FixReason {
    pub fn description(self) -> &'static str {
        match self {
            Self::DependencyChanged => "The dependency was changed or removed",
            Self::ManifestDeleted => "The manifest file was deleted",
            Self::ManifestSuperseded => "The manifest file was superseded by a corresponding lockfile",
        }
    }
}

str_enum!(
    /// Union of `AUTO_DISMISSED_REASONS` and `AUTO_REOPENED_REASONS` (rb:198-200).
    AutoReason {
        RuleCreated => "rule_created", PreviousRuleUpdated => "previous_rule_updated", RuleEnabled => "rule_enabled",
        AlertCreated => "alert_created", AlertUpdated => "alert_updated", PreviousRuleDeleted => "previous_rule_deleted",
        RuleUpdated => "rule_updated", PreviousRuleDisabled => "previous_rule_disabled", RuleDisabled => "rule_disabled"
    }
);

impl AutoReason {
    pub fn is_auto_dismiss_reason(self) -> bool {
        !matches!(self, Self::RuleDisabled)
    }
    pub fn is_auto_reopen_reason(self) -> bool {
        matches!(self, Self::PreviousRuleDeleted | Self::PreviousRuleDisabled | Self::RuleDisabled | Self::PreviousRuleUpdated | Self::AlertUpdated)
    }
}

/// Why the alert last changed state (`last_state_change_reason`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateChangeReason {
    Dismissed(DismissReason),
    Fixed(Option<FixReason>),
    Auto(AutoReason),
    ManuallyReopened,
    Reintroduced,
}

/// Auto-dismissal rule evaluation, supplied by the caller (the rule engine
/// lives outside this crate: `applied_auto_dismissal_rule`, `dependabot_rules_enabled?`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AutoRuleContext {
    pub rules_enabled: bool,
    /// The rule that currently matches the alert, if any.
    pub applied_rule: Option<u64>,
    /// Whether the rule that last auto-dismissed the alert still applies
    /// (`applied_auto_dismissal_rule(rule_id: last_state_change_rule_id)` present).
    pub last_rule_still_applies: bool,
}

/// The Rails-owned alert row (read model).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependabotAlert {
    pub number: u64,
    pub state: AlertState,
    pub severity: Option<AdvisorySeverity>,
    pub last_state_change_reason: Option<StateChangeReason>,
    pub last_state_change_rule_id: Option<u64>,
    pub last_state_change_actor: Option<u64>,
    pub comment: Option<String>,
    /// `state_auto_changeable` column; a manual reopen clears it (rb:969-981).
    pub state_auto_changeable: bool,
}

impl DependabotAlert {
    pub fn new(number: u64, severity: Option<AdvisorySeverity>) -> Self {
        Self {
            number,
            state: AlertState::Open,
            severity,
            last_state_change_reason: None,
            last_state_change_rule_id: None,
            last_state_change_actor: None,
            comment: None,
            state_auto_changeable: true,
        }
    }

    /// rb:955-957
    pub fn dismissable(&self) -> bool {
        self.state == AlertState::Open
    }
    /// rb:983-985
    pub fn reopenable(&self) -> bool {
        matches!(self.state, AlertState::Dismissed | AlertState::AutoDismissed)
    }
    /// rb:1032-1034
    pub fn fixable(&self) -> bool {
        matches!(self.state, AlertState::Open | AlertState::Dismissed | AlertState::AutoDismissed)
    }
    /// rb:1153-1163
    pub fn auto_dismissable(&self, ctx: &AutoRuleContext) -> bool {
        self.state_auto_changeable
            && (self.state == AlertState::Open || (self.state == AlertState::AutoDismissed && !ctx.last_rule_still_applies))
    }
    /// rb:1236-1238
    pub fn auto_reopenable(&self) -> bool {
        self.state == AlertState::AutoDismissed && self.state_auto_changeable
    }

    /// `dismiss` (rb:922-953). Returns `Ok(false)` when not dismissable, like legacy.
    /// The reason may be the key or the label.
    pub fn dismiss(&mut self, reason: &str, actor: u64, comment: Option<String>) -> Result<bool, SecurityError> {
        let reason = DismissReason::parse_key_or_label(reason)?;
        if !self.dismissable() {
            return Ok(false);
        }
        self.set(AlertState::Dismissed, StateChangeReason::Dismissed(reason), Some(actor), comment, None);
        Ok(true)
    }

    /// `reopen` (rb:969-981): also clears `state_auto_changeable`.
    pub fn reopen(&mut self, actor: u64) -> bool {
        if !self.reopenable() {
            return false;
        }
        self.set(AlertState::Open, StateChangeReason::ManuallyReopened, Some(actor), None, None);
        self.state_auto_changeable = false;
        true
    }

    /// `fix` (rb:1018-1030).
    pub fn fix(&mut self, reason: Option<FixReason>) -> bool {
        if !self.fixable() {
            return false;
        }
        self.set(AlertState::Fixed, StateChangeReason::Fixed(reason), None, None, None);
        true
    }

    /// `reintroduce` (rb:1068-1084): a fixed or withdrawn alert becomes open again.
    pub fn reintroduce(&mut self) -> bool {
        if !matches!(self.state, AlertState::Fixed | AlertState::Withdrawn) {
            return false;
        }
        self.set(AlertState::Open, StateChangeReason::Reintroduced, None, None, None);
        true
    }

    /// `auto_dismiss` (rb:1115-1151). A non-auto-dismiss reason is an error.
    pub fn auto_dismiss(&mut self, reason: AutoReason, ctx: &AutoRuleContext) -> Result<bool, SecurityError> {
        if !reason.is_auto_dismiss_reason() {
            return Err(SecurityError::InvalidReason(reason.as_str().into()));
        }
        if !(self.auto_dismissable(ctx) && ctx.applied_rule.is_some() && ctx.rules_enabled) {
            return Ok(false);
        }
        self.set(AlertState::AutoDismissed, StateChangeReason::Auto(reason), None, None, ctx.applied_rule);
        Ok(true)
    }

    /// `auto_reopen` (rb:1195-1234). An auto-dismiss-only reason returns
    /// `Ok(false)`; anything else that is not a reopen reason is an error
    /// (with this closed enum every reason is one or the other).
    pub fn auto_reopen(&mut self, reason: AutoReason, ctx: &AutoRuleContext) -> Result<bool, SecurityError> {
        if !reason.is_auto_reopen_reason() {
            return Ok(false);
        }
        if !(self.auto_reopenable() && (ctx.applied_rule.is_none() || !ctx.rules_enabled)) {
            return Ok(false);
        }
        self.set(AlertState::Open, StateChangeReason::Auto(reason), None, None, None);
        Ok(true)
    }

    fn set(&mut self, to: AlertState, reason: StateChangeReason, actor: Option<u64>, comment: Option<String>, rule: Option<u64>) {
        self.state = to;
        self.last_state_change_reason = Some(reason);
        self.last_state_change_actor = actor;
        self.comment = comment;
        self.last_state_change_rule_id = rule;
    }

    /// `dismiss_reason` (rb:712-714): the label, only while dismissed.
    pub fn dismiss_reason_label(&self) -> Option<&'static str> {
        match (self.state, self.last_state_change_reason) {
            (AlertState::Dismissed, Some(StateChangeReason::Dismissed(r))) => Some(r.label()),
            _ => None,
        }
    }
}

/// A REST `PATCH .../dependabot/alerts/:n` state change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateChangeRequest {
    /// "dismissed" or anything else (treated as "open", like legacy).
    pub state: String,
    pub dismissed_reason: Option<String>,
    pub dismissed_comment: Option<String>,
}

/// Validates a REST state change in legacy order and returns the error the
/// API must render. `delegated_dismissal_required` comes from
/// `DelegatedClosures#requires_dismissal_request?` (computed by the caller).
pub fn validate_state_change(
    alert: &DependabotAlert,
    req: &StateChangeRequest,
    delegated_dismissal_required: bool,
) -> Result<(), ApiError> {
    if alert.state == AlertState::Fixed {
        return Err(ApiError::new(409, "Fixed alerts cannot be dismissed or reopened"));
    }
    if req.state == "dismissed" {
        if alert.state == AlertState::Dismissed {
            return Err(ApiError::new(409, format!("Alert {} is already dismissed", alert.number)));
        }
        let Some(reason) = &req.dismissed_reason else {
            return Err(ApiError::new(400, "Setting an alert to 'dismissed' requires a 'dismissed_reason'"));
        };
        if delegated_dismissal_required {
            return Err(ApiError::new(403, DIRECT_DISMISSAL_FORBIDDEN_MESSAGE));
        }
        if DismissReason::parse_key_or_label(reason).is_err() {
            // Legacy raises ArgumentError, rendered by the API error handler as 400.
            return Err(ApiError::new(400, format!("Invalid reason: {reason:?}")));
        }
    } else {
        if alert.state == AlertState::Open {
            return Err(ApiError::new(409, format!("Alert {} is already open", alert.number)));
        }
        for (field, v) in [("dismissed_reason", &req.dismissed_reason), ("dismissed_comment", &req.dismissed_comment)] {
            if v.as_deref().is_some_and(|s| !s.trim().is_empty()) {
                return Err(ApiError::new(400, format!("Can't set '{field}' when setting an alert to 'open'")));
            }
        }
    }
    Ok(())
}

/// The UI path rejects comments over the limit with a bare 400
/// (app/controllers/repos/dependabot_alerts_controller.rb:475-478).
pub fn comment_within_limit(comment: Option<&str>) -> bool {
    comment.is_none_or(|c| c.chars().count() <= STATE_CHANGE_COMMENT_MAX_LENGTH)
}

/// packages/security_products/app/public/dependabot/security_product/delegated_closures.rb:12
pub const DIRECT_DISMISSAL_FORBIDDEN_MESSAGE: &str = "Delegated alert dismissal is enabled for this repository. You do not have permission to dismiss this alert directly; create a dismissal request instead.";
