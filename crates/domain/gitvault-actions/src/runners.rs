//! Self-hosted runners and runner groups: the data model Rails renders, the
//! label rules it applies before calling the runner service, group visibility,
//! and registration/removal token issuance.
//!
//! Runners and groups are stored by the runner service (Launch self-hosted
//! runners / Runner Admin); Rails holds no rows for them
//! (`packages/actions/app/models/actions/runner.rb`, `runner_group.rb`). The
//! registration token, however, is minted by Rails itself: a
//! `SignedAuthToken` for the current user with an owner-specific scope and a
//! one-hour expiry (app/api/repository_runners.rb:46-49). The signing format
//! (`SignedAuthToken::Version3`) is an auth-layer primitive behind
//! `ports::TokenSigner`.

use crate::error::ActionsError;
use crate::{Timestamp, HOUR};

/// Runner status strings (runner.rb:11-15).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunnerStatus {
    Online,
    Offline,
    Idle,
    Active,
    Disabled,
}

impl RunnerStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Online => "online",
            Self::Offline => "offline",
            Self::Idle => "idle",
            Self::Active => "active",
            Self::Disabled => "disabled",
        }
    }
}

/// `SYSTEM_LABEL_TYPE` / `CUSTOM_LABEL_TYPE` (runner.rb:17-18).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelType {
    /// `"system"`: read-only (os, arch, `self-hosted`).
    System,
    /// `"user"`.
    Custom,
}

impl LabelType {
    /// `LABEL_TYPE_MAPPING` (app/api/serializer/actions_runners_dependency.rb:240-243).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "read-only",
            Self::Custom => "custom",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub id: u64,
    pub name: String,
    pub label_type: LabelType,
}

/// Who owns a runner, a group, or a registration token.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RunnerOwner {
    Repository(u64),
    Organization(u64),
    Enterprise(u64),
}

/// `Actions::Runner` (runner.rb:20, 94-111).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Runner {
    pub id: u64,
    pub name: String,
    pub os: String,
    pub arch: Option<String>,
    /// The raw status from the runner service: `Online` or `Offline`.
    pub raw_status: RunnerStatus,
    pub current_parallelism: u32,
    pub labels: Vec<Label>,
    pub runner_group_id: Option<u64>,
    pub inherited: bool,
    pub version: Option<String>,
    pub owner: RunnerOwner,
}

impl Runner {
    /// `status` (runner.rb:113-120): disabled by owner wins; online splits by load.
    pub fn status(&self, repo_runners_disabled_by_owner: bool) -> RunnerStatus {
        if repo_runners_disabled_by_owner {
            return RunnerStatus::Disabled;
        }
        if self.raw_status == RunnerStatus::Online {
            return if self.current_parallelism == 0 { RunnerStatus::Idle } else { RunnerStatus::Active };
        }
        self.raw_status
    }

    /// `remove_custom_label!` checks (runner.rb:321-357). Returns the label id
    /// the runner service should remove.
    pub fn label_to_remove(&self, label_name: &str) -> Result<u64, ActionsError> {
        if label_name.trim().is_empty() {
            return Err(ActionsError::invalid("Label name not provided"));
        }
        let lower = label_name.to_lowercase();
        let found: Vec<&Label> = self.labels.iter().filter(|l| l.name.to_lowercase() == lower).collect();
        match found.as_slice() {
            [] => Err(ActionsError::NotFound),
            [l] if l.label_type == LabelType::System => Err(ActionsError::invalid("Cannot remove read-only label")),
            [l] => Ok(l.id),
            _ => Err(ActionsError::Upstream { message: "Found more than one matching label".into() }),
        }
    }
}

/// Request label sanitising: strip, then drop case-insensitive duplicates
/// keeping the first (actions_runner_labels_helper.rb:33; repository_runners.rb:76).
pub fn sanitize_labels<S: AsRef<str>>(labels: &[S]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    labels
        .iter()
        .map(|l| l.as_ref().trim().to_string())
        .filter(|l| seen.insert(l.to_lowercase()))
        .collect()
}

/// Runner group visibility (runner_groups_client.rb:9-11). Runner Admin's
/// `VISIBILITY_*` and Launch's `PRIVATE` normalise onto these (runner_group.rb:317-322).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupVisibility {
    All,
    Selected,
    /// Legacy Launch value; treated as `All`.
    Private,
}

impl GroupVisibility {
    pub fn as_api(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Selected => "selected",
            Self::Private => "private",
        }
    }

    fn normalized(self) -> Self {
        if self == Self::Private {
            Self::All
        } else {
            self
        }
    }
}

/// `DEFAULT_GROUP_ID` (runner_group.rb:52): the "Default" group created by the
/// actions service.
pub const DEFAULT_GROUP_ID: u64 = 1;

/// `Actions::RunnerGroup` (runner_group.rb:54-110).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunnerGroup {
    pub id: u64,
    pub name: String,
    pub visibility: GroupVisibility,
    pub allow_public: bool,
    pub inherited: bool,
    pub inherited_allow_public: bool,
    /// Repository ids for `Selected` visibility.
    pub selected_repository_ids: Vec<u64>,
    pub selected_workflow_refs: Vec<String>,
    pub restricted_to_workflows: bool,
    pub hosted: bool,
    pub precreated: bool,
    pub owner: RunnerOwner,
}

impl RunnerGroup {
    pub fn is_default(&self) -> bool {
        self.id == DEFAULT_GROUP_ID
    }

    /// `computed_allow_public` (runner_group.rb:113-116).
    pub fn computed_allow_public(&self) -> bool {
        if self.inherited {
            self.allow_public && self.inherited_allow_public
        } else {
            self.allow_public
        }
    }

    /// `runner_group_visible_to_repo?` (runner_group.rb:276-293).
    pub fn visible_to_repo(&self, repository_id: u64, repository_public: bool) -> bool {
        if self.visibility.normalized() == GroupVisibility::Selected
            && !self.selected_repository_ids.contains(&repository_id)
        {
            return false;
        }
        !repository_public || self.computed_allow_public()
    }
}

/// Token lifetime for registration and removal tokens (repository_runners.rb:46, 139).
pub const RUNNER_TOKEN_TTL: i64 = HOUR;

/// `runner_registration_token_scope` per owner type
/// (repository/actions_dependency.rb:246-248, organization/actions_dependency.rb:74-76,
/// business/actions_dependency.rb:68-70). Creation and deletion tokens share it
/// (`runner_creation_token_scope`, `runner_deletion_token_scope`).
pub fn registration_token_scope(owner: RunnerOwner) -> String {
    match owner {
        RunnerOwner::Repository(id) => format!("RegisterActionsRunner:{id}"),
        RunnerOwner::Organization(id) => format!("CreateOrgActionsRunner:{id}"),
        RunnerOwner::Enterprise(id) => format!("CreateBusinessActionsRunner:{id}"),
    }
}

/// Which token is being issued. Both use the same scope and TTL in legacy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunnerTokenKind {
    Registration,
    Removal,
}

/// The issued token (`{ token:, expires_at: }`, repository_runners.rb:49).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunnerToken {
    pub token: String,
    pub expires_at: Timestamp,
}

/// Preconditions for repository-level token issuance (repository_runners.rb:17-22).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RepoRunnerSettings {
    pub repo_runners_enabled: bool,
    pub disabled_by_owner: bool,
    /// The caller authenticated with a remote-auth (runner) token.
    pub using_remote_auth_token: bool,
}

pub fn check_repo_token_issuance(s: RepoRunnerSettings) -> Result<(), ActionsError> {
    if !s.repo_runners_enabled {
        return Err(ActionsError::NotFound);
    }
    if s.disabled_by_owner {
        return Err(ActionsError::forbidden("Repository level self-hosted runners are disabled on this repository"));
    }
    if s.using_remote_auth_token {
        return Err(ActionsError::NotFound);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runner() -> Runner {
        Runner {
            id: 1,
            name: "r".into(),
            os: "linux".into(),
            arch: Some("x64".into()),
            raw_status: RunnerStatus::Online,
            current_parallelism: 0,
            labels: vec![
                Label { id: 1, name: "self-hosted".into(), label_type: LabelType::System },
                Label { id: 2, name: "gpu".into(), label_type: LabelType::Custom },
            ],
            runner_group_id: Some(1),
            inherited: false,
            version: None,
            owner: RunnerOwner::Repository(9),
        }
    }

    #[test]
    fn status() {
        let mut r = runner();
        assert_eq!(r.status(false), RunnerStatus::Idle);
        r.current_parallelism = 1;
        assert_eq!(r.status(false), RunnerStatus::Active);
        assert_eq!(r.status(true), RunnerStatus::Disabled);
        r.raw_status = RunnerStatus::Offline;
        assert_eq!(r.status(false), RunnerStatus::Offline);
    }

    #[test]
    fn labels() {
        let r = runner();
        assert_eq!(r.label_to_remove("GPU"), Ok(2));
        assert_eq!(r.label_to_remove("self-hosted").unwrap_err().message(), "Cannot remove read-only label");
        assert_eq!(r.label_to_remove("nope"), Err(ActionsError::NotFound));
        assert_eq!(r.label_to_remove(" ").unwrap_err().message(), "Label name not provided");
        assert_eq!(sanitize_labels(&[" a ", "A", "b"]), vec!["a".to_string(), "b".to_string()]);
    }

    #[test]
    fn group_visibility() {
        let mut g = RunnerGroup {
            id: 2,
            name: "g".into(),
            visibility: GroupVisibility::Selected,
            allow_public: false,
            inherited: false,
            inherited_allow_public: false,
            selected_repository_ids: vec![5],
            selected_workflow_refs: vec![],
            restricted_to_workflows: false,
            hosted: false,
            precreated: false,
            owner: RunnerOwner::Organization(1),
        };
        assert!(g.visible_to_repo(5, false));
        assert!(!g.visible_to_repo(6, false));
        assert!(!g.visible_to_repo(5, true));
        g.allow_public = true;
        assert!(g.visible_to_repo(5, true));
        g.inherited = true;
        assert!(!g.visible_to_repo(5, true));
        g.visibility = GroupVisibility::Private;
        g.inherited = false;
        assert!(g.visible_to_repo(6, true));
    }

    #[test]
    fn scopes() {
        assert_eq!(registration_token_scope(RunnerOwner::Repository(3)), "RegisterActionsRunner:3");
        assert_eq!(registration_token_scope(RunnerOwner::Organization(3)), "CreateOrgActionsRunner:3");
        assert_eq!(registration_token_scope(RunnerOwner::Enterprise(3)), "CreateBusinessActionsRunner:3");
        let s = RepoRunnerSettings { repo_runners_enabled: true, disabled_by_owner: true, using_remote_auth_token: false };
        assert!(matches!(check_repo_token_issuance(s), Err(ActionsError::Forbidden(_))));
    }
}
