//! Organization membership (legacy `packages/orgs/app/models/organization.rb`
//! and `organization/role.rb`).
//!
//! Invariant: an organization always has at least one owner. Legacy enforces it
//! with `prevent_removal_of_last_admin!` (organization.rb:663-675) on demote,
//! remove, and convert to outside collaborator.

use std::collections::{BTreeMap, BTreeSet};

use crate::error::OrgError;
use crate::ids::{BusinessId, OrgId, UserId};

/// A direct member's role. Legacy stores this as an ability action (`:admin`
/// for owners, `:read` for members; organization.rb:1033-1038).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberRole {
    Owner,
    Member,
}

/// `Organization::Role` types (organization/role.rb:39-56). `Admin` is shown
/// as "Owner". `Suspended` needs enterprise identity data and is never
/// produced here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RoleType {
    Suspended,
    Admin,
    DirectMember,
    OutsideCollaborator,
    BillingManager,
    Unaffiliated,
}

impl RoleType {
    /// `Role.name_for_type` (organization/role.rb:39-56).
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Admin => "Owner",
            Self::DirectMember => "Member",
            Self::OutsideCollaborator => "Outside collaborator",
            Self::BillingManager => "Billing manager",
            Self::Suspended => "Suspended member",
            Self::Unaffiliated => "Unaffiliated",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Organization {
    pub id: OrgId,
    pub login: String,
    pub business: Option<BusinessId>,
    /// `can_be_orphaned?` (organization.rb:628-635), computed from the
    /// enterprise (trial cancelled, or IdP provisioning with SAML).
    pub can_be_orphaned: bool,
    members: BTreeMap<UserId, MemberRole>,
    billing_managers: BTreeSet<UserId>,
    outside_collaborators: BTreeSet<UserId>,
}

impl Organization {
    /// Billing managers, for storage adapters.
    pub fn billing_managers(&self) -> &BTreeSet<UserId> {
        &self.billing_managers
    }

    /// A new organization with its first owner, so the invariant holds from creation.
    pub fn new(id: OrgId, login: impl Into<String>, owner: UserId) -> Self {
        Self {
            id,
            login: login.into(),
            business: None,
            can_be_orphaned: false,
            members: BTreeMap::from([(owner, MemberRole::Owner)]),
            billing_managers: BTreeSet::new(),
            outside_collaborators: BTreeSet::new(),
        }
    }

    pub fn member_role(&self, user: UserId) -> Option<MemberRole> {
        self.members.get(&user).copied()
    }

    pub fn owners(&self) -> impl Iterator<Item = UserId> + '_ {
        self.members
            .iter()
            .filter(|(_, r)| **r == MemberRole::Owner)
            .map(|(u, _)| *u)
    }

    pub fn members(&self) -> impl Iterator<Item = (UserId, MemberRole)> + '_ {
        self.members.iter().map(|(u, r)| (*u, *r))
    }

    pub fn is_billing_manager(&self, user: UserId) -> bool {
        self.billing_managers.contains(&user)
    }

    pub fn is_outside_collaborator(&self, user: UserId) -> bool {
        self.outside_collaborators.contains(&user)
    }

    /// `last_admin?` (organization.rb:638-660), without the in-flight
    /// `RemoveUsersOrganizationOrchestration` adjustment.
    pub fn is_last_owner(&self, user: UserId) -> bool {
        self.member_role(user) == Some(MemberRole::Owner) && self.owners().count() == 1
    }

    fn prevent_removal_of_last_owner(&self, user: UserId) -> Result<(), OrgError> {
        if self.is_last_owner(user) {
            Err(OrgError::LastOwner { user })
        } else {
            Ok(())
        }
    }

    /// Adds or re-roles a direct member (`add_member`, organization.rb:717).
    /// Demoting the last owner is refused.
    pub fn add_member(&mut self, user: UserId, role: MemberRole) -> Result<(), OrgError> {
        if role != MemberRole::Owner {
            self.prevent_removal_of_last_owner(user)?;
        }
        self.members.insert(user, role);
        Ok(())
    }

    /// `update_member` (organization.rb:1033-1050): no-op for non-members;
    /// "You can't demote the last admin".
    pub fn update_member(&mut self, user: UserId, role: MemberRole) -> Result<(), OrgError> {
        if !self.members.contains_key(&user) {
            return Ok(());
        }
        self.add_member(user, role)
    }

    /// `remove_member!` (organization.rb:1388-1408): no-op for non-members;
    /// the last owner may only go when `allow_last_admin_removal` and the org
    /// `can_be_orphaned`.
    pub fn remove_member(
        &mut self,
        user: UserId,
        allow_last_admin_removal: bool,
    ) -> Result<(), OrgError> {
        if !self.members.contains_key(&user) {
            return Ok(());
        }
        if !(allow_last_admin_removal && self.can_be_orphaned) {
            self.prevent_removal_of_last_owner(user)?;
        }
        self.members.remove(&user);
        Ok(())
    }

    /// `convert_to_outside_collaborator!` (organization.rb:1104-1148).
    pub fn convert_to_outside_collaborator(&mut self, user: UserId) -> Result<(), OrgError> {
        if !self.members.contains_key(&user) {
            return Err(OrgError::NotAMember { user });
        }
        self.prevent_removal_of_last_owner(user)?;
        self.members.remove(&user);
        self.outside_collaborators.insert(user);
        Ok(())
    }

    pub fn add_outside_collaborator(&mut self, user: UserId) {
        self.outside_collaborators.insert(user);
    }

    /// `remove_outside_collaborator!` (organization.rb:1188-1192): no-op if not one.
    pub fn remove_outside_collaborator(&mut self, user: UserId) {
        self.outside_collaborators.remove(&user);
    }

    /// Billing managers are not members (organization.rb:2254-2256 unions them).
    pub fn add_billing_manager(&mut self, user: UserId) {
        self.billing_managers.insert(user);
    }

    pub fn remove_billing_manager(&mut self, user: UserId) {
        self.billing_managers.remove(&user);
    }

    /// `Role#type` (organization/role.rb:61-77): the primary role.
    pub fn role_type(&self, user: UserId) -> RoleType {
        match self.member_role(user) {
            Some(MemberRole::Owner) => RoleType::Admin,
            Some(MemberRole::Member) => RoleType::DirectMember,
            None if self.is_outside_collaborator(user) => RoleType::OutsideCollaborator,
            None => RoleType::Unaffiliated,
        }
    }

    /// `Role#types` (organization/role.rb:84-100): every role, in legacy order.
    pub fn role_types(&self, user: UserId) -> Vec<RoleType> {
        let mut v = Vec::new();
        match self.member_role(user) {
            Some(MemberRole::Owner) => v.push(RoleType::Admin),
            Some(MemberRole::Member) => v.push(RoleType::DirectMember),
            None => {}
        }
        if self.is_outside_collaborator(user) {
            v.push(RoleType::OutsideCollaborator);
        }
        if self.is_billing_manager(user) {
            v.push(RoleType::BillingManager);
        }
        if v.is_empty() {
            v.push(RoleType::Unaffiliated);
        }
        v
    }

    /// `Role#can_be_modified_by?` (organization/role.rb:107-109).
    pub fn role_modifiable_by(&self, member: UserId, actor: UserId) -> bool {
        actor != member
            && matches!(
                self.role_type(member),
                RoleType::Admin | RoleType::DirectMember
            )
            && self.member_role(actor) == Some(MemberRole::Owner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: UserId = UserId(1);
    const B: UserId = UserId(2);

    fn org() -> Organization {
        Organization::new(OrgId(10), "acme", A)
    }

    #[test]
    fn last_owner_cannot_be_demoted_removed_or_converted() {
        let mut o = org();
        assert_eq!(
            o.update_member(A, MemberRole::Member),
            Err(OrgError::LastOwner { user: A })
        );
        assert_eq!(
            o.remove_member(A, false),
            Err(OrgError::LastOwner { user: A })
        );
        assert_eq!(
            o.remove_member(A, true),
            Err(OrgError::LastOwner { user: A })
        );
        assert_eq!(
            o.convert_to_outside_collaborator(A),
            Err(OrgError::LastOwner { user: A })
        );
        assert_eq!(o.owners().collect::<Vec<_>>(), vec![A]);
    }

    #[test]
    fn orphanable_org_allows_last_owner_removal_when_asked() {
        let mut o = org();
        o.can_be_orphaned = true;
        assert!(o.remove_member(A, false).is_err());
        assert!(o.remove_member(A, true).is_ok());
    }

    #[test]
    fn second_owner_unblocks() {
        let mut o = org();
        o.add_member(B, MemberRole::Owner).unwrap();
        o.update_member(A, MemberRole::Member).unwrap();
        assert!(o.is_last_owner(B));
        o.convert_to_outside_collaborator(A).unwrap();
        assert_eq!(o.role_type(A), RoleType::OutsideCollaborator);
    }

    #[test]
    fn non_member_ops() {
        let mut o = org();
        assert!(o.update_member(B, MemberRole::Owner).is_ok());
        assert_eq!(o.member_role(B), None);
        assert!(o.remove_member(B, false).is_ok());
        assert_eq!(
            o.convert_to_outside_collaborator(B),
            Err(OrgError::NotAMember { user: B })
        );
    }

    #[test]
    fn role_types_and_names() {
        let mut o = org();
        o.add_member(B, MemberRole::Member).unwrap();
        o.add_billing_manager(B);
        assert_eq!(
            o.role_types(B),
            vec![RoleType::DirectMember, RoleType::BillingManager]
        );
        assert_eq!(o.role_types(UserId(9)), vec![RoleType::Unaffiliated]);
        assert_eq!(RoleType::Admin.display_name(), "Owner");
        assert!(o.role_modifiable_by(B, A));
        assert!(!o.role_modifiable_by(A, A));
        assert!(!o.role_modifiable_by(A, B));
    }
}
