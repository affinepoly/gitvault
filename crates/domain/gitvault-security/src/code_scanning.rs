//! Code scanning alerts. Alerts and their analysis results live in the code
//! scanning engine (Turboscan); Rails owns the dismissal/reopen request
//! validation and the reason vocabulary:
//! lib/github/turboscan.rb:27-34, 1120-1192 and
//! app/api/repository_code_scanning.rb:529-598.

use crate::error::ApiError;
use crate::severity::{RuleSeverity, SecuritySeverity};

/// `RESOLUTION_NOTE_MAX_LENGTH` (turboscan.rb:34).
pub const RESOLUTION_NOTE_MAX_LENGTH: usize = 280;

/// API state. The engine calls a dismissed alert `closed_resolved` and a
/// fixed one `closed_fixed` (turboscan.rb:1124-1134).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeScanningAlertState {
    Open,
    Dismissed,
    Fixed,
}

impl CodeScanningAlertState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Dismissed => "dismissed",
            Self::Fixed => "fixed",
        }
    }
    /// The engine's filter spelling.
    pub fn engine_filter(self) -> &'static str {
        match self {
            Self::Open => "alert_state_filter_open",
            Self::Dismissed => "alert_state_filter_closed_resolved",
            Self::Fixed => "alert_state_filter_closed_fixed",
        }
    }
}

/// `CLOSED_REASONS` (turboscan.rb:27-32): engine symbol and API string.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DismissedReason {
    FalsePositive,
    WontFix,
    UsedInTests,
    Mitigated,
}

impl DismissedReason {
    pub const ALL: &'static [Self] = &[Self::FalsePositive, Self::WontFix, Self::UsedInTests, Self::Mitigated];

    pub fn api_str(self) -> &'static str {
        match self {
            Self::FalsePositive => "false positive",
            Self::WontFix => "won't fix",
            Self::UsedInTests => "used in tests",
            Self::Mitigated => "mitigated",
        }
    }
    pub fn engine_str(self) -> &'static str {
        match self {
            Self::FalsePositive => "FALSE_POSITIVE",
            Self::WontFix => "WONT_FIX",
            Self::UsedInTests => "USED_IN_TESTS",
            Self::Mitigated => "MITIGATED",
        }
    }
    /// `resolution_reason_sym` (turboscan.rb:1120-1122): exact API string only.
    pub fn parse_api(s: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|r| r.api_str() == s)
    }
}

/// The read model of an engine alert.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeScanningAlert {
    pub number: u64,
    pub rule_id: String,
    pub tool: String,
    pub state: CodeScanningAlertState,
    pub severity: Option<RuleSeverity>,
    pub security_severity: Option<SecuritySeverity>,
    pub dismissed_reason: Option<DismissedReason>,
    pub dismissed_comment: Option<String>,
    pub dismissed_by: Option<u64>,
}

/// `dismissed_comment_valid?` (turboscan.rb:1182-1187): absent is valid.
pub fn dismissed_comment_valid(comment: Option<&str>) -> bool {
    comment.is_none_or(|c| c.chars().count() <= RESOLUTION_NOTE_MAX_LENGTH)
}

/// `dismissed_request_comment_valid?` (turboscan.rb:1189-1192): required.
pub fn dismissal_request_comment_valid(comment: Option<&str>) -> bool {
    comment.is_some_and(|c| !c.trim().is_empty() && c.chars().count() <= RESOLUTION_NOTE_MAX_LENGTH)
}

/// `normalize_dismissed_comment` (turboscan.rb:1177-1180): universal newlines.
pub fn normalize_comment(comment: &str) -> String {
    comment.replace("\r\n", "\n").replace('\r', "\n")
}

/// What a valid dismiss request turns into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DismissAction {
    /// Close the alert directly in the engine.
    Close { reason: DismissedReason, comment: Option<String> },
    /// Delegated dismissal is enabled: create a dismissal request.
    CreateRequest { reason: DismissedReason, comment: String },
}

/// `dismiss_alert!` (repository_code_scanning.rb:529-560).
pub fn validate_dismiss(
    current: CodeScanningAlertState,
    dismissed_reason: Option<&str>,
    dismissed_comment: Option<&str>,
    delegated_dismissal_enabled: bool,
    create_request: bool,
) -> Result<DismissAction, ApiError> {
    let Some(reason) = dismissed_reason else {
        return Err(ApiError::new(400, "Setting an alert to \"dismissed\" requires a \"dismissed_reason\""));
    };
    let reason = DismissedReason::parse_api(reason).ok_or_else(|| ApiError::new(400, "Dismissed reason is not valid."))?;
    if current == CodeScanningAlertState::Dismissed {
        return Err(ApiError::new(400, "Alert is already dismissed."));
    }
    if !dismissed_comment_valid(dismissed_comment) {
        return Err(ApiError::new(400, "Alert dismissal comment is not valid."));
    }
    let comment = dismissed_comment.map(normalize_comment);
    if delegated_dismissal_enabled {
        if !create_request {
            return Err(ApiError::new(400, "Delegated alert dismissal is enabled. The alert cannot be dismissed when the create_request parameter is false."));
        }
        return match comment {
            Some(c) if !c.trim().is_empty() => Ok(DismissAction::CreateRequest { reason, comment: c }),
            _ => Err(ApiError::new(400, "Alert dismissal comment is not valid.")),
        };
    }
    Ok(DismissAction::Close { reason, comment })
}

/// `deliver_open_alert!` (repository_code_scanning.rb:562-585).
pub fn validate_reopen(
    current: CodeScanningAlertState,
    dismissed_reason: Option<&str>,
    dismissed_comment: Option<&str>,
    has_pending_request: bool,
) -> Result<(), ApiError> {
    let present = |v: Option<&str>| v.is_some_and(|s| !s.trim().is_empty());
    if present(dismissed_reason) {
        return Err(ApiError::new(400, "Can't set a \"dismissed_reason\" when setting an alert to \"open\""));
    }
    if present(dismissed_comment) {
        return Err(ApiError::new(400, "Can't set a \"dismissed_comment\" when setting an alert to \"open\""));
    }
    if has_pending_request {
        return Err(ApiError::new(400, "The alert cannot be opened when there is a pending dismissal request."));
    }
    if current == CodeScanningAlertState::Open {
        return Err(ApiError::new(400, "Alert is already open."));
    }
    Ok(())
}

/// Errors for an existing/failed dismissal request (rb:522-525, 593-596).
pub fn pending_request_exists() -> ApiError {
    ApiError::new(409, "An alert dismissal request already exists.")
}
