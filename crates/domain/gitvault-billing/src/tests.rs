use std::collections::HashMap;

use crate::messages;
use crate::plan::{self, Feature, Limit, Plan, Visibility, BUSINESS_PLUS, EMU_USER, ENTERPRISE, FREE};
use crate::seats::*;
use crate::trade::*;
use crate::*;

fn acct(kind: AccountKind, plan: &'static Plan) -> Account {
    Account { id: 1, kind, plan, disabled: false, trade: TradeRestriction::Unrestricted }
}

#[test]
fn find_only_defined_plans() {
    assert_eq!(Plan::find("FREE", false).map(|p| p.name), Some("free"));
    assert!(Plan::find("enterprise", false).is_none());
    assert!(Plan::find("enterprise", true).is_some());
    for missing in [plan::names::PRO, plan::names::BUSINESS, plan::names::FREE_WITH_ADDONS] {
        assert!(Plan::find(missing, true).is_none());
    }
}

#[test]
fn free_plan_table() {
    assert!(FREE.supports(Feature::ProtectedBranches, Some(Visibility::Private), false));
    assert!(!FREE.supports(Feature::AllowCodespaces, None, false));
    assert!(!FREE.supports(Feature::SshCertificates, None, false));
    assert!(FREE.supports(Feature::SshCertificates, None, true));
    assert!(!FREE.supports(Feature::Attestations, Some(Visibility::Private), false));
    assert!(FREE.supports(Feature::Attestations, Some(Visibility::Public), false));
    // internal falls back to private
    assert!(!FREE.supports(Feature::Attestations, Some(Visibility::Internal), false));
    assert_eq!(FREE.limit(Limit::Repos, Some(Visibility::Private), false), 0);
    assert_eq!(FREE.limit(Limit::Repos, Some(Visibility::Public), false), plan::UNLIMITED_SENTINEL);
    assert_eq!(FREE.limit(Limit::RawBlobAccessExpiresInSeconds, Some(Visibility::Private), false), 3600);
    assert_eq!(FREE.limit(Limit::RawBlobAccessExpiresInSeconds, None, false), 604_800);
    assert!(!FREE.unlimited_repos(true));
}

#[test]
fn emu_and_business_plus_overrides() {
    assert!(!EMU_USER.supports(Feature::Wikis, Some(Visibility::Private), false));
    assert!(EMU_USER.supports(Feature::Wikis, Some(Visibility::Public), false));
    assert!(!EMU_USER.supports(Feature::CustomRoles, None, false));
    assert_eq!(EMU_USER.limit(Limit::ManualReviewRequests, Some(Visibility::Private), true), 1);
    assert_eq!(EMU_USER.limit(Limit::ManualReviewRequests, Some(Visibility::Private), false), 15);
    assert_eq!(EMU_USER.limit(Limit::RawBlobAccessExpiresInSeconds, Some(Visibility::Private), false), 60);
    assert!(BUSINESS_PLUS.supports(Feature::EnterpriseRulesets, None, true));
    assert!(!BUSINESS_PLUS.supports(Feature::DisplayCommenterFullName, Some(Visibility::Public), false));
    assert_eq!(BUSINESS_PLUS.limit(Limit::Repos, Some(Visibility::Private), true), 999_999);
    assert!(BUSINESS_PLUS.unlimited_repos(true));
    assert!(BUSINESS_PLUS.per_seat());
    assert_eq!(BUSINESS_PLUS.trial_actions_included_minutes("2022-01-01"), 3000);
    assert_eq!(BUSINESS_PLUS.trial_actions_included_minutes("2021-05-01"), 2000);
    assert_eq!(BUSINESS_PLUS.trial_actions_included_minutes("2020-01-01"), 50_000);
    assert!(!ENTERPRISE.supports(Feature::MergeQueue, Some(Visibility::Private), true));
    assert_eq!(BUSINESS_PLUS.display_name(true), "enterprise");
    assert_eq!(FREE.display_name(true), "free");
}

#[tokio::test]
async fn mem_adapter_and_disabled_fallback() {
    let e = MemEntitlements::new();
    let mut a = acct(AccountKind::Organization, &BUSINESS_PLUS);
    assert!(e.allows(&a, FeatureCheck::account(Feature::EnterpriseRulesets)).await.is_allowed());
    a.disabled = true;
    // repository checks fall back to free; account checks do not
    assert_eq!(
        e.allows(&a, FeatureCheck::repo(Feature::EnterpriseRulesets, Visibility::Private)).await,
        Decision::Denied(DenyReason::PlanDoesNotInclude)
    );
    assert!(e.allows(&a, FeatureCheck::account(Feature::EnterpriseRulesets)).await.is_allowed());
    assert_eq!(e.limit(&a, Quota::ActionsPrivateMinutes).await, Some(50_000));
    e.set_seats(1, 7);
    assert_eq!(e.limit(&a, Quota::Seats).await, Some(7));
    assert_eq!(e.usage(&a, Quota::SharedStorageMb).await, None);
    e.set_usage(1, Quota::SharedStorageMb, 3);
    assert_eq!(e.usage(&a, Quota::SharedStorageMb).await, Some(3));
    let free = acct(AccountKind::User, &FREE);
    assert_eq!(e.limit(&free, Quota::Seats).await, None);
}

#[tokio::test]
async fn business_ignores_org_features() {
    let e = MemEntitlements::new();
    let b = acct(AccountKind::Business, &FREE);
    assert!(!e.allows(&b, FeatureCheck::account(Feature::IpAllowlist)).await.is_allowed());
    let o = acct(AccountKind::Organization, &FREE);
    assert!(e.allows(&o, FeatureCheck::account(Feature::IpAllowlist)).await.is_allowed());
}

#[tokio::test]
async fn unlimited_adapter() {
    let e = UnlimitedEntitlements;
    let a = acct(AccountKind::User, &FREE);
    assert!(e.allows(&a, FeatureCheck::account(Feature::MergeQueue)).await.is_allowed());
    assert_eq!(e.limit(&a, Quota::Plan(Limit::Repos, Some(Visibility::Private))).await, None);
}

#[test]
fn upgrade_gates() {
    let free_org = acct(AccountKind::Organization, &FREE);
    let g = UpgradeGate::EnterpriseRulesets;
    assert!(!plan_allows(&free_org, g.check(Visibility::Private)).is_allowed());
    assert_eq!(g.message(), "Upgrade to GitVault Enterprise to enable this feature.");
    assert!(plan_allows(&free_org, UpgradeGate::OrgPrivateProtectedBranches.check(Visibility::Private)).is_allowed());
    assert_eq!(messages::upgrade_to_next_plan(true), "Upgrade to GitVault Team or make this repository public to enable this feature.");
    assert!(messages::api_access_restricted("https://docs.example").starts_with("Due to U.S. trade controls law restrictions, we are unable"));
    assert_eq!(
        messages::insufficient_licenses_for_org(1, "acme", 1),
        "Insufficient licenses to add this organization (1 license required to add acme, 1 more must be purchased for the enterprise account)"
    );
}

#[test]
fn org_seats() {
    let i = OrgSeatInputs {
        member_ids: vec![1, 2],
        admin_ids: vec![1],
        user_ids_with_private_repo_access: vec![3],
        pending_non_manager_invited_user_ids: vec![4],
        private_repo_invitee_ids: vec![3],
        pending_invited_non_user_emails: vec!["a@x".into()],
        private_repo_non_user_invited_emails: vec!["a@x".into(), "b@x".into()],
    };
    assert_eq!(org_filled_seats(&i), 6);
    let s = OrgSeats { per_seat_plan: true, seats: 6, filled: 6, unlimited_seat_coupon: false };
    assert!(s.at_limit());
    assert!(!s.has_seat_for(false));
    assert!(s.has_seat_for(true));
    assert!(!OrgSeats { per_seat_plan: false, ..s }.at_limit());
    assert!(OrgSeats { unlimited_seat_coupon: true, ..s }.has_seat_for(false));
    assert_eq!(user_filled_seats(2), 3);
    assert!(repo_at_seat_limit(3, repo_filled_seats(2, 1)));
}

#[test]
fn business_seats() {
    use BusinessRole::*;
    assert!(!business_role_consumes_license(OrgBillingManager, false));
    assert!(!business_role_consumes_license(PrivateRepoCollaborator { on_fork: true }, false));
    assert!(business_role_consumes_license(PendingOrgInvite { billing_manager: false }, false));
    assert!(!business_role_consumes_license(PendingOrgInvite { billing_manager: false }, true));
    let mut owners = HashMap::new();
    owners.insert("u1@corp".to_string(), 1);
    owners.insert("u9@corp".to_string(), 9);
    owners.insert("u9b@corp".to_string(), 9);
    let c = vec![
        (Licensee::User(1), OrgMember),
        (Licensee::User(1), OrgAdmin),
        (Licensee::Email("U1@corp".into()), PendingOrgInvite { billing_manager: false }),
        (Licensee::Email("u9@corp".into()), PendingOrgInvite { billing_manager: false }),
        (Licensee::Email("u9b@corp".into()), PendingPrivateRepoInvite { on_fork: false }),
        (Licensee::Email("x@y".into()), PendingOrgInvite { billing_manager: false }),
        (Licensee::User(2), OrgBillingManager),
    ];
    assert_eq!(business_consumed_licenses(&c, false, &owners), 3);
    assert_eq!(business_consumed_licenses(&c, true, &owners), 1);

    let b = BusinessLicenses { trial: false, metered_plan: false, purchased_enterprise: 10, purchased_volume_with_overages: 0, consumed_enterprise: 10, consumed_volume: 0 };
    assert_eq!(b.available_invitable(), 0);
    assert!(b.has_sufficient_for(0));
    assert!(!b.has_sufficient_for(1));
    assert_eq!(b.additional_required_for_org(3), 3);
    let m = BusinessLicenses { metered_plan: true, ..b };
    assert!(m.unlimited());
    assert_eq!(m.available_invitable(), UNLIMITED_AVAILABLE_LICENSES);
    assert!(!BusinessLicenses { trial: true, ..m }.unlimited());
    assert!(!m.can_manage_seats());
}

#[test]
fn trade_rules() {
    let org = |r| TradeOwner { kind: TradeOwnerKind::Organization, restriction: r };
    let repo = |public, owner, full| TradeRepo { public, owner, network_owner: None, plan_owner_org_fully_restricted: full };
    assert!(!repo(false, org(TradeRestriction::Tier0), false).restricted());
    assert!(repo(false, org(TradeRestriction::Tier1), false).restricted());
    assert!(!repo(true, org(TradeRestriction::Tier1), false).restricted());
    assert!(repo(true, org(TradeRestriction::Full), true).restricted());
    assert!(repo(false, org(TradeRestriction::Full), true).restricted());
    let user = TradeOwner { kind: TradeOwnerKind::User, restriction: TradeRestriction::Full };
    assert!(repo(false, user, false).restricted());
    assert!(repo(false, user, false).migration_restricted());
    let biz = TradeOwner { kind: TradeOwnerKind::Business, restriction: TradeRestriction::Full };
    assert!(!biz.has_any());
    let mut fork = repo(false, org(TradeRestriction::Unrestricted), false);
    fork.network_owner = Some(user);
    assert!(fork.restricted_by_owner());
    assert!(repo(false, org(TradeRestriction::Unrestricted), true).read_only(true));
}
