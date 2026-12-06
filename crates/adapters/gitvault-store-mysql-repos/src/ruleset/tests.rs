use gitvault_core::protection::RequiredStatusCheck;
use serde_json::json;

use super::*;

fn repo() -> RepoTarget {
    RepoTarget { id: 5, name: "web".into(), org: Some((9, "acme".into())) }
}

#[test]
fn simple_rule_types() {
    for (t, r) in [
        ("creation", Rule::Creation),
        ("update", Rule::Update),
        ("deletion", Rule::Deletion),
        ("non_fast_forward", Rule::NonFastForward),
        ("required_linear_history", Rule::RequiredLinearHistory),
        ("required_signatures", Rule::RequiredSignatures),
        ("pull_request", Rule::PullRequest),
        ("merge_queue", Rule::MergeQueue),
    ] {
        assert_eq!(rule_from_config(t, None).unwrap(), r);
        assert_eq!(rule_from_config(t, Some("{\"x\": 1}")).unwrap(), r);
    }
}

#[test]
fn unknown_rule_type_is_unsupported() {
    for t in ["file_path_restriction", "workflows", "ruleset_required_signatures", "Creation"] {
        assert_eq!(rule_from_config(t, None).unwrap(), Rule::Unsupported { rule_type: t.into() });
    }
}

#[test]
fn status_checks_and_deployments() {
    let p = r#"{"required_status_checks":[{"context":"ci","integration_id":3},{"context":"lint"}],"do_not_enforce_on_create":true,"strict_required_status_checks_policy":false}"#;
    assert_eq!(
        rule_from_config("required_status_checks", Some(p)).unwrap(),
        Rule::RequiredStatusChecks {
            checks: vec![RequiredStatusCheck::new("ci", Some(3)), RequiredStatusCheck::new("lint", None)],
            strict: false,
            do_not_enforce_on_create: true,
        }
    );
    // Ruby truthiness: any non-nil, non-false value.
    let p = r#"{"required_status_checks":[],"do_not_enforce_on_create":"false","strict_required_status_checks_policy":true}"#;
    assert_eq!(
        rule_from_config("required_status_checks", Some(p)).unwrap(),
        Rule::RequiredStatusChecks { checks: vec![], strict: true, do_not_enforce_on_create: true }
    );
    assert_eq!(
        rule_from_config("required_status_checks", None).unwrap(),
        Rule::RequiredStatusChecks { checks: vec![], strict: false, do_not_enforce_on_create: false }
    );
    assert!(rule_from_config("required_status_checks", Some(r#"{"required_status_checks":[{"context":"a","integration_id":-1}]}"#)).is_err());
    assert!(rule_from_config("required_status_checks", Some(r#"{"required_status_checks":[{}]}"#)).is_err());
    assert!(rule_from_config("required_status_checks", Some("not json")).is_err());
    assert_eq!(
        rule_from_config("required_deployments", Some(r#"{"required_deployment_environments":["prod"]}"#)).unwrap(),
        Rule::RequiredDeployments { environments: vec!["prod".into()] }
    );
    assert!(rule_from_config("required_deployments", Some(r#"{"required_deployment_environments":"prod"}"#)).is_err());
}

#[test]
fn patterns() {
    let p = r#"{"operator":"starts_with","pattern":"feat/","negate":"true","name":""}"#;
    assert_eq!(
        rule_from_config("branch_name_pattern", Some(p)).unwrap(),
        Rule::BranchNamePattern(NamePattern { operator: PatternOperator::StartsWith, pattern: "feat/".into(), negate: true })
    );
    let p = r#"{"operator":"ends_with","pattern":"x"}"#;
    assert!(matches!(rule_from_config("tag_name_pattern", Some(p)).unwrap(), Rule::TagNamePattern(NamePattern { operator: PatternOperator::EndsWith, negate: false, .. })));
    let p = r#"{"operator":"contains","pattern":"x","negate":false}"#;
    assert!(matches!(rule_from_config("commit_message_pattern", Some(p)).unwrap(), Rule::CommitMessagePattern(NamePattern { operator: PatternOperator::Contains, .. })));
    // Any other operator is a regex (metadata_pattern_rule.rb `else regex = pattern`).
    let p = r#"{"operator":"bogus","pattern":"^a"}"#;
    assert!(matches!(rule_from_config("committer_email_pattern", Some(p)).unwrap(), Rule::CommitterEmailPattern(NamePattern { operator: PatternOperator::Regex, .. })));
    let p = r#"{"operator":"regex","pattern":".*"}"#;
    assert!(matches!(rule_from_config("commit_author_email_pattern", Some(p)).unwrap(), Rule::CommitAuthorEmailPattern(_)));
    assert_eq!(
        rule_from_config("branch_name_pattern", Some(r#"{"operator":"regex"}"#)).unwrap(),
        Rule::Unsupported { rule_type: "branch_name_pattern".into() }
    );
}

#[test]
fn bypass_actors() {
    let mut roles = HashMap::new();
    roles.insert(1, RoleRow { name: b"write".to_vec(), owner_id: None });
    roles.insert(2, RoleRow { name: b"maintain".to_vec(), owner_id: None });
    roles.insert(3, RoleRow { name: b"admin".to_vec(), owner_id: None });
    roles.insert(4, RoleRow { name: b"auditor".to_vec(), owner_id: Some(9) });
    roles.insert(5, RoleRow { name: b"read".to_vec(), owner_id: None });
    let b = |kind: &str, id: Option<u64>, mode: u8| BypassRow { ruleset_id: 1, actor_id: id, bypass_mode: mode, kind: kind.into() };
    use gitvault_core::rulesets::BypassMode;
    assert_eq!(bypass_actor(&b("UserBypassActor", Some(7), 0), &roles).unwrap(), BypassActor { kind: BypassActorKind::User(7), mode: BypassMode::Always });
    assert_eq!(bypass_actor(&b("RepositoryRoleBypassActor", Some(1), 1), &roles).unwrap().kind, BypassActorKind::RepositoryRole(RepoRole::Write));
    assert_eq!(bypass_actor(&b("RepositoryRoleBypassActor", Some(2), 0), &roles).unwrap().kind, BypassActorKind::RepositoryRole(RepoRole::Maintain));
    assert_eq!(bypass_actor(&b("RepositoryRoleBypassActor", Some(3), 0), &roles).unwrap().kind, BypassActorKind::RepositoryRole(RepoRole::Admin));
    assert_eq!(bypass_actor(&b("RepositoryRoleBypassActor", Some(4), 0), &roles).unwrap().kind, BypassActorKind::RepositoryRole(RepoRole::Custom(4)));
    assert_eq!(bypass_actor(&b("RepositoryRoleBypassActor", Some(5), 0), &roles).unwrap().kind, BypassActorKind::Unsupported);
    assert_eq!(bypass_actor(&b("RepositoryRoleBypassActor", Some(99), 0), &roles).unwrap().kind, BypassActorKind::Unsupported);
    assert_eq!(bypass_actor(&b("OrganizationAdminBypassActor", None, 2), &roles).unwrap(), BypassActor { kind: BypassActorKind::OrganizationAdmin, mode: BypassMode::Exempt });
    assert_eq!(bypass_actor(&b("TeamBypassActor", Some(3), 0), &roles).unwrap().kind, BypassActorKind::Unsupported);
    assert_eq!(bypass_actor(&b("DeployKeyBypassActor", None, 0), &roles).unwrap().kind, BypassActorKind::Unsupported);
    assert!(bypass_actor(&b("WhoKnowsBypassActor", None, 0), &roles).is_err());
    assert!(bypass_actor(&b("UserBypassActor", Some(7), 3), &roles).is_err());
}

#[test]
fn name_conditions() {
    let m = |p: serde_json::Value, n: &str| name_condition_matches(&p, n).unwrap();
    assert!(m(json!({"include": ["~ALL"], "exclude": []}), "web"));
    assert!(m(json!({"include": ["w*"], "exclude": ["*-old"]}), "web"));
    assert!(!m(json!({"include": ["w*"], "exclude": ["we?"]}), "web"));
    assert!(m(json!({"include": [], "exclude": ["x"]}), "web"));
    assert!(!m(json!({"include": [], "exclude": []}), "web"));
    assert!(!m(json!({}), "web"));
    assert!(m(json!({"include": ["*"]}), ".github"));
}

#[test]
fn id_conditions() {
    use base64::Engine;
    let legacy = base64::engine::general_purpose::STANDARD.encode("010:Repository5");
    let other = base64::engine::general_purpose::STANDARD.encode("010:Repository6");
    assert!(id_condition_matches(&json!({"repository_ids": [legacy]}), "repository_ids", "Repository", "R", 5).unwrap());
    assert!(!id_condition_matches(&json!({"repository_ids": [other.clone()]}), "repository_ids", "Repository", "R", 5).unwrap());
    assert!(!id_condition_matches(&json!({}), "repository_ids", "Repository", "R", 5).unwrap());
    // Undecodable ids fail closed.
    assert!(id_condition_matches(&json!({"repository_ids": [other, "???"]}), "repository_ids", "Repository", "R", 5).unwrap());
}

#[test]
fn applies_to_source() {
    let r = repo();
    // Repository rulesets always apply.
    assert!(applies("Repository", &[], &r).unwrap());
    // Organization rulesets need a matching repository condition.
    assert!(!applies("User", &[(0, json!({"include": ["~ALL"]}))], &r).unwrap());
    assert!(applies("User", &[(1, json!({"include": ["web"]}))], &r).unwrap());
    assert!(applies("Organization", &[(1, json!({"include": ["web"]}))], &r).unwrap());
    assert!(!applies("User", &[(1, json!({"include": ["api"]}))], &r).unwrap());
    // The first repository condition decides.
    assert!(!applies("User", &[(1, json!({"include": ["api"]})), (3, json!({}))], &r).unwrap());
    // Properties cannot be evaluated: fail closed (applies).
    assert!(applies("User", &[(3, json!({"include": [{"name": "x", "property_values": ["y"]}]}))], &r).unwrap());
    // Business rulesets need repository and organization conditions.
    assert!(!applies("Business", &[(1, json!({"include": ["~ALL"]}))], &r).unwrap());
    assert!(applies("Business", &[(1, json!({"include": ["~ALL"]})), (4, json!({"include": ["ac*"]}))], &r).unwrap());
    assert!(!applies("Business", &[(1, json!({"include": ["~ALL"]})), (4, json!({"include": ["other"]}))], &r).unwrap());
    assert!(applies("Business", &[(1, json!({"include": ["~ALL"]})), (6, json!({}))], &r).unwrap());
    assert!(applies("Business", &[(1, json!({"include": ["~ALL"]})), (5, json!({"organization_ids": [format!("O_{}", {
        use base64::Engine; base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([0x92, 0x00, 0x09])
    })]}))], &r).unwrap());
    assert!(applies("Weird", &[], &r).is_err());
    assert!(applies("User", &[(9, json!({}))], &r).is_err());
}

#[test]
fn builds_rulesets() {
    use gitvault_core::rulesets::{RulesetEnforcement, Target};
    let rows = vec![
        RulesetRow { id: 2, name: "org".into(), source_id: 9, source_type: "User".into(), enforcement: 2, target: 0 },
        RulesetRow { id: 1, name: "repo".into(), source_id: 5, source_type: "Repository".into(), enforcement: 1, target: 1 },
        RulesetRow { id: 3, name: "org-skip".into(), source_id: 9, source_type: "User".into(), enforcement: 1, target: 0 },
    ];
    let children = Children {
        rules: vec![
            RuleRow { ruleset_id: 1, rule_type: "deletion".into(), parameters: None },
            RuleRow { ruleset_id: 2, rule_type: "code_scanning".into(), parameters: Some("{}".into()) },
        ],
        conditions: vec![
            ConditionRow { ruleset_id: 1, target: 0, parameters: r#"{"include":["refs/tags/v*"],"exclude":[]}"#.into() },
            ConditionRow { ruleset_id: 2, target: 0, parameters: r#"{"include":["~DEFAULT_BRANCH"],"exclude":[]}"#.into() },
            ConditionRow { ruleset_id: 2, target: 1, parameters: r#"{"include":["~ALL"],"exclude":[]}"#.into() },
            ConditionRow { ruleset_id: 3, target: 1, parameters: r#"{"include":["api"],"exclude":[]}"#.into() },
        ],
        bypass: vec![BypassRow { ruleset_id: 1, actor_id: None, bypass_mode: 0, kind: "OrganizationAdminBypassActor".into() }],
        roles: HashMap::new(),
    };
    let out = build(rows, &children, &repo()).unwrap();
    assert_eq!(out.len(), 2);
    assert_eq!(out[0].id, 2);
    assert_eq!(out[0].source, Source::Organization);
    assert_eq!(out[0].enforcement, RulesetEnforcement::Evaluate);
    assert_eq!(out[0].target, Target::Branch);
    assert_eq!(out[0].rules, vec![Rule::Unsupported { rule_type: "code_scanning".into() }]);
    assert_eq!(out[0].ref_name.as_ref().unwrap().include, vec!["~DEFAULT_BRANCH".to_string()]);
    assert_eq!(out[1].source, Source::Repository);
    assert_eq!(out[1].target, Target::Tag);
    assert_eq!(out[1].rules, vec![Rule::Deletion]);
    assert_eq!(out[1].bypass_actors.len(), 1);

    // No ref_name condition: None (matches nothing in core).
    let rows = vec![RulesetRow { id: 1, name: "r".into(), source_id: 5, source_type: "Repository".into(), enforcement: 1, target: 0 }];
    let out = build(rows, &Children::default(), &repo()).unwrap();
    assert_eq!(out[0].ref_name, None);

    // Unknown enforcement is a storage error.
    let rows = vec![RulesetRow { id: 1, name: "r".into(), source_id: 5, source_type: "Repository".into(), enforcement: 7, target: 0 }];
    assert!(build(rows, &Children::default(), &repo()).is_err());
}
