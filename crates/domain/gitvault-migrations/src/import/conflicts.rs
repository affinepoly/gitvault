//! `ConflictsDetector` and its per-model detectors
//! (`lib/github/migrator/conflicts_detector{,/*}.rb`). Checks the unmapped,
//! non-final user, organization, repository and team resources and
//! proposes an action for each conflict. Project conflicts are not ported.

use std::collections::BTreeMap;

use crate::import::mapper::MigrationScope;
use crate::import::resource::{migratable_model_for, Action, MigratableResource, ResourceSet, MIGRATABLE_MODELS};
use crate::import::{TargetKind, TargetLookup, TargetModel, UrlTranslator};

/// One conflict, as `gh-migrator conflicts` lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub model_type: String,
    pub source_url: String,
    pub target_url: Option<String>,
    pub action: Option<Action>,
    pub notes: Option<String>,
}

/// `ConflictDetectionResult`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Detection {
    target_url: Option<String>,
    action: Option<Action>,
    notes: Option<String>,
}

impl Detection {
    fn new(target_url: Option<String>, action: Action, notes: Option<&str>) -> Self {
        Self { target_url, action: Some(action), notes: notes.map(Into::into) }
    }
    fn is_conflict(&self) -> bool {
        self.target_url.is_some() || self.action.is_some() || self.notes.is_some()
    }
}

pub struct Detector<'a, T: TargetLookup> {
    pub target: &'a T,
    pub translator: &'a UrlTranslator,
    pub resources: &'a ResourceSet,
    pub scope: Option<MigrationScope>,
    /// `GitVault.url`, for the ghost user's URL.
    pub base_url: &'a str,
    /// The ghost login (`User.ghost.login`).
    pub ghost_login: &'a str,
    pub enterprise: bool,
}

impl<T: TargetLookup> Detector<'_, T> {
    /// `ConflictsDetector#call`, stopping after `max` conflicts.
    pub fn detect(&self, max: Option<usize>) -> Vec<Conflict> {
        let mut out = Vec::new();
        for mm in MIGRATABLE_MODELS.iter().filter(|m| m.check_for_conflicts()) {
            for res in self.resources.by_model_type(mm.model_type) {
                if res.state.is_mapped() || res.state.is_final() {
                    continue;
                }
                if max.is_some_and(|m| out.len() >= m) {
                    return out;
                }
                let d = match mm.model_type {
                    "user" => self.user(res),
                    "organization" => self.organization(res),
                    "repository" => self.repository(res),
                    "team" => self.team(res),
                    _ => continue,
                };
                if d.is_conflict() {
                    out.push(Conflict {
                        model_type: mm.model_type.into(),
                        source_url: res.source_url.clone(),
                        target_url: d.target_url,
                        action: d.action,
                        notes: d.notes,
                    });
                }
            }
        }
        out
    }

    /// `conflicts?`.
    pub fn any(&self) -> bool {
        !self.detect(Some(1)).is_empty()
    }

    fn reference_url(res: &MigratableResource) -> String {
        res.target_url.clone().unwrap_or_else(|| res.source_url.clone())
    }

    fn recommended(&self, res: &MigratableResource) -> Option<Action> {
        res.model_type.as_deref().and_then(|m| migratable_model_for(m, self.enterprise)).and_then(|m| m.recommended_action)
    }

    fn invalid(&self, url: &str) -> bool {
        !self.target.url_valid(url)
    }

    fn mannequin_url(&self, res: &MigratableResource) -> String {
        let login = res.source_url.rsplit('/').next().unwrap_or_default();
        format!("{}/{}", self.base_url.trim_end_matches('/'), login)
    }

    /// `UserConflictsDetector`.
    fn user(&self, res: &MigratableResource) -> Detection {
        let reference = Self::reference_url(res);
        if reference.is_empty() {
            return Detection::default();
        }
        let scoped = self.scope.is_some();
        let model = self.target.model_for_url(&reference).or_else(|| {
            // existing_mannequin
            let scope = self.scope?;
            if !res.is_skip() {
                return None;
            }
            let login = self.translator.extract(self.translator.to.get("user")?, &reference)?.get("user")?.clone();
            self.target.mannequin(scope.org_id, &login)
        });
        let skipping_to_mannequin = |m: &TargetModel| res.is_skip() && matches!(m.kind, TargetKind::Mannequin { .. });
        if let Some(m) = model.as_ref().filter(|m| !skipping_to_mannequin(m)) {
            if matches!(m.kind, TargetKind::User { ghost: true }) {
                return Detection::new(
                    Some(format!("{}/{}", self.base_url.trim_end_matches('/'), self.ghost_login)),
                    Action::Map,
                    Some("Ghost user already exists on target"),
                );
            }
            let member = self.scope.is_some_and(|s| self.target.is_member(s.org_id, m.id));
            if !scoped || matches!(m.kind, TargetKind::Mannequin { .. }) || member {
                return Detection { target_url: Some(m.url.clone()), action: self.recommended(res), notes: None };
            }
            if res.is_skip() {
                return Detection::default();
            }
            return Detection::new(
                Some(reference),
                Action::Skip,
                Some("User exists on target, but is not a member of the importing Organization"),
            );
        }
        if self.invalid(&reference) {
            if !scoped {
                return Detection::new(None, Action::Rename, Some("Invalid value in url"));
            }
            if res.is_skip() {
                return Detection::default();
            }
            return Detection::new(Some(self.mannequin_url(res)), Action::Skip, Some("Invalid value in url"));
        }
        if scoped && !res.is_skip() {
            return Detection::new(Some(self.mannequin_url(res)), Action::Skip, Some("User does not exist on target"));
        }
        Detection::default()
    }

    /// `OrganizationConflictsDetector`.
    fn organization(&self, res: &MigratableResource) -> Detection {
        let reference = Self::reference_url(res);
        let org_map_conflict = |scope: MigrationScope| {
            Detection {
                target_url: self.target.account(scope.org_id).map(|o| o.url),
                action: self.recommended(res),
                notes: Some("Organizations must be mapped to importing Organization".into()),
            }
        };
        if let Some(m) = self.target.model_for_url(&reference) {
            return match self.scope {
                Some(s) if m.id != s.org_id || m.kind != TargetKind::Organization => org_map_conflict(s),
                _ => Detection { target_url: Some(m.url), action: self.recommended(res), notes: None },
            };
        }
        if self.invalid(&reference) {
            return match self.scope {
                Some(s) => org_map_conflict(s),
                None => Detection::new(None, Action::Rename, Some("Invalid value in url")),
            };
        }
        match self.scope {
            Some(s) => org_map_conflict(s),
            None => Detection::default(),
        }
    }

    fn parent_model(&self, source_url: &str) -> Option<TargetModel> {
        let parent = self.resources.resources.iter().find(|r| r.source_url == source_url)?;
        self.target.account(parent.model_id?)
    }

    /// `RepositoryConflictsDetector`.
    fn repository(&self, res: &MigratableResource) -> Detection {
        let unrewritten = Self::reference_url(res);
        let tr = self.translator;
        let (Some(src_repo), Some(src_org), Some(src_user), Some(to_repo)) =
            (tr.from.get("repository"), tr.from.get("organization"), tr.from.get("user"), tr.to.get("repository"))
        else {
            return Detection::default();
        };
        let repo_params = tr.extract(src_repo, &res.source_url).unwrap_or_default();
        let owner = repo_params.get("owner").cloned().unwrap_or_default();
        let with = |k: &str| {
            let mut p = repo_params.clone();
            p.insert(k.into(), owner.clone());
            p
        };
        let parent_org_url = tr.expand(src_org, &with("organization"));
        let parent_user_url = tr.expand(src_user, &with("user"));

        // unsupported_import_found?
        if self.scope.is_some() {
            let owned_by_org = self
                .resources
                .resources
                .iter()
                .find(|r| r.source_url == parent_org_url)
                .is_some_and(|r| r.model_type.as_deref() == Some("organization"));
            if !owned_by_org {
                return Detection::new(None, Action::Conflict, Some("User repository imports are not supported."));
            }
        }

        let parent = self
            .parent_model(&parent_org_url)
            .filter(|m| m.kind == TargetKind::Organization)
            .or_else(|| self.parent_model(&parent_user_url).filter(|m| matches!(m.kind, TargetKind::User { .. })));
        let reference = parent.and_then(|p| {
            let mut params: BTreeMap<String, String> = match &res.target_url {
                Some(t) => tr.extract(to_repo, t)?,
                None => repo_params.clone(),
            };
            params.extend(tr.default_params());
            params.insert("owner".into(), p.login.clone()?);
            Some(tr.expand(to_repo, &params))
        });
        if let Some(m) = reference.as_deref().and_then(|u| self.target.model_for_url(u)) {
            return Detection {
                target_url: Some(m.url),
                action: Some(Action::Rename),
                notes: if res.target_url.is_some() { res.warning.clone() } else { None },
            };
        }
        if self.invalid(&unrewritten) {
            return Detection::new(None, Action::Rename, Some("Invalid value in url"));
        }
        Detection::default()
    }

    /// `TeamConflictsDetector`.
    fn team(&self, res: &MigratableResource) -> Detection {
        let unrewritten = Self::reference_url(res);
        let tr = self.translator;
        let reference = (|| {
            let params = tr.extract(tr.from.get("team")?, &res.source_url)?;
            let mut org_params = params.clone();
            org_params.insert("organization".into(), params.get("owner")?.clone());
            let parent_org_url = tr.expand(tr.from.get("organization")?, &org_params);
            let org_target = self.resources.target_url_for(&parent_org_url)?;
            let org = self.target.model_for_url(&org_target)?;
            let mut p = params.clone();
            p.extend(tr.default_params());
            p.insert("owner".into(), org.login?);
            p.insert("team".into(), parameterize(params.get("team")?));
            Some(tr.expand(tr.to.get("team")?, &p))
        })();
        if let Some(m) = reference.as_deref().and_then(|u| self.target.model_for_url(u)) {
            return Detection { target_url: Some(m.url), action: self.recommended(res), notes: None };
        }
        if self.invalid(&unrewritten) {
            return Detection::new(None, Action::Rename, Some("Invalid value in url"));
        }
        Detection::default()
    }
}

/// ActiveSupport `String#parameterize` (ASCII): lower-case, runs of other
/// characters become one `-`, no leading or trailing `-`.
pub fn parameterize(s: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push(c.to_ascii_lowercase());
        } else {
            dash = true;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::mapper::tests::target;
    use crate::import::resource::ResourceState;

    fn translator() -> UrlTranslator {
        UrlTranslator::new(None, "https", "gv.test")
    }

    fn set(rs: Vec<MigratableResource>) -> ResourceSet {
        ResourceSet { resources: rs }
    }

    fn r(mt: &str, src: &str) -> MigratableResource {
        MigratableResource::new("g", mt, src)
    }

    fn detect(rs: &ResourceSet, scoped: bool) -> Vec<Conflict> {
        let t = target();
        let tr = translator();
        Detector {
            target: &t,
            translator: &tr,
            resources: rs,
            scope: scoped.then_some(MigrationScope { org_id: 1 }),
            base_url: "https://gv.test",
            ghost_login: "ghost",
            enterprise: false,
        }
        .detect(None)
    }

    #[test]
    fn users() {
        let rs = set(vec![
            r("user", "https://gv.test/mona"),
            r("user", "https://gv.test/hubot"),
            r("user", "https://gv.test/newbie"),
            r("user", "https://gv.test/ghost"),
            r("user", "https://gv.test/bad-"),
        ]);
        let c = detect(&rs, true);
        let summary: Vec<_> = c.iter().map(|c| (c.target_url.clone().unwrap_or_default(), c.action, c.notes.clone().unwrap_or_default())).collect();
        assert_eq!(
            summary,
            vec![
                ("https://gv.test/mona".into(), Some(Action::Map), String::new()),
                ("https://gv.test/hubot".into(), Some(Action::Skip), "User exists on target, but is not a member of the importing Organization".into()),
                ("https://gv.test/newbie".into(), Some(Action::Skip), "User does not exist on target".into()),
                ("https://gv.test/ghost".into(), Some(Action::Map), "Ghost user already exists on target".into()),
                ("https://gv.test/bad-".into(), Some(Action::Skip), "Invalid value in url".into()),
            ]
        );
        // Unscoped: a missing user is no conflict.
        let rs = set(vec![r("user", "https://gv.test/newbie")]);
        assert!(detect(&rs, false).is_empty());
    }

    #[test]
    fn mapped_and_final_resources_are_skipped() {
        let mut a = r("user", "https://gv.test/hubot");
        a.state = ResourceState::Map;
        let mut b = r("user", "https://gv.test/hubot2");
        b.state = ResourceState::Imported;
        assert!(detect(&set(vec![a, b]), true).is_empty());
    }

    #[test]
    fn organizations() {
        let c = detect(&set(vec![r("organization", "https://src.test/acme")]), true);
        assert_eq!(c[0].target_url.as_deref(), Some("https://gv.test/acme"));
        assert_eq!(c[0].notes.as_deref(), Some("Organizations must be mapped to importing Organization"));
        let c = detect(&set(vec![r("organization", "https://gv.test/acme")]), true);
        assert_eq!((c[0].action, c[0].notes.clone()), (Some(Action::Map), None));
        let c = detect(&set(vec![r("organization", "https://gv.test/other")]), true);
        assert!(c[0].notes.is_some());
    }

    #[test]
    fn repositories() {
        // A user-owned repository cannot be imported into an organization.
        let c = detect(&set(vec![r("repository", "https://src.test/mona/x")]), true);
        assert_eq!(c[0].notes.as_deref(), Some("User repository imports are not supported."));
        // The parent org maps to acme; acme/widgets exists, so rename.
        let mut org = r("organization", "https://src.test/old");
        org.model_id = Some(1);
        org.state = ResourceState::Map;
        let c = detect(&set(vec![org.clone(), r("repository", "https://src.test/old/widgets")]), true);
        assert_eq!(c.len(), 1);
        assert_eq!((c[0].action, c[0].target_url.as_deref()), (Some(Action::Rename), Some("https://gv.test/acme/widgets")));
        let c = detect(&set(vec![org, r("repository", "https://src.test/old/fresh")]), true);
        assert!(c.is_empty());
    }

    #[test]
    fn teams() {
        let mut org = r("organization", "https://src.test/old");
        org.target_url = Some("https://gv.test/acme".into());
        org.state = ResourceState::Map;
        let c = detect(&set(vec![org.clone(), r("team", "https://src.test/orgs/old/teams/Core")]), true);
        assert_eq!((c[0].action, c[0].target_url.as_deref()), (Some(Action::Merge), Some("https://gv.test/orgs/acme/teams/core")));
        assert!(detect(&set(vec![org, r("team", "https://src.test/orgs/old/teams/new")]), true).is_empty());
        assert_eq!(parameterize("Core Team!"), "core-team");
    }
}
