use super::*;
use std::collections::BTreeSet;

const ORG: u64 = 100;
const ALICE: u64 = 1;

fn r(n: u64) -> RepoId {
    RepoId::new(n).unwrap()
}

fn org_repo(vis: Visibility) -> (AbilityAuthorizer<MemAbilityStore>, RepoId) {
    let s = MemAbilityStore::new();
    let repo = r(7);
    s.put_repo(repo, RepoFacts { owner: Owner::Org(ORG), visibility: vis, archived: false, locked: false });
    (AbilityAuthorizer::new(s), repo)
}

fn who(id: u64) -> Principal {
    Principal::actor(id)
}

fn d(a: &AbilityAuthorizer<MemAbilityStore>, p: &Principal, act: Action, repo: RepoId) -> Decision {
    a.decide(p, act, repo)
}

fn role(a: &AbilityAuthorizer<MemAbilityStore>, repo: RepoId) -> Option<RepoRole> {
    effective_permission(a.store(), ALICE, repo).unwrap().role
}

#[test]
fn ranking_matches_legacy() {
    assert!(RepoRole::Read < RepoRole::Triage);
    assert!(RepoRole::TriagePlus < RepoRole::Write);
    assert!(RepoRole::Write < RepoRole::Maintain);
    assert!(RepoRole::Maintain < RepoRole::Admin);
    assert_eq!(RepoRole::Triage.ability_action(), AbilityAction::Read);
    assert_eq!(RepoRole::Maintain.ability_action(), AbilityAction::Write);
}

#[test]
fn private_repo_denies_strangers_and_anonymous() {
    let (a, repo) = org_repo(Visibility::Private);
    assert_eq!(d(&a, &Principal::Anonymous, Action::ReadRefs, repo), Decision::Deny);
    assert_eq!(d(&a, &who(ALICE), Action::ReadRefs, repo), Decision::Deny);
}

#[test]
fn public_repo_read_only_for_everyone() {
    let (a, repo) = org_repo(Visibility::Public);
    assert_eq!(d(&a, &Principal::Anonymous, Action::ReadRefs, repo), Decision::Allow);
    assert_eq!(d(&a, &who(ALICE), Action::WriteRef, repo), Decision::Deny);
}

#[test]
fn unknown_repo_denies() {
    let (a, _) = org_repo(Visibility::Public);
    assert_eq!(d(&a, &who(ALICE), Action::ReadRefs, r(999)), Decision::Deny);
}

#[test]
fn highest_source_wins_direct_does_not_cap_team() {
    let (a, repo) = org_repo(Visibility::Private);
    a.store().grant_user(ALICE, repo, RoleRef::Preset(RepoRole::Read));
    a.store().add_team_member(10, ALICE);
    a.store().grant_team(10, repo, RoleRef::Preset(RepoRole::Maintain));
    let e = effective_permission(a.store(), ALICE, repo).unwrap();
    assert_eq!(e.role, Some(RepoRole::Maintain));
    assert_eq!(e.source, Some(Source::Team(10)));
    assert_eq!(d(&a, &who(ALICE), Action::WriteRef, repo), Decision::Allow);
    assert_eq!(d(&a, &who(ALICE), Action::AdminRepo, repo), Decision::Deny);
}

#[test]
fn child_team_inherits_parent_grant() {
    let (a, repo) = org_repo(Visibility::Private);
    a.store().add_team_member(11, ALICE);
    a.store().set_parent_team(11, 10);
    a.store().set_parent_team(10, 9);
    a.store().grant_team(9, repo, RoleRef::Preset(RepoRole::Write));
    a.store().grant_team(11, repo, RoleRef::Preset(RepoRole::Triage));
    let e = effective_permission(a.store(), ALICE, repo).unwrap();
    assert_eq!((e.role, e.source), (Some(RepoRole::Write), Some(Source::Team(9))));
}

#[test]
fn parent_team_does_not_inherit_child_grant() {
    let (a, repo) = org_repo(Visibility::Private);
    a.store().add_team_member(10, ALICE);
    a.store().set_parent_team(11, 10);
    a.store().grant_team(11, repo, RoleRef::Preset(RepoRole::Write));
    assert_eq!(role(&a, repo), None);
}

#[test]
fn team_cycle_terminates() {
    let (a, repo) = org_repo(Visibility::Private);
    a.store().add_team_member(10, ALICE);
    a.store().set_parent_team(10, 11);
    a.store().set_parent_team(11, 10);
    assert_eq!(role(&a, repo), None);
}

#[test]
fn org_base_permission_applies_to_members_only() {
    let (a, repo) = org_repo(Visibility::Private);
    a.store().set_org_base_permission(ORG, Some(RepoRole::Write));
    assert_eq!(role(&a, repo), None);
    a.store().set_org_role(ALICE, ORG, OrgRole::Member);
    assert_eq!(role(&a, repo), Some(RepoRole::Write));
    // A higher direct grant beats the base; a lower one does not lower it.
    a.store().grant_user(ALICE, repo, RoleRef::Preset(RepoRole::Read));
    assert_eq!(role(&a, repo), Some(RepoRole::Write));
    a.store().grant_user(ALICE, repo, RoleRef::Preset(RepoRole::Admin));
    assert_eq!(role(&a, repo), Some(RepoRole::Admin));
}

#[test]
fn org_base_none_grants_nothing() {
    let (a, repo) = org_repo(Visibility::Private);
    a.store().set_org_role(ALICE, ORG, OrgRole::Member);
    a.store().set_org_base_permission(ORG, None);
    assert_eq!(role(&a, repo), None);
}

#[test]
fn org_owner_implies_admin_and_bypass() {
    let (a, repo) = org_repo(Visibility::Private);
    a.store().set_org_role(ALICE, ORG, OrgRole::Owner);
    a.store().grant_user(ALICE, repo, RoleRef::Preset(RepoRole::Read));
    let e = effective_permission(a.store(), ALICE, repo).unwrap();
    assert_eq!((e.role, e.source), (Some(RepoRole::Admin), Some(Source::OrgOwner)));
    assert_eq!(a.bypass_branch_protection(&who(ALICE), repo), Decision::Allow);
}

#[test]
fn user_repo_owner_is_admin() {
    let s = MemAbilityStore::new();
    let repo = r(3);
    s.put_repo(repo, RepoFacts { owner: Owner::User(ALICE), visibility: Visibility::Private, archived: false, locked: false });
    let a = AbilityAuthorizer::new(s);
    assert_eq!(d(&a, &who(ALICE), Action::AdminRepo, repo), Decision::Allow);
    assert_eq!(d(&a, &who(2), Action::ReadRefs, repo), Decision::Deny);
}

#[test]
fn owner_id_does_not_collide_with_org_id() {
    // Org 100 owns the repo; user 100 is unrelated.
    let (a, repo) = org_repo(Visibility::Private);
    assert_eq!(d(&a, &who(ORG), Action::ReadRefs, repo), Decision::Deny);
}

#[test]
fn archived_and_locked_block_write_even_for_admin() {
    for (archived, locked) in [(true, false), (false, true)] {
        let s = MemAbilityStore::new();
        let repo = r(5);
        s.put_repo(repo, RepoFacts { owner: Owner::Org(ORG), visibility: Visibility::Private, archived, locked });
        s.grant_user(ALICE, repo, RoleRef::Preset(RepoRole::Admin));
        let a = AbilityAuthorizer::new(s);
        assert_eq!(d(&a, &who(ALICE), Action::ReadRefs, repo), Decision::Allow);
        assert_eq!(d(&a, &who(ALICE), Action::WriteRef, repo), Decision::Deny);
        assert_eq!(d(&a, &who(ALICE), Action::AdminRepo, repo), Decision::Allow);
        assert_eq!(a.bypass_branch_protection(&who(ALICE), repo), Decision::Deny);
    }
}

#[test]
fn maintain_does_not_bypass_branch_protection() {
    let (a, repo) = org_repo(Visibility::Private);
    a.store().grant_user(ALICE, repo, RoleRef::Preset(RepoRole::Maintain));
    assert_eq!(a.bypass_branch_protection(&who(ALICE), repo), Decision::Deny);
    a.store().grant_user(ALICE, repo, RoleRef::Preset(RepoRole::Admin));
    assert_eq!(a.bypass_branch_protection(&who(ALICE), repo), Decision::Allow);
}

#[test]
fn custom_role_uses_base_and_fgp() {
    let (a, repo) = org_repo(Visibility::Private);
    a.store().put_custom_role(CustomRole {
        id: 50,
        org: ORG,
        base: RepoRole::Maintain,
        permissions: BTreeSet::from([FGP_BYPASS_BRANCH_PROTECTION.to_string()]),
    });
    a.store().grant_user(ALICE, repo, RoleRef::Custom(50));
    assert_eq!(d(&a, &who(ALICE), Action::WriteRef, repo), Decision::Allow);
    assert_eq!(d(&a, &who(ALICE), Action::AdminRepo, repo), Decision::Deny);
    assert_eq!(a.bypass_branch_protection(&who(ALICE), repo), Decision::Allow);
}

#[test]
fn custom_role_from_other_org_or_admin_base_is_ignored() {
    let (a, repo) = org_repo(Visibility::Private);
    a.store().put_custom_role(CustomRole { id: 51, org: 999, base: RepoRole::Write, permissions: BTreeSet::new() });
    a.store().put_custom_role(CustomRole { id: 52, org: ORG, base: RepoRole::Admin, permissions: BTreeSet::new() });
    a.store().grant_user(ALICE, repo, RoleRef::Custom(51));
    a.store().add_team_member(10, ALICE);
    a.store().grant_team(10, repo, RoleRef::Custom(52));
    assert_eq!(role(&a, repo), None);
}

#[test]
fn triage_reads_but_cannot_write() {
    let (a, repo) = org_repo(Visibility::Private);
    a.store().grant_user(ALICE, repo, RoleRef::Preset(RepoRole::TriagePlus));
    assert_eq!(d(&a, &who(ALICE), Action::ReadRefs, repo), Decision::Allow);
    assert_eq!(d(&a, &who(ALICE), Action::WriteRef, repo), Decision::Deny);
}

struct Broken;
impl AbilityStore for Broken {
    fn repo(&self, _: RepoId) -> Result<Option<RepoFacts>, StoreError> {
        Err(StoreError("down".into()))
    }
    fn user_grant(&self, _: u64, _: RepoId) -> Result<Option<RoleRef>, StoreError> { unreachable!() }
    fn team_grant(&self, _: u64, _: RepoId) -> Result<Option<RoleRef>, StoreError> { unreachable!() }
    fn teams_of(&self, _: u64) -> Result<Vec<u64>, StoreError> { unreachable!() }
    fn parent_team(&self, _: u64) -> Result<Option<u64>, StoreError> { unreachable!() }
    fn org_role(&self, _: u64, _: u64) -> Result<Option<OrgRole>, StoreError> { unreachable!() }
    fn org_base_permission(&self, _: u64) -> Result<Option<RepoRole>, StoreError> { unreachable!() }
    fn custom_role(&self, _: u64) -> Result<Option<CustomRole>, StoreError> { unreachable!() }
    fn user_grant_repos(&self, _: u64) -> Result<Vec<RepoId>, StoreError> { unreachable!() }
    fn orgs_of(&self, _: u64) -> Result<Vec<u64>, StoreError> { unreachable!() }
    fn repo_grant_users(&self, _: RepoId) -> Result<Vec<u64>, StoreError> { unreachable!() }
}

#[test]
fn listing_grants_and_memberships() {
    let s = MemAbilityStore::new();
    s.grant_user(ALICE, r(3), RoleRef::Preset(RepoRole::Read));
    s.grant_user(ALICE, r(1), RoleRef::Preset(RepoRole::Write));
    s.grant_user(ALICE + 1, r(2), RoleRef::Preset(RepoRole::Read));
    s.set_org_role(ALICE, 9, OrgRole::Member);
    s.set_org_role(ALICE, 4, OrgRole::Owner);
    assert_eq!(s.user_grant_repos(ALICE).unwrap(), vec![r(1), r(3)]);
    assert_eq!(s.orgs_of(ALICE).unwrap(), vec![4, 9]);
    assert!(s.orgs_of(ALICE + 1).unwrap().is_empty());
    s.grant_user(ALICE + 2, r(3), RoleRef::Preset(RepoRole::Admin));
    assert_eq!(s.repo_grant_users(r(3)).unwrap(), vec![ALICE, ALICE + 2]);
    assert!(s.repo_grant_users(r(9)).unwrap().is_empty());
}

#[test]
fn store_error_is_deny() {
    let a = AbilityAuthorizer::new(Broken);
    assert_eq!(a.decide(&Principal::Anonymous, Action::ReadRefs, r(1)), Decision::Deny);
}

#[test]
fn token_principals_need_the_credential_layer() {
    use gitvault_core::auth::{CredentialAuthorizer, CredentialGrant, CredentialKind, RepoFactsSource};
    use std::sync::Arc;
    #[derive(Debug)]
    struct ReadOnly;
    impl CredentialGrant for ReadOnly {
        fn kind(&self) -> CredentialKind {
            CredentialKind::FineGrainedToken
        }
        fn permits(&self, a: Action, _: &gitvault_core::auth::RepoFacts) -> bool {
            a == Action::ReadRefs
        }
    }
    let (a, repo) = org_repo(Visibility::Private);
    a.store().set_org_role(ALICE, ORG, OrgRole::Owner);
    let facts = a.facts(repo).unwrap();
    assert!(facts.owner_is_org && facts.owner_id == ORG && !facts.public);
    let tok = Principal::with_grant(ALICE, Arc::new(ReadOnly));
    // Alone, the user layer denies a grant-carrying principal.
    assert_eq!(a.decide(&tok, Action::ReadRefs, repo), Decision::Deny);
    assert_eq!(a.decide(&who(ALICE), Action::WriteWorkflowRef, repo), Decision::Allow);
    let c = CredentialAuthorizer::new(a, MemFacts(facts));
    assert_eq!(c.decide(&tok, Action::ReadRefs, repo), Decision::Allow);
    assert_eq!(c.decide(&tok, Action::WriteRef, repo), Decision::Deny);
    assert_eq!(c.decide(&who(ALICE), Action::WriteRef, repo), Decision::Allow);

    struct MemFacts(gitvault_core::auth::RepoFacts);
    impl RepoFactsSource for MemFacts {
        fn facts(&self, _: RepoId) -> Option<gitvault_core::auth::RepoFacts> {
            Some(self.0)
        }
    }
}

/// The user layer of the repository-resource actions: the minimum preset
/// role per action (`IntegrationInstallation::AbilityCollection` coarse
/// permissions: read for reads, write for writes; secrets and variables
/// `contents.writable_by?`; pages admin and repository hooks admin).
#[test]
fn resource_actions_follow_the_role_table() {
    use RepoRole::*;
    #[rustfmt::skip]
    let table: &[(Action, Option<RepoRole>)] = &[
        (Action::ReadIssues, Some(Read)),
        (Action::WriteIssues, Some(Write)),
        (Action::ReadPullRequests, Some(Read)),
        (Action::WritePullRequests, Some(Write)),
        (Action::ReadDiscussions, Some(Read)),
        (Action::WriteDiscussions, Some(Write)),
        (Action::ReadActions, Some(Read)),
        (Action::WriteActions, Some(Write)),
        (Action::ReadSecrets, Some(Write)),
        (Action::WriteSecrets, Some(Write)),
        (Action::ReadVariables, Some(Write)),
        (Action::WriteVariables, Some(Write)),
        (Action::ReadPages, Some(Read)),
        (Action::WritePages, Some(Write)),
        (Action::AdminPages, Some(Admin)),
        (Action::ReadRepoHooks, Some(Admin)),
        (Action::WriteRepoHooks, Some(Admin)),
        (Action::AdminRepoHooks, Some(Admin)),
        (Action::Fork, Some(Read)),
    ];
    for (action, min) in table {
        for held in [None, Some(Read), Some(Triage), Some(Write), Some(Maintain), Some(Admin)] {
            let (a, repo) = org_repo(Visibility::Private);
            if let Some(h) = held {
                a.store().grant_user(ALICE, repo, RoleRef::Preset(h));
            }
            let want = match (held, min) {
                (Some(h), Some(m)) if h >= *m => Decision::Allow,
                _ => Decision::Deny,
            };
            assert_eq!(d(&a, &who(ALICE), *action, repo), want, "{action:?} with {held:?}");
        }
    }
}

#[test]
fn resource_reads_on_public_repositories() {
    let (a, repo) = org_repo(Visibility::Public);
    for action in [Action::ReadIssues, Action::ReadPullRequests, Action::ReadDiscussions, Action::ReadActions] {
        assert_eq!(d(&a, &Principal::Anonymous, action, repo), Decision::Allow, "{action:?}");
    }
    // Pages and forks need a signed-in user; secrets, variables and hooks
    // are never public.
    for action in [Action::ReadPages, Action::Fork] {
        assert_eq!(d(&a, &Principal::Anonymous, action, repo), Decision::Deny, "{action:?}");
        assert_eq!(d(&a, &who(ALICE), action, repo), Decision::Allow, "{action:?}");
    }
    for action in [Action::ReadSecrets, Action::ReadVariables, Action::ReadRepoHooks, Action::WriteIssues] {
        assert_eq!(d(&a, &who(ALICE), action, repo), Decision::Deny, "{action:?}");
    }
}

#[test]
fn resource_writes_stop_on_archived_repositories() {
    let s = MemAbilityStore::new();
    let repo = r(7);
    s.put_repo(repo, RepoFacts { owner: Owner::Org(ORG), visibility: Visibility::Private, archived: true, locked: false });
    s.grant_user(ALICE, repo, RoleRef::Preset(RepoRole::Admin));
    let a = AbilityAuthorizer::new(s);
    assert_eq!(d(&a, &who(ALICE), Action::ReadIssues, repo), Decision::Allow);
    for action in [Action::WriteIssues, Action::WriteSecrets, Action::WritePages] {
        assert_eq!(d(&a, &who(ALICE), action, repo), Decision::Deny, "{action:?}");
    }
}
