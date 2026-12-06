//! Retention: how far back entries exist and how far back a query reaches.
//!
//! - Stored retention on a server deployment is the curator setting
//!   (`AuditLogSettings.retention_months`, default `"inf"`,
//!   `packages/admin/app/models/audit_log_settings.rb:14-22`; choices
//!   `["inf", 3, 6, 9, 12]`, `businesses/audit_log_curator_controller.rb:90-98`).
//!   `AuditLogCuratorJob` keeps the monthly slices of the current month and
//!   the `n - 1` before it and drops the rest; values below 3 (and `"inf"`)
//!   keep everything (`app/jobs/audit_log_curator_job.rb:28-39`).
//! - Git events can be collected only with finite retention: setting
//!   `"inf"` turns them off (`audit_log_curator_controller.rb:22,33-35`).
//! - A query without `created:` covers the last three months
//!   (`QUERY_INDEXES`, `build_default_created_filter`,
//!   `audit_log_query.rb:8,573-578`); an organization query on cloud also
//!   limits history (`limit_history: !single_business_environment?`,
//!   `app/api/audit_log/helpers.rb:120`) to the monthly slices from three
//!   months back (`LIMITED_HISTORY_INDEXES`, `build_index_name`, :616-637).

use crate::time::{self, Millis};

/// `QUERY_INDEXES` (audit_log_query.rb:8).
pub const DEFAULT_QUERY_MONTHS: i64 = 3;
/// `LIMITED_HISTORY_INDEXES` (audit_log_query.rb:11).
pub const LIMITED_HISTORY_MONTHS: i64 = 3;
/// The curator's choices (audit_log_curator_controller.rb:91).
pub const RETENTION_CHOICES: [&str; 5] = ["inf", "3", "6", "9", "12"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetentionPolicy {
    Infinite,
    /// Keep this many calendar months, the current one included.
    Months(u32),
}

impl RetentionPolicy {
    /// From the stored setting value. Ruby `value.to_i`: `"inf"` and junk
    /// are 0, and anything up to 2 is treated as infinite.
    pub fn from_setting(value: &str) -> Self {
        let digits: String = value.trim_start().chars().take_while(|c| c.is_ascii_digit()).collect();
        match digits.parse::<u32>() {
            Ok(n) if n > 2 => RetentionPolicy::Months(n),
            _ => RetentionPolicy::Infinite,
        }
    }

    /// Whether an entry at `ts` survives the curator at `now`.
    pub fn retains(&self, ts: Millis, now: Millis) -> bool {
        match *self {
            RetentionPolicy::Infinite => true,
            RetentionPolicy::Months(n) => {
                let oldest = time::month_key(time::add_months(now, -(i64::from(n) - 1)));
                time::month_key(ts) >= oldest
            }
        }
    }

    /// Git events may be collected (`git_checkbox_disabled: value == "inf"`).
    pub fn git_events_allowed(&self) -> bool {
        matches!(self, RetentionPolicy::Months(_))
    }
}

/// The time window a query reads. Legacy reads whole monthly slices, chosen
/// from the created range clamped to now and, with limited history, to three
/// months back (`build_index_name`, audit_log_query.rb:616-637); the
/// created filter then applies inside them. Returns `(first, last)`
/// millisecond bounds of those slices.
pub fn slice_window(from: Millis, to: Millis, now: Millis, limit_history: bool) -> (Millis, Millis) {
    let mut max = to.min(now);
    let mut min = from.min(now);
    if limit_history {
        let limit = time::beginning_of_day(time::add_months(now, -LIMITED_HISTORY_MONTHS));
        min = min.max(limit);
        max = max.max(limit);
    }
    (time::beginning_of_month(min), time::end_of_month(max))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::Civil;

    fn at(y: i64, m: u32, d: u32) -> Millis {
        Civil::new(y, m, d, 12, 0, 0, 0).unwrap().to_millis()
    }

    #[test]
    fn settings() {
        assert_eq!(RetentionPolicy::from_setting("inf"), RetentionPolicy::Infinite);
        assert_eq!(RetentionPolicy::from_setting("2"), RetentionPolicy::Infinite);
        assert_eq!(RetentionPolicy::from_setting("6"), RetentionPolicy::Months(6));
        assert!(!RetentionPolicy::Infinite.git_events_allowed());
        assert!(RetentionPolicy::Months(3).git_events_allowed());
    }

    #[test]
    fn curator_keeps_calendar_months() {
        let now = at(2024, 3, 15);
        let p = RetentionPolicy::Months(3);
        assert!(p.retains(at(2024, 1, 1), now));
        assert!(!p.retains(at(2023, 12, 31), now));
        assert!(RetentionPolicy::Infinite.retains(0, now));
    }

    #[test]
    fn limited_history_clamps_to_whole_months() {
        let now = at(2024, 5, 20);
        let (lo, hi) = slice_window(at(2020, 1, 1), at(2030, 1, 1), now, true);
        assert_eq!(lo, Civil::new(2024, 2, 1, 0, 0, 0, 0).unwrap().to_millis());
        assert_eq!(hi, time::end_of_month(now));
        let (lo, _) = slice_window(at(2020, 1, 1), now, now, false);
        assert_eq!(lo, Civil::new(2020, 1, 1, 0, 0, 0, 0).unwrap().to_millis());
    }
}
