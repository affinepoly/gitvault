//! Legacy string discriminators in the hooks tables.

use gitvault_core::StorageError;
use gitvault_webhooks::events::TargetKind;

use crate::webhooks::bad_data;

/// `hook_event_subscriptions.subscriber_type` for hooks: the polymorphic
/// `as: :subscriber` association on `Hook` (packages/webhooks/app/models/hook.rb:44-48)
/// stores the base class name.
pub const SUBSCRIBER_HOOK: &str = "Hook";

/// `hooks.installation_target_type` values, `VALID_INSTALLATION_TYPES`
/// (packages/webhooks/app/models/hook.rb:24).
pub mod target_type {
    pub const REPOSITORY: &str = "Repository";
    /// Users and organizations: Organization is STI on `users`, so the
    /// polymorphic column stores the base class "User" (hook.rb:109-115).
    pub const USER: &str = "User";
    pub const BUSINESS: &str = "Business";
    pub const INTEGRATION: &str = "Integration";
    pub const MARKETPLACE_LISTING: &str = "Marketplace::Listing";
    pub const SPONSORS_LISTING: &str = "SponsorsListing";
}

/// The stored `installation_target_type` for a target kind. Organization and
/// User both store "User" (hook.rb:109), as `TargetKind::legacy_type` does.
pub fn target_type_for(kind: TargetKind) -> &'static str {
    match kind {
        TargetKind::Repository => target_type::REPOSITORY,
        TargetKind::Organization | TargetKind::User => target_type::USER,
        TargetKind::Business => target_type::BUSINESS,
        TargetKind::Integration => target_type::INTEGRATION,
        TargetKind::MarketplaceListing => target_type::MARKETPLACE_LISTING,
        TargetKind::SponsorsListing => target_type::SPONSORS_LISTING,
    }
}

/// `installation_target_type` -> kind. A "User" row is an organization or a
/// user; `user_is_org` must say which (from `users.type`, another keyspace).
/// `None` for a "User" row is an error, never a guess.
pub fn target_kind_from(ty: &str, user_is_org: Option<bool>) -> Result<TargetKind, StorageError> {
    Ok(match ty {
        target_type::REPOSITORY => TargetKind::Repository,
        target_type::USER => match user_is_org {
            Some(true) => TargetKind::Organization,
            Some(false) => TargetKind::User,
            None => return Err(bad_data("hook target type User needs users.type to tell user from organization")),
        },
        target_type::BUSINESS => TargetKind::Business,
        target_type::INTEGRATION => TargetKind::Integration,
        target_type::MARKETPLACE_LISTING => TargetKind::MarketplaceListing,
        target_type::SPONSORS_LISTING => TargetKind::SponsorsListing,
        other => return Err(bad_data(format!("unknown hooks.installation_target_type {other:?}"))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [TargetKind; 7] = [
        TargetKind::Repository,
        TargetKind::Organization,
        TargetKind::Integration,
        TargetKind::Business,
        TargetKind::User,
        TargetKind::MarketplaceListing,
        TargetKind::SponsorsListing,
    ];

    #[test]
    fn round_trips() {
        for k in ALL {
            let is_org = Some(k == TargetKind::Organization);
            assert_eq!(target_kind_from(target_type_for(k), is_org).unwrap(), k);
        }
    }

    #[test]
    fn organization_is_stored_as_user() {
        assert_eq!(target_type_for(TargetKind::Organization), "User");
        assert!(target_kind_from("User", None).is_err());
    }

    #[test]
    fn unknown_type_is_an_error() {
        assert!(target_kind_from("Organization", None).is_err());
        assert!(target_kind_from("Gist", Some(false)).is_err());
    }
}
