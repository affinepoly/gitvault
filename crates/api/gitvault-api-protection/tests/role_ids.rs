//! `RepositoryRole` bypass ids mean the roles `gitvault-admin setup`
//! stores, as legacy resolves them against `roles`.

use gitvault_api_protection::ruleset::RoleNames;
use gitvault_core::rulesets::RepoRole;
use gitvault_setup::memory::MemRoleStore;
use gitvault_setup::{roles, system_roles, RoleStore};

#[tokio::test]
async fn system_ids_are_the_ones_setup_assigns() {
    let store = MemRoleStore::new();
    roles::reconcile(&store, system_roles::SYSTEM_ROLES, system_roles::OUT_OF_SCOPE_ROLES).await.unwrap();
    let stored = RoleNames::new(store.preset_roles().await.unwrap().into_iter().map(|r| (r.id, r.name)));
    let system = RoleNames::system();
    for name in ["read", "write", "admin", "triage", "maintain"] {
        assert_eq!(stored.id_of(name), system.id_of(name), "{name}");
    }
    assert_eq!(system.role(system.id_of("write").unwrap()), RepoRole::Write);
    assert_eq!(system.role(system.id_of("maintain").unwrap()), RepoRole::Maintain);
    assert_eq!(system.role(system.id_of("admin").unwrap()), RepoRole::Admin);
}

#[test]
fn ids_resolve_by_name_not_by_number() {
    let roles = RoleNames::new([(10, "admin".to_owned()), (11, "write".to_owned()), (12, "read".to_owned())]);
    assert_eq!(roles.role(10), RepoRole::Admin);
    assert_eq!(roles.role(11), RepoRole::Write);
    // A preset role that cannot bypass, and an unknown (custom) id, match nobody built in.
    assert_eq!(roles.role(12), RepoRole::Custom(12));
    assert_eq!(roles.role(5), RepoRole::Custom(5));
    assert!(RoleNames::default().is_empty());
}
