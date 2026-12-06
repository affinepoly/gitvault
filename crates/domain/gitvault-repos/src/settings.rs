//! Repository settings that legacy keeps in configuration entries rather
//! than on the `repositories` row: discussions (`Configurable::DiscussionsEnablement`,
//! key `discussions.enable`) and the pull request merge settings
//! (`Repository::PullRequestDependency#update_merge_settings`,
//! pull_request_dependency.rb:194-420).
//!
//! [`RepoSettings::defaults`] are legacy's values for a repository with no
//! entries; [`MergeSettingsUpdate::apply`] ports
//! `validate_merge_settings_update!` and the update.

use std::collections::HashMap;
use std::sync::Mutex;

use gitvault_core::RepoId;

/// `Configurable::SquashMergeCommitTitle::VALUES`.
pub const SQUASH_TITLE_VALUES: [&str; 2] = ["PR_TITLE", "COMMIT_OR_PR_TITLE"];
/// `Configurable::SquashMergeCommitMessage::VALUES`.
pub const SQUASH_MESSAGE_VALUES: [&str; 3] = ["PR_BODY", "COMMIT_MESSAGES", "BLANK"];
/// `Configurable::MergeCommitTitle::VALUES`.
pub const MERGE_TITLE_VALUES: [&str; 2] = ["PR_TITLE", "MERGE_MESSAGE"];
/// `Configurable::MergeCommitMessage::VALUES`.
pub const MERGE_MESSAGE_VALUES: [&str; 3] = ["PR_BODY", "PR_TITLE", "BLANK"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoSettings {
    /// `discussions_on?`.
    pub has_discussions: bool,
    pub allow_merge_commit: bool,
    pub allow_squash_merge: bool,
    pub allow_rebase_merge: bool,
    pub allow_auto_merge: bool,
    pub delete_branch_on_merge: bool,
    pub allow_update_branch: bool,
    pub use_squash_pr_title_as_default: bool,
    pub squash_merge_commit_title: &'static str,
    pub squash_merge_commit_message: &'static str,
    pub merge_commit_title: &'static str,
    pub merge_commit_message: &'static str,
}

impl RepoSettings {
    /// Legacy's values with no configuration entries
    /// (create_repository_orchestration.rb:71-83).
    pub fn defaults() -> Self {
        Self {
            has_discussions: false,
            allow_merge_commit: true,
            allow_squash_merge: true,
            allow_rebase_merge: true,
            allow_auto_merge: false,
            delete_branch_on_merge: false,
            allow_update_branch: false,
            use_squash_pr_title_as_default: false,
            squash_merge_commit_title: "COMMIT_OR_PR_TITLE",
            squash_merge_commit_message: "COMMIT_MESSAGES",
            merge_commit_title: "MERGE_MESSAGE",
            merge_commit_message: "PR_TITLE",
        }
    }
}

impl Default for RepoSettings {
    fn default() -> Self {
        Self::defaults()
    }
}

/// `Repository::PullRequestDependency::MergeMethodError`: the reason symbol
/// and message (pull_request_dependency.rb:20-50).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeMethodError {
    ProtectedBranchPolicy,
    NoMergeMethod,
    NoSquashMergeStrategy,
    InvalidSquashCommitSettingCombo,
    InvalidMergeCommitSettingCombo,
    NoMergeStrategy,
}

impl MergeMethodError {
    pub fn reason(self) -> &'static str {
        match self {
            Self::ProtectedBranchPolicy => "protected_branch_policy",
            Self::NoMergeMethod => "no_merge_method",
            Self::NoSquashMergeStrategy => "no_squash_merge_strategy",
            Self::InvalidSquashCommitSettingCombo => "invalid_squash_commit_setting_combo",
            Self::InvalidMergeCommitSettingCombo => "invalid_merge_commit_setting_combo",
            Self::NoMergeStrategy => "no_merge_strategy",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::ProtectedBranchPolicy => "Sorry, you need to allow either squash or rebase merge strategies, or both.",
            Self::NoMergeMethod => "Sorry, you need to allow at least one merge strategy.",
            Self::NoSquashMergeStrategy => "Sorry, you need to allow the squash merge strategy in order to set the default squash commit message title or message.",
            Self::InvalidSquashCommitSettingCombo => "Sorry, invalid setting combination. The following are valid combinations for the squash commit title and message: PR_TITLE and PR_BODY, PR_TITLE and BLANK, PR_TITLE and COMMIT_MESSAGES, COMMIT_OR_PR_TITLE and COMMIT_MESSAGES.",
            Self::InvalidMergeCommitSettingCombo => "Sorry, invalid setting combination. The following are valid combinations for the merge commit title and message: PR_TITLE and PR_BODY, PR_TITLE and BLANK, MERGE_MESSAGE and PR_TITLE.",
            Self::NoMergeStrategy => "Sorry, you need to allow the merge commit strategy in order to set the default merge commit message title and message.",
        }
    }
}

/// The merge settings a request names; `None` keeps the current value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergeSettingsUpdate {
    pub allow_merge_commit: Option<bool>,
    pub allow_squash_merge: Option<bool>,
    pub allow_rebase_merge: Option<bool>,
    pub allow_auto_merge: Option<bool>,
    pub delete_branch_on_merge: Option<bool>,
    pub allow_update_branch: Option<bool>,
    pub use_squash_pr_title_as_default: Option<bool>,
    pub squash_merge_commit_title: Option<String>,
    pub squash_merge_commit_message: Option<String>,
    pub merge_commit_title: Option<String>,
    pub merge_commit_message: Option<String>,
}

fn known(values: &[&'static str], v: &str) -> Option<&'static str> {
    values.iter().copied().find(|x| *x == v)
}

impl MergeSettingsUpdate {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// `update_merge_settings` with `validate_merge_settings_update!`
    /// (pull_request_dependency.rb:194-262). `linear_history_required`: a
    /// protected branch of the repository requires linear history.
    pub fn apply(&self, current: &RepoSettings, linear_history_required: bool) -> Result<RepoSettings, MergeMethodError> {
        let merge = self.allow_merge_commit.unwrap_or(current.allow_merge_commit);
        let squash = self.allow_squash_merge.unwrap_or(current.allow_squash_merge);
        let rebase = self.allow_rebase_merge.unwrap_or(current.allow_rebase_merge);
        if merge && !squash && !rebase && linear_history_required {
            return Err(MergeMethodError::ProtectedBranchPolicy);
        }
        if !merge && !squash && !rebase {
            return Err(MergeMethodError::NoMergeMethod);
        }
        let (sq_title, sq_message) = (self.squash_merge_commit_title.as_deref(), self.squash_merge_commit_message.as_deref());
        if sq_title.is_some() || sq_message.is_some() {
            let updated = sq_title.is_some_and(|t| t != current.squash_merge_commit_title)
                || sq_message.is_some_and(|m| m != current.squash_merge_commit_message);
            if !squash && updated {
                return Err(MergeMethodError::NoSquashMergeStrategy);
            }
            let bad = |v: Option<&str>, values: &[&'static str]| v.is_some_and(|v| known(values, v).is_none());
            if bad(sq_title, &SQUASH_TITLE_VALUES) || bad(sq_message, &SQUASH_MESSAGE_VALUES) {
                return Err(MergeMethodError::InvalidSquashCommitSettingCombo);
            }
            if matches!(sq_message, Some("PR_BODY" | "BLANK")) && sq_title != Some("PR_TITLE") {
                return Err(MergeMethodError::InvalidSquashCommitSettingCombo);
            }
            if sq_title == Some("COMMIT_OR_PR_TITLE") && sq_message != Some("COMMIT_MESSAGES") {
                return Err(MergeMethodError::InvalidSquashCommitSettingCombo);
            }
        }
        let (m_title, m_message) = (self.merge_commit_title.as_deref(), self.merge_commit_message.as_deref());
        if m_title.is_some() || m_message.is_some() {
            let updated = m_title.is_some_and(|t| t != current.merge_commit_title)
                || m_message.is_some_and(|m| m != current.merge_commit_message);
            if !merge && updated {
                return Err(MergeMethodError::NoMergeStrategy);
            }
            let ok = |v: Option<&str>, values: &[&'static str]| v.is_some_and(|v| known(values, v).is_some());
            if !ok(m_title, &MERGE_TITLE_VALUES) || !ok(m_message, &MERGE_MESSAGE_VALUES) {
                return Err(MergeMethodError::InvalidMergeCommitSettingCombo);
            }
            if matches!(m_message, Some("PR_BODY" | "BLANK")) && m_title != Some("PR_TITLE") {
                return Err(MergeMethodError::InvalidMergeCommitSettingCombo);
            }
            if m_title == Some("MERGE_MESSAGE") && m_message != Some("PR_TITLE") {
                return Err(MergeMethodError::InvalidMergeCommitSettingCombo);
            }
            if m_title == Some("PR_TITLE") && matches!(m_message, None | Some("PR_TITLE")) {
                return Err(MergeMethodError::InvalidMergeCommitSettingCombo);
            }
        }
        let mut next = current.clone();
        next.allow_merge_commit = merge;
        next.allow_squash_merge = squash;
        next.allow_rebase_merge = rebase;
        next.allow_auto_merge = self.allow_auto_merge.unwrap_or(current.allow_auto_merge);
        next.delete_branch_on_merge = self.delete_branch_on_merge.unwrap_or(current.delete_branch_on_merge);
        next.allow_update_branch = self.allow_update_branch.unwrap_or(current.allow_update_branch);
        next.use_squash_pr_title_as_default =
            self.use_squash_pr_title_as_default.unwrap_or(current.use_squash_pr_title_as_default);
        if let Some(v) = sq_title.and_then(|v| known(&SQUASH_TITLE_VALUES, v)) {
            next.squash_merge_commit_title = v;
        }
        if let Some(v) = sq_message.and_then(|v| known(&SQUASH_MESSAGE_VALUES, v)) {
            next.squash_merge_commit_message = v;
        }
        if let Some(v) = m_title.and_then(|v| known(&MERGE_TITLE_VALUES, v)) {
            next.merge_commit_title = v;
        }
        if let Some(v) = m_message.and_then(|v| known(&MERGE_MESSAGE_VALUES, v)) {
            next.merge_commit_message = v;
        }
        Ok(next)
    }
}

/// In-memory settings per repository (absent = [`RepoSettings::defaults`]).
#[derive(Default)]
pub struct MemRepoSettings {
    rows: Mutex<HashMap<RepoId, RepoSettings>>,
}

impl MemRepoSettings {
    pub fn get(&self, repo: RepoId) -> RepoSettings {
        self.rows.lock().unwrap().get(&repo).cloned().unwrap_or_default()
    }

    pub fn put(&self, repo: RepoId, settings: RepoSettings) {
        self.rows.lock().unwrap().insert(repo, settings);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn upd() -> MergeSettingsUpdate {
        MergeSettingsUpdate::default()
    }

    #[test]
    fn at_least_one_merge_method() {
        let d = RepoSettings::defaults();
        let u = MergeSettingsUpdate { allow_merge_commit: Some(false), allow_squash_merge: Some(false), allow_rebase_merge: Some(false), ..upd() };
        assert_eq!(u.apply(&d, false), Err(MergeMethodError::NoMergeMethod));
        let u = MergeSettingsUpdate { allow_squash_merge: Some(false), allow_rebase_merge: Some(false), ..upd() };
        assert_eq!(u.apply(&d, true), Err(MergeMethodError::ProtectedBranchPolicy));
        let next = u.apply(&d, false).unwrap();
        assert!(next.allow_merge_commit && !next.allow_squash_merge && !next.allow_rebase_merge);
    }

    #[test]
    fn commit_message_combinations() {
        let d = RepoSettings::defaults();
        let sq = |t: Option<&str>, m: Option<&str>| MergeSettingsUpdate {
            squash_merge_commit_title: t.map(Into::into),
            squash_merge_commit_message: m.map(Into::into),
            ..upd()
        };
        assert!(sq(Some("PR_TITLE"), Some("PR_BODY")).apply(&d, false).is_ok());
        assert_eq!(sq(None, Some("BLANK")).apply(&d, false), Err(MergeMethodError::InvalidSquashCommitSettingCombo));
        assert_eq!(sq(Some("COMMIT_OR_PR_TITLE"), Some("PR_BODY")).apply(&d, false), Err(MergeMethodError::InvalidSquashCommitSettingCombo));
        assert_eq!(sq(Some("NOPE"), None).apply(&d, false), Err(MergeMethodError::InvalidSquashCommitSettingCombo));
        let mc = |t: &str, m: Option<&str>| MergeSettingsUpdate {
            merge_commit_title: Some(t.into()),
            merge_commit_message: m.map(Into::into),
            ..upd()
        };
        let next = mc("PR_TITLE", Some("PR_BODY")).apply(&d, false).unwrap();
        assert_eq!((next.merge_commit_title, next.merge_commit_message), ("PR_TITLE", "PR_BODY"));
        assert_eq!(mc("PR_TITLE", None).apply(&d, false), Err(MergeMethodError::InvalidMergeCommitSettingCombo));
        let off = MergeSettingsUpdate { allow_merge_commit: Some(false), ..mc("PR_TITLE", Some("BLANK")) };
        assert_eq!(off.apply(&d, false), Err(MergeMethodError::NoMergeStrategy));
    }
}
