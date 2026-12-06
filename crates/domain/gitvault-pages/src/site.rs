//! The Pages site (`Page`, `packages/artifacts/app/models/page.rb`): source
//! branch and directory, build type, visibility, custom domain columns and
//! soft deletion.

use gitvault_core::ids::RepoId;

/// `Page::VALID_SOURCES` (`page.rb:8`).
pub const VALID_SOURCES: [&str; 3] = ["gh-pages", "master", "master /docs"];
/// `Page::VALID_LEGACY_BRANCHES` (`page.rb:9`).
pub const VALID_LEGACY_BRANCHES: [&str; 2] = ["master", "gh-pages"];
/// `Page::VALID_SUBDIRS` (`page.rb:10`).
pub const VALID_SUBDIRS: [&str; 2] = ["/", "/docs"];
/// `Page::WORKFLOW_NAME` (`page.rb:11`).
pub const WORKFLOW_NAME: &str = "pages-build-deployment";
/// `Page::ARTIFACT_NAME` / `Page::ENVIRONMENT_NAME` (`page.rb:12-13`).
pub const ENVIRONMENT_NAME: &str = "gitvault-pages";
/// `Page::SOFT_DELETION_LIMIT` (`page.rb:14`), seconds.
pub const SOFT_DELETION_LIMIT: i64 = 90 * 24 * 3600;

/// `enum :build_type` (`page.rb:46`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BuildType {
    #[default]
    Legacy,
    Workflow,
}

impl BuildType {
    pub fn as_str(self) -> &'static str {
        match self {
            BuildType::Legacy => "legacy",
            BuildType::Workflow => "workflow",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "legacy" => Some(BuildType::Legacy),
            "workflow" => Some(BuildType::Workflow),
            _ => None,
        }
    }
}

/// `Page::Build::STATUSES` (`page/build.rb:8-11`); the page's `status`
/// column mirrors the latest primary build (`Build#update_page_status`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildStatus {
    Building,
    Errored,
    Built,
}

impl BuildStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            BuildStatus::Building => "building",
            BuildStatus::Errored => "errored",
            BuildStatus::Built => "built",
        }
    }
}

/// A row of `pages`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub id: u64,
    pub repo_id: RepoId,
    pub status: Option<BuildStatus>,
    pub cname: Option<String>,
    pub parent_domain: Option<String>,
    pub www_parent_domain: Option<String>,
    /// `four_oh_four`: the source has a `404.html` blob.
    pub four_oh_four: bool,
    pub build_type: BuildType,
    /// Legacy source column: `master`, `master /docs` or `None`.
    pub source: Option<String>,
    pub source_ref_name: Option<String>,
    pub source_subdir: Option<String>,
    pub public: bool,
    pub https_redirect: bool,
    pub hsts_max_age: Option<i64>,
    pub subdomain: Option<String>,
    /// Unix seconds.
    pub deleted_at: Option<i64>,
    pub deleted_cname: Option<String>,
    pub built_revision: Option<String>,
}

impl Page {
    /// `repo.build_page` with no attributes.
    pub fn new(repo_id: RepoId) -> Self {
        Self {
            id: 0,
            repo_id,
            status: None,
            cname: None,
            parent_domain: None,
            www_parent_domain: None,
            four_oh_four: false,
            build_type: BuildType::Legacy,
            source: None,
            source_ref_name: None,
            source_subdir: None,
            public: true,
            https_redirect: false,
            hsts_max_age: None,
            subdomain: None,
            deleted_at: None,
            deleted_cname: None,
            built_revision: None,
        }
    }

    /// `Page#workflow_build_enabled?` (`page.rb:135`).
    pub fn workflow_build_enabled(&self, build_types_enabled: bool) -> bool {
        build_types_enabled && self.build_type == BuildType::Workflow
    }

    /// `Page#ignore_blob_cname?` (`page.rb:206`).
    pub fn ignore_blob_cname(&self, build_types_enabled: bool) -> bool {
        self.workflow_build_enabled(build_types_enabled)
    }

    /// `Page#source_branch` (`page.rb:158-181`). `primary` is
    /// `repository.is_user_pages_repo?`.
    pub fn source_branch(&self, primary: bool, default_branch: &str) -> String {
        if let Some(r) = &self.source_ref_name {
            return r.clone();
        }
        match self.source.as_deref() {
            Some("master") | Some("master /docs") => "master".into(),
            _ if primary => default_branch.into(),
            _ => "gh-pages".into(),
        }
    }

    /// `Page#source_dir` (`page.rb:184`).
    pub fn source_dir(&self) -> String {
        if let Some(s) = &self.source_subdir {
            return s.clone();
        }
        if self.source.as_deref() == Some("master /docs") {
            "/docs".into()
        } else {
            "/".into()
        }
    }

    /// `Page#subdir_source?`
    pub fn subdir_source(&self) -> bool {
        self.source_dir() != "/"
    }

    /// `Page#source_file_path` (`page.rb:1446`): the path inside the source
    /// directory without leading or trailing slash.
    pub fn source_file_path(&self, file: &str) -> String {
        let dir = self.source_dir();
        let joined = if file.is_empty() {
            dir
        } else if dir.ends_with('/') {
            format!("{dir}{file}")
        } else {
            format!("{dir}/{file}")
        };
        let s = joined.strip_prefix('/').unwrap_or(&joined);
        s.strip_suffix('/').unwrap_or(s).to_owned()
    }

    /// `Page#cname_path`
    pub fn cname_path(&self) -> String {
        self.source_file_path("CNAME")
    }

    /// `Page#set_source` (`page.rb:213`), without the save. Callers then run
    /// [`Page::before_save`].
    pub fn set_source(
        &mut self,
        source: Option<&str>,
        build_type: Option<BuildType>,
        ref_name: Option<&str>,
        subdir: Option<&str>,
    ) {
        if let (Some(r), Some(d)) = (ref_name, subdir) {
            self.source = match (r, d) {
                ("master", "/") => Some("master".into()),
                ("master", "/docs") => Some("master /docs".into()),
                _ => None,
            };
            self.source_ref_name = Some(r.into());
            self.source_subdir = Some(d.into());
        } else if let Some(s @ ("master" | "master /docs")) = source {
            self.source = Some(s.into());
        } else if source.is_some() {
            self.source = None;
        }
        if let Some(bt) = build_type {
            self.build_type = bt;
        }
    }

    /// `validate_legacy_source` (`page.rb:200`), a `before_validation`
    /// skipped for workflow builds.
    pub fn validate_legacy_source(&mut self) {
        if !matches!(self.source.as_deref(), Some("master" | "master /docs")) {
            self.source = None;
        }
    }

    /// `initialize_source_fields` (`page.rb:256`), `before_create` unless
    /// workflow.
    pub fn initialize_source_fields(&mut self, primary: bool, default_branch: &str) {
        if self.source_ref_name.is_none() || self.source_subdir.is_none() {
            self.source_ref_name = Some(self.source_branch(primary, default_branch));
            self.source_subdir = Some(self.source_dir());
        }
    }

    /// `legacy_backport_source_fields` (`page.rb:299`), `before_update`
    /// unless workflow.
    pub fn legacy_backport_source_fields(&mut self, primary: bool) {
        if !(self.source_ref_name.is_none() || self.source_subdir.is_none()) {
            return;
        }
        let (r, d) = if primary {
            ("master", "/")
        } else {
            match self.source.as_deref() {
                Some("master") => ("master", "/"),
                Some("master /docs") => ("master", "/docs"),
                _ => ("gh-pages", "/"),
            }
        };
        self.source_ref_name = Some(r.into());
        self.source_subdir = Some(d.into());
    }

    /// The source callbacks around a save: `validate_legacy_source`, then
    /// `initialize_source_fields` on create or `legacy_backport_source_fields`
    /// on update, all skipped for workflow builds (`page.rb:59-62`).
    pub fn before_save(&mut self, is_new: bool, build_types_enabled: bool, primary: bool, default_branch: &str) {
        if self.workflow_build_enabled(build_types_enabled) {
            return;
        }
        self.validate_legacy_source();
        if is_new {
            self.initialize_source_fields(primary, default_branch);
        } else {
            self.legacy_backport_source_fields(primary);
        }
    }

    /// `Page#soft_deleted?`
    pub fn soft_deleted(&self) -> bool {
        self.deleted_at.is_some()
    }

    /// `page.deleted_at && page.should_soft_delete?`: the page is disabled
    /// because the plan no longer supports it.
    pub fn disabled_by_plan(&self, soft_deletion: bool) -> bool {
        self.deleted_at.is_some() && soft_deletion
    }

    /// `ensure_soft_deleted_page_has_no_cname` and
    /// `ensure_live_page_has_no_deleted_cname` (`page.rb:1727-1741`): the
    /// model errors as `(attribute, message)`.
    pub fn validation_errors(&self, soft_deletion: bool) -> Vec<(&'static str, &'static str)> {
        let mut out = Vec::new();
        if !soft_deletion {
            return out;
        }
        if self.deleted_at.is_some() && self.cname.is_some() {
            out.push(("cname", "can not be present while the page has a deleted_at date"));
        }
        if self.deleted_at.is_none() && self.deleted_cname.is_some() {
            out.push(("deleted_cname", "can not be present unless the page has a deleted_at date"));
        }
        out
    }

    /// `Page#soft_delete!` (`page.rb:1205`). `false` when nothing changed.
    pub fn soft_delete(&mut self, now: i64, soft_deletion: bool) -> bool {
        if self.deleted_at.is_some() || !soft_deletion {
            return false;
        }
        self.deleted_at = Some(now);
        self.deleted_cname = self.cname.take();
        true
    }

    /// `Page#restore_deleted` (`page.rb:1219`). `cname_taken` is whether the
    /// deleted cname is now used elsewhere (the `RecordNotUnique` retry).
    pub fn restore_deleted(&mut self, cname_taken: bool) -> bool {
        if self.deleted_at.is_none() {
            return false;
        }
        self.deleted_at = None;
        let c = self.deleted_cname.take();
        self.cname = if cname_taken { None } else { c };
        true
    }
}

/// The repository facts the source rules need: `repo.pages_branch`
/// (`repository/pages_dependency.rb:136`).
pub fn pages_branch(
    page: Option<&Page>,
    build_types_enabled: bool,
    primary: bool,
    default_branch: &str,
) -> Option<String> {
    match page {
        Some(p) if p.workflow_build_enabled(build_types_enabled) => None,
        Some(p) => Some(p.source_branch(primary, default_branch)),
        None if primary => Some(default_branch.into()),
        None => Some("gh-pages".into()),
    }
}

/// `validate_source_fields` (`repository_pages.rb:14`). The error is the 400
/// "Invalid source/path value".
pub fn validate_source_fields(
    branch: Option<&str>,
    path: Option<&str>,
    set_default_ref_name: bool,
    primary: bool,
    default_branch: &str,
) -> Result<(Option<String>, String), crate::policy::PagesError> {
    if let Some(p) = path {
        if !VALID_SUBDIRS.contains(&p) {
            return Err(crate::policy::PagesError::InvalidSourcePath);
        }
    }
    let mut r = branch.map(str::to_owned);
    if set_default_ref_name && r.is_none() {
        r = Some(if primary { default_branch.into() } else { "gh-pages".into() });
    }
    Ok((r, path.unwrap_or("/").to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> Page {
        Page::new(RepoId::new(1).unwrap())
    }

    #[test]
    fn source_branch_and_dir() {
        let mut p = page();
        assert_eq!(p.source_branch(false, "main"), "gh-pages");
        assert_eq!(p.source_branch(true, "main"), "main");
        p.source = Some("master /docs".into());
        assert_eq!(p.source_branch(false, "main"), "master");
        assert_eq!(p.source_dir(), "/docs");
        assert_eq!(p.cname_path(), "docs/CNAME");
        p.source_ref_name = Some("site".into());
        p.source_subdir = Some("/".into());
        assert_eq!(p.source_branch(false, "main"), "site");
        assert_eq!(p.cname_path(), "CNAME");
    }

    #[test]
    fn set_source_backports_legacy_value() {
        let mut p = page();
        p.set_source(None, None, Some("master"), Some("/docs"));
        assert_eq!(p.source.as_deref(), Some("master /docs"));
        p.set_source(None, Some(BuildType::Workflow), Some("main"), Some("/"));
        assert_eq!(p.source, None);
        assert_eq!(p.build_type, BuildType::Workflow);
        p.set_source(Some("gh-pages"), None, None, None);
        assert_eq!(p.source, None);
    }

    #[test]
    fn create_initializes_source_fields() {
        let mut p = page();
        p.source = Some("gh-pages".into());
        p.before_save(true, true, false, "main");
        assert_eq!(p.source, None);
        assert_eq!(p.source_ref_name.as_deref(), Some("gh-pages"));
        assert_eq!(p.source_subdir.as_deref(), Some("/"));
    }

    #[test]
    fn source_fields_validation() {
        assert_eq!(
            validate_source_fields(None, Some("/x"), true, false, "main"),
            Err(crate::policy::PagesError::InvalidSourcePath)
        );
        assert_eq!(
            validate_source_fields(None, None, true, false, "main"),
            Ok((Some("gh-pages".into()), "/".into()))
        );
        assert_eq!(validate_source_fields(None, None, true, true, "main"), Ok((Some("main".into()), "/".into())));
        assert_eq!(validate_source_fields(None, None, false, true, "main"), Ok((None, "/".into())));
    }

    #[test]
    fn soft_delete_round_trip() {
        let mut p = page();
        p.cname = Some("example.com".into());
        assert!(!p.soft_delete(5, false));
        assert!(p.soft_delete(5, true));
        assert_eq!(p.cname, None);
        assert!(p.validation_errors(true).is_empty());
        assert!(p.restore_deleted(false));
        assert_eq!(p.cname.as_deref(), Some("example.com"));
    }
}
