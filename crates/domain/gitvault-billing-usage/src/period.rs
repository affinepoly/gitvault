//! Usage report periods (app/api/billing.rb:3220-3231, 3282-3302, 3361-3366).

use crate::days_from_civil;

/// `BillingPlatform::Base::BillingPeriod`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BillingPeriod {
    Yearly,
    Monthly,
    Daily,
}

/// Raw `year`, `month`, `day`, `hour` query parameters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PeriodParams {
    pub year: Option<String>,
    pub month: Option<String>,
    pub day: Option<String>,
    pub hour: Option<String>,
}

/// `Hourly time period filtering is deprecated` (billing.rb:3364).
pub const HOURLY_DEPRECATED: &str = "Hourly time period filtering is deprecated";

/// A resolved period: its start and the granularity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimePeriod {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub period: BillingPeriod,
}

/// Ruby `String#to_i`: leading optional sign and digits, else 0.
fn ruby_to_i(s: &str) -> i64 {
    let t = s.trim_start();
    let (neg, digits) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let n: i64 = digits.chars().take_while(char::is_ascii_digit).fold(0i64, |a, c| {
        a.saturating_mul(10).saturating_add(c as i64 - '0' as i64)
    });
    if neg { -n } else { n }
}

impl TimePeriod {
    /// `validate_no_hourly_param` then `parse_time_period_params` and
    /// `get_billing_period_from_params` with `default_current_year: true`.
    /// `now_year` is the current UTC year. `Err` carries the 400 message.
    pub fn from_params(p: &PeriodParams, now_year: i64) -> Result<Self, &'static str> {
        if p.hour.as_deref().is_some_and(|h| !h.trim().is_empty()) {
            return Err(HOURLY_DEPRECATED);
        }
        let year = p.year.as_deref().map_or(now_year, ruby_to_i);
        let month = p.month.as_deref().map_or(1, ruby_to_i);
        let day = p.day.as_deref().map_or(1, ruby_to_i);
        let period = if p.day.is_some() {
            BillingPeriod::Daily
        } else if p.month.is_some() {
            BillingPeriod::Monthly
        } else {
            BillingPeriod::Yearly
        };
        Ok(Self { year, month: month.clamp(0, 13) as u32, day: day.clamp(0, 32) as u32, period })
    }

    /// The half-open range `[start, end)` in seconds since the epoch. An
    /// out-of-range month or day yields an empty range.
    pub fn range(&self) -> (i64, i64) {
        let valid_month = (1..=12).contains(&self.month);
        match self.period {
            BillingPeriod::Yearly => {
                let s = days_from_civil(self.year, 1, 1);
                (s * 86_400, days_from_civil(self.year + 1, 1, 1) * 86_400)
            }
            BillingPeriod::Monthly if valid_month => {
                let s = days_from_civil(self.year, self.month, 1);
                let (ny, nm) = if self.month == 12 { (self.year + 1, 1) } else { (self.year, self.month + 1) };
                (s * 86_400, days_from_civil(ny, nm, 1) * 86_400)
            }
            BillingPeriod::Daily if valid_month && (1..=31).contains(&self.day) => {
                let s = days_from_civil(self.year, self.month, self.day);
                let (y, m, d) = crate::civil_from_days(s);
                if (y, m, d) != (self.year, self.month, self.day) {
                    return (0, 0);
                }
                (s * 86_400, (s + 1) * 86_400)
            }
            _ => (0, 0),
        }
    }
}
