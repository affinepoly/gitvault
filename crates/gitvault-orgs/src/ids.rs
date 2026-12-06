//! Identifiers. `UserId` is local on purpose: this crate must not depend on
//! `gitvault-users`, and core defines no user id.

macro_rules! id {
    ($(#[$m:meta])* $name:ident) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub u64);
    };
}

id!(
    /// A user (legacy `users.id`).
    UserId
);
id!(
    /// An organization (legacy `users.id` with type `Organization`).
    OrgId
);
id!(
    /// A team (legacy `teams.id`).
    TeamId
);
id!(
    /// An enterprise account (legacy `businesses.id`).
    BusinessId
);
