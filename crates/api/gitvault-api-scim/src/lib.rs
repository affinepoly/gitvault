//! SCIM 2.0 provisioning endpoints.
//!
//! - Organization Users: `app/api/organizations_scim.rb`.
//! - Enterprise Users without managed users (IdP provisioning):
//!   `app/api/enterprise_users_scim.rb` with
//!   `Platform::Provisioning::IdentityProvisioner`.
//! - Enterprise Groups for managed-user enterprises (`ExternalGroup`):
//!   `app/api/enterprise_groups_scim.rb` delegating to
//!   `app/api/scim/group_scim.rb`.
//!
//! JSON is `app/api/serializer/scim_dependency.rb`; the domain (models,
//! provisioning, PATCH operations, filters, pagination) is `gitvault_sso`.
//!
//! Paths are the legacy internal ones with numeric ids:
//! `/scim/v2/organizations/{org_id}/Users[/{guid}]`,
//! `/scim/v2/enterprises/{enterprise_id}/Users[/{guid}]` and
//! `/scim/v2/enterprises/{enterprise_id}/Groups[/{guid}]`. Legacy routes
//! enterprises by slug; the rewrite layer maps public paths. `location` and
//! `$ref` URLs use the public form (login or slug), as legacy does.
//!
//! Audit: the enterprise endpoints record
//! `external_identity.scim_api_{success,failure}` and
//! `external_group.scim_api_{success,failure}` after every request but a
//! successful GET (`Api::SCIM::SCIMAuditDependency`), and group changes
//! record `external_group.{provision,update,delete,update_display_name}`
//! (`ExternalGroup#instrument_event`). The organization endpoints and the
//! non-managed enterprise provisioner record nothing in legacy.

mod handlers;
pub mod memory;
mod serial;

use std::sync::Arc;

use axum::routing::get;
use axum::Router;

use gitvault_audit::recorder::AuditRecorder;
use gitvault_orgs::OrgStore;
use gitvault_sso::access::AccountGrantPolicy;
use gitvault_sso::store::{AccountFacts, Directory, Invitations, SsoStore};

/// What the SCIM handlers need.
pub trait ScimBackend: Send + Sync + 'static {
    type Api: gitvault_api::Backend;
    type Orgs: OrgStore + Send + Sync;
    type Sso: SsoStore;
    type Facts: AccountFacts;
    type Directory: Directory;
    type Invitations: Invitations;
    type Policy: AccountGrantPolicy;
    type Audit: AuditRecorder;

    fn api(&self) -> &Self::Api;
    fn orgs(&self) -> &Self::Orgs;
    fn sso(&self) -> &Self::Sso;
    fn facts(&self) -> &Self::Facts;
    fn directory(&self) -> &Self::Directory;
    fn invitations(&self) -> &Self::Invitations;
    fn policy(&self) -> &Self::Policy;
    fn audit(&self) -> &Self::Audit;
    /// Unix seconds.
    fn now(&self) -> i64;
}

/// The routes. Legacy operation ids in comments.
pub fn routes<B: ScimBackend>() -> Router<Arc<B>> {
    use handlers::*;
    Router::new()
        // scim/list-provisioned-identities, scim/provision-and-invite-user
        .route("/scim/v2/organizations/{org_id}/Users", get(org_list::<B>).post(org_create::<B>))
        // scim/get-provisioning-information-for-user, scim/set-information-for-provisioned-user,
        // scim/update-attribute-for-user, scim/delete-user-from-org
        .route(
            "/scim/v2/organizations/{org_id}/Users/{guid}",
            get(org_get::<B>).put(org_replace::<B>).patch(org_patch::<B>).delete(org_delete::<B>),
        )
        // enterprise-admin/list-provisioned-identities-enterprise,
        // enterprise-admin/provision-enterprise-user
        .route("/scim/v2/enterprises/{enterprise_id}/Users", get(ent_list::<B>).post(ent_create::<B>))
        // enterprise-admin/get-provisioning-information-for-enterprise-user,
        // enterprise-admin/set-information-for-provisioned-enterprise-user,
        // enterprise-admin/update-attribute-for-enterprise-user,
        // enterprise-admin/delete-user-from-enterprise
        .route(
            "/scim/v2/enterprises/{enterprise_id}/Users/{guid}",
            get(ent_get::<B>).put(ent_replace::<B>).patch(ent_patch::<B>).delete(ent_delete::<B>),
        )
        // enterprise-admin/list-provisioned-groups-enterprise,
        // enterprise-admin/provision-enterprise-group
        .route("/scim/v2/enterprises/{enterprise_id}/Groups", get(group_list::<B>).post(group_create::<B>))
        // enterprise-admin/get-provisioning-information-for-enterprise-group,
        // enterprise-admin/set-information-for-provisioned-enterprise-group,
        // enterprise-admin/update-attribute-for-enterprise-group,
        // enterprise-admin/delete-scim-group-from-enterprise
        .route(
            "/scim/v2/enterprises/{enterprise_id}/Groups/{guid}",
            get(group_get::<B>).put(group_replace::<B>).patch(group_patch::<B>).delete(group_delete::<B>),
        )
}
