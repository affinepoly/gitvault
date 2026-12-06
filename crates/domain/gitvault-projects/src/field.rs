//! Project fields (`MemexProjectColumn`, packages/planning/app/models/memex_project_column.rb)
//! and their settings (`MemexProjectColumn::Settings*`).

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};

use crate::error::ValidationError;
use crate::model::{ProjectId, COLUMN_LIMIT};
use crate::validation::date::{cwday, parse_ymd};
use crate::validation::{
    blank, bytesize_too_long, greater_than, less_than_or_equal_to, too_long, CANT_BE_BLANK,
    INVALID, NOT_A_NUMBER, NOT_INCLUDED,
};

pub type FieldId = u64;

/// `enum :data_type` (memex_project_column.rb:115-136). The discriminants
/// are the stored values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DataType {
    Assignees = 0,
    Labels = 1,
    Milestone = 2,
    Repository = 3,
    Title = 4,
    LinkedPullRequests = 5,
    Reviewers = 6,
    Tracks = 7,
    TrackedBy = 8,
    IssueType = 9,
    ParentIssue = 10,
    SubIssuesProgress = 11,
    Created = 13,
    Updated = 14,
    Closed = 15,
    Text = 60,
    SingleSelect = 61,
    Number = 62,
    Date = 63,
    Iteration = 64,
    MultiSelect = 65,
}

impl DataType {
    pub fn as_str(self) -> &'static str {
        match self {
            DataType::Assignees => "assignees",
            DataType::Labels => "labels",
            DataType::Milestone => "milestone",
            DataType::Repository => "repository",
            DataType::Title => "title",
            DataType::LinkedPullRequests => "linked_pull_requests",
            DataType::Reviewers => "reviewers",
            DataType::Tracks => "tracks",
            DataType::TrackedBy => "tracked_by",
            DataType::IssueType => "issue_type",
            DataType::ParentIssue => "parent_issue",
            DataType::SubIssuesProgress => "sub_issues_progress",
            DataType::Created => "created",
            DataType::Updated => "updated",
            DataType::Closed => "closed",
            DataType::Text => "text",
            DataType::SingleSelect => "single_select",
            DataType::Number => "number",
            DataType::Date => "date",
            DataType::Iteration => "iteration",
            DataType::MultiSelect => "multi_select",
        }
    }

    /// The types the add-field endpoint creates (its OpenAPI `data_type`
    /// enum; `add_user_defined_field!`, helpers.rb:466).
    pub fn parse_user_creatable(s: &str) -> Option<Self> {
        match s {
            "text" => Some(DataType::Text),
            "number" => Some(DataType::Number),
            "date" => Some(DataType::Date),
            "single_select" => Some(DataType::SingleSelect),
            "iteration" => Some(DataType::Iteration),
            _ => None,
        }
    }

    /// `GENERIC_TYPES` (memex_project_column.rb:104).
    pub fn is_generic(self) -> bool {
        matches!(
            self,
            DataType::Text
                | DataType::SingleSelect
                | DataType::Number
                | DataType::Date
                | DataType::Iteration
                | DataType::MultiSelect
        )
    }

    /// `special_type?`: the value comes from the item's content (issue or
    /// pull request data) rather than from a stored field value.
    pub fn is_special(self) -> bool {
        !self.is_generic()
    }

    /// `Field::*.rest_api_serializable?`: false for the base class
    /// (field/base.rb:67), the system date fields
    /// (helper/system_date_field.rb:27) and the deprecated tracks fields.
    pub fn rest_api_serializable(self) -> bool {
        !matches!(
            self,
            DataType::Tracks | DataType::TrackedBy | DataType::Created | DataType::Updated | DataType::Closed
        )
    }

    /// Deprecated types that do not count towards [`COLUMN_LIMIT`]
    /// (`column_can_be_created`, memex_project_column.rb:847).
    fn counts_towards_limit(self) -> bool {
        !matches!(self, DataType::Tracks | DataType::TrackedBy)
    }
}

/// `MemexProjectColumn::Settings::DEFAULT_COLOR` and `ALLOWED_COLORS`.
pub const DEFAULT_COLOR: &str = "GRAY";
pub const ALLOWED_COLORS: [&str; 8] = ["GRAY", "BLUE", "GREEN", "ORANGE", "RED", "PINK", "PURPLE", "YELLOW"];
/// `Settings::Options::OPTION_LIMIT`.
pub const OPTION_LIMIT: usize = 100;
/// `Settings::OptionEntry::NAME_BYTESIZE_LIMIT` and `DESCRIPTION_CHAR_LIMIT`.
pub const OPTION_NAME_BYTESIZE_LIMIT: usize = 1024;
pub const OPTION_DESCRIPTION_CHAR_LIMIT: usize = 450;
/// `Settings::Configuration::MAX_ITERATION_COUNT_LIMIT`.
pub const MAX_ITERATION_COUNT_LIMIT: usize = 500;
/// `Settings::Iteration` title limit and the duration bound.
pub const ITERATION_TITLE_LIMIT: usize = 500;
pub const MAX_DURATION: i64 = 9_999_999;
/// `MemexProjectColumn::NAME_BYTESIZE_LIMIT`.
pub const NAME_BYTESIZE_LIMIT: usize = 255;
/// `RESERVED_COLUMN_NAME_CHARACTERS`.
pub const RESERVED_NAME_CHARACTERS: [&str; 1] = [":"];

/// `RESERVED_COLUMN_NAMES` plus `Type` (reserved when issue types are on,
/// `reserved_column_names`, memex_project_column.rb:364-372).
pub const RESERVED_NAMES: [&str; 17] = [
    "Assignees",
    "Reviewers",
    "Labels",
    "Linked issues",
    "Linked pull requests",
    "Milestone",
    "Repository",
    "Title",
    "Tracks",
    "Tracked by",
    "Status",
    "Parent issue",
    "Sub-issues progress",
    "Created",
    "Updated",
    "Closed",
    "Type",
];

/// A single-select option (`Settings::OptionEntry`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectOption {
    pub id: String,
    pub name: String,
    pub color: String,
    pub description: String,
}

/// An iteration (`Settings::Iteration`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Iteration {
    pub id: String,
    pub title: String,
    /// `YYYY-MM-DD`.
    pub start_date: String,
    pub duration: i64,
}

impl Iteration {
    /// Days since the epoch of the start date.
    pub fn start_days(&self) -> Option<i64> {
        parse_ymd(&self.start_date)
    }

    /// `completed?`: today is after the inclusive end date
    /// (`start + duration - 1`).
    pub fn completed(&self, today_days: i64) -> bool {
        match self.start_days() {
            Some(start) => today_days > start + self.duration.max(1) - 1,
            None => false,
        }
    }
}

/// `Settings::Configuration` for iteration fields.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IterationConfig {
    /// ISO weekday, 1..=7.
    pub start_day: Option<i64>,
    pub duration: Option<i64>,
    pub iterations: Vec<Iteration>,
    pub completed_iterations: Vec<Iteration>,
}

impl IterationConfig {
    /// `settings_iterations_objects_all`: active, then completed.
    pub fn all(&self) -> impl Iterator<Item = &Iteration> {
        self.iterations.iter().chain(self.completed_iterations.iter())
    }

    /// `partition_iterations` (configuration.rb): drop iterations sharing a
    /// start date (first wins), sort by start, split into active and
    /// completed (most recent first).
    pub fn partition(&mut self, today_days: i64) {
        let mut all: Vec<Iteration> = self.iterations.drain(..).chain(self.completed_iterations.drain(..)).collect();
        all.sort_by_key(|i| i.start_days());
        all.dedup_by_key(|i| i.start_days());
        let (mut completed, active): (Vec<_>, Vec<_>) = all.into_iter().partition(|i| i.completed(today_days));
        completed.reverse();
        self.iterations = active;
        self.completed_iterations = completed;
    }
}

/// Field settings. Only the parts the ported field types use: options for
/// single-select, the iteration configuration.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldSettings {
    pub options: Vec<SelectOption>,
    pub iteration: Option<IterationConfig>,
}

/// A project field (`MemexProjectColumn`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    /// Assigned by the store.
    pub id: FieldId,
    pub project_id: ProjectId,
    pub name: String,
    pub data_type: DataType,
    pub user_defined: bool,
    /// 1-based, unique per project.
    pub position: u64,
    pub settings: FieldSettings,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Field {
    /// `status?`: the system single-select named Status.
    pub fn is_status(&self) -> bool {
        self.data_type == DataType::SingleSelect && self.name == STATUS_NAME
    }

    pub fn option(&self, id: &str) -> Option<&SelectOption> {
        self.settings.options.iter().find(|o| o.id == id)
    }

    pub fn iteration(&self, id: &str) -> Option<&Iteration> {
        self.settings.iteration.as_ref()?.all().find(|i| i.id == id)
    }
}

pub const TITLE_NAME: &str = "Title";
pub const STATUS_NAME: &str = "Status";

/// `generate_name_slug` (memex_project_column.rb:377).
pub fn name_slug(name: &str) -> String {
    name.to_lowercase().replace(' ', "-")
}

/// An 8-hex-digit id (`SecureRandom.hex(4)`).
pub fn generate_short_id() -> String {
    let mut h = RandomState::new().build_hasher();
    h.write_u64(0);
    format!("{:08x}", h.finish() as u32)
}

/// `SYSTEM_DEFINED_COLUMNS` (memex_project_column.rb:195-307), in order;
/// the second element is `default_column` (visible in the first view).
pub fn system_fields() -> Vec<(Field, bool)> {
    let defs: [(&str, DataType, bool); 16] = [
        (TITLE_NAME, DataType::Title, true),
        ("Assignees", DataType::Assignees, true),
        (STATUS_NAME, DataType::SingleSelect, true),
        ("Labels", DataType::Labels, false),
        ("Linked pull requests", DataType::LinkedPullRequests, false),
        ("Milestone", DataType::Milestone, false),
        ("Repository", DataType::Repository, false),
        ("Type", DataType::IssueType, false),
        ("Reviewers", DataType::Reviewers, false),
        ("Parent issue", DataType::ParentIssue, false),
        ("Sub-issues progress", DataType::SubIssuesProgress, false),
        ("Created", DataType::Created, false),
        ("Updated", DataType::Updated, false),
        ("Closed", DataType::Closed, false),
        ("Tracks", DataType::Tracks, false),
        ("Tracked by", DataType::TrackedBy, false),
    ];
    defs.iter()
        .take(14) // Tracks / Tracked by are deprecated and no longer created.
        .enumerate()
        .map(|(i, (name, dt, default))| {
            let mut settings = FieldSettings::default();
            if *name == STATUS_NAME {
                settings.options = [
                    ("f75ad846", "Todo", "GREEN", "This item hasn't been started"),
                    ("47fc9ee4", "In Progress", "YELLOW", "This is actively being worked on"),
                    ("98236657", "Done", "PURPLE", "This has been completed"),
                ]
                .iter()
                .map(|(id, n, c, d)| SelectOption {
                    id: (*id).into(),
                    name: (*n).into(),
                    color: (*c).into(),
                    description: (*d).into(),
                })
                .collect();
            }
            let field = Field {
                id: 0,
                project_id: 0,
                name: (*name).into(),
                data_type: *dt,
                user_defined: false,
                position: i as u64 + 1,
                settings,
                created_at: 0,
                updated_at: 0,
            };
            (field, *default)
        })
        .collect()
}

/// A requested single-select option (`opt.slice(:name, :color, :description)`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OptionInput {
    pub name: Option<String>,
    pub color: Option<String>,
    pub description: Option<String>,
}

/// A requested iteration.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IterationInput {
    pub title: Option<String>,
    pub start_date: Option<String>,
    pub duration: Option<i64>,
}

/// The REST `iteration_configuration` (helpers.rb:481-488).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IterationConfigInput {
    /// `YYYY-MM-DD`; its weekday becomes `start_day`.
    pub start_date: String,
    pub duration: Option<i64>,
    pub iterations: Vec<IterationInput>,
}

/// A new user-defined field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewField {
    pub name: String,
    pub data_type: DataType,
    pub options: Option<Vec<OptionInput>>,
    pub iteration: Option<IterationConfigInput>,
}

fn downcase(s: &str) -> String {
    s.to_lowercase()
}

/// `OptionEntry.new` and its validations; errors are the entry's full
/// messages.
fn build_option(input: &OptionInput) -> (SelectOption, Vec<String>) {
    let name = input.name.as_deref().map(str::trim).unwrap_or("").to_owned();
    let color = match input.color.as_deref() {
        Some(c) if !blank(c) => c.to_owned(),
        _ => DEFAULT_COLOR.to_owned(),
    };
    let description = input.description.as_deref().map(str::trim).unwrap_or("").to_owned();
    let mut errs = Vec::new();
    if blank(&name) {
        errs.push(format!("Name {CANT_BE_BLANK}"));
    }
    if name.len() > OPTION_NAME_BYTESIZE_LIMIT {
        errs.push(format!("Name {}", bytesize_too_long(OPTION_NAME_BYTESIZE_LIMIT)));
    }
    if blank(&name) {
        // `validates :name_html, presence: true`: the rendered name is blank too.
        errs.push(format!("Name html {CANT_BE_BLANK}"));
    }
    if !ALLOWED_COLORS.contains(&color.as_str()) {
        errs.push(format!("Color {NOT_INCLUDED}"));
    }
    if description.chars().count() > OPTION_DESCRIPTION_CHAR_LIMIT {
        errs.push(format!("Description {}", too_long(OPTION_DESCRIPTION_CHAR_LIMIT)));
    }
    (SelectOption { id: generate_short_id(), name, color, description }, errs)
}

/// `Settings::Iteration` validations (iteration.rb), as full messages.
fn iteration_errors(it: &IterationInput) -> Vec<String> {
    let mut errs = Vec::new();
    let title = it.title.as_deref().unwrap_or("");
    if blank(title) {
        errs.push(format!("Title {CANT_BE_BLANK}"));
    }
    if title.chars().count() > ITERATION_TITLE_LIMIT {
        errs.push(format!("Title {}", too_long(ITERATION_TITLE_LIMIT)));
    }
    let start = it.start_date.as_deref().unwrap_or("");
    if blank(start) {
        errs.push(format!("Start date {CANT_BE_BLANK}"));
    }
    if !iso_date_format(start) {
        errs.push(format!("Start date {INVALID}"));
    }
    duration_errors(&mut errs, it.duration);
    if parse_ymd(start).is_none() {
        errs.push("Start date not a recognized date format".to_owned());
    }
    errs
}

/// `ISO_DATE_REGEX`: `\d{4}-(0[1-9]|1[0-2])-(0[1-9]|[12]\d|3[01])`.
fn iso_date_format(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' || !s[..4].bytes().all(|c| c.is_ascii_digit()) {
        return false;
    }
    let two = |r: std::ops::Range<usize>| s[r].parse::<u32>().ok();
    matches!((two(5..7), two(8..10)), (Some(m), Some(d)) if (1..=12).contains(&m) && (1..=31).contains(&d))
}

fn duration_errors(errs: &mut Vec<String>, duration: Option<i64>) {
    match duration {
        None => {
            errs.push(format!("Duration {CANT_BE_BLANK}"));
            errs.push(format!("Duration {NOT_A_NUMBER}"));
        }
        Some(d) if d <= 0 => errs.push(format!("Duration {}", greater_than(0))),
        Some(d) if d > MAX_DURATION => errs.push(format!("Duration {}", less_than_or_equal_to(MAX_DURATION))),
        Some(_) => {}
    }
}

/// Builds and validates a user-defined field (`build_user_defined_column`,
/// memex_project.rb:536, and the column validations,
/// memex_project_column.rb:145-176). `existing` is the project's fields;
/// `today_days` partitions iterations. The returned field has no id.
pub fn build_user_field(
    project_id: ProjectId,
    existing: &[Field],
    spec: &NewField,
    today_days: i64,
    now: i64,
) -> Result<Field, Vec<ValidationError>> {
    let mut errs = Vec::new();
    let name = spec.name.as_str();
    if blank(name) {
        errs.push(ValidationError::new("Name", CANT_BE_BLANK));
    }
    if name.len() > NAME_BYTESIZE_LIMIT {
        errs.push(ValidationError::new("Name", bytesize_too_long(NAME_BYTESIZE_LIMIT)));
    }
    if RESERVED_NAMES.iter().any(|r| r.eq_ignore_ascii_case(name)) {
        errs.push(ValidationError::new("Name", "cannot have a reserved value"));
    }
    let slug = name_slug(name);
    if existing.iter().any(|f| name_slug(&f.name) == slug) {
        errs.push(ValidationError::new("Name slug", "has already been taken"));
    }
    if RESERVED_NAME_CHARACTERS.iter().any(|c| name.contains(c)) {
        errs.push(ValidationError::new(
            "Name",
            format!("cannot contain any of the following characters: {}", RESERVED_NAME_CHARACTERS.join(", ")),
        ));
    }
    if !existing.iter().any(|f| !f.user_defined) {
        errs.push(ValidationError::new(
            "User defined",
            "column cannot be added until default columns have been persisted",
        ));
    }
    if existing.iter().filter(|f| f.data_type.counts_towards_limit()).count() >= COLUMN_LIMIT {
        errs.push(ValidationError::base(format!(
            "Projects cannot have more than {COLUMN_LIMIT} fields, including default and custom fields"
        )));
    }

    // Settings: each nested message is downcased once per level
    // (`errors.add(:option, msg.downcase)`, then `errors.add(:settings, msg.downcase)`).
    let mut settings = FieldSettings::default();
    let mut settings_errs: Vec<String> = Vec::new();
    if let Some(opts) = &spec.options {
        if !matches!(spec.data_type, DataType::SingleSelect | DataType::MultiSelect) && !opts.is_empty() {
            settings_errs.push(format!("Options key is not supported for {} column", spec.data_type.as_str()));
        }
        for o in opts {
            let (opt, oerrs) = build_option(o);
            settings_errs.extend(oerrs.iter().map(|m| format!("Option {}", downcase(m))));
            settings.options.push(opt);
        }
        if opts.len() > OPTION_LIMIT {
            settings_errs.push(format!("Options cannot contain more than {OPTION_LIMIT} entries"));
        }
    }
    if let Some(cfg) = &spec.iteration {
        let start_day = parse_ymd(&cfg.start_date).map(|d| i64::from(cwday(d)));
        match start_day {
            None => {
                settings_errs.push(format!("Start day {CANT_BE_BLANK}"));
                settings_errs.push(format!("Start day {NOT_A_NUMBER}"));
                settings_errs.push(format!("Start day {NOT_INCLUDED}"));
            }
            Some(d) if !(1..=7).contains(&d) => settings_errs.push(format!("Start day {NOT_INCLUDED}")),
            Some(_) => {}
        }
        let mut derrs = Vec::new();
        duration_errors(&mut derrs, cfg.duration);
        settings_errs.extend(derrs);
        let mut iterations = Vec::new();
        for it in &cfg.iterations {
            for m in iteration_errors(it) {
                settings_errs.push(format!("Iterations {}", downcase(&m)));
            }
            iterations.push(Iteration {
                id: generate_short_id(),
                title: it.title.clone().unwrap_or_default(),
                start_date: it.start_date.clone().unwrap_or_default(),
                duration: it.duration.unwrap_or(0),
            });
        }
        if iterations.len() > MAX_ITERATION_COUNT_LIMIT {
            settings_errs.push(format!(
                "exceeds the maximum limit of iterations allowed, {MAX_ITERATION_COUNT_LIMIT}"
            ));
        }
        let mut config = IterationConfig { start_day, duration: cfg.duration, iterations, completed_iterations: vec![] };
        if settings_errs.is_empty() {
            config.partition(today_days);
        }
        settings.iteration = Some(config);
    }
    errs.extend(settings_errs.iter().map(|m| ValidationError::new("Settings", downcase(m))));

    if !errs.is_empty() {
        return Err(errs);
    }
    let position = existing.iter().map(|f| f.position).max().unwrap_or(0) + 1;
    Ok(Field {
        id: 0,
        project_id,
        name: name.to_owned(),
        data_type: spec.data_type,
        user_defined: true,
        position,
        settings,
        created_at: now,
        updated_at: now,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defaults() -> Vec<Field> {
        system_fields()
            .into_iter()
            .enumerate()
            .map(|(i, (mut f, _))| {
                f.id = i as u64 + 1;
                f
            })
            .collect()
    }

    fn spec(name: &str, dt: DataType) -> NewField {
        NewField { name: name.into(), data_type: dt, options: None, iteration: None }
    }

    fn msgs(r: Result<Field, Vec<ValidationError>>) -> Vec<String> {
        r.unwrap_err().iter().map(ValidationError::full_message).collect()
    }

    #[test]
    fn system_fields_have_status_options() {
        let f = defaults();
        assert_eq!(f.len(), 14);
        assert!(f[2].is_status());
        assert_eq!(f[2].settings.options[0].id, "f75ad846");
    }

    #[test]
    fn name_rules() {
        let f = defaults();
        assert_eq!(msgs(build_user_field(1, &f, &spec("status", DataType::Text), 0, 0)), [
            "Name cannot have a reserved value",
            "Name slug has already been taken"
        ]);
        assert_eq!(msgs(build_user_field(1, &f, &spec("a:b", DataType::Text), 0, 0)), [
            "Name cannot contain any of the following characters: :"
        ]);
        assert_eq!(msgs(build_user_field(1, &f, &spec(" ", DataType::Text), 0, 0)), ["Name can't be blank"]);
        let ok = build_user_field(1, &f, &spec("Estimate", DataType::Number), 0, 5).unwrap();
        assert_eq!(ok.position, 15);
        assert!(ok.user_defined);
    }

    #[test]
    fn column_limit() {
        let mut f = defaults();
        for i in 0..36 {
            let mut x = f[0].clone();
            x.name = format!("F{i}");
            x.user_defined = true;
            f.push(x);
        }
        assert_eq!(msgs(build_user_field(1, &f, &spec("More", DataType::Text), 0, 0)), [
            "Projects cannot have more than 50 fields, including default and custom fields"
        ]);
    }

    #[test]
    fn option_messages() {
        let f = defaults();
        let mut s = spec("Priority", DataType::SingleSelect);
        s.options = Some(vec![
            OptionInput { name: Some("P0".into()), color: Some("TEAL".into()), description: None },
            OptionInput { name: Some("".into()), color: None, description: None },
        ]);
        assert_eq!(msgs(build_user_field(1, &f, &s, 0, 0)), [
            "Settings option color is not included in the list",
            "Settings option name can't be blank",
            "Settings option name html can't be blank",
        ]);
    }

    #[test]
    fn iterations_partition_and_validate() {
        let f = defaults();
        let mut s = spec("Sprint", DataType::Iteration);
        s.iteration = Some(IterationConfigInput {
            start_date: "2024-01-01".into(),
            duration: Some(14),
            iterations: vec![
                IterationInput { title: Some("S2".into()), start_date: Some("2024-01-15".into()), duration: Some(14) },
                IterationInput { title: Some("S1".into()), start_date: Some("2024-01-01".into()), duration: Some(14) },
            ],
        });
        let today = parse_ymd("2024-01-20").unwrap();
        let field = build_user_field(1, &f, &s, today, 0).unwrap();
        let cfg = field.settings.iteration.unwrap();
        assert_eq!(cfg.start_day, Some(1));
        assert_eq!(cfg.iterations.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), ["S2"]);
        assert_eq!(cfg.completed_iterations[0].title, "S1");

        s.iteration.as_mut().unwrap().iterations[0].title = None;
        s.iteration.as_mut().unwrap().iterations[1].duration = Some(0);
        assert_eq!(msgs(build_user_field(1, &f, &s, today, 0)), [
            "Settings iterations title can't be blank",
            "Settings iterations duration must be greater than 0",
        ]);
    }
}
