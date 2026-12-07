//! Attempt limits for every factor (legacy `config/authentication_limits.rb`).
//!
//! A limit counts attempts per key inside a window and, once the count
//! reaches the maximum, refuses the key until the window (or the ban, when
//! longer) ends. Keys name what is limited: the submitted login (whether or
//! not such an account exists, so a refusal reveals nothing), the client
//! IP, or the user behind a half-finished sign-in. The limiter fails closed:
//! a store error refuses the attempt.

/// One limit: at most `max` attempts per `window_secs`; reaching it refuses
/// the key for `ban_secs` (or the rest of the window when that is longer).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limit {
    /// Name used in the key, such as `short_login`.
    pub name: &'static str,
    pub max: u32,
    pub window_secs: u64,
    pub ban_secs: u64,
}

impl Limit {
    /// Password attempts per submitted login: 5 per 5 minutes, then 10
    /// minutes refused (`short_login`).
    pub const SHORT_LOGIN: Limit = Limit { name: "short_login", max: 5, window_secs: 300, ban_secs: 600 };
    /// Password attempts per submitted login: 100 per 12 hours, then a
    /// day refused (`long_login` bans for a week; a day keeps a targeted
    /// lockout short while still stopping a slow guesser).
    pub const LONG_LOGIN: Limit = Limit { name: "long_login", max: 100, window_secs: 43_200, ban_secs: 86_400 };
    /// Password attempts per client IP: 10 per 5 minutes (`short_ip`).
    pub const SHORT_IP: Limit = Limit { name: "short_ip", max: 10, window_secs: 300, ban_secs: 300 };
    /// Password attempts per client IP: 200 per 12 hours, then a week
    /// refused (`long_ip`).
    pub const LONG_IP: Limit = Limit { name: "long_ip", max: 200, window_secs: 43_200, ban_secs: 604_800 };
    /// Second-factor attempts (codes and recovery codes) per user: 5 per
    /// 10 minutes (`2fa_login`).
    pub const TWO_FACTOR: Limit = Limit { name: "2fa_login", max: 5, window_secs: 600, ban_secs: 600 };
    /// Second-factor attempts per user: 200 per month (`2fa_login`, long).
    pub const TWO_FACTOR_LONG: Limit = Limit { name: "2fa_login_long", max: 200, window_secs: 2_592_000, ban_secs: 2_592_000 };
    /// Sudo verifications per user: 5 per 5 minutes, then 10 minutes
    /// refused (`change_password`, which legacy sudo passwords share).
    pub const SUDO: Limit = Limit { name: "sudo", max: 5, window_secs: 300, ban_secs: 600 };
    /// Reset requests per submitted address: 4 per 30 minutes
    /// (`short_password_reset_email`), counted whether or not the address
    /// belongs to anyone.
    pub const RESET_EMAIL: Limit = Limit { name: "reset_email", max: 4, window_secs: 1_800, ban_secs: 1_800 };
    /// Reset requests and reset link uses per client IP: 20 per 30 minutes.
    pub const RESET_IP: Limit = Limit { name: "reset_ip", max: 20, window_secs: 1_800, ban_secs: 1_800 };

    /// The store key for this limit and a subject.
    ///
    /// # Parameters:
    /// - `subject`: what is counted, such as `login:octo` or `ip:1.2.3.4`.
    ///
    /// # Returns
    /// `<name>:<sha256(subject)>`, so stored keys hold no logins, emails
    /// or addresses.
    pub fn key(&self, subject: &str) -> String {
        format!("{}:{}", self.name, crate::secret::SecretToken::hash_of(subject))
    }
}

/// The counter state of one key, as stored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counter {
    /// Attempts in the current window.
    pub count: u32,
    /// Unix seconds when the window started.
    pub window_start: u64,
    /// Refused until this time, if banned.
    pub banned_until: Option<u64>,
}

impl Counter {
    /// Whether the key is refused at `now` without counting.
    ///
    /// # Parameters:
    /// - `limit`: the limit.
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// `true` while banned, or while a full window has not ended.
    pub fn refused(&self, limit: &Limit, now: u64) -> bool {
        if self.banned_until.is_some_and(|b| now < b) {
            return true;
        }
        now < self.window_start.saturating_add(limit.window_secs) && self.count >= limit.max
    }

    /// Counts one attempt at `now`.
    ///
    /// # Parameters:
    /// - `limit`: the limit.
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// The updated counter. Reaching the maximum sets the ban.
    pub fn hit(mut self, limit: &Limit, now: u64) -> Counter {
        if now >= self.window_start.saturating_add(limit.window_secs) {
            self.count = 0;
            self.window_start = now;
        }
        self.count = self.count.saturating_add(1);
        if self.count >= limit.max {
            self.banned_until = Some(now.saturating_add(limit.ban_secs));
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_bans_and_resets() {
        let l = Limit { name: "t", max: 3, window_secs: 100, ban_secs: 500 };
        let mut c = Counter::default();
        for t in [10, 11] {
            c = c.hit(&l, t);
            assert!(!c.refused(&l, t));
        }
        c = c.hit(&l, 12);
        assert!(c.refused(&l, 12));
        // The ban outlasts the window.
        assert!(c.refused(&l, 400));
        assert!(!c.refused(&l, 513));
        c = c.hit(&l, 600);
        assert_eq!(c.count, 1);
    }

    #[test]
    fn keys_hide_the_subject() {
        let k = Limit::SHORT_LOGIN.key("login:octo");
        assert!(k.starts_with("short_login:"));
        assert!(!k.contains("octo"));
    }
}
