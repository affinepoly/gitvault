//! Severities and their ordering.
//!
//! * Advisory (Dependabot) severity: `Vulnerability::SharedMethods::SEVERITIES`
//!   (packages/security_products/app/models/vulnerability/shared_methods.rb:75-97),
//!   ordered low < moderate < high < critical; `SEVERITY_BY_INDEX` is the rank.
//! * Code scanning rule severity (note/warning/error) and security severity
//!   (low/medium/high/critical) are engine enums (`Turboscan::Proto::Severity`,
//!   `SecuritySeverity`, lib/github/turboscan.rb:1019-1036, 1167-1174).
//! * Threshold choices: repository config strings
//!   (packages/code_scanning/app/public/configurable/code_scanning_severities.rb:4-18)
//!   and ruleset strings (packages/branch_protections/app/models/rule_engine/rules/code_scanning_rule.rb:9-20);
//!   which severities a choice counts follows
//!   `PullRequestAlertSummarizer#security_severity_count`/`#severity_count`
//!   (packages/security_products/app/models/code_scanning/pull_request_alert_summarizer.rb:204-229).

macro_rules! str_enum {
    ($(#[$m:meta])* $name:ident { $($v:ident => $s:literal),* $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum $name { $($v),* }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$v),*];
            pub fn as_str(self) -> &'static str { match self { $($name::$v => $s),* } }
            pub fn parse(s: &str) -> Option<Self> { match s { $($s => Some($name::$v),)* _ => None } }
        }
    };
}
pub(crate) use str_enum;

str_enum!(
    /// Advisory severity; `Ord` is the legacy sort order (low first).
    AdvisorySeverity { Low => "low", Moderate => "moderate", High => "high", Critical => "critical" }
);

impl AdvisorySeverity {
    /// `SEVERITY_BY_INDEX` (shared_methods.rb:93-97).
    pub fn index(self) -> usize {
        self as usize
    }
}

str_enum!(
    /// Code scanning rule severity; `Ord` puts note lowest.
    RuleSeverity { Note => "note", Warning => "warning", Error => "error" }
);

str_enum!(
    /// Code scanning security severity; `Ord` puts low lowest.
    SecuritySeverity { Low => "low", Medium => "medium", High => "high", Critical => "critical" }
);

str_enum!(
    /// `code_scanning.severity_choice` (code_scanning_severities.rb:5-10).
    SeverityChoice { None => "none", Errors => "errors", ErrorsAndWarnings => "errors_and_warnings", All => "all" }
);

str_enum!(
    /// `code_scanning.security_severity_choice` (code_scanning_severities.rb:12-18).
    SecuritySeverityChoice { None => "none", Critical => "critical", HighOrHigher => "high", MediumOrHigher => "medium", All => "all" }
);

impl SecuritySeverityChoice {
    /// The ruleset spelling (code_scanning_rule.rb:16-20), which differs from the
    /// repository config spelling for the two "or higher" values.
    pub fn ruleset_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Critical => "critical",
            Self::HighOrHigher => "high_or_higher",
            Self::MediumOrHigher => "medium_or_higher",
            Self::All => "all",
        }
    }

    pub fn parse_ruleset(s: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|c| c.ruleset_str() == s)
    }

    /// Whether an alert of `sev` counts against this threshold. An unknown
    /// config value falls back to critical only (summarizer.rb:215-216), which
    /// callers get by parsing failures mapping to `Critical`.
    pub fn includes(self, sev: SecuritySeverity) -> bool {
        match self {
            Self::None => false,
            Self::All => true,
            Self::MediumOrHigher => sev >= SecuritySeverity::Medium,
            Self::HighOrHigher => sev >= SecuritySeverity::High,
            Self::Critical => sev == SecuritySeverity::Critical,
        }
    }

    /// Parse with the legacy fallback (`else` branch is critical).
    pub fn parse_or_default(s: &str) -> Self {
        Self::parse(s).unwrap_or(Self::Critical)
    }
}

impl SeverityChoice {
    /// summarizer.rb:220-229; unknown values fall back to errors only.
    pub fn includes(self, sev: RuleSeverity) -> bool {
        match self {
            Self::None => false,
            Self::All => true,
            Self::ErrorsAndWarnings => sev >= RuleSeverity::Warning,
            Self::Errors => sev == RuleSeverity::Error,
        }
    }

    pub fn parse_or_default(s: &str) -> Self {
        Self::parse(s).unwrap_or(Self::Errors)
    }
}

/// Sort highest first like `ORDER BY FIELD(severity, 'critical','high','moderate','low')`
/// (`SEVERITY_RSORT_STR`, shared_methods.rb:92). MySQL `FIELD` yields 0 for a
/// value not in the list, so unknown severities sort *first*, as in legacy.
pub fn sort_highest_first<T>(items: &mut [T], sev: impl Fn(&T) -> Option<AdvisorySeverity>) {
    let key = |s: Option<AdvisorySeverity>| match s {
        None => 0,
        Some(s) => AdvisorySeverity::ALL.len() - s.index(),
    };
    items.sort_by_key(|i| key(sev(i)));
}
