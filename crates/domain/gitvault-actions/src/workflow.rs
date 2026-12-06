//! Workflow files: path rules, the workflow state machine, and the event sets
//! Rails uses to decide whether to ask Launch about an event at all.
//!
//! Legacy: `packages/actions/app/models/actions/workflow.rb` and
//! `packages/actions/app/models/repository/workflows_dependency.rb`. Parsing
//! YAML and matching `on:` filters (branches, paths, types) is Launch's job;
//! Rails only extracts the set of trigger event names (`workflow_triggers`).

use std::collections::BTreeSet;

use crate::error::ActionsError;
use crate::{Timestamp, DAY};

/// `WORKFLOWS_BASE_PATH` (workflow.rb:85).
pub const WORKFLOWS_BASE_PATH: &str = ".gitvault/";
/// `WORKFLOWS_PATH` (workflow.rb:86).
pub const WORKFLOWS_PATH: &str = ".gitvault/workflows/";
/// `WORKFLOWS_LAB_PATH` (workflow.rb:87).
pub const WORKFLOWS_LAB_PATH: &str = ".gitvault/workflows-lab/";
/// `WORKFLOW_PATHS` (workflow.rb:88).
pub const WORKFLOW_PATHS: [&str; 2] = [WORKFLOWS_PATH, WORKFLOWS_LAB_PATH];
/// `DYNAMIC_BASE_PATH` (workflow.rb:99).
pub const DYNAMIC_BASE_PATH: &str = "dynamic/";
/// `REQUIRED_WORKFLOWS_BASE_PATH` (workflow.rb:95).
pub const REQUIRED_WORKFLOWS_BASE_PATH: &str = "required/";
/// `PLACEHOLDER_NAME` (workflow.rb:108).
pub const PLACEHOLDER_NAME: &str = "(Unnamed workflow)";
/// `REPOSITORY_INACTIVITY_THRESHOLD` days (workflow.rb:112).
pub const REPOSITORY_INACTIVITY_THRESHOLD_DAYS: i64 = 60;
/// `INACTIVITY_WARNING_WINDOW` days (workflow.rb:113).
pub const INACTIVITY_WARNING_WINDOW_DAYS: i64 = 7;
/// `WORKFLOW_FILE_LIMIT` (workflows_dependency.rb:17): above this many files the
/// trigger scan gives up.
pub const WORKFLOW_FILE_LIMIT: usize = 60;
/// `MYSQL_TEXT_FIELD_LIMIT` for `workflow_dispatch` inputs JSON (workflows.rb:88-90).
pub const DISPATCH_INPUTS_MAX_BYTES: usize = 65_535;

/// A blob directly in a workflows directory with a `.yml`/`.yaml` name
/// (`yml_files_at_path`, workflows_dependency.rb:144-152; `WORKFLOW_PATHS`).
/// Subdirectories do not count.
pub fn is_workflow_file(path: &str) -> bool {
    WORKFLOW_PATHS.iter().any(|dir| {
        path.strip_prefix(dir)
            .is_some_and(|rest| !rest.contains('/') && (rest.ends_with(".yml") || rest.ends_with(".yaml")))
    })
}

/// `full_path_from_filename` (workflow.rb:115-117).
pub fn full_path_from_filename(filename: &str) -> String {
    if filename.starts_with(WORKFLOWS_PATH) {
        filename.to_string()
    } else {
        format!("{WORKFLOWS_PATH}{filename}")
    }
}

/// `REQUIRED_WORKFLOWS_PATH_METADATA_REGEX` (workflow.rb:94):
/// `\Arequired/[0-9]+/.+[.]{1}y[a]?ml\z`.
pub fn is_required_workflow_metadata_path(path: &str) -> bool {
    let Some(rest) = path.strip_prefix(REQUIRED_WORKFLOWS_BASE_PATH) else { return false };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || rest.as_bytes().get(digits) != Some(&b'/') {
        return false;
    }
    let tail = &rest[digits + 1..];
    let stem = tail.strip_suffix(".yml").or_else(|| tail.strip_suffix(".yaml"));
    stem.is_some_and(|s| !s.is_empty() && !s.contains('\n'))
}

/// `Workflow.url_safe_name` (workflow.rb:203-205).
pub fn url_safe_name(name: &str) -> String {
    name.replace('\n', "%0A")
}

/// `Actions::Workflow.state` (workflow.rb:32).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WorkflowState {
    Active,
    Deleted,
    DisabledFork,
    DisabledInactivity,
    DisabledManually,
    DisabledAdmin,
}

impl WorkflowState {
    pub fn db_value(self) -> u8 {
        match self {
            Self::Active => 0,
            Self::Deleted => 1,
            Self::DisabledFork => 2,
            Self::DisabledInactivity => 3,
            Self::DisabledManually => 4,
            Self::DisabledAdmin => 5,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Deleted => "deleted",
            Self::DisabledFork => "disabled_fork",
            Self::DisabledInactivity => "disabled_inactivity",
            Self::DisabledManually => "disabled_manually",
            Self::DisabledAdmin => "disabled_admin",
        }
    }

    fn is_disabled_variant(self) -> bool {
        matches!(self, Self::DisabledFork | Self::DisabledInactivity | Self::DisabledManually | Self::DisabledAdmin)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workflow {
    pub id: u64,
    pub repository_id: u64,
    pub path: String,
    pub name: String,
    pub state: WorkflowState,
    /// > 0 for required workflows (workflow.rb:308-310).
    pub imposer_repository_id: u64,
    pub present_in_default_branch: bool,
    pub enabled_at: Option<Timestamp>,
    pub disabled_at: Option<Timestamp>,
}

/// Facts about the repository the workflow rules need.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RepoActivity {
    pub public: bool,
    pub fork: bool,
    pub updated_at: Option<Timestamp>,
    pub pushed_at: Option<Timestamp>,
    pub enterprise: bool,
}

/// The ways enable/disable can be refused (workflow.rb:449-497, app/api/workflows.rb:134-161).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateChangeRefusal {
    CannotBeEnabled,
    NotActive,
    CannotBeDisabled,
}

impl Workflow {
    /// `dynamic?` (workflow.rb:694-696).
    pub fn dynamic(&self) -> bool {
        self.path.starts_with(DYNAMIC_BASE_PATH)
    }

    /// `required?` (workflow.rb:308-310).
    pub fn required(&self) -> bool {
        self.imposer_repository_id > 0
    }

    /// `lab?` (workflow.rb:250-252).
    pub fn lab(&self) -> bool {
        self.path.starts_with(WORKFLOWS_LAB_PATH)
    }

    /// `disableable?` (workflow.rb:365-370): Launch ignores state for dynamic and
    /// required workflows.
    pub fn disableable(&self) -> bool {
        !(self.dynamic() || self.required())
    }

    /// `disabled?` (workflow.rb:359-363).
    pub fn disabled(&self) -> bool {
        self.disableable() && self.state.is_disabled_variant()
    }

    /// `latest_timestamp` (workflow.rb:527-529).
    pub fn latest_timestamp(&self, repo: &RepoActivity) -> Timestamp {
        [repo.updated_at, repo.pushed_at, self.enabled_at].into_iter().flatten().max().unwrap_or(0)
    }

    /// `within_churning_threshold?` (workflow.rb:531-533).
    pub fn within_churning_threshold(&self, repo: &RepoActivity, now: Timestamp) -> bool {
        self.latest_timestamp(repo) < now - (REPOSITORY_INACTIVITY_THRESHOLD_DAYS - INACTIVITY_WARNING_WINDOW_DAYS) * DAY
    }

    /// `churning?` (workflow.rb:535-541). `has_schedule_trigger` comes from the parsed file.
    pub fn churning(&self, repo: &RepoActivity, has_schedule_trigger: bool, now: Timestamp) -> bool {
        !repo.enterprise && repo.public && self.within_churning_threshold(repo, now) && has_schedule_trigger
    }

    /// `enable` (workflow.rb:449-461).
    pub fn enable(&mut self, churning: bool, now: Timestamp) -> Result<(), StateChangeRefusal> {
        if self.state == WorkflowState::DisabledAdmin {
            return Err(StateChangeRefusal::CannotBeEnabled);
        }
        if !(self.disabled() || churning || self.state == WorkflowState::Active) {
            return Err(StateChangeRefusal::CannotBeEnabled);
        }
        self.state = WorkflowState::Active;
        self.enabled_at = Some(now);
        Ok(())
    }

    /// `disable` (workflow.rb:463-475).
    pub fn disable(&mut self) -> Result<(), StateChangeRefusal> {
        if self.state != WorkflowState::Active {
            return Err(StateChangeRefusal::NotActive);
        }
        if !self.disableable() {
            return Err(StateChangeRefusal::CannotBeDisabled);
        }
        self.state = WorkflowState::DisabledManually;
        Ok(())
    }

    /// `admin_disable` (workflow.rb:477-488).
    pub fn admin_disable(&mut self, now: Timestamp) -> Result<(), StateChangeRefusal> {
        if !self.disableable() {
            return Err(StateChangeRefusal::CannotBeDisabled);
        }
        self.state = WorkflowState::DisabledAdmin;
        self.disabled_at = Some(now);
        Ok(())
    }

    /// `admin_enable` (workflow.rb:490-501).
    pub fn admin_enable(&mut self, now: Timestamp) -> Result<(), StateChangeRefusal> {
        if self.state != WorkflowState::DisabledAdmin {
            return Err(StateChangeRefusal::CannotBeEnabled);
        }
        self.state = WorkflowState::Active;
        self.enabled_at = Some(now);
        Ok(())
    }
}

/// `PUT .../enable` error mapping (app/api/workflows.rb:132-139).
pub fn enable_api(workflow: &mut Workflow, churning: bool, now: Timestamp) -> Result<(), ActionsError> {
    let was_admin = workflow.state == WorkflowState::DisabledAdmin;
    workflow.enable(churning, now).map_err(|_| {
        if was_admin {
            ActionsError::forbidden(
                "GitVault Actions is currently disabled for this workflow. Please contact GitVault Support for assistance.",
            )
        } else {
            ActionsError::forbidden("Unable to enable a workflow that is not active.")
        }
    })
}

/// `PUT .../disable` error mapping (app/api/workflows.rb:156-161).
pub fn disable_api(workflow: &mut Workflow) -> Result<(), ActionsError> {
    if !workflow.disableable() {
        return Err(ActionsError::invalid("Unable to disable this workflow."));
    }
    workflow.disable().map_err(|_| ActionsError::forbidden("Unable to disable a workflow that is not active."))
}

/// `workflow_dispatch` refusals Rails checks before calling Launch (app/api/workflows.rb:72-90).
pub fn check_dispatch(workflow: &Workflow, has_dispatch_trigger: bool, inputs_json_len: usize) -> Result<(), ActionsError> {
    if workflow.disabled() {
        return Err(ActionsError::invalid("Cannot trigger a 'workflow_dispatch' on a disabled workflow"));
    }
    if !has_dispatch_trigger {
        return Err(ActionsError::invalid("Workflow does not have 'workflow_dispatch' trigger"));
    }
    if inputs_json_len > DISPATCH_INPUTS_MAX_BYTES {
        return Err(ActionsError::invalid("inputs are too large."));
    }
    Ok(())
}

/// Input to `create_or_update_workflow` (workflow.rb:379-447).
#[derive(Clone, Debug)]
pub struct UpsertWorkflow<'a> {
    pub path: &'a str,
    /// `None` when the caller does not pass a state (e.g. check-suite run creation).
    pub state: Option<WorkflowState>,
    /// The triggering event name, if any.
    pub event: Option<&'a str>,
    pub imposer_repository_id: u64,
    /// `actions_preserve_workflow_disable_intent` (workflow.rb:197-199).
    pub preserve_disable_intent: bool,
}

/// The state `create_or_update_workflow` writes (workflow.rb:409-433), and
/// whether the inactivity-disabled email (and Launch schedule deletion) is due.
pub fn upsert_state(
    existing: Option<&Workflow>,
    input: &UpsertWorkflow<'_>,
    repo: &RepoActivity,
    now: Timestamp,
) -> (WorkflowState, bool) {
    let mut state = input.state.unwrap_or(WorkflowState::Active);
    if input.imposer_repository_id == 0
        && !(input.path.starts_with(WORKFLOWS_BASE_PATH) || input.path.starts_with(DYNAMIC_BASE_PATH))
    {
        state = WorkflowState::Deleted;
    }
    let mut disabled_email = false;
    if input.event == Some("schedule") && repo.public && !repo.enterprise {
        let latest = existing.map_or(0, |w| w.latest_timestamp(repo));
        if latest < now - REPOSITORY_INACTIVITY_THRESHOLD_DAYS * DAY {
            state = WorkflowState::DisabledInactivity;
            disabled_email = existing.is_none_or(|w| w.state != state);
        }
    }
    if let Some(w) = existing {
        if input.preserve_disable_intent
            && input.state.is_none()
            && matches!(w.state, WorkflowState::DisabledManually | WorkflowState::DisabledAdmin)
        {
            state = w.state;
        }
    }
    (state, disabled_email)
}

/// The state `persist_existing_workflows` gives each default-branch workflow
/// (workflows_dependency.rb:86-94).
pub fn persisted_state(existing: Option<&Workflow>, repo: &RepoActivity, has_schedule_trigger: bool, disable_scheduled_on_fork: bool) -> WorkflowState {
    if disable_scheduled_on_fork && repo.public && repo.fork && has_schedule_trigger {
        return WorkflowState::DisabledFork;
    }
    match existing {
        Some(w) if matches!(w.state, WorkflowState::DisabledManually | WorkflowState::DisabledAdmin) => w.state,
        _ => WorkflowState::Active,
    }
}

/// `DEFAULT_BRANCH_EVENTS` (workflows_dependency.rb:11).
pub const DEFAULT_BRANCH_EVENTS: &[&str] = &[
    "branch_protection_rule", "check_run", "check_suite", "delete", "discussion", "discussion_comment", "fork",
    "gollum", "issue_comment", "issues", "label", "milestone", "page_build", "project", "project_card",
    "project_column", "public", "repository_dispatch", "status", "watch", "workflow_run",
];
/// `NON_DEFAULT_BRANCH_EVENTS` (workflows_dependency.rb:12).
pub const NON_DEFAULT_BRANCH_EVENTS: &[&str] = &[
    "create", "deployment", "deployment_status", "merge_group", "pull_request", "pull_request_review",
    "pull_request_review_comment", "push", "registry_package", "release", "workflow_dispatch",
];
/// `NON_STANDARD_EVENTS` (workflows_dependency.rb:13).
pub const NON_STANDARD_EVENTS: &[&str] = &["image_version", "pull_request_target", "schedule", "workflow_call"];

/// `ALL_EVENTS` membership (workflows_dependency.rb:14).
pub fn is_known_event(event: &str) -> bool {
    DEFAULT_BRANCH_EVENTS.contains(&event) || NON_DEFAULT_BRANCH_EVENTS.contains(&event) || NON_STANDARD_EVENTS.contains(&event)
}

/// `has_workflow_trigger_for?` (workflows_dependency.rb:121-140). The only
/// event matching Rails does: events tied to the default branch are forwarded
/// only if some default-branch workflow lists them. `triggers` is `None` when
/// the scan failed or there is no workflows tree; legacy then answers `false`
/// for a missing tree and `true` on error, which the caller decides.
pub fn has_workflow_trigger_for(event: &str, default_branch_triggers: Option<&BTreeSet<String>>) -> bool {
    if !DEFAULT_BRANCH_EVENTS.contains(&event) {
        return true;
    }
    default_branch_triggers.is_some_and(|t| t.contains(event))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Timestamp = 1_700_000_000;

    fn wf(state: WorkflowState) -> Workflow {
        Workflow {
            id: 1,
            repository_id: 1,
            path: ".gitvault/workflows/ci.yml".into(),
            name: "CI".into(),
            state,
            imposer_repository_id: 0,
            present_in_default_branch: true,
            enabled_at: None,
            disabled_at: None,
        }
    }

    fn repo() -> RepoActivity {
        RepoActivity { public: true, fork: false, updated_at: Some(NOW), pushed_at: None, enterprise: false }
    }

    #[test]
    fn paths() {
        assert!(is_workflow_file(".gitvault/workflows/ci.yml"));
        assert!(is_workflow_file(".gitvault/workflows-lab/ci.yaml"));
        assert!(!is_workflow_file(".gitvault/workflows/sub/ci.yml"));
        assert!(!is_workflow_file(".gitvault/workflows/ci.json"));
        assert!(!is_workflow_file(".github/workflows/ci.yml"));
        assert_eq!(full_path_from_filename("ci.yml"), ".gitvault/workflows/ci.yml");
        assert!(is_required_workflow_metadata_path("required/1234/required_workflows/test.yml"));
        assert!(!is_required_workflow_metadata_path("required/abc/test.yml"));
        assert_eq!(url_safe_name("a\nb"), "a%0Ab");
    }

    #[test]
    fn enable_disable() {
        let mut w = wf(WorkflowState::Active);
        w.disable().unwrap();
        assert_eq!(w.state, WorkflowState::DisabledManually);
        assert_eq!(w.disable(), Err(StateChangeRefusal::NotActive));
        w.enable(false, NOW).unwrap();
        assert_eq!(w.enabled_at, Some(NOW));

        let mut w = wf(WorkflowState::DisabledAdmin);
        assert_eq!(
            enable_api(&mut w, false, NOW).unwrap_err().message(),
            "GitVault Actions is currently disabled for this workflow. Please contact GitVault Support for assistance."
        );
        w.admin_enable(NOW).unwrap();

        let mut w = wf(WorkflowState::Deleted);
        assert_eq!(enable_api(&mut w, false, NOW).unwrap_err().message(), "Unable to enable a workflow that is not active.");

        let mut w = wf(WorkflowState::Active);
        w.path = "dynamic/pages/x".into();
        assert!(!w.disabled());
        assert_eq!(disable_api(&mut w).unwrap_err().message(), "Unable to disable this workflow.");
    }

    #[test]
    fn upsert_rules() {
        let input = UpsertWorkflow { path: "other/ci.yml", state: None, event: None, imposer_repository_id: 0, preserve_disable_intent: false };
        assert_eq!(upsert_state(None, &input, &repo(), NOW).0, WorkflowState::Deleted);

        let stale = RepoActivity { updated_at: Some(NOW - 61 * DAY), ..repo() };
        let existing = wf(WorkflowState::Active);
        let input = UpsertWorkflow { path: ".gitvault/workflows/ci.yml", event: Some("schedule"), ..input };
        assert_eq!(upsert_state(Some(&existing), &input, &stale, NOW), (WorkflowState::DisabledInactivity, true));

        let manual = wf(WorkflowState::DisabledManually);
        let keep = UpsertWorkflow { event: None, preserve_disable_intent: true, ..input };
        assert_eq!(upsert_state(Some(&manual), &keep, &repo(), NOW).0, WorkflowState::DisabledManually);
    }

    #[test]
    fn persisted_state_rules() {
        let fork = RepoActivity { fork: true, ..repo() };
        assert_eq!(persisted_state(None, &fork, true, true), WorkflowState::DisabledFork);
        assert_eq!(persisted_state(Some(&wf(WorkflowState::DisabledAdmin)), &repo(), false, false), WorkflowState::DisabledAdmin);
        assert_eq!(persisted_state(Some(&wf(WorkflowState::DisabledInactivity)), &repo(), false, false), WorkflowState::Active);
    }

    #[test]
    fn churning_window() {
        let w = wf(WorkflowState::Active);
        let r = RepoActivity { updated_at: Some(NOW - 54 * DAY), ..repo() };
        assert!(w.churning(&r, true, NOW));
        assert!(!w.churning(&r, false, NOW));
    }

    #[test]
    fn trigger_matching() {
        assert!(has_workflow_trigger_for("push", None));
        let t: BTreeSet<String> = ["issues".to_string()].into();
        assert!(has_workflow_trigger_for("issues", Some(&t)));
        assert!(!has_workflow_trigger_for("watch", Some(&t)));
        assert!(is_known_event("pull_request_target"));
    }

    #[test]
    fn dispatch() {
        let w = wf(WorkflowState::Active);
        assert!(check_dispatch(&w, true, 10).is_ok());
        assert_eq!(check_dispatch(&w, false, 10).unwrap_err().message(), "Workflow does not have 'workflow_dispatch' trigger");
    }
}
