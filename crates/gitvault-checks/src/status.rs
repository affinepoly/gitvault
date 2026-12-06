//! Commit statuses.
//!
//! Legacy: `packages/statuses/app/models/status.rb` (states, validations,
//! limits) and `packages/statuses/app/public/statuses/domain.rb` and
//! `service.rb` (current status per context).

use std::collections::BTreeMap;

use gitvault_core::{Oid, RepoId};

use crate::error::Invalid;
use crate::state::State;
use crate::text::unicode3;

/// `Status::MAX_PER_SHA_AND_CONTEXT` (status.rb:35).
pub const MAX_PER_SHA_AND_CONTEXT: u64 = 900;
/// `Status::MAX_PER_SHA` (status.rb:36).
pub const MAX_PER_SHA: u64 = 5_000;
/// `validates_length_of :description, maximum: 140` (status.rb:69).
pub const MAX_DESCRIPTION_CHARS: usize = 140;
/// `validates_length_of :context, maximum: 255` (status.rb:70).
pub const MAX_CONTEXT_CHARS: usize = 255;
/// `MYSQL_TEXT_FIELD_LIMIT` (lib/github/config/mysql.rb:248), the target_url bytesize cap.
pub const MAX_TARGET_URL_BYTES: usize = 65_535;

pub const PER_SHA_AND_CONTEXT_MESSAGE: &str = "This SHA and context has reached the maximum number of statuses.";
pub const PER_SHA_MESSAGE: &str = "This SHA has reached the maximum number of statuses.";

/// The states a status can be created with: `States - %w[expected]`
/// (status.rb:38, 68). `expected` exists only as a placeholder for a required
/// context that has not reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CommitState {
    Error,
    Failure,
    Pending,
    Success,
}

impl CommitState {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "error" => Some(Self::Error),
            "failure" => Some(Self::Failure),
            "pending" => Some(Self::Pending),
            "success" => Some(Self::Success),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        self.state().as_str()
    }

    pub fn state(self) -> State {
        match self {
            Self::Error => State::Error,
            Self::Failure => State::Failure,
            Self::Pending => State::Pending,
            Self::Success => State::Success,
        }
    }
}

/// A stored status. Statuses are immutable: a state change is a new row
/// (status.rb:288-293).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitStatus {
    /// Monotonic with insertion; "current" means highest id (domain.rb:555-567).
    pub id: u64,
    pub repo: RepoId,
    pub sha: Oid,
    pub context: String,
    pub state: CommitState,
    pub description: Option<String>,
    pub target_url: Option<String>,
    pub creator_id: u64,
    /// The integration behind the creator when it is a bot (status.rb:268-281).
    pub integration_id: Option<u64>,
    pub created_at: u64,
}

/// A create request, before validation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewStatus {
    pub repo: RepoId,
    /// Raw sha as given; validated with `GitRPC::Util.valid_full_oid?`.
    pub sha: String,
    pub context: String,
    /// Raw state as given.
    pub state: String,
    pub description: Option<String>,
    pub target_url: Option<String>,
    pub creator_id: u64,
    pub integration_id: Option<u64>,
}

/// The per-sha cap is behind two feature flags in legacy (status.rb:121-126).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PerShaLimit {
    /// Neither flag on: not counted.
    #[default]
    Off,
    /// `commit_status_total_per_sha_limit_monitoring`: counted and logged, not refused.
    Monitor,
    /// `commit_status_total_per_sha_limit_enforcement`: refused at the cap.
    Enforce,
}

/// Counts the limit validations need, read before the insert.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct StatusCounts {
    /// Rows with this repo, sha and context. Note: legacy counts with the
    /// context *before* `normalize_context` strips it, because validation runs
    /// before `before_create` (status.rb:55, 110-113, 365-367).
    pub per_sha_and_context: u64,
    pub per_sha: u64,
}

/// A validated status, ready to insert. `context` is stripped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidStatus {
    pub repo: RepoId,
    pub sha: Oid,
    pub context: String,
    pub state: CommitState,
    pub description: Option<String>,
    pub target_url: Option<String>,
    pub creator_id: u64,
    pub integration_id: Option<u64>,
}

fn valid_full_oid(raw: &str) -> Option<Oid> {
    // `valid_full_oid?` accepts either case; storage keeps lowercase.
    Oid::new(&raw.to_ascii_lowercase())
}

/// The `Status` validations in legacy declaration order (status.rb:62-73), then
/// `normalize_context` (status.rb:365-367).
pub fn validate(new: NewStatus, counts: StatusCounts, per_sha: PerShaLimit) -> Result<ValidStatus, Vec<Invalid>> {
    let mut errs = Vec::new();
    let sha = valid_full_oid(&new.sha);
    if sha.is_none() {
        errs.push(Invalid::new("sha", "must be a valid hex object ID"));
    }
    if !new.context.is_empty() && counts.per_sha_and_context >= MAX_PER_SHA_AND_CONTEXT {
        errs.push(Invalid::new("base", PER_SHA_AND_CONTEXT_MESSAGE));
    }
    if per_sha == PerShaLimit::Enforce && counts.per_sha >= MAX_PER_SHA {
        errs.push(Invalid::new("base", PER_SHA_MESSAGE));
    }
    for (field, value) in [
        ("context", Some(&new.context)),
        ("description", new.description.as_ref()),
        ("target_url", new.target_url.as_ref()),
    ] {
        if value.is_some_and(|v| !unicode3(v)) {
            errs.push(Invalid::new(field, "doesn't accept 4-byte Unicode"));
        }
    }
    if new.sha.is_empty() {
        errs.push(Invalid::new("sha", "can't be blank"));
    }
    // Rails `presence` treats whitespace-only as blank.
    if new.context.trim().is_empty() {
        errs.push(Invalid::new("context", "can't be blank"));
    }
    let state = CommitState::parse(&new.state);
    if state.is_none() {
        errs.push(Invalid::new("state", "is not included in the list"));
    }
    if new.description.as_ref().is_some_and(|d| d.chars().count() > MAX_DESCRIPTION_CHARS) {
        errs.push(Invalid::new("description", "is too long (maximum is 140 characters)"));
    }
    if new.context.chars().count() > MAX_CONTEXT_CHARS {
        errs.push(Invalid::new("context", "is too long (maximum is 255 characters)"));
    }
    if let Some(url) = &new.target_url {
        if url.len() > MAX_TARGET_URL_BYTES {
            // BytesizeValidator divides the byte cap by 4 for the message (bytesize.rb:30).
            errs.push(Invalid::new("target_url", format!("is too long (maximum is {} characters)", MAX_TARGET_URL_BYTES / 4)));
        }
        if !url.is_empty() && !url.starts_with("http") {
            errs.push(Invalid::new("target_url", "must use http(s) scheme"));
        }
    }
    match (sha, state) {
        (Some(sha), Some(state)) if errs.is_empty() => Ok(ValidStatus {
            repo: new.repo,
            sha,
            context: new.context.trim().to_owned(),
            state,
            description: new.description,
            target_url: new.target_url,
            creator_id: new.creator_id,
            integration_id: new.integration_id,
        }),
        _ => Err(errs),
    }
}

/// The current status for each (sha, context): the highest id, returned in id
/// order (domain.rb:555-567, `MAX(id) ... GROUP BY sha, context ORDER BY id`).
pub fn current_by_context<'a>(statuses: impl IntoIterator<Item = &'a CommitStatus>) -> Vec<CommitStatus> {
    let mut latest: BTreeMap<(&str, &str), &CommitStatus> = BTreeMap::new();
    for s in statuses {
        let e = latest.entry((s.sha.as_str(), s.context.as_str())).or_insert(s);
        if s.id > e.id {
            *e = s;
        }
    }
    let mut out: Vec<CommitStatus> = latest.into_values().cloned().collect();
    out.sort_by_key(|s| s.id);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new(context: &str, state: &str) -> NewStatus {
        NewStatus {
            repo: RepoId::new(1).unwrap(),
            sha: "a".repeat(40),
            context: context.into(),
            state: state.into(),
            description: None,
            target_url: None,
            creator_id: 7,
            integration_id: None,
        }
    }

    #[test]
    fn strips_context_and_accepts_known_states() {
        let v = validate(new("  ci ", "success"), StatusCounts::default(), PerShaLimit::Off).unwrap();
        assert_eq!(v.context, "ci");
        let e = validate(new("ci", "expected"), StatusCounts::default(), PerShaLimit::Off).unwrap_err();
        assert_eq!(e, vec![Invalid::new("state", "is not included in the list")]);
    }

    #[test]
    fn limits() {
        let at = StatusCounts { per_sha_and_context: 900, per_sha: 5_000 };
        let e = validate(new("ci", "success"), at, PerShaLimit::Monitor).unwrap_err();
        assert_eq!(e, vec![Invalid::new("base", PER_SHA_AND_CONTEXT_MESSAGE)]);
        let under = StatusCounts { per_sha_and_context: 899, per_sha: 5_000 };
        let e = validate(new("ci", "success"), under, PerShaLimit::Enforce).unwrap_err();
        assert_eq!(e, vec![Invalid::new("base", PER_SHA_MESSAGE)]);
        assert!(validate(new("ci", "success"), under, PerShaLimit::Monitor).is_ok());
    }

    #[test]
    fn field_rules() {
        let mut n = new("ci", "success");
        n.target_url = Some("ftp://x".into());
        n.description = Some("x".repeat(141));
        n.sha = "nothex".into();
        let e = validate(n, StatusCounts::default(), PerShaLimit::Off).unwrap_err();
        let fields: Vec<_> = e.iter().map(|i| i.field).collect();
        assert_eq!(fields, ["sha", "description", "target_url"]);
        let mut n = new("ci\u{1F600}", "success");
        n.target_url = Some(String::new());
        let e = validate(n, StatusCounts::default(), PerShaLimit::Off).unwrap_err();
        assert_eq!(e, vec![Invalid::new("context", "doesn't accept 4-byte Unicode")]);
    }
}
