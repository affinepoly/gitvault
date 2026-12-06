//! Projects and items (`memex_projects`, `memex_project_items`, `draft_issues`).

use crate::error::ValidationError;
use crate::validation::{blank, bytesize_too_long, too_long, CANT_BE_BLANK};

pub type ProjectId = u64;
pub type ItemId = u64;
pub type UserId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OwnerKind {
    User,
    Organization,
}

/// `belongs_to :owner, polymorphic: true` with `owner_type` in
/// `%w[Organization User]` (memex_project.rb:71,136).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OwnerRef {
    pub kind: OwnerKind,
    pub id: u64,
}

impl OwnerRef {
    pub fn user(id: u64) -> Self {
        Self { kind: OwnerKind::User, id }
    }
    pub fn org(id: u64) -> Self {
        Self { kind: OwnerKind::Organization, id }
    }
}

/// `MemexProject::TITLE_BYTESIZE_LIMIT` (memex_project.rb:119).
pub const TITLE_BYTESIZE_LIMIT: usize = 1024;
/// `MemexProject::DEFAULT_TITLE`.
pub const DEFAULT_TITLE: &str = "Untitled table";
/// `MemexProject::COLUMN_LIMIT`.
pub const COLUMN_LIMIT: usize = 50;
/// `MemexProject::SHORT_DESCRIPTION_LIMIT`.
pub const SHORT_DESCRIPTION_LIMIT: usize = 300;
/// `MemexProjectItem::ITEM_LIMIT` (memex_project_item.rb:179).
pub const ITEM_LIMIT: usize = 50_000;

/// Org-wide base role of an organization project
/// (`MemexProject::PermissionsDependency#organization_wide_role`, stored in
/// configurations under `memex_project_organization_wide_role`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OrgWideRole {
    #[default]
    None,
    Read,
    Write,
    Admin,
}

/// A project (`MemexProject`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    pub id: ProjectId,
    pub owner: OwnerRef,
    /// Per-owner sequence (`set_number`, memex_project.rb:1371).
    pub number: u64,
    pub creator_id: UserId,
    /// `nil` displays as [`DEFAULT_TITLE`].
    pub title: Option<String>,
    pub description: Option<String>,
    pub short_description: Option<String>,
    pub public: bool,
    pub closed_at: Option<i64>,
    pub deleted_at: Option<i64>,
    pub deleted_by: Option<UserId>,
    /// `is_template?` (the project is marked as an owner template, legacy
    /// `memex_templates`).
    pub is_template: bool,
    pub org_wide_role: OrgWideRole,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Project {
    /// `display_title`.
    pub fn display_title(&self) -> &str {
        self.title.as_deref().unwrap_or(DEFAULT_TITLE)
    }

    pub fn closed(&self) -> bool {
        self.closed_at.is_some()
    }

    pub fn deleted(&self) -> bool {
        self.deleted_at.is_some()
    }

    /// `"closed"` or `"open"` (`projects_hash`, projects_v2_dependency.rb:110).
    pub fn state(&self) -> &'static str {
        if self.closed() {
            "closed"
        } else {
            "open"
        }
    }
}

/// Input for a new project.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewProject {
    pub title: Option<String>,
    pub description: Option<String>,
    pub short_description: Option<String>,
    pub public: bool,
}

/// `validates :title` and `:short_description` (memex_project.rb:134-140).
pub fn validate_project(title: Option<&str>, short_description: Option<&str>) -> Vec<ValidationError> {
    let mut errs = Vec::new();
    if let Some(t) = title {
        if blank(t) {
            errs.push(ValidationError::new("Title", CANT_BE_BLANK));
        }
        if t.len() > TITLE_BYTESIZE_LIMIT {
            errs.push(ValidationError::new("Title", bytesize_too_long(TITLE_BYTESIZE_LIMIT)));
        }
    }
    if let Some(s) = short_description {
        if s.chars().count() > SHORT_DESCRIPTION_LIMIT {
            errs.push(ValidationError::new("Short description", too_long(SHORT_DESCRIPTION_LIMIT)));
        }
    }
    errs
}

/// `DraftIssue::TITLE_BYTESIZE_LIMIT` (draft_issue.rb:13).
pub const DRAFT_TITLE_BYTESIZE_LIMIT: usize = 1024;
/// `MYSQL_UNICODE_BLOB_LIMIT` (lib/github/config/mysql.rb:253).
pub const DRAFT_BODY_BYTESIZE_LIMIT: usize = 262_144;

/// A draft issue (`DraftIssue`), owned by its item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftIssue {
    /// Assigned by the store.
    pub id: u64,
    pub title: String,
    pub body: Option<String>,
}

/// The validations of `DraftIssue` (draft_issue.rb:46-49), as they surface on
/// the item through `has_one :draft_issue, autosave: true`
/// (`"Draft issue title ..."`).
pub fn validate_draft(title: &str, body: Option<&str>) -> Vec<ValidationError> {
    let mut errs = Vec::new();
    if blank(title) {
        errs.push(ValidationError::new("Draft issue title", CANT_BE_BLANK));
    }
    if title.len() > DRAFT_TITLE_BYTESIZE_LIMIT {
        errs.push(ValidationError::new("Draft issue title", bytesize_too_long(DRAFT_TITLE_BYTESIZE_LIMIT)));
    }
    if body.is_some_and(|b| b.len() > DRAFT_BODY_BYTESIZE_LIMIT) {
        errs.push(ValidationError::new("Draft issue body", bytesize_too_long(DRAFT_BODY_BYTESIZE_LIMIT)));
    }
    errs
}

/// What an item points at (`MemexProjectItem::ContentType`, without the
/// Copilot `MemexAgentTask`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemContent {
    Issue { id: u64 },
    PullRequest { id: u64 },
    DraftIssue(DraftIssue),
}

/// The `content_type` strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ContentType {
    Issue,
    PullRequest,
    DraftIssue,
}

impl ContentType {
    pub fn as_str(self) -> &'static str {
        match self {
            ContentType::Issue => "Issue",
            ContentType::PullRequest => "PullRequest",
            ContentType::DraftIssue => "DraftIssue",
        }
    }

    /// The types the add-item endpoint accepts (`find_content!`, helpers.rb:63-74).
    pub fn parse_linkable(s: &str) -> Option<Self> {
        match s {
            "Issue" => Some(ContentType::Issue),
            "PullRequest" => Some(ContentType::PullRequest),
            _ => None,
        }
    }
}

impl ItemContent {
    pub fn content_type(&self) -> ContentType {
        match self {
            ItemContent::Issue { .. } => ContentType::Issue,
            ItemContent::PullRequest { .. } => ContentType::PullRequest,
            ItemContent::DraftIssue(_) => ContentType::DraftIssue,
        }
    }

    /// `(content_type, content_id)` for linked content; the uniqueness key
    /// (`validates_uniqueness_of :content_id, scope: [:memex_project_id, :content_type]`).
    pub fn linked_key(&self) -> Option<(ContentType, u64)> {
        match self {
            ItemContent::Issue { id } => Some((ContentType::Issue, *id)),
            ItemContent::PullRequest { id } => Some((ContentType::PullRequest, *id)),
            ItemContent::DraftIssue(_) => None,
        }
    }
}

/// A project item (`MemexProjectItem`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: ItemId,
    pub project_id: ProjectId,
    pub content: ItemContent,
    pub creator_id: UserId,
    /// Order within the project (legacy `priority`); assigned by the store,
    /// new items go to the bottom.
    pub position: u64,
    pub archived_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Project roles (`Role::MEMEX_PROJECTS_SYSTEM_ROLES`: project_reader,
/// project_writer, project_admin).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProjectRole {
    Read,
    Write,
    Admin,
}

impl ProjectRole {
    /// `sanitize_role` (permissions_dependency.rb): `reader`, `project_reader`, ...
    pub fn parse(name: &str) -> Option<Self> {
        match name.strip_prefix("project_").unwrap_or(name) {
            "reader" => Some(ProjectRole::Read),
            "writer" => Some(ProjectRole::Write),
            "admin" => Some(ProjectRole::Admin),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ProjectRole::Read => "project_reader",
            ProjectRole::Write => "project_writer",
            ProjectRole::Admin => "project_admin",
        }
    }
}

impl OrgWideRole {
    pub fn role(self) -> Option<ProjectRole> {
        match self {
            OrgWideRole::None => None,
            OrgWideRole::Read => Some(ProjectRole::Read),
            OrgWideRole::Write => Some(ProjectRole::Write),
            OrgWideRole::Admin => Some(ProjectRole::Admin),
        }
    }
}

/// Who a collaborator grant is for (`MemexCollaborator`: User or Team).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CollaboratorActor {
    User(u64),
    Team(u64),
}

/// A role grant on a project (`UserRole` with `target_type = "MemexProject"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Collaborator {
    pub actor: CollaboratorActor,
    pub role: ProjectRole,
}
