//! Secret scanning alerts: `TokenScanResult`
//! (packages/secret_scanning/app/models/token_scan_result.rb) and the REST
//! validation of app/api/repository_secret_scanning.rb:27-37, 280-305.
//!
//! Detection (finding tokens in content) is the token scanning service; see
//! [`crate::ports::SecretDetector`].

use crate::error::ApiError;
use crate::severity::str_enum;

/// Max `resolution_comment` length (repository_secret_scanning.rb:297).
pub const RESOLUTION_COMMENT_MAX_LENGTH: usize = 280;

str_enum!(
    /// `enum :resolution` (token_scan_result.rb:27-37), legacy discriminants 0..=8 in order.
    Resolution {
        Revoked => "revoked", FalsePositive => "false_positive", UsedInTests => "used_in_tests", WontFix => "wont_fix",
        Reopened => "reopened", PatternDeleted => "pattern_deleted", PatternEdited => "pattern_edited",
        ResolutionUnknown => "resolution_unknown", HiddenByConfig => "hidden_by_config"
    }
);

impl Resolution {
    /// Values a REST caller may set (`secret-scanning-alert-resolution.yaml`).
    pub const USER_SETTABLE: &'static [Resolution] = &[Self::FalsePositive, Self::WontFix, Self::Revoked, Self::UsedInTests];

    /// Values accepted by the list `resolution` filter (repository_secret_scanning.rb:37).
    pub const FILTERABLE: &'static [Resolution] =
        &[Self::Revoked, Self::FalsePositive, Self::UsedInTests, Self::PatternDeleted, Self::PatternEdited, Self::WontFix];

    /// Legacy view label (app/view_models/repository_token_scanning/view.rb:13-15).
    pub fn label(self) -> &'static str {
        match self {
            Self::FalsePositive => "false positive",
            Self::UsedInTests => "used in tests",
            Self::WontFix => "won't fix",
            other => other.as_str(),
        }
    }
}

/// Alert state as the API reports it: resolved iff a resolution other than
/// `reopened` is set (token_scan_result.rb:45-46, 124-130).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecretAlertState {
    Open,
    Resolved,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretScanningAlert {
    pub number: u64,
    pub token_type: String,
    /// 64 hex chars (`validates_length_of :token_signature, is: 64`, rb:75).
    pub token_signature: String,
    pub resolution: Option<Resolution>,
    pub resolver: Option<u64>,
    pub resolution_comment: Option<String>,
}

impl SecretScanningAlert {
    pub fn new(number: u64, token_type: impl Into<String>, token_signature: impl Into<String>) -> Self {
        Self { number, token_type: token_type.into(), token_signature: token_signature.into(), resolution: None, resolver: None, resolution_comment: None }
    }

    /// rb:124-126
    pub fn resolved(&self) -> bool {
        self.resolution.is_some_and(|r| r != Resolution::Reopened)
    }
    /// rb:128-130
    pub fn reopened(&self) -> bool {
        self.resolution == Some(Resolution::Reopened)
    }
    pub fn state(&self) -> SecretAlertState {
        if self.resolved() { SecretAlertState::Resolved } else { SecretAlertState::Open }
    }

    /// `resolve!` (rb:116-122): reopening is also a "resolution" (`reopened`),
    /// and the resolver is always recorded (`validates_presence_of :resolver_id, if: :resolution?`).
    pub fn resolve(&mut self, resolution: Resolution, actor: u64, comment: Option<String>) {
        self.resolution = Some(resolution);
        self.resolver = Some(actor);
        self.resolution_comment = comment;
    }

    pub fn signature_valid(&self) -> bool {
        self.token_signature.len() == 64
    }
}

/// REST state change body.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StateChangeRequest {
    pub state: Option<String>,
    pub resolution: Option<String>,
    pub resolution_comment: Option<String>,
}

/// Validates a REST state change (repository_secret_scanning.rb:280-305) and
/// returns the resolution to apply (`reopened` for any state but `resolved`).
pub fn validate_state_change(alert: &SecretScanningAlert, req: &StateChangeRequest) -> Result<Resolution, ApiError> {
    let state = req.state.as_deref().unwrap_or_default();
    let comment_present = req.resolution_comment.as_deref().is_some_and(|c| !c.trim().is_empty());
    let alert_open = !alert.resolved();
    let requested_open = state == "open";
    let same_resolution = req.resolution.as_deref() == alert.resolution.map(Resolution::as_str);
    if ((alert_open && requested_open) || same_resolution) && comment_present {
        return Err(ApiError::new(422, "Can't set a \"resolution_comment\" without a new resolution"));
    }
    if state == "resolved" {
        let Some(res) = req.resolution.as_deref() else {
            return Err(ApiError::new(422, "Setting an alert to \"resolved\" requires a \"resolution\""));
        };
        if comment_present && req.resolution_comment.as_deref().is_some_and(|c| c.chars().count() > RESOLUTION_COMMENT_MAX_LENGTH) {
            return Err(ApiError::new(400, "Invalid Argument Error: \"resolution_comment\" must be 280 characters or less"));
        }
        // The schema enum rejects anything else before the handler runs.
        Resolution::parse(res)
            .filter(|r| Resolution::USER_SETTABLE.contains(r))
            .ok_or_else(|| ApiError::new(422, format!("Invalid resolution: {res}")))
    } else {
        if req.resolution.as_deref().is_some_and(|r| !r.trim().is_empty()) {
            return Err(ApiError::new(422, "Can't set a \"resolution\" when setting an alert state to \"open\""));
        }
        Ok(Resolution::Reopened)
    }
}

/// Parses the comma-separated list `resolution` filter (rb:31-40).
pub fn parse_resolution_filter(param: &str) -> Result<Vec<Resolution>, ApiError> {
    param
        .split(',')
        .map(|r| {
            Resolution::parse(r).filter(|r| Resolution::FILTERABLE.contains(r)).ok_or_else(|| {
                ApiError::new(422, "resolution is invalid: it must be one of 'revoked', 'false_positive', 'used_in_tests', 'pattern_deleted', 'pattern_edited' or 'wont_fix'")
            })
        })
        .collect()
}

/// The list `state` filter (rb:24-28), case-insensitive.
pub fn parse_state_filter(state: &str) -> Result<SecretAlertState, ApiError> {
    match state.to_lowercase().as_str() {
        "open" => Ok(SecretAlertState::Open),
        "resolved" => Ok(SecretAlertState::Resolved),
        _ => Err(ApiError::new(400, "State needs to be either 'open' or 'resolved'")),
    }
}
