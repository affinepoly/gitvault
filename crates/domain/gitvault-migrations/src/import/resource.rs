//! `MigratableResource` (`packages/import_export/app/models/migratable_resource.rb`)
//! and the per-model table of `MigratableModels::MIGRATABLE_MODELS`
//! (`lib/github/migrator/migratable_models.rb:155-330`).

/// A mapping action (and the pending state it leaves the resource in).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    Map,
    Rename,
    MapOrRename,
    Merge,
    Conflict,
    Skip,
}

impl Action {
    pub fn name(self) -> &'static str {
        match self {
            Self::Map => "map",
            Self::Rename => "rename",
            Self::MapOrRename => "map_or_rename",
            Self::Merge => "merge",
            Self::Conflict => "conflict",
            Self::Skip => "skip",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Self::Map, Self::Rename, Self::MapOrRename, Self::Merge, Self::Conflict, Self::Skip]
            .into_iter()
            .find(|a| a.name() == s)
    }
}

/// `MigratableResource.states`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResourceState {
    Export,
    Import,
    Map,
    Rename,
    Merge,
    Conflict,
    Skip,
    Exported,
    Imported,
    Mapped,
    Renamed,
    Merged,
    Skipped,
    FailedExport,
    FailedImport,
    FailedMap,
    FailedRename,
    FailedMerge,
    FailedSkip,
}

impl ResourceState {
    pub fn value(self) -> u8 {
        use ResourceState::*;
        match self {
            Export => 0,
            Import => 1,
            Map => 2,
            Rename => 3,
            Merge => 4,
            Conflict => 5,
            Skip => 6,
            Exported => 10,
            Imported => 11,
            Mapped => 12,
            Renamed => 13,
            Merged => 14,
            Skipped => 15,
            FailedExport => 20,
            FailedImport => 21,
            FailedMap => 22,
            FailedRename => 23,
            FailedMerge => 24,
            FailedSkip => 25,
        }
    }

    /// `FINAL_STATES`.
    pub fn is_final(self) -> bool {
        self.value() >= 10
    }

    /// `MAPPED_STATES` (`map rename merge skip`).
    pub fn is_mapped(self) -> bool {
        matches!(self, Self::Map | Self::Rename | Self::Merge | Self::Skip)
    }

    /// The pending state for a mapping action (`migratable_resource.state = action`).
    pub fn from_action(a: Action) -> Self {
        match a {
            Action::Map => Self::Map,
            Action::Rename => Self::Rename,
            Action::Merge => Self::Merge,
            Action::Conflict => Self::Conflict,
            Action::Skip => Self::Skip,
            // Never stored: the mapper resolves it to map or rename first.
            Action::MapOrRename => Self::Map,
        }
    }
}

/// A row of `migratable_resources`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigratableResource {
    pub guid: String,
    pub model_type: Option<String>,
    pub source_url: String,
    pub target_url: Option<String>,
    pub state: ResourceState,
    pub model_id: Option<u64>,
    pub warning: Option<String>,
}

impl MigratableResource {
    pub fn new(guid: &str, model_type: &str, source_url: &str) -> Self {
        Self {
            guid: guid.into(),
            model_type: Some(model_type.into()),
            source_url: source_url.into(),
            target_url: None,
            state: ResourceState::Import,
            model_id: None,
            warning: None,
        }
    }

    pub fn is_skip(&self) -> bool {
        self.state == ResourceState::Skip
    }
}

/// An entry of `MIGRATABLE_MODELS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MigratableModel {
    pub model_type: &'static str,
    pub plural: &'static str,
    pub mapping_actions: &'static [Action],
    pub recommended_action: Option<Action>,
    pub cache_url_lookups: bool,
    /// Has an importer (`ImportPreparer` only reads these).
    pub importable: bool,
}

impl MigratableModel {
    /// `check_for_conflicts?`: any action besides `map`.
    pub fn check_for_conflicts(&self) -> bool {
        self.mapping_actions.iter().any(|a| *a != Action::Map)
    }
}

use Action::*;

/// `USER_MAPPING_ACTIONS` outside GitVault Enterprise; GHES has no `skip`
/// (no mannequins).
pub const USER_MAPPING_ACTIONS: &[Action] = &[Map, Rename, MapOrRename, Conflict, Skip];
pub const USER_MAPPING_ACTIONS_ENTERPRISE: &[Action] = &[Map, Rename, MapOrRename, Conflict];

const fn m(
    model_type: &'static str,
    plural: &'static str,
    mapping_actions: &'static [Action],
    recommended_action: Option<Action>,
    cache_url_lookups: bool,
    importable: bool,
) -> MigratableModel {
    MigratableModel { model_type, plural, mapping_actions, recommended_action, cache_url_lookups, importable }
}

/// In migration order.
pub const MIGRATABLE_MODELS: &[MigratableModel] = &[
    m("user", "users", USER_MAPPING_ACTIONS, Some(Map), true, true),
    m("bot", "bots", USER_MAPPING_ACTIONS, Some(Map), true, false),
    m("organization", "organizations", &[Map, Rename, Conflict], Some(Map), true, true),
    m("repository", "repositories", &[Map, Rename], Some(Rename), true, true),
    m("repository_advisory", "repository_advisories", &[Map], None, false, false),
    m("team", "teams", &[Map, Merge], Some(Merge), true, true),
    m("protected_branch", "protected_branches", &[Map], None, true, true),
    m("milestone", "milestones", &[Map], None, true, true),
    m("issue", "issues", &[Map], None, true, true),
    m("pull_request", "pull_requests", &[Map], None, true, true),
    m("project", "projects", &[Map, Rename, Merge, Conflict], Some(Merge), true, true),
    m("pull_request_review", "pull_request_reviews", &[Map], None, false, true),
    m("pull_request_review_thread", "pull_request_review_threads", &[Map], None, false, false),
    m("pull_request_review_comment", "pull_request_review_comments", &[Map], None, false, true),
    m("commit_comment", "commit_comments", &[Map], None, false, true),
    m("issue_comment", "issue_comments", &[Map], None, false, true),
    m("issue_event", "issue_events", &[Map], None, false, true),
    m("attachment", "attachments", &[Map], None, false, true),
    m("release", "releases", &[Map], None, false, true),
    m("repository_file", "repository_files", &[Map], None, false, true),
    m("discussion", "discussions", &[Map], None, false, false),
    m("discussion_category", "discussion_categories", &[Map], None, false, false),
    m("discussion_comment", "discussion_comments", &[Map], None, false, false),
];

/// `migratable_model_for(model_type)`. `enterprise` drops `skip` from the
/// user models.
pub fn migratable_model_for(model_type: &str, enterprise: bool) -> Option<MigratableModel> {
    let mut mm = *MIGRATABLE_MODELS.iter().find(|mm| mm.model_type == model_type)?;
    if enterprise && (mm.model_type == "user" || mm.model_type == "bot") {
        mm.mapping_actions = USER_MAPPING_ACTIONS_ENTERPRISE;
    }
    Some(mm)
}

/// The resources of one migration guid (`MigratableResource.for_guid`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResourceSet {
    pub resources: Vec<MigratableResource>,
}

impl ResourceSet {
    /// `by_source_url`.
    pub fn by_source_url(&self, url: &str) -> Option<&MigratableResource> {
        self.resources.iter().find(|r| r.source_url == url)
    }

    pub fn by_source_url_mut(&mut self, url: &str) -> Option<&mut MigratableResource> {
        self.resources.iter_mut().find(|r| r.source_url == url)
    }

    /// `target_url_for(source_url)`.
    pub fn target_url_for(&self, url: &str) -> Option<String> {
        self.by_source_url(url).and_then(|r| r.target_url.clone())
    }

    pub fn by_model_type<'a>(&'a self, model_type: &'a str) -> impl Iterator<Item = &'a MigratableResource> + 'a {
        self.resources.iter().filter(move |r| r.model_type.as_deref() == Some(model_type))
    }

    /// `will_create_model`: `import` or `rename`.
    pub fn will_create_model(&self) -> impl Iterator<Item = &MigratableResource> {
        self.resources.iter().filter(|r| matches!(r.state, ResourceState::Import | ResourceState::Rename))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_table() {
        let user = migratable_model_for("user", false).unwrap();
        assert!(user.mapping_actions.contains(&Skip));
        assert!(!migratable_model_for("user", true).unwrap().mapping_actions.contains(&Skip));
        assert!(user.check_for_conflicts());
        assert!(!migratable_model_for("issue", false).unwrap().check_for_conflicts());
        assert_eq!(migratable_model_for("team", false).unwrap().recommended_action, Some(Merge));
        assert!(migratable_model_for("widget", false).is_none());
    }

    #[test]
    fn states() {
        assert!(ResourceState::Skipped.is_final());
        assert!(!ResourceState::Skip.is_final());
        assert!(ResourceState::Skip.is_mapped());
        assert!(!ResourceState::Conflict.is_mapped());
        assert_eq!(Action::parse("map_or_rename"), Some(MapOrRename));
    }
}
