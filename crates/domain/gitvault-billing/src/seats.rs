//! Seat counting rules as pure functions.

use std::collections::{BTreeSet, HashMap};

pub type UserId = u64;

/// Inputs to `Organization::LicenseHolder`
/// (packages/licensing/app/models/organization/license_holder.rb:12-27).
#[derive(Clone, Debug, Default)]
pub struct OrgSeatInputs {
    /// `pending_non_manager_invited_user_ids` (billing-manager invites excluded).
    pub pending_non_manager_invited_user_ids: Vec<UserId>,
    pub private_repo_invitee_ids: Vec<UserId>,
    pub member_ids: Vec<UserId>,
    /// Outside collaborators with private repository access.
    pub user_ids_with_private_repo_access: Vec<UserId>,
    pub admin_ids: Vec<UserId>,
    pub pending_invited_non_user_emails: Vec<String>,
    pub private_repo_non_user_invited_emails: Vec<String>,
}

/// Users and emails holding an org seat (`LicenseAttributer#user_ids/#emails`,
/// packages/licensing/app/models/organization/license_attributer.rb:10-20).
pub fn org_seat_holders(i: &OrgSeatInputs) -> (BTreeSet<UserId>, BTreeSet<String>) {
    let users = i
        .pending_non_manager_invited_user_ids
        .iter()
        .chain(&i.private_repo_invitee_ids)
        .chain(&i.member_ids)
        .chain(&i.user_ids_with_private_repo_access)
        .chain(&i.admin_ids)
        .copied()
        .collect();
    let emails = i
        .pending_invited_non_user_emails
        .iter()
        .chain(&i.private_repo_non_user_invited_emails)
        .cloned()
        .collect();
    (users, emails)
}

/// `unique_count` (license_attributer.rb:18-20): distinct users + distinct emails.
pub fn org_filled_seats(i: &OrgSeatInputs) -> u64 {
    let (u, e) = org_seat_holders(i);
    (u.len() + e.len()) as u64
}

/// `filled_seats` for a user account: private collaborators + the user
/// (packages/billing/app/models/user/billing_dependency.rb:1663-1677).
pub fn user_filled_seats(collaborators_on_private_repos: u64) -> u64 {
    collaborators_on_private_repos + 1
}

/// Repository `filled_seats` = members + invitees
/// (packages/billing/app/models/repository/plan_dependency.rb:56-58).
pub fn repo_filled_seats(members: u64, invitees: u64) -> u64 {
    members + invitees
}

/// Repository `at_seat_limit?` against `plan_limit(:collaborators)`
/// (plan_dependency.rb:61-83).
pub fn repo_at_seat_limit(collaborator_limit: u64, filled: u64) -> bool {
    collaborator_limit.saturating_sub(filled) < 1
}

/// Org (not delegated to a business) seat state.
#[derive(Clone, Copy, Debug)]
pub struct OrgSeats {
    pub per_seat_plan: bool,
    pub seats: u64,
    pub filled: u64,
    /// `has_unlimited_seat_coupon?`: active trial coupon (billing_dependency.rb:2164-2168).
    pub unlimited_seat_coupon: bool,
}

impl OrgSeats {
    /// `available_invitable_seats` (billing_dependency.rb:2070-2076).
    pub fn available(&self) -> u64 {
        self.seats.saturating_sub(self.filled)
    }

    /// `at_seat_limit?` (billing_dependency.rb:2096-2104): only per-seat plans.
    pub fn at_limit(&self) -> bool {
        !self.unlimited_seat_coupon && self.per_seat_plan && self.available() < 1
    }

    /// `has_seat_for?` (billing_dependency.rb:2109-2119): room, or already
    /// holds a seat.
    pub fn has_seat_for(&self, already_holds_seat: bool) -> bool {
        self.unlimited_seat_coupon || !self.at_limit() || already_holds_seat
    }
}

/// Why someone touches a business; decides whether they consume a license.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BusinessRole {
    OrgAdmin,
    OrgMember,
    OrgBillingManager,
    /// Outside collaborator on a private repo of a managed org.
    PrivateRepoCollaborator { on_fork: bool },
    PendingOrgInvite { billing_manager: bool },
    PendingPrivateRepoInvite { on_fork: bool },
    /// User of a connected Enterprise Server instance.
    EnterpriseServerUser,
    PendingEnterpriseAdmin,
}

/// The five rules plus Enterprise Server users
/// (packages/licensing/app/models/business/license_attributer.rb:143-152;
/// invites excluded for metered plans at :116-118).
pub fn business_role_consumes_license(role: BusinessRole, metered_plan: bool) -> bool {
    use BusinessRole::*;
    match role {
        OrgAdmin | OrgMember | EnterpriseServerUser => true,
        OrgBillingManager | PendingEnterpriseAdmin => false,
        PrivateRepoCollaborator { on_fork } => !on_fork,
        PendingOrgInvite { billing_manager } => !billing_manager && !metered_plan,
        PendingPrivateRepoInvite { on_fork } => !on_fork && !metered_plan,
    }
}

/// A license candidate: a user account or a bare email (invite).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Licensee {
    User(UserId),
    Email(String),
}

/// `unique_count` (license_attributer.rb:154-167): consuming users plus
/// consuming emails, where an email that is a verified business email of a
/// consuming (or any) user counts once with that user. Suspended members are
/// excluded by the caller (`suspended_member_ids`, :291-320).
pub fn business_consumed_licenses(
    candidates: &[(Licensee, BusinessRole)],
    metered_plan: bool,
    verified_email_owner: &HashMap<String, UserId>,
) -> u64 {
    let mut users = BTreeSet::new();
    let mut emails = BTreeSet::new();
    for (who, role) in candidates {
        if !business_role_consumes_license(*role, metered_plan) {
            continue;
        }
        match who {
            Licensee::User(id) => {
                users.insert(*id);
            }
            Licensee::Email(e) => {
                emails.insert(e.to_lowercase());
            }
        }
    }
    let mut count = users.len() as u64;
    let mut email_users = BTreeSet::new();
    for e in &emails {
        match verified_email_owner.get(e) {
            // Counted once per owning user, whatever number of emails.
            Some(uid) => {
                if !users.contains(uid) && email_users.insert(*uid) {
                    count += 1;
                }
            }
            None => count += 1,
        }
    }
    count
}

/// Business license state (packages/licensing/app/models/business/license_dependency.rb).
#[derive(Clone, Copy, Debug)]
pub struct BusinessLicenses {
    pub trial: bool,
    pub metered_plan: bool,
    pub purchased_enterprise: u64,
    /// Visual Studio bundle seats, with overages (`purchased_volume_licenses_with_overages`, :179-182).
    pub purchased_volume_with_overages: u64,
    pub consumed_enterprise: u64,
    pub consumed_volume: u64,
}

/// Licenses reported as available for unlimited businesses (license_dependency.rb:39).
pub const UNLIMITED_AVAILABLE_LICENSES: u64 = 1000;

impl BusinessLicenses {
    /// `has_unlimited_seats?` (license_dependency.rb:341-345).
    pub fn unlimited(&self) -> bool {
        !self.trial && self.metered_plan
    }

    /// `can_manage_seats?` (:349-353).
    pub fn can_manage_seats(&self) -> bool {
        !(self.unlimited() || self.metered_plan)
    }

    /// `total_consumed_licenses` (:64-67).
    pub fn total_consumed(&self) -> u64 {
        self.consumed_enterprise + self.consumed_volume
    }

    /// `available_invitable_licenses` (:37-42), non-GVES path.
    pub fn available_invitable(&self) -> u64 {
        if self.unlimited() {
            return UNLIMITED_AVAILABLE_LICENSES;
        }
        (self.purchased_volume_with_overages + self.purchased_enterprise).saturating_sub(self.total_consumed())
    }

    /// `has_sufficient_licenses_for?` (:190-199), non-GVES path.
    pub fn has_sufficient_for(&self, additional_consumed: u64) -> bool {
        self.available_invitable() > 0 || additional_consumed == 0
    }

    /// `has_sufficient_licenses_for_users?` (:201-213), non-GVES path.
    pub fn has_sufficient_for_users(&self, additional_consumed: u64) -> bool {
        additional_consumed <= self.available_invitable()
    }

    /// `additional_licenses_required_for_organization` (:217-225), given the
    /// org is not yet a member and the extra licenses it would consume.
    pub fn additional_required_for_org(&self, additional_consumed: u64) -> u64 {
        if self.metered_plan || additional_consumed == 0 {
            return 0;
        }
        let avail = (self.purchased_volume_with_overages + self.purchased_enterprise) as i128
            - self.total_consumed() as i128;
        (additional_consumed as i128 - avail).max(0) as u64
    }
}
