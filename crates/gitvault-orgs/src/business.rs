//! Enterprise accounts (legacy `packages/admin/app/models/business.rb`).

use std::collections::BTreeSet;

use crate::error::OrgError;
use crate::ids::{BusinessId, OrgId, UserId};
use crate::slug::{is_reserved_business_slug, is_valid_business_slug_format};

/// `OWNER_ROLE`, `BILLING_MANAGER_ROLE`, `UNAFFILIATED_ROLE` (business.rb:111-114).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BusinessRole {
    Owner,
    BillingManager,
    Unaffiliated,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Business {
    pub id: BusinessId,
    pub name: String,
    pub slug: String,
    owners: BTreeSet<UserId>,
    billing_managers: BTreeSet<UserId>,
    pub organizations: BTreeSet<OrgId>,
}

impl Business {
    /// Billing managers, for storage adapters.
    pub fn billing_managers(&self) -> &BTreeSet<UserId> {
        &self.billing_managers
    }

    /// A new enterprise with its first owner (`grant_initial_owners`,
    /// business.rb:494). Checks slug format and the denylist; uniqueness is
    /// the store's job.
    pub fn new(
        id: BusinessId,
        name: impl Into<String>,
        slug: impl Into<String>,
        owner: UserId,
    ) -> Result<Self, OrgError> {
        let slug = slug.into();
        validate_slug(&slug)?;
        Ok(Self {
            id,
            name: name.into(),
            slug,
            owners: BTreeSet::from([owner]),
            billing_managers: BTreeSet::new(),
            organizations: BTreeSet::new(),
        })
    }

    pub fn owners(&self) -> impl Iterator<Item = UserId> + '_ {
        self.owners.iter().copied()
    }

    /// Role, owner first (`ADMIN_ROLES`, business.rb:114).
    pub fn role_of(&self, user: UserId) -> BusinessRole {
        if self.owners.contains(&user) {
            BusinessRole::Owner
        } else if self.billing_managers.contains(&user) {
            BusinessRole::BillingManager
        } else {
            BusinessRole::Unaffiliated
        }
    }

    /// `add_owner` (business.rb:2201-2212); idempotent. 2FA, SSO and seat
    /// checks are not ported.
    pub fn add_owner(&mut self, user: UserId) {
        self.owners.insert(user);
    }

    pub fn add_billing_manager(&mut self, user: UserId) {
        self.billing_managers.insert(user);
    }

    pub fn remove_billing_manager(&mut self, user: UserId) {
        self.billing_managers.remove(&user);
    }

    /// `last_owner?` (business.rb:4594-4596).
    pub fn is_last_owner(&self, user: UserId) -> bool {
        self.owners.contains(&user) && self.owners.len() == 1
    }

    /// `remove_owner` (business.rb:2296-2309) with
    /// `block_removal_of_last_owner` (business.rb:5173-5177). No-op for
    /// non-owners. `allow_removal_of_last_owner` is for cancelling trials.
    pub fn remove_owner(
        &mut self,
        user: UserId,
        allow_removal_of_last_owner: bool,
    ) -> Result<(), OrgError> {
        if !self.owners.contains(&user) {
            return Ok(());
        }
        if !allow_removal_of_last_owner && self.is_last_owner(user) {
            return Err(OrgError::LastOwner { user });
        }
        self.owners.remove(&user);
        Ok(())
    }

    /// The owner part of `remove_member` (business.rb:2394-2398): the sole
    /// owner cannot leave. Removes every enterprise role.
    pub fn remove_member(&mut self, user: UserId) -> Result<(), OrgError> {
        if self.owners.len() == 1 && self.owners.contains(&user) {
            return Err(OrgError::LastOwner { user });
        }
        self.owners.remove(&user);
        self.billing_managers.remove(&user);
        Ok(())
    }
}

/// Slug format, length and denylist (business.rb:535-539, :549).
pub fn validate_slug(slug: &str) -> Result<(), OrgError> {
    if !is_valid_business_slug_format(slug) {
        return Err(OrgError::InvalidBusinessSlug);
    }
    if is_reserved_business_slug(slug) {
        return Err(OrgError::ReservedBusinessSlug);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_checked_on_create() {
        assert_eq!(
            Business::new(BusinessId(1), "x", "a--b", UserId(1)),
            Err(OrgError::InvalidBusinessSlug)
        );
        assert_eq!(
            Business::new(BusinessId(1), "x", "Trials", UserId(1)),
            Err(OrgError::ReservedBusinessSlug)
        );
    }

    #[test]
    fn last_owner_rules() {
        let mut b = Business::new(BusinessId(1), "Acme", "acme", UserId(1)).unwrap();
        assert_eq!(
            b.remove_owner(UserId(1), false),
            Err(OrgError::LastOwner { user: UserId(1) })
        );
        assert!(b.remove_member(UserId(1)).is_err());
        b.add_billing_manager(UserId(2));
        assert_eq!(b.role_of(UserId(2)), BusinessRole::BillingManager);
        b.add_owner(UserId(2));
        assert_eq!(b.role_of(UserId(2)), BusinessRole::Owner);
        b.remove_owner(UserId(1), false).unwrap();
        assert!(b.is_last_owner(UserId(2)));
        assert!(b.remove_owner(UserId(2), true).is_ok());
        assert_eq!(b.owners().count(), 0);
    }
}
