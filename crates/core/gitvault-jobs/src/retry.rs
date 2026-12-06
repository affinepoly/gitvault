//! Retry policy: capped exponential backoff with jitter (fundamental 08,
//! decision 7).
//!
//! The delay before attempt `n + 1`, after `n` failures, is
//! `min(cap, base * 2^(n-1))`, then "equal jitter": half of it fixed, the
//! other half spread uniformly. The jitter keeps workers that failed together
//! (a database blip) from retrying together. After `max_attempts` failures
//! the event is dead-lettered.
//!
//! Legacy declares retries per job class (`retry_on *Orchestration::RETRYABLE_ERRORS,
//! wait: :polynomially_longer, attempts: 8` in
//! `packages/repositories/app/jobs/ref_push_backfill_job.rb:19`); fundamental
//! 08 replaces that with one policy per runtime, configured per deployment.

use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetryPolicy {
    pub base: Duration,
    pub cap: Duration,
    /// Failed attempts after which the event is dead-lettered. At least 1.
    pub max_attempts: u32,
}

impl Default for RetryPolicy {
    /// 8 attempts, as the legacy backfill job; 1 s doubling to 5 minutes.
    fn default() -> Self {
        Self { base: Duration::from_secs(1), cap: Duration::from_secs(300), max_attempts: 8 }
    }
}

impl RetryPolicy {
    /// The backoff before the next attempt, after `failures` failed attempts
    /// (`failures >= 1`). `entropy` picks the jitter; pass a random value.
    pub fn delay(&self, failures: u32, entropy: u64) -> Duration {
        let exp = failures.saturating_sub(1).min(32);
        let raw = self.base.as_millis().saturating_mul(1u128 << exp);
        let capped = raw.min(self.cap.as_millis()) as u64;
        let half = capped / 2;
        let spread = capped - half;
        let jitter = if spread == 0 { 0 } else { mix(entropy) % (spread + 1) };
        Duration::from_millis(half + jitter)
    }

    /// Whether `failures` failed attempts exhaust the policy.
    pub fn exhausted(&self, failures: u32) -> bool {
        failures >= self.max_attempts.max(1)
    }
}

/// splitmix64: spreads correlated inputs (sequential ids) over the range.
pub fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Entropy for [`RetryPolicy::delay`] without a random number crate: the
/// subject id, the attempt and the wall clock's sub-second nanos.
pub fn entropy(subject: u64, attempt: u32) -> u64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64)
        .unwrap_or(0);
    mix(subject ^ ((attempt as u64) << 48) ^ nanos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grows_exponentially_and_caps() {
        let p = RetryPolicy { base: Duration::from_millis(100), cap: Duration::from_millis(1000), max_attempts: 5 };
        for (failures, full) in [(1, 100u64), (2, 200), (3, 400), (4, 800), (5, 1000), (40, 1000)] {
            for e in 0..50 {
                let d = p.delay(failures, e).as_millis() as u64;
                assert!(d >= full / 2 && d <= full, "failures {failures}: {d} not in [{}, {full}]", full / 2);
            }
        }
    }

    #[test]
    fn jitter_spreads() {
        let p = RetryPolicy { base: Duration::from_secs(10), cap: Duration::from_secs(10), max_attempts: 3 };
        let distinct: std::collections::BTreeSet<_> = (0..20).map(|e| p.delay(1, e)).collect();
        assert!(distinct.len() > 10);
    }

    #[test]
    fn exhaustion() {
        let p = RetryPolicy { max_attempts: 3, ..RetryPolicy::default() };
        assert!(!p.exhausted(2));
        assert!(p.exhausted(3));
        assert!(RetryPolicy { max_attempts: 0, ..p }.exhausted(1));
    }
}
