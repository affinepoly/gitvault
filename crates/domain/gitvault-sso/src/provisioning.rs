//! Identity and group provisioning.
//!
//! Legacy: `app/platform/provisioning/organization_identity_provisioner.rb`
//! (organization SCIM), `identity_provisioner.rb` (enterprise SCIM without
//! managed users), `scim_mapper.rb` (finding the identity for SCIM data),
//! `base_group_provisioner.rb` with `scim_group_mapper.rb` (enterprise
//! groups), and the result model in `result.rb`, `error.rb`, `errors.rb`
//! and `provisioner_status.rb`.

use gitvault_orgs::{OrgError, OrgStore, Organization};

use crate::enforcement::business_member;
use crate::error::SsoError;
use crate::group::{self, ExternalGroup};
use crate::identity::{external_id_taken_message, user_name_taken_message, ExternalIdentity};
use crate::ids::{BusinessId, IdentityId, OrgId, ProviderTarget, UserId};
use crate::json::Json;
use crate::scim::IdentityFilter;
use crate::store::{AccountFacts, Directory, IdentityQuery, InviteError, Invitations, SsoStore};
use crate::user_data::UserData;

// ------------------------------------------------------------------ errors

/// `Platform::Provisioning::Error` reasons used here, with their default
/// messages and status codes (error.rb:24-58).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    AddMember,
    TargetAtSeatLimit,
    IdentityNotFound,
    DuplicateIdentityFound,
    Internal,
    BadRequest,
    InvalidIdentity,
    InviteIdentity,
    Forbidden,
    GroupNotFound,
    InvalidGroup,
    DuplicateGroupFound,
}

impl Reason {
    pub fn default_message(self) -> &'static str {
        match self {
            Self::AddMember => "Unable to add user as an organization member",
            Self::TargetAtSeatLimit => "There are no available seats",
            Self::IdentityNotFound => "Unable to find the provisioned identity",
            Self::DuplicateIdentityFound => "Duplicate identity found during provisioning",
            Self::Internal => "An error occurred provisioning your account. Please try again",
            Self::BadRequest => "Misconfigured IdP, missing required attributes",
            Self::InvalidIdentity => "The identity was invalid",
            Self::InviteIdentity => "Error sending invitation to provisioned identity",
            Self::Forbidden => "The action you are trying to perform is forbidden",
            Self::GroupNotFound => "Unable to find the provisioned group",
            Self::InvalidGroup => "The group was invalid",
            Self::DuplicateGroupFound => "Duplicate group found during provisioning",
        }
    }

    pub fn status(self) -> u16 {
        match self {
            Self::AddMember | Self::TargetAtSeatLimit | Self::Forbidden => 403,
            Self::IdentityNotFound | Self::GroupNotFound => 404,
            Self::DuplicateIdentityFound | Self::InvalidIdentity | Self::DuplicateGroupFound => 409,
            Self::Internal => 500,
            Self::BadRequest | Self::InviteIdentity | Self::InvalidGroup => 400,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProvisionError {
    pub reason: Reason,
    pub message: String,
}

impl ProvisionError {
    pub fn new(reason: Reason, message: impl Into<String>) -> Self {
        Self { reason, message: message.into() }
    }

    pub fn default(reason: Reason) -> Self {
        Self::new(reason, reason.default_message())
    }
}

/// `ProvisionerStatus::INTERNAL_ERROR` and friends.
pub const INTERNAL_ERROR: &str = "An internal error has occurred. Please try again. If the problem persists, contact support.";
pub const IDENTITY_NOT_FOUND: &str =
    "Unable to find the submitted identity. Please verify the identity information and submit again.";
pub const SELF_DEPROVISION_ERROR: &str = "Unable to deprovision the admin authenticated to perform the SCIM actions. Authenticate your SCIM client with a different account and try again.";
pub const ORG_DELETED: &str = "Unable to perform this action. The organization has been deleted.";
pub const GROUP_NOT_FOUND: &str =
    "Unable to find the submitted external group. Please verify the group information and submit again.";
pub const GROUP_FOUND: &str =
    "Found duplicate group during provisioning. Please verify the group information and submit again.";
pub const MEMBER_DELETED: &str = "Cannot add a member that has been deleted through SCIM.";

/// A failed `Platform::Provisioning::Result`; never empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure(pub Vec<ProvisionError>);

impl Failure {
    pub fn one(reason: Reason, message: impl Into<String>) -> Self {
        Self(vec![ProvisionError::new(reason, message)])
    }

    pub fn internal() -> Self {
        Self::one(Reason::Internal, INTERNAL_ERROR)
    }

    pub fn has(&self, reason: Reason) -> bool {
        self.0.iter().any(|e| e.reason == reason)
    }

    pub fn messages(&self) -> Vec<String> {
        self.0.iter().map(|e| e.message.clone()).collect()
    }

    /// `Result#error_code` (result.rb:111-135): the status of the first
    /// error of the highest-priority reason present.
    pub fn status(&self) -> u16 {
        const ORDER: [Reason; 12] = [
            Reason::InvalidIdentity,
            Reason::DuplicateIdentityFound,
            Reason::InvalidGroup,
            Reason::DuplicateGroupFound,
            Reason::IdentityNotFound,
            Reason::TargetAtSeatLimit,
            Reason::AddMember,
            Reason::InviteIdentity,
            Reason::Forbidden,
            Reason::GroupNotFound,
            Reason::Internal,
            Reason::BadRequest,
        ];
        for r in ORDER {
            if self.has(r) {
                // `Errors#get` returns the only error when there is one.
                return if self.0.len() == 1 { self.0[0].reason.status() } else { r.status() };
            }
        }
        self.0.first().map_or(500, |e| e.reason.status())
    }
}

impl From<SsoError> for Failure {
    fn from(_: SsoError) -> Self {
        Failure::internal()
    }
}

impl From<gitvault_core::StorageError> for Failure {
    fn from(_: gitvault_core::StorageError) -> Self {
        Failure::internal()
    }
}

/// A provisioned identity. `destroyed` after a deprovision (the SCIM view
/// then says `"active": false`).
#[derive(Clone, Debug, PartialEq)]
pub struct Provisioned {
    pub identity: ExternalIdentity,
    pub destroyed: bool,
}

/// The ports provisioning uses.
pub struct Env<'a, S, O, F, D, I> {
    pub store: &'a S,
    pub orgs: &'a O,
    pub facts: &'a F,
    pub directory: &'a D,
    pub invitations: &'a I,
    /// Unix seconds.
    pub now: i64,
}

impl<S, O, F, D, I> Env<'_, S, O, F, D, I>
where
    S: SsoStore,
    O: OrgStore + Sync,
    F: AccountFacts,
    D: Directory,
    I: Invitations,
{
    // -------------------------------------------------------- identities

    /// `ScimMapper.find_identity` (scim_mapper.rb:34-71): a live identity
    /// with the external id, else a live SAML identity whose NameID is the
    /// user name.
    async fn find_identity(&self, target: ProviderTarget, data: &UserData) -> Result<Option<ExternalIdentity>, Failure> {
        if let Some(x) = data.external_id() {
            let found = self.store.identities(target, IdentityQuery::Filter(IdentityFilter::ExternalId(x.into()))).await?;
            if let Some(i) = found.into_iter().find(|i| i.deleted_at.is_none()) {
                return Ok(Some(i));
            }
        }
        if let Some(u) = data.user_name() {
            let found = self.store.identities(target, IdentityQuery::NameId(u.into())).await?;
            return Ok(found.into_iter().find(|i| i.deleted_at.is_none()));
        }
        Ok(None)
    }

    /// The uniqueness validations (external_identity.rb:924-961) for a
    /// changed `user_name` or `external_id`.
    async fn uniqueness_errors(&self, i: &ExternalIdentity, previous: Option<&ExternalIdentity>) -> Result<Vec<String>, Failure> {
        let mut errors = Vec::new();
        if let Some(u) = i.user_name.as_deref().filter(|u| previous.and_then(|p| p.user_name.as_deref()) != Some(*u)) {
            let others = self.store.identities(i.provider, IdentityQuery::Filter(IdentityFilter::UserName(u.into()))).await?;
            if let Some(o) = others.into_iter().find(|o| o.id != i.id && o.deleted_at.is_none()) {
                let login = match o.user {
                    Some(user) => self.directory.login(user).await?,
                    None => None,
                };
                errors.push(user_name_taken_message(u, login.as_deref()));
            }
        }
        if let Some(x) = i.external_id.as_deref().filter(|x| previous.and_then(|p| p.external_id.as_deref()) != Some(*x)) {
            let others = self.store.identities(i.provider, IdentityQuery::Filter(IdentityFilter::ExternalId(x.into()))).await?;
            if others.iter().any(|o| o.id != i.id) {
                errors.push(external_id_taken_message(x));
            }
        }
        Ok(errors)
    }

    /// `provision_identity` (organization_identity_provisioner.rb:465-498):
    /// find or build, set the SCIM data, validate and save. Returns the
    /// saved identity and what it was before (for rollback).
    async fn provision_identity(
        &self,
        target: ProviderTarget,
        existing: Option<ExternalIdentity>,
        data: UserData,
    ) -> Result<(ExternalIdentity, Option<ExternalIdentity>), Failure> {
        let identity = match existing {
            Some(i) => Some(i),
            None => self.find_identity(target, &data).await?,
        };
        let previous = identity.clone();
        let mut identity = identity.unwrap_or_else(|| ExternalIdentity::new(target));
        identity.set_scim_user_data(data);
        identity.truncate_columns();
        let errors = self.uniqueness_errors(&identity, previous.as_ref()).await?;
        if !errors.is_empty() {
            // `save_identity`: one base error is an invalid identity (409);
            // several are bad requests (400).
            let reason = if errors.len() == 1 { Reason::InvalidIdentity } else { Reason::BadRequest };
            return Err(Failure(errors.into_iter().map(|m| ProvisionError::new(reason, m)).collect()));
        }
        identity.updated_at = self.now;
        let identity = if previous.is_some() {
            self.store.update_identity(identity.clone()).await?;
            identity
        } else {
            identity.created_at = self.now;
            self.store.insert_identity(identity).await?
        };
        Ok((identity, previous))
    }

    async fn rollback(&self, identity: &ExternalIdentity, previous: Option<ExternalIdentity>) {
        // Best effort, as legacy's `update!`/`destroy` after a failed block.
        let _ = match previous {
            Some(p) => self.store.update_identity(p).await,
            None => self.store.delete_identity(identity.id).await,
        };
    }

    async fn live_org(&self, org: OrgId) -> Result<Organization, Failure> {
        let o = match self.orgs.get_org(org).await {
            Ok(o) => o,
            Err(_) => return Err(Failure::internal()),
        };
        if self.facts.org(org).await?.soft_deleted {
            return Err(Failure::one(Reason::Forbidden, ORG_DELETED));
        }
        Ok(o)
    }

    async fn invite(&self, org: &Organization, identity: &ExternalIdentity, inviter: UserId) -> Result<(), Failure> {
        let Some(email) = identity.scim.email() else { return Ok(()) };
        match self.invitations.invite_identity(org.id, &email, inviter, &identity.guid).await {
            Ok(()) => Ok(()),
            Err(InviteError::NoSeats) => Err(Failure::one(
                Reason::TargetAtSeatLimit,
                format!(
                    "Unable to provision user. The organization {} has no available seats. Purchase more seats and try again.",
                    org.login
                ),
            )),
            Err(InviteError::Invalid(m)) => Err(Failure::one(Reason::InviteIdentity, m)),
            Err(InviteError::Storage(_)) => Err(Failure::internal()),
        }
    }

    /// `OrganizationIdentityProvisioner.provision_and_invite` (:118-130):
    /// POST. An identity without a linked user and with an email gets an
    /// invitation.
    pub async fn org_provision_and_invite(&self, org: OrgId, data: UserData, inviter: UserId) -> Result<Provisioned, Failure> {
        let org = self.live_org(org).await?;
        let (identity, previous) = self.provision_identity(ProviderTarget::Org(org.id), None, data).await?;
        if identity.user.is_none() && identity.scim.email().is_some_and(|e| !e.trim().is_empty()) {
            if let Err(f) = self.invite(&org, &identity, inviter).await {
                self.rollback(&identity, previous).await;
                return Err(f);
            }
        }
        Ok(Provisioned { identity, destroyed: false })
    }

    /// `OrganizationIdentityProvisioner.provision` (:47-66): PUT and PATCH.
    /// A pending invitation sent to a different email is replaced when an
    /// inviter is given.
    pub async fn org_provision(&self, org: OrgId, guid: &str, data: UserData, inviter: Option<UserId>) -> Result<Provisioned, Failure> {
        let org = self.live_org(org).await?;
        let target = ProviderTarget::Org(org.id);
        let Some(existing) = self.store.identity_by_guid(target, guid).await? else {
            return Err(Failure::one(Reason::IdentityNotFound, IDENTITY_NOT_FOUND));
        };
        let (identity, previous) = self.provision_identity(target, Some(existing), data).await?;
        let pending = self.invitations.pending_identity_invitation(org.id, &identity.guid).await?;
        let different = identity.user.is_none() && pending.as_deref().is_some_and(|p| identity.scim.email().as_deref() != Some(p));
        if different {
            let Some(inviter) = inviter else {
                self.rollback(&identity, previous).await;
                return Err(Failure::internal());
            };
            let emails: Vec<String> = pending.into_iter().collect();
            self.invitations.cancel_pending(org.id, None, &emails, &identity.guid, inviter).await?;
            if let Err(f) = self.invite(&org, &identity, inviter).await {
                self.rollback(&identity, previous).await;
                return Err(f);
            }
        }
        Ok(Provisioned { identity, destroyed: false })
    }

    /// `OrganizationIdentityProvisioner.deprovision` (:143-212): cancels
    /// invitations, drops the user's credential authorizations, removes the
    /// member, and destroys the identity.
    pub async fn org_deprovision(&self, org: OrgId, guid: &str, actor: UserId) -> Result<Provisioned, Failure> {
        let mut org = self.live_org(org).await?;
        let target = ProviderTarget::Org(org.id);
        let Some(identity) = self.store.identity_by_guid(target, guid).await? else {
            return Err(Failure::one(Reason::IdentityNotFound, IDENTITY_NOT_FOUND));
        };
        if identity.user == Some(actor) {
            return Err(Failure::one(Reason::Forbidden, SELF_DEPROVISION_ERROR));
        }
        self.invitations.cancel_pending(org.id, identity.user, &identity.scim.emails(), &identity.guid, actor).await?;
        if let Some(user) = identity.user {
            self.store.delete_credential_authorizations(user, &[org.id]).await?;
            // An org owner is never left without owners; legacy raises.
            if org.remove_member(user, false).is_err() {
                return Err(Failure::internal());
            }
            self.orgs.update_org(&org).await.map_err(|_| Failure::internal())?;
        }
        self.store.delete_identity(identity.id).await?;
        Ok(Provisioned { identity, destroyed: true })
    }

    // -------------------------------------------------------- enterprise

    /// `IdentityProvisioner.provision` (identity_provisioner.rb:56-124)
    /// without an invitation: POST (no GUID), PUT and PATCH.
    pub async fn business_provision(
        &self,
        business: BusinessId,
        existing: Option<ExternalIdentity>,
        data: UserData,
    ) -> Result<Provisioned, Failure> {
        let (identity, _) = self.provision_identity(ProviderTarget::Business(business), existing, data).await?;
        Ok(Provisioned { identity, destroyed: false })
    }

    /// `IdentityProvisioner.deprovision` (identity_provisioner.rb:261-330)
    /// with `Business#remove_member` (business.rb:2370-2411).
    pub async fn business_deprovision(&self, business: BusinessId, guid: &str, actor: UserId) -> Result<Provisioned, Failure> {
        let target = ProviderTarget::Business(business);
        let Some(identity) = self.store.identity_by_guid(target, guid).await? else {
            return Err(Failure::one(Reason::IdentityNotFound, IDENTITY_NOT_FOUND));
        };
        if identity.user == Some(actor) {
            return Err(Failure::one(Reason::Forbidden, SELF_DEPROVISION_ERROR));
        }
        let mut biz = self.orgs.get_business(business).await.map_err(|_| Failure::internal())?;
        let org_ids: Vec<OrgId> = biz.organizations.iter().copied().collect();
        if let Some(user) = identity.user {
            let login = self.directory.login(user).await?.unwrap_or_default();
            if !business_member(self.orgs, &biz, user).await? {
                return Err(Failure::one(Reason::Forbidden, format!("User {login} doesn't belong to {}", biz.name)));
            }
            if biz.owners().collect::<Vec<_>>() == [user] {
                return Err(Failure::one(
                    Reason::Forbidden,
                    format!("User {login} is the last admin in the {} enterprise", biz.name),
                ));
            }
            let mut orgs = Vec::new();
            for id in &org_ids {
                match self.orgs.get_org(*id).await {
                    Ok(o) => orgs.push(o),
                    Err(OrgError::OrgNotFound(_)) => {}
                    Err(_) => return Err(Failure::internal()),
                }
            }
            let sole: Vec<&str> = orgs.iter().filter(|o| o.is_last_owner(user)).map(|o| o.login.as_str()).collect();
            if !sole.is_empty() {
                return Err(Failure::one(
                    Reason::Forbidden,
                    format!("User {login} is the last admin in these organizations: {}", sole.join(", ")),
                ));
            }
            for org in &org_ids {
                self.invitations.cancel_pending(*org, Some(user), &identity.scim.emails(), &identity.guid, actor).await?;
            }
            self.store.delete_credential_authorizations(user, &org_ids).await?;
            for mut o in orgs {
                if o.member_role(user).is_some() {
                    o.remove_member(user, false).map_err(|_| Failure::internal())?;
                    self.orgs.update_org(&o).await.map_err(|_| Failure::internal())?;
                }
            }
            biz.remove_member(user).map_err(|_| Failure::internal())?;
            self.orgs.update_business(&biz).await.map_err(|_| Failure::internal())?;
        }
        self.store.delete_identity(identity.id).await?;
        Ok(Provisioned { identity, destroyed: true })
    }

    // ------------------------------------------------------------ groups

    /// `BaseGroupProvisioner#provision_group` (base_group_provisioner.rb:112-150):
    /// a soft-deleted group with the external id is restored and updated; a
    /// live one is a duplicate.
    pub async fn group_provision(&self, business: BusinessId, data: UserData) -> Result<ExternalGroup, Failure> {
        let target = ProviderTarget::Business(business);
        if let Some(x) = data.external_id() {
            let found = self.store.groups(target, Some(crate::scim::GroupFilter::ExternalId(x.into()))).await?;
            if let Some(mut g) = found.into_iter().next() {
                if g.deleted_at.is_some() {
                    g.deleted_at = None;
                    return self.group_update(business, g, data).await;
                }
                return Err(Failure::one(Reason::DuplicateGroupFound, GROUP_FOUND));
            }
        }
        let mut g = ExternalGroup::new(target);
        set_group_data(&mut g, &data);
        invalid_group(&g)?;
        let ops = self.member_ops(target, &data).await?;
        g.created_at = self.now;
        g.updated_at = self.now;
        apply_member_ops(&mut g, ops);
        match self.store.insert_group(g).await {
            Ok(g) => Ok(g),
            Err(gitvault_core::StorageError::Conflict { .. }) => Err(Failure::one(Reason::DuplicateGroupFound, GROUP_FOUND)),
            Err(e) => Err(e.into()),
        }
    }

    /// `update_group` (:154-176): replaces the member list when
    /// `replace_all_members`, else applies tagged member operations.
    pub async fn group_update(&self, business: BusinessId, mut g: ExternalGroup, data: UserData) -> Result<ExternalGroup, Failure> {
        let target = ProviderTarget::Business(business);
        if data.replace_all_members {
            let ops = self.member_ops(target, &data).await?;
            g.members.clear();
            apply_member_ops(&mut g, ops);
        } else {
            let ops = self.member_ops(target, &data).await?;
            apply_member_ops(&mut g, ops);
        }
        set_group_data(&mut g, &data);
        invalid_group(&g)?;
        g.updated_at = self.now;
        self.store.update_group(g.clone()).await?;
        Ok(g)
    }

    /// `deprovision_group` (:188-201): soft delete.
    pub async fn group_deprovision(&self, mut g: ExternalGroup) -> Result<ExternalGroup, Failure> {
        if g.deleted_at.is_some() {
            return Ok(g);
        }
        g.deleted_at = Some(self.now);
        g.updated_at = self.now;
        self.store.update_group(g.clone()).await?;
        Ok(g)
    }

    /// `preprocess_group_members` / `reconcile_members`: resolves member
    /// GUIDs. Unknown identities are a 404, SCIM-deleted ones a 403, and a
    /// non-string GUID a 400.
    async fn member_ops(&self, target: ProviderTarget, data: &UserData) -> Result<Vec<(IdentityId, bool)>, Failure> {
        let mut ops = Vec::new();
        for m in data.fetch_all("members") {
            let Some(guid) = m.value_str() else { return Err(Failure(vec![ProvisionError::default(Reason::BadRequest)])) };
            let add = m.meta("operation").and_then(Json::as_str) != Some("remove");
            let identity = self.store.identity_by_guid(target, guid).await?;
            match identity {
                None if add => return Err(Failure::one(Reason::IdentityNotFound, IDENTITY_NOT_FOUND)),
                None => {}
                Some(i) if add && i.deleted_at.is_some() => return Err(Failure::one(Reason::AddMember, MEMBER_DELETED)),
                Some(i) => ops.push((i.id, add)),
            }
        }
        Ok(ops)
    }
}

/// `SCIMGroupMapper.set_group_data`: `externalId` and `displayName`. Patch
/// data without them keeps the stored values.
fn set_group_data(g: &mut ExternalGroup, data: &UserData) {
    if let Some(a) = data.fetch("externalId") {
        g.external_id = a.value.to_ruby_s();
    }
    if let Some(a) = data.fetch("displayName") {
        g.display_name = a.value.to_ruby_s();
    }
}

fn invalid_group(g: &ExternalGroup) -> Result<(), Failure> {
    let errors = group::validate(g);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(Failure(errors.into_iter().map(|m| ProvisionError::new(Reason::InvalidGroup, m)).collect()))
    }
}

fn apply_member_ops(g: &mut ExternalGroup, ops: Vec<(IdentityId, bool)>) {
    for (id, add) in ops {
        if add {
            if !g.members.contains(&id) {
                g.members.push(id);
            }
        } else {
            g.members.retain(|m| *m != id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_code_priority() {
        let f = Failure(vec![
            ProvisionError::default(Reason::BadRequest),
            ProvisionError::default(Reason::IdentityNotFound),
        ]);
        assert_eq!(f.status(), 404);
        assert_eq!(Failure::one(Reason::InvalidIdentity, "x").status(), 409);
        assert_eq!(Failure::internal().status(), 500);
    }
}
