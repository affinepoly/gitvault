//! Stored records: browser sessions, half-finished sign-ins, password reset
//! tokens, two-factor credentials and passkeys. Every bearer secret is
//! held as a hash ([`crate::secret::SecretToken::hash_of`]).

/// Where a request came from, recorded on sessions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClientInfo {
    /// The client IP address as the server saw it.
    pub ip: String,
    /// The `User-Agent` header, truncated by the caller.
    pub user_agent: String,
}

impl ClientInfo {
    /// Longest user agent kept, in bytes.
    pub const MAX_USER_AGENT: usize = 512;

    /// Builds the record, truncating the user agent.
    ///
    /// # Parameters:
    /// - `ip`: the client address.
    /// - `user_agent`: the raw header value.
    ///
    /// # Returns
    /// The client information.
    pub fn new(ip: impl Into<String>, user_agent: &str) -> Self {
        let mut end = user_agent.len().min(Self::MAX_USER_AGENT);
        while !user_agent.is_char_boundary(end) {
            end -= 1;
        }
        Self { ip: ip.into(), user_agent: user_agent[..end].to_owned() }
    }
}

/// A signed-in browser session (legacy `user_sessions`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebSession {
    /// Store-assigned id; 0 before insertion.
    pub id: u64,
    /// The signed-in user.
    pub user_id: u64,
    /// Hash of the cookie value.
    pub hashed_key: String,
    /// Unix seconds.
    pub created_at: u64,
    /// Unix seconds of the last recorded use (throttled).
    pub accessed_at: u64,
    /// Absolute end of the session, Unix seconds, whatever the activity.
    pub expires_at: u64,
    /// Sudo mode is active until this time, if set.
    pub sudo_until: Option<u64>,
    /// When the session was signed out or revoked.
    pub revoked_at: Option<u64>,
    /// Whether a second factor was verified at sign-in.
    pub two_factor_verified: bool,
    /// Address at sign-in.
    pub ip: String,
    /// Address of the last recorded use.
    pub last_ip: String,
    /// User agent at sign-in.
    pub user_agent: String,
}

/// Why a session is not usable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionState {
    /// Usable.
    Active,
    /// Signed out or revoked.
    Revoked,
    /// Past its absolute lifetime.
    Expired,
    /// Unused for longer than the idle timeout.
    Idle,
}

impl WebSession {
    /// The session's state at `now`.
    ///
    /// # Parameters:
    /// - `now`: Unix seconds.
    /// - `idle_secs`: the idle timeout.
    ///
    /// # Returns
    /// [`SessionState::Active`] only when not revoked, before the absolute
    /// end, and used within the idle timeout.
    pub fn state(&self, now: u64, idle_secs: u64) -> SessionState {
        if self.revoked_at.is_some() {
            SessionState::Revoked
        } else if now >= self.expires_at {
            SessionState::Expired
        } else if now >= self.accessed_at.saturating_add(idle_secs) {
            SessionState::Idle
        } else {
            SessionState::Active
        }
    }

    /// Whether sudo mode is active at `now`.
    ///
    /// # Parameters:
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// `true` only when a positive verification set `sudo_until` in the
    /// future.
    pub fn sudo_active(&self, now: u64) -> bool {
        self.sudo_until.is_some_and(|t| now < t)
    }
}

/// A sign-in whose password was right and which waits for the second
/// factor. Held on the server under a random handle, consumed once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingSignIn {
    /// Store-assigned id; 0 before insertion.
    pub id: u64,
    pub user_id: u64,
    /// Hash of the handle in the pending cookie.
    pub hashed_handle: String,
    /// Unix seconds.
    pub created_at: u64,
    /// Unix seconds.
    pub expires_at: u64,
    /// Wrong codes entered against this handle.
    pub failures: u32,
    /// Where to go once signed in (already validated as a local path).
    pub return_to: Option<String>,
}

/// A password reset token (legacy sends a signed link; here the token is a
/// server-side record, single use, short lived).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResetToken {
    /// Store-assigned id; 0 before insertion.
    pub id: u64,
    pub user_id: u64,
    /// Hash of the token in the mailed link.
    pub hashed_token: String,
    /// Unix seconds.
    pub created_at: u64,
    /// Unix seconds.
    pub expires_at: u64,
}

/// A user's authenticator-app credential (legacy
/// `two_factor_credentials`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TwoFactorRecord {
    pub user_id: u64,
    /// The Base32 secret as the codec encoded it.
    pub otp_secret: Vec<u8>,
    /// `None` while set-up waits for the first code.
    pub enabled_at: Option<u64>,
    /// The last time step accepted, for replay protection.
    pub last_step: Option<u64>,
}

/// A registered passkey or security key (legacy `webauthn_user_handles` /
/// `u2f_registrations`). Only listing and revocation are served.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Passkey {
    pub id: u64,
    pub user_id: u64,
    /// The user's nickname for it.
    pub nickname: String,
    /// Credential id, Base64.
    pub credential_id: String,
    /// Unix seconds.
    pub created_at: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> WebSession {
        WebSession {
            id: 1,
            user_id: 2,
            hashed_key: "h".into(),
            created_at: 100,
            accessed_at: 100,
            expires_at: 1_000,
            sudo_until: None,
            revoked_at: None,
            two_factor_verified: false,
            ip: String::new(),
            last_ip: String::new(),
            user_agent: String::new(),
        }
    }

    #[test]
    fn states() {
        let mut s = session();
        assert_eq!(s.state(150, 100), SessionState::Active);
        assert_eq!(s.state(200, 100), SessionState::Idle);
        s.accessed_at = 990;
        assert_eq!(s.state(1_000, 100), SessionState::Expired);
        s.revoked_at = Some(1);
        assert_eq!(s.state(150, 100), SessionState::Revoked);
    }

    #[test]
    fn sudo_needs_a_future_deadline() {
        let mut s = session();
        assert!(!s.sudo_active(10));
        s.sudo_until = Some(20);
        assert!(s.sudo_active(19));
        assert!(!s.sudo_active(20));
    }

    #[test]
    fn user_agent_is_truncated_on_a_char_boundary() {
        let ua = "é".repeat(400);
        let c = ClientInfo::new("1.2.3.4", &ua);
        assert!(c.user_agent.len() <= ClientInfo::MAX_USER_AGENT);
    }
}
