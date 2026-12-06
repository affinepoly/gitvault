use gitvault_authz::RepoRole;
use gitvault_core::RepoId;

use crate::code_scanning::{self as cs, CodeScanningAlertState as CsState, DismissAction, DismissedReason};
use crate::dependabot::{self as dep, AlertState, AutoReason, AutoRuleContext, DependabotAlert, DismissReason};
use crate::enablement::*;
use crate::memory::*;
use crate::permissions::*;
use crate::ports::*;
use crate::push_protection::*;
use crate::secret_scanning::{self as ss, Resolution, SecretScanningAlert};
use crate::severity::*;
use crate::SecurityError;

// ---- severity ---------------------------------------------------------

#[test]
fn advisory_severity_order_and_sort() {
    assert!(AdvisorySeverity::Low < AdvisorySeverity::Moderate && AdvisorySeverity::High < AdvisorySeverity::Critical);
    assert_eq!(AdvisorySeverity::Critical.index(), 3);
    let mut v = vec![Some(AdvisorySeverity::Low), None, Some(AdvisorySeverity::Critical), Some(AdvisorySeverity::High)];
    sort_highest_first(&mut v, |s| *s);
    assert_eq!(v, vec![None, Some(AdvisorySeverity::Critical), Some(AdvisorySeverity::High), Some(AdvisorySeverity::Low)]);
}

#[test]
fn severity_thresholds() {
    use SecuritySeverity::*;
    assert!(SecuritySeverityChoice::HighOrHigher.includes(Critical));
    assert!(!SecuritySeverityChoice::HighOrHigher.includes(Medium));
    assert!(SecuritySeverityChoice::MediumOrHigher.includes(Medium));
    assert!(!SecuritySeverityChoice::None.includes(Critical));
    assert_eq!(SecuritySeverityChoice::parse("high"), Some(SecuritySeverityChoice::HighOrHigher));
    assert_eq!(SecuritySeverityChoice::parse_ruleset("high_or_higher"), Some(SecuritySeverityChoice::HighOrHigher));
    assert_eq!(SecuritySeverityChoice::parse_or_default("bogus"), SecuritySeverityChoice::Critical);
    assert!(SeverityChoice::ErrorsAndWarnings.includes(RuleSeverity::Warning));
    assert!(!SeverityChoice::ErrorsAndWarnings.includes(RuleSeverity::Note));
    assert_eq!(SeverityChoice::parse_or_default("x"), SeverityChoice::Errors);
}

// ---- dependabot -------------------------------------------------------

#[test]
fn dependabot_dismiss_reopen_fix() {
    let mut a = DependabotAlert::new(7, Some(AdvisorySeverity::High));
    assert!(matches!(a.dismiss("nope", 1, None), Err(SecurityError::InvalidReason(_))));
    assert!(a.dismiss("No bandwidth to fix this", 1, Some("later".into())).unwrap());
    assert_eq!(a.state, AlertState::Dismissed);
    assert_eq!(a.dismiss_reason_label(), Some(DismissReason::NoBandwidth.label()));
    assert!(!a.dismiss("not_used", 1, None).unwrap(), "only open alerts are dismissable");
    assert!(a.reopen(2));
    assert!(!a.state_auto_changeable, "manual reopen pins the state");
    assert!(!a.reopen(2));
    assert!(a.fix(Some(dep::FixReason::ManifestDeleted)));
    assert!(!a.fix(None));
    assert!(a.reintroduce());
    assert_eq!(a.state.open_or_closed(), "open");
}

#[test]
fn dependabot_auto_dismiss_and_reopen() {
    let mut a = DependabotAlert::new(1, None);
    let on = AutoRuleContext { rules_enabled: true, applied_rule: Some(9), last_rule_still_applies: false };
    assert!(a.auto_dismiss(AutoReason::RuleDisabled, &on).is_err());
    assert!(!a.auto_dismiss(AutoReason::RuleCreated, &AutoRuleContext { applied_rule: None, ..on }).unwrap());
    assert!(a.auto_dismiss(AutoReason::RuleCreated, &on).unwrap());
    assert_eq!(a.last_state_change_rule_id, Some(9));
    // Still matched and enabled: stays dismissed.
    assert!(!a.auto_reopen(AutoReason::RuleDisabled, &on).unwrap());
    // Auto-dismiss-only reason: no-op.
    assert!(!a.auto_reopen(AutoReason::RuleCreated, &AutoRuleContext::default()).unwrap());
    assert!(a.auto_reopen(AutoReason::RuleDisabled, &AutoRuleContext { rules_enabled: false, ..on }).unwrap());
    assert_eq!(a.state, AlertState::Open);
    // Manually reopened alerts are never auto-dismissed again.
    a.dismiss("inaccurate", 1, None).unwrap();
    a.reopen(1);
    assert!(!a.auto_dismiss(AutoReason::AlertUpdated, &on).unwrap());
}

#[test]
fn dependabot_api_validation() {
    let mut a = DependabotAlert::new(3, None);
    let req = |state: &str, reason: Option<&str>, comment: Option<&str>| dep::StateChangeRequest {
        state: state.into(),
        dismissed_reason: reason.map(Into::into),
        dismissed_comment: comment.map(Into::into),
    };
    assert_eq!(dep::validate_state_change(&a, &req("open", None, None), false).unwrap_err().message, "Alert 3 is already open");
    assert_eq!(dep::validate_state_change(&a, &req("dismissed", None, None), false).unwrap_err().message, "Setting an alert to 'dismissed' requires a 'dismissed_reason'");
    assert_eq!(dep::validate_state_change(&a, &req("dismissed", Some("not_used"), None), true).unwrap_err().status, 403);
    assert!(dep::validate_state_change(&a, &req("dismissed", Some("not_used"), None), false).is_ok());
    a.dismiss("not_used", 1, None).unwrap();
    assert_eq!(dep::validate_state_change(&a, &req("dismissed", Some("not_used"), None), false).unwrap_err().status, 409);
    assert_eq!(dep::validate_state_change(&a, &req("open", None, Some("x")), false).unwrap_err().message, "Can't set 'dismissed_comment' when setting an alert to 'open'");
    a.fix(None);
    assert_eq!(dep::validate_state_change(&a, &req("open", None, None), false).unwrap_err().message, "Fixed alerts cannot be dismissed or reopened");
    assert!(dep::comment_within_limit(Some(&"x".repeat(280))));
    assert!(!dep::comment_within_limit(Some(&"x".repeat(281))));
}

// ---- secret scanning --------------------------------------------------

#[test]
fn secret_resolution_states() {
    let mut a = SecretScanningAlert::new(1, "github_pat", "a".repeat(64));
    assert!(a.signature_valid());
    assert_eq!(a.state(), ss::SecretAlertState::Open);
    a.resolve(Resolution::Revoked, 5, None);
    assert!(a.resolved());
    a.resolve(Resolution::Reopened, 5, None);
    assert!(a.reopened() && !a.resolved());
    assert_eq!(Resolution::WontFix.label(), "won't fix");
}

#[test]
fn secret_api_validation() {
    let open = SecretScanningAlert::new(1, "t", "a".repeat(64));
    let r = |state: &str, res: Option<&str>, c: Option<&str>| ss::StateChangeRequest { state: Some(state.into()), resolution: res.map(Into::into), resolution_comment: c.map(Into::into) };
    assert_eq!(ss::validate_state_change(&open, &r("open", None, Some("hi"))).unwrap_err().message, "Can't set a \"resolution_comment\" without a new resolution");
    assert_eq!(ss::validate_state_change(&open, &r("resolved", None, None)).unwrap_err().message, "Setting an alert to \"resolved\" requires a \"resolution\"");
    assert_eq!(ss::validate_state_change(&open, &r("resolved", Some("revoked"), Some(&"x".repeat(281)))).unwrap_err().status, 400);
    assert_eq!(ss::validate_state_change(&open, &r("resolved", Some("pattern_deleted"), None)).unwrap_err().status, 422);
    assert_eq!(ss::validate_state_change(&open, &r("resolved", Some("false_positive"), Some("ok"))), Ok(Resolution::FalsePositive));
    assert_eq!(ss::validate_state_change(&open, &r("open", Some("revoked"), None)).unwrap_err().message, "Can't set a \"resolution\" when setting an alert state to \"open\"");
    assert_eq!(ss::validate_state_change(&open, &r("open", None, None)), Ok(Resolution::Reopened));
    assert!(ss::parse_resolution_filter("revoked,wont_fix").is_ok());
    assert!(ss::parse_resolution_filter("reopened").is_err());
    assert!(ss::parse_state_filter("RESOLVED").is_ok());
    assert_eq!(ss::parse_state_filter("x").unwrap_err().message, "State needs to be either 'open' or 'resolved'");
}

// ---- code scanning ----------------------------------------------------

#[test]
fn code_scanning_dismiss_and_reopen() {
    assert_eq!(cs::validate_dismiss(CsState::Open, None, None, false, false).unwrap_err().message, "Setting an alert to \"dismissed\" requires a \"dismissed_reason\"");
    assert_eq!(cs::validate_dismiss(CsState::Open, Some("false_positive"), None, false, false).unwrap_err().message, "Dismissed reason is not valid.");
    assert_eq!(cs::validate_dismiss(CsState::Dismissed, Some("won't fix"), None, false, false).unwrap_err().message, "Alert is already dismissed.");
    assert_eq!(cs::validate_dismiss(CsState::Open, Some("won't fix"), Some(&"x".repeat(281)), false, false).unwrap_err().message, "Alert dismissal comment is not valid.");
    assert_eq!(
        cs::validate_dismiss(CsState::Open, Some("used in tests"), Some("a\r\nb"), false, false),
        Ok(DismissAction::Close { reason: DismissedReason::UsedInTests, comment: Some("a\nb".into()) })
    );
    assert!(cs::validate_dismiss(CsState::Open, Some("false positive"), Some("c"), true, false).unwrap_err().message.starts_with("Delegated alert dismissal is enabled."));
    assert_eq!(cs::validate_dismiss(CsState::Open, Some("false positive"), None, true, true).unwrap_err().message, "Alert dismissal comment is not valid.");
    assert!(matches!(cs::validate_dismiss(CsState::Open, Some("false positive"), Some("c"), true, true), Ok(DismissAction::CreateRequest { .. })));

    assert_eq!(cs::validate_reopen(CsState::Open, None, None, false).unwrap_err().message, "Alert is already open.");
    assert_eq!(cs::validate_reopen(CsState::Dismissed, None, None, true).unwrap_err().message, "The alert cannot be opened when there is a pending dismissal request.");
    assert!(cs::validate_reopen(CsState::Dismissed, None, None, false).is_ok());
    assert!(cs::dismissal_request_comment_valid(Some("why")));
    assert!(!cs::dismissal_request_comment_valid(None));
}

// ---- permissions ------------------------------------------------------

fn actor(role: Option<RepoRole>, org_role: Option<OrgSecurityRole>) -> SecurityActor {
    SecurityActor { user: 1, repo_role: role, org_role, org_owned: true, ..Default::default() }
}

#[test]
fn alert_permissions() {
    let read = actor(Some(RepoRole::Read), None);
    let write = actor(Some(RepoRole::Write), None);
    let admin = actor(Some(RepoRole::Admin), None);
    let manager = actor(Some(RepoRole::Read), Some(OrgSecurityRole::SecurityManager));
    let viewer = actor(None, Some(OrgSecurityRole::SecurityViewer));

    assert!(!can_view_dependabot_alerts(&read));
    assert!(can_view_dependabot_alerts(&write) && can_resolve_dependabot_alerts(&write));
    assert!(can_view_dependabot_alerts(&viewer) && !can_resolve_dependabot_alerts(&viewer));
    assert!(can_resolve_dependabot_alerts(&manager));
    assert!(!dependabot_alerts_visible(&write, false));
    assert!(dependabot_alerts_visible(&SecurityActor { site_admin: true, ..read }, false));

    assert!(!can_view_secret_scanning_alerts(&write));
    assert!(can_view_secret_scanning_alerts(&admin) && can_view_secret_scanning_alerts(&viewer));
    assert!(!can_resolve_secret_scanning_alerts(&viewer, &SecretAlertFacts::default()));
    assert!(can_resolve_secret_scanning_alerts(&manager, &SecretAlertFacts::default()));
    assert!(can_resolve_secret_scanning_alerts(&read, &SecretAlertFacts { actor_authored_commit: true, ..Default::default() }));

    assert!(can_read_code_scanning(&viewer) && !can_write_code_scanning(&viewer));
    assert!(can_write_code_scanning(&write) && can_write_code_scanning(&manager));
    assert!(!can_read_code_scanning(&read));

    assert!(can_manage_repo_security_products(&admin) && can_manage_repo_security_products(&manager));
    assert!(!can_manage_repo_security_products(&SecurityActor { is_bot: true, ..admin }));
    assert!(!can_manage_repo_security_products(&SecurityActor { org_owned: false, ..manager }), "security manager is an org role");
}

// ---- enablement -------------------------------------------------------

fn private_repo() -> RepoSecurityFacts {
    RepoSecurityFacts {
        advanced_security_purchased: true,
        secret_scanning_available: true,
        bundled_ghas: true,
        policy_allows_enablement: true,
        advanced_security_user_enabled: true,
        token_scanning_user_enabled: true,
        push_protection_user_enabled: true,
        ..Default::default()
    }
}

#[test]
fn enablement_chain() {
    let r = private_repo();
    assert!(advanced_security_enabled(&r) && secret_scanning_enabled(&r) && push_protection_enabled(&r, false));

    let no_ghas = RepoSecurityFacts { advanced_security_user_enabled: false, ..r.clone() };
    assert!(!secret_scanning_enabled(&no_ghas), "bundled GHAS gates secret scanning");
    assert!(!push_protection_enabled(&no_ghas, false));
    assert_eq!(can_enable_secret_scanning(&no_ghas), Err(EnablementError::AdvancedSecurityDisabled));
    assert_eq!(can_enable_push_protection(&no_ghas).unwrap_err().message(), "Push protection can only be changed on repositories with secret scanning enabled.");

    let importing = RepoSecurityFacts { importing: true, ..r.clone() };
    assert!(!push_protection_enabled(&importing, false) && push_protection_enabled(&importing, true));

    let locked = RepoSecurityFacts { token_scanning_staff_disabled: true, ..r.clone() };
    assert!(!secret_scanning_enabled(&locked));

    let public = RepoSecurityFacts { public: true, ..Default::default() };
    assert_eq!(can_enable_advanced_security(&public), Err(EnablementError::AdvancedSecurityEnabledOnPublicRepo));
    assert_eq!(can_enable_advanced_security(&RepoSecurityFacts { advanced_security_purchased: false, ..r.clone() }).unwrap_err().message(), "Advanced security has not been purchased.");
    assert_eq!(can_enable_advanced_security(&RepoSecurityFacts { would_exceed_seats: true, ..r.clone() }), Err(EnablementError::AdvancedSecurityWouldExceedLimit));
}

#[test]
fn push_protection_inherited_by_emu_forks() {
    let fork = RepoSecurityFacts { fork: true, owner: OwnerKind::ManagedUser, parent_push_protection_enabled: true, ..Default::default() };
    assert!(push_protection_enabled(&fork, false));
    let user_fork = RepoSecurityFacts { owner: OwnerKind::User, ..fork };
    assert!(!push_protection_enabled(&user_fork, false));
}

#[test]
fn delegated_bypass_inheritance() {
    let r = private_repo();
    assert!(!delegated_bypass_enabled(&r));
    assert!(delegated_bypass_enabled(&RepoSecurityFacts { delegated_bypass: ConfigValue::Local(true), ..r.clone() }));
    assert!(!delegated_bypass_enabled(&RepoSecurityFacts { delegated_bypass: ConfigValue::Inherited(true), ..r.clone() }), "inherited repo config is ignored");
    let cfg = RepoSecurityFacts { org_delegated_bypass_available: true, config_delegated_bypass: FeatureState::Enabled, ..r.clone() };
    assert!(delegated_bypass_enabled(&cfg));
    let off = RepoSecurityFacts { config_delegated_bypass: FeatureState::Disabled, delegated_bypass: ConfigValue::Local(true), ..cfg.clone() };
    assert!(!delegated_bypass_enabled(&off), "configuration beats the repository value");
    assert!(!delegated_bypass_enabled(&RepoSecurityFacts { owner: OwnerKind::User, ..cfg }));

    let org = OrgSecurityFacts { advanced_security_purchased: true, token_scanning_available: true, push_protection_new_repos_enable: true, ..Default::default() };
    assert!(org_push_protection_for_new_repos(&org));
    assert!(!org_push_protection_for_new_repos(&OrgSecurityFacts { advanced_security_purchased: false, ..org }));
}

// ---- push protection --------------------------------------------------

fn secret(id: &str) -> DetectedSecret {
    DetectedSecret { token_type: "t".into(), token_signature: format!("sig-{id}"), resource_id: id.into(), label: None, path: "a".into(), commit_oid: "c".into() }
}

#[test]
fn bypass_reasons() {
    assert_eq!(BypassReason::parse("FALSE_POSITIVE"), Some(BypassReason::FalsePositive));
    assert_eq!(BypassReason::parse_ui("tests"), Some(BypassReason::UsedInTests));
    assert_eq!(BypassReason::parse_ui("used_in_tests"), None);
}

#[test]
fn bypassers_exempt_vs_review() {
    let team_review = Bypasser { id: 1, reviewer_type: BypasserType::Team, reviewer_id: 10, mode: BypasserMode::Review };
    let team_exempt = Bypasser { id: 2, reviewer_type: BypasserType::Team, reviewer_id: 11, mode: BypasserMode::Exempt };
    let app = Bypasser { id: 3, reviewer_type: BypasserType::Integration, reviewer_id: 99, mode: BypasserMode::Exempt };
    let list = [team_review, team_exempt, app];
    let human = BypassActor::default();
    let in_team = |t: u64| move |b: &Bypasser| b.reviewer_id == t;

    assert!(can_skip_push_protection(&human, &list, in_team(11)));
    assert!(!can_skip_push_protection(&human, &list, in_team(10)), "review-mode members cannot skip");
    assert!(can_review_bypass_request(&human, true, &list, in_team(10)).0);
    assert!(!can_review_bypass_request(&human, true, &list, in_team(11)).0, "exempt members cannot review");
    assert!(!can_review_bypass_request(&human, false, &list, in_team(10)).0);
    assert!(can_review_bypass_request(&BypassActor { has_bypass_review_fgp: true, ..human }, true, &[], |_| false).0);

    let bot = BypassActor { programmatic: true, integration_id: Some(99), ..Default::default() };
    assert!(can_skip_push_protection(&bot, &list, |_| true));
    assert!(!can_skip_push_protection(&BypassActor { integration_id: Some(1), ..bot }, &list, |_| true));

    assert!(is_valid_bypasser(1, BypasserTarget::OrgAdmin, 5));
    assert!(!is_valid_bypasser(2, BypasserTarget::OrgAdmin, 5));
    assert!(!is_valid_bypasser(7, BypasserTarget::Role(Some(BypasserRole::Preset { admin_or_maintain: false })), 5));
    assert!(is_valid_bypasser(7, BypasserTarget::Role(Some(BypasserRole::Custom { owner_org: 5 })), 5));
}

#[test]
fn bypass_requests() {
    let mk = |id, status, expires_at| BypassRequest { id, repo: 1, requester: 2, resource_id: "r".into(), reason: BypassReason::UsedInTests, requester_comment: None, status, created_at: 0, expires_at };
    let existing = [mk(1, RequestStatus::Pending, 100), mk(2, RequestStatus::Rejected, 100), mk(3, RequestStatus::Approved, 100), mk(4, RequestStatus::Pending, 5)];
    assert_eq!(requests_to_cancel(&existing, 1, 2, "r", 10), vec![1, 2]);
    assert_eq!(validate_review_message(Some("  ")), Err("Message is required"));
    assert_eq!(validate_review_message(Some(&"x".repeat(2049))), Err("Message exceeds 2048 character limit"));
    assert_eq!(review_status("approve"), Ok(RequestStatus::Approved));
    assert_eq!(review_status("maybe"), Err("Invalid status: maybe".into()));
}

#[test]
fn push_decisions() {
    let secrets = vec![secret("a"), secret("b")];
    let ctx = PushContext { push_protection_enabled: true, ..Default::default() };
    assert_eq!(decide_push(secrets.clone(), &PushContext::default()), PushDecision::Allow);
    assert!(matches!(decide_push(secrets.clone(), &ctx), PushDecision::Block { must_request: false, ref secrets } if secrets.len() == 2));
    let allowed = PushContext { allowed_signatures: vec!["sig-a".into(), "sig-b".into()], ..ctx.clone() };
    assert_eq!(decide_push(secrets.clone(), &allowed), PushDecision::Allow);
    let delegated = PushContext { delegated_bypass_enabled: true, approved_resources: vec!["a".into()], ..allowed };
    assert!(matches!(decide_push(secrets.clone(), &delegated), PushDecision::Block { must_request: true, ref secrets } if secrets.len() == 1));
    assert_eq!(decide_push(secrets, &PushContext { actor_can_skip: true, ..delegated }), PushDecision::Allow);
}

// ---- ports ------------------------------------------------------------

#[tokio::test]
async fn memory_adapters() {
    let repo = RepoId::new(1).unwrap();
    let det = MemSecretDetector::default();
    det.secrets_by_oid.lock().unwrap().insert("n".into(), vec![secret("a")]);
    let found = det.scan_push(repo, &[RefUpdate { refname: "refs/heads/main".into(), old_oid: "o".into(), new_oid: "n".into() }]).await.unwrap();
    assert_eq!(found.len(), 1);
    det.allow_secret(repo, 2, "sig-a", BypassReason::FalsePositive).await.unwrap();
    det.alerts.lock().unwrap().insert(repo, vec![SecretScanningAlert::new(1, "t", "a".repeat(64))]);
    let a = det.resolve_alert(repo, 1, Resolution::Revoked, 2, None).await.unwrap();
    assert!(a.resolved());
    assert_eq!(det.resolve_alert(repo, 9, Resolution::Revoked, 2, None).await, Err(SecurityError::NotFound));

    let eng = MemCodeScanningEngine::default();
    eng.alerts.lock().unwrap().insert(repo, vec![cs::CodeScanningAlert {
        number: 1, rule_id: "js/xss".into(), tool: "CodeQL".into(), state: CsState::Open,
        severity: Some(RuleSeverity::Error), security_severity: Some(SecuritySeverity::High),
        dismissed_reason: None, dismissed_comment: None, dismissed_by: None,
    }]);
    let a = eng.close_alert(repo, 1, DismissedReason::WontFix, 3, None).await.unwrap();
    assert_eq!(a.state, CsState::Dismissed);
    assert_eq!(eng.open_alert(repo, 1, 3).await.unwrap().state, CsState::Open);

    let db = MemAdvisoryDatabase::default();
    db.advisories.lock().unwrap().push(Advisory { ghsa_id: "GHSA-1".into(), severity: AdvisorySeverity::Critical, ecosystem: "npm".into(), package: "Left-Pad".into(), vulnerable_range: "< 1.0".into() });
    assert!(db.advisory("GHSA-1").await.unwrap().is_some());
    assert_eq!(db.advisories_for_package("npm", "left-pad").await.unwrap().len(), 1);
}
