//! `ImportMapper::MappingInput` and `MigratableResourceMapper`
//! (`lib/github/migrator/import_mapper/*.rb`): apply one mapping (map,
//! rename, skip to a mannequin, ...) to a resource, with the legacy
//! messages.

use crate::error::MigrationError;
use crate::import::resource::{migratable_model_for, Action, MigratableResource, ResourceState};
use crate::import::{TargetKind, TargetLookup, TargetModel};

/// `MappingInput`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MappingInput {
    pub source_url: String,
    pub target_url: Option<String>,
    pub action: Option<Action>,
    /// Kept only when it names a migratable model.
    pub model_type: Option<String>,
}

impl MappingInput {
    /// Fails with "missing argument: target_url" unless the action is `skip`.
    pub fn new(
        source_url: &str,
        target_url: Option<&str>,
        action: Option<Action>,
        model_type: Option<&str>,
    ) -> Result<Self, MigrationError> {
        let target_url = target_url.filter(|t| !t.trim().is_empty()).map(str::to_owned);
        if target_url.is_none() && action != Some(Action::Skip) {
            return Err(MigrationError::MissingTargetUrl);
        }
        Ok(Self {
            source_url: source_url.into(),
            target_url,
            action,
            model_type: model_type.filter(|m| migratable_model_for(m, false).is_some()).map(str::to_owned),
        })
    }
}

/// The importing organization (`organization:`); `None` is an unscoped
/// (GHES admin) migration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MigrationScope {
    pub org_id: u64,
}

const MODEL_TYPES_REQUIRING_MAPPING: [&str; 2] = ["organization", "user"];

fn fail(res: &mut MigratableResource, err: MigrationError) -> MigrationError {
    res.warning = Some(err.message());
    err
}

fn action_name(a: Option<Action>) -> &'static str {
    a.map_or("", Action::name)
}

/// `MigratableResourceMapper#call`. On success the resource is in the
/// action's pending state with no warning; on failure the warning holds the
/// message and the error is returned.
pub fn map_resource(
    res: &mut MigratableResource,
    input: &MappingInput,
    scope: Option<MigrationScope>,
    target: &impl TargetLookup,
    enterprise: bool,
) -> Result<(), MigrationError> {
    if res.model_type.is_none() {
        res.model_type = input.model_type.clone();
    }
    res.target_url = input.target_url.clone();
    let target_url = input.target_url.clone().unwrap_or_default();
    let requires_map =
        scope.is_some() && input.model_type.as_deref().is_some_and(|m| MODEL_TYPES_REQUIRING_MAPPING.contains(&m));
    let mut action = input.action;

    if action == Some(Action::Skip) {
        // attempt_skip
        let Some(scope) = scope else {
            return Err(fail(res, MigrationError::FailedMapping("Cannot skip without a migration scope".into())));
        };
        if let Some(user) = target.model_for_url(&target_url) {
            if target.is_member(scope.org_id, user.id) {
                return Err(fail(
                    res,
                    MigrationError::FailedMapping(format!(
                        "Cannot skip and use the URL {target_url} because there is already a user with that URL"
                    )),
                ));
            }
        }
        let login = target_url.rsplit('/').next().unwrap_or_default();
        if let Some(m) = target.mannequin(scope.org_id, login) {
            res.model_id = Some(m.id);
        }
    } else {
        // attempt_map_or_rename
        let model = input.target_url.as_deref().and_then(|u| target.model_for_url(u));
        if let Some(model) = model {
            if action == Some(Action::Rename) {
                return Err(fail(
                    res,
                    MigrationError::CannotRenameToExistingModel(format!(
                        "Cannot rename {} to {} because target already exists",
                        input.source_url, target_url
                    )),
                ));
            }
            if outside_scope(&model, scope, target) {
                action = Some(Action::Conflict);
            }
            if action != Some(Action::Conflict) {
                res.model_id = Some(model.id);
            }
            if matches!(action, None | Some(Action::MapOrRename)) {
                action = Some(Action::Map);
            }
        } else if action == Some(Action::Map) {
            if requires_map {
                action = Some(Action::Conflict);
            } else {
                return Err(fail(
                    res,
                    MigrationError::CannotMapToMissingTarget(format!(
                        "Cannot map {} to {} because target could not be found",
                        input.source_url, target_url
                    )),
                ));
            }
        } else {
            if matches!(action, None | Some(Action::MapOrRename)) {
                action = Some(Action::Rename);
            }
            if requires_map {
                return Err(fail(
                    res,
                    MigrationError::FailedMapping(format!(
                        "Unsupported action {} for {}. This operation is not supported.",
                        action_name(action),
                        res.model_type.as_deref().unwrap_or_default()
                    )),
                ));
            }
        }
    }

    let model = res.model_type.as_deref().and_then(|m| migratable_model_for(m, enterprise));
    match model {
        None => {
            return Err(fail(
                res,
                MigrationError::FailedMapping(
                    "Model name required because it cannot be inferred from a pre-existing record".into(),
                ),
            ))
        }
        Some(mm) if !action.is_some_and(|a| mm.mapping_actions.contains(&a)) => {
            let allowed: Vec<&str> = mm.mapping_actions.iter().map(|a| a.name()).collect();
            return Err(fail(
                res,
                MigrationError::FailedMapping(format!(
                    "Unsupported action {} for {}, must be one of {}",
                    action_name(action),
                    mm.model_type,
                    allowed.join(", ")
                )),
            ));
        }
        Some(_) => {}
    }

    res.warning = None;
    res.state = ResourceState::from_action(action.unwrap_or(Action::Map));
    Ok(())
}

/// `model_outside_target_scope?`: another organization, or a user (not a
/// ghost) who is not a member of the importing organization.
fn outside_scope(model: &TargetModel, scope: Option<MigrationScope>, target: &impl TargetLookup) -> bool {
    let Some(scope) = scope else { return false };
    match model.kind {
        TargetKind::Organization => model.id != scope.org_id,
        TargetKind::User { ghost: false } => !target.is_member(scope.org_id, model.id),
        _ => false,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::HashMap;

    /// A target with users `mona` (member of org 1), `hubot` (not a member),
    /// org `acme` (1), org `other` (2), mannequin `ghost-mona` in org 1, and
    /// repo `acme/widgets`.
    #[derive(Default)]
    pub struct Target {
        pub models: HashMap<String, TargetModel>,
        pub members: Vec<(u64, u64)>,
        pub mannequins: Vec<(u64, TargetModel)>,
    }

    pub fn target() -> Target {
        let mut t = Target::default();
        let mut add = |url: &str, id, kind, login: Option<&str>| {
            t.models.insert(url.into(), TargetModel { id, kind, login: login.map(Into::into), url: url.into() });
        };
        add("https://gv.test/mona", 10, TargetKind::User { ghost: false }, Some("mona"));
        add("https://gv.test/hubot", 11, TargetKind::User { ghost: false }, Some("hubot"));
        add("https://gv.test/ghost", 12, TargetKind::User { ghost: true }, Some("ghost"));
        add("https://gv.test/acme", 1, TargetKind::Organization, Some("acme"));
        add("https://gv.test/other", 2, TargetKind::Organization, Some("other"));
        add("https://gv.test/acme/widgets", 100, TargetKind::Repository, None);
        add("https://gv.test/orgs/acme/teams/core", 200, TargetKind::Team, None);
        t.members.push((1, 10));
        t.mannequins.push((
            1,
            TargetModel {
                id: 50,
                kind: TargetKind::Mannequin { source_login: "octo".into() },
                login: Some("octo".into()),
                url: "https://gv.test/octo".into(),
            },
        ));
        t
    }

    impl TargetLookup for Target {
        fn model_for_url(&self, url: &str) -> Option<TargetModel> {
            self.models.get(url).cloned()
        }
        fn account(&self, id: u64) -> Option<TargetModel> {
            self.models.values().find(|m| m.id == id && m.login.is_some()).cloned()
        }
        fn is_member(&self, org: u64, user: u64) -> bool {
            self.members.contains(&(org, user))
        }
        fn mannequin(&self, org: u64, login: &str) -> Option<TargetModel> {
            self.mannequins.iter().find(|(o, m)| *o == org && m.login.as_deref() == Some(login)).map(|(_, m)| m.clone())
        }
    }

    const SCOPE: Option<MigrationScope> = Some(MigrationScope { org_id: 1 });

    fn res(model_type: &str, src: &str) -> MigratableResource {
        MigratableResource::new("g", model_type, src)
    }

    fn input(src: &str, target: Option<&str>, action: Option<Action>, mt: Option<&str>) -> MappingInput {
        MappingInput::new(src, target, action, mt).unwrap()
    }

    #[test]
    fn target_url_required_unless_skip() {
        assert_eq!(MappingInput::new("s", None, Some(Action::Map), None), Err(MigrationError::MissingTargetUrl));
        assert!(MappingInput::new("s", None, Some(Action::Skip), None).is_ok());
        assert_eq!(MappingInput::new("s", Some("t"), None, Some("widget")).unwrap().model_type, None);
    }

    #[test]
    fn map_to_existing_member() {
        let mut r = res("user", "https://src/mona");
        map_resource(&mut r, &input("https://src/mona", Some("https://gv.test/mona"), None, Some("user")), SCOPE, &target(), false)
            .unwrap();
        assert_eq!(r.state, ResourceState::Map);
        assert_eq!(r.model_id, Some(10));
        assert_eq!(r.warning, None);
    }

    #[test]
    fn non_member_becomes_conflict() {
        let mut r = res("user", "https://src/hubot");
        map_resource(&mut r, &input("https://src/hubot", Some("https://gv.test/hubot"), Some(Action::Map), Some("user")), SCOPE, &target(), false)
            .unwrap();
        assert_eq!(r.state, ResourceState::Conflict);
        assert_eq!(r.model_id, None);
    }

    #[test]
    fn rename_onto_existing_fails() {
        let mut r = res("repository", "https://src/acme/widgets");
        let err = map_resource(
            &mut r,
            &input("https://src/acme/widgets", Some("https://gv.test/acme/widgets"), Some(Action::Rename), None),
            SCOPE,
            &target(),
            false,
        )
        .unwrap_err();
        assert_eq!(
            err,
            MigrationError::CannotRenameToExistingModel(
                "Cannot rename https://src/acme/widgets to https://gv.test/acme/widgets because target already exists".into()
            )
        );
        assert_eq!(r.warning.as_deref(), Some(err.message().as_str()));
    }

    #[test]
    fn map_to_missing() {
        let mut r = res("repository", "https://src/acme/x");
        let err = map_resource(&mut r, &input("https://src/acme/x", Some("https://gv.test/acme/x"), Some(Action::Map), None), SCOPE, &target(), false)
            .unwrap_err();
        assert!(matches!(err, MigrationError::CannotMapToMissingTarget(_)));
        // Users and organizations in a scoped migration become conflicts instead.
        let mut r = res("user", "https://src/nobody");
        map_resource(&mut r, &input("https://src/nobody", Some("https://gv.test/nobody"), Some(Action::Map), Some("user")), SCOPE, &target(), false)
            .unwrap();
        assert_eq!(r.state, ResourceState::Conflict);
    }

    #[test]
    fn rename_to_new_name() {
        let mut r = res("repository", "https://src/acme/widgets");
        map_resource(&mut r, &input("https://src/acme/widgets", Some("https://gv.test/acme/widgets2"), None, None), SCOPE, &target(), false)
            .unwrap();
        assert_eq!(r.state, ResourceState::Rename);
        let mut r = res("user", "https://src/nobody");
        let err = map_resource(&mut r, &input("https://src/nobody", Some("https://gv.test/nobody"), None, Some("user")), SCOPE, &target(), false)
            .unwrap_err();
        assert_eq!(err.message(), "Unsupported action rename for user. This operation is not supported.");
    }

    #[test]
    fn skip_to_mannequin() {
        let mut r = res("user", "https://src/octo");
        map_resource(&mut r, &input("https://src/octo", Some("https://gv.test/octo"), Some(Action::Skip), None), SCOPE, &target(), false)
            .unwrap();
        assert_eq!((r.state, r.model_id), (ResourceState::Skip, Some(50)));
        let err = map_resource(&mut r, &input("https://src/mona", Some("https://gv.test/mona"), Some(Action::Skip), None), SCOPE, &target(), false)
            .unwrap_err();
        assert_eq!(
            err.message(),
            "Cannot skip and use the URL https://gv.test/mona because there is already a user with that URL"
        );
        let err = map_resource(&mut r, &input("https://src/x", None, Some(Action::Skip), None), None, &target(), false).unwrap_err();
        assert_eq!(err.message(), "Cannot skip without a migration scope");
        // GHES users cannot be skipped.
        let mut r = res("user", "https://src/octo");
        let err = map_resource(&mut r, &input("https://src/octo", Some("https://gv.test/octo"), Some(Action::Skip), None), SCOPE, &target(), true)
            .unwrap_err();
        assert_eq!(err.message(), "Unsupported action skip for user, must be one of map, rename, map_or_rename, conflict");
    }

    #[test]
    fn unsupported_action_and_unknown_model() {
        let mut r = res("issue", "https://src/a/b/issues/1");
        let err = map_resource(&mut r, &input("https://src/a/b/issues/1", Some("https://gv.test/a/b/issues/9"), Some(Action::Merge), None), SCOPE, &target(), false)
            .unwrap_err();
        assert_eq!(err.message(), "Unsupported action merge for issue, must be one of map");
        let mut r = MigratableResource { model_type: None, ..res("x", "https://src/q") };
        let err = map_resource(&mut r, &input("https://src/q", Some("https://gv.test/q2"), None, None), None, &target(), false).unwrap_err();
        assert_eq!(err.message(), "Model name required because it cannot be inferred from a pre-existing record");
    }

    #[test]
    fn other_org_is_conflict() {
        let mut r = res("organization", "https://src/acme");
        map_resource(&mut r, &input("https://src/acme", Some("https://gv.test/other"), Some(Action::Map), Some("organization")), SCOPE, &target(), false)
            .unwrap();
        assert_eq!(r.state, ResourceState::Conflict);
    }
}
