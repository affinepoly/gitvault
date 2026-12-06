//! Views as stored configuration (`MemexProjectView`,
//! packages/planning/app/models/memex_project_view.rb). Layout settings,
//! aggregation settings and slice-by are not ported.

use crate::error::ValidationError;
use crate::field::FieldId;
use crate::model::{ProjectId, UserId};
use crate::validation::{blank, bytesize_too_long, too_long, CANT_BE_BLANK};

/// `NAME_BYTESIZE_LIMIT`, `FILTER_CHARACTERS_LIMIT`, `MAX_VIEW_COUNT`
/// (memex_project_view.rb:16-20).
pub const NAME_BYTESIZE_LIMIT: usize = 128;
pub const FILTER_CHARACTERS_LIMIT: usize = 512;
pub const MAX_VIEW_COUNT: usize = 50;
/// `SORT_BY_ERROR`.
pub const SORT_BY_ERROR: &str = "must be a list of [field_id, \"asc\" | \"desc\"]";

/// `enum :layout` (memex_project_view.rb:61). The deprecated timeline layout
/// is stored but reported as `roadmap` (`layout_parameter`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Table = 0,
    Board = 1,
    List = 2,
    DeprecatedTimeline = 3,
    Roadmap = 4,
}

impl Layout {
    /// `layout_parameter` (memex_project_view.rb:960).
    pub fn parameter(self) -> &'static str {
        match self {
            Layout::Table => "table",
            Layout::Board => "board",
            Layout::List => "list",
            Layout::DeprecatedTimeline | Layout::Roadmap => "roadmap",
        }
    }

    /// The layouts the create-view endpoint accepts (`create_view!`, helpers.rb:766).
    pub fn parse_creatable(s: &str) -> Option<Self> {
        match s {
            "table" => Some(Layout::Table),
            "board" => Some(Layout::Board),
            "roadmap" => Some(Layout::Roadmap),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortDirection {
    Asc,
    Desc,
}

impl SortDirection {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "asc" => Some(SortDirection::Asc),
            "desc" => Some(SortDirection::Desc),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            SortDirection::Asc => "asc",
            SortDirection::Desc => "desc",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub id: u64,
    pub project_id: ProjectId,
    /// Per-project sequence.
    pub number: u64,
    pub name: String,
    pub layout: Layout,
    pub filter: Option<String>,
    pub visible_fields: Vec<FieldId>,
    pub sort_by: Vec<(FieldId, SortDirection)>,
    pub group_by: Vec<FieldId>,
    pub vertical_group_by: Vec<FieldId>,
    pub creator_id: UserId,
    /// Order among the project's views (legacy `priority`); lower first.
    pub position: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Input for a new view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewView {
    pub name: String,
    pub layout: Layout,
    pub filter: Option<String>,
    pub visible_fields: Vec<FieldId>,
    pub sort_by: Vec<(FieldId, SortDirection)>,
    pub group_by: Vec<FieldId>,
    pub vertical_group_by: Vec<FieldId>,
}

/// `remove_duplicate_field_references`: first occurrence wins.
pub fn dedup_keep_first<T: PartialEq + Clone>(v: &[T]) -> Vec<T> {
    let mut out: Vec<T> = Vec::with_capacity(v.len());
    for x in v {
        if !out.contains(x) {
            out.push(x.clone());
        }
    }
    out
}

/// The model validations that do not need other rows except the view
/// count (memex_project_view.rb:63-94).
pub fn validate_view(new: &NewView, existing_views: usize) -> Vec<ValidationError> {
    let mut errs = Vec::new();
    if let Some(f) = &new.filter {
        if f.chars().count() > FILTER_CHARACTERS_LIMIT {
            errs.push(ValidationError::new("Filter", too_long(FILTER_CHARACTERS_LIMIT)));
        }
    }
    if blank(&new.name) {
        errs.push(ValidationError::new("Name", CANT_BE_BLANK));
    }
    if new.name.len() > NAME_BYTESIZE_LIMIT {
        errs.push(ValidationError::new("Name", bytesize_too_long(NAME_BYTESIZE_LIMIT)));
    }
    // `project.memex_project_views.size > MAX_VIEW_COUNT` counts the view
    // being built.
    if existing_views + 1 > MAX_VIEW_COUNT {
        errs.push(ValidationError::base(format!("Views are limited to {MAX_VIEW_COUNT} per project")));
    }
    errs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nv(name: &str) -> NewView {
        NewView {
            name: name.into(),
            layout: Layout::Table,
            filter: None,
            visible_fields: vec![],
            sort_by: vec![],
            group_by: vec![],
            vertical_group_by: vec![],
        }
    }

    #[test]
    fn rules() {
        assert!(validate_view(&nv("Board"), 0).is_empty());
        let msgs: Vec<_> = validate_view(&nv(""), 50).iter().map(ValidationError::full_message).collect();
        assert_eq!(msgs, ["Name can't be blank", "Views are limited to 50 per project"]);
        assert_eq!(dedup_keep_first(&[3, 2, 1, 2, 3]), [3, 2, 1]);
        assert_eq!(Layout::DeprecatedTimeline.parameter(), "roadmap");
    }
}
