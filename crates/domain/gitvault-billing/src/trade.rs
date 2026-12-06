//! Trade-compliance restrictions as data plus the read-only effects legacy
//! derives from them. Screening itself is external.

/// `TradeControls::Restriction#type`
/// (packages/management_tools/app/models/trade_controls/restriction.rb:28-34).
/// A user without a record is `Unrestricted` (user/trade_controls_dependency.rb:92-103).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TradeRestriction {
    #[default]
    Unrestricted,
    /// Financial + full feature restriction.
    Full,
    /// Financial restriction, no free feature restrictions (orgs only).
    Tier0,
    /// Financial restriction, free private repos restricted (orgs only).
    Tier1,
}

impl TradeRestriction {
    /// `any?` (restriction.rb:86-88).
    pub fn any(self) -> bool {
        self != Self::Unrestricted
    }

    /// `tiered_restriction?` (restriction.rb:91-93).
    pub fn tiered(self) -> bool {
        matches!(self, Self::Tier0 | Self::Tier1)
    }
}

/// Owner kind for trade rules. Businesses are never restricted in legacy
/// (business/trade_controls_dependency.rb:10-21).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TradeOwnerKind {
    User,
    Organization,
    Business,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TradeOwner {
    pub kind: TradeOwnerKind,
    pub restriction: TradeRestriction,
}

impl TradeOwner {
    fn effective(&self) -> TradeRestriction {
        if self.kind == TradeOwnerKind::Business {
            TradeRestriction::Unrestricted
        } else {
            self.restriction
        }
    }

    pub fn has_any(&self) -> bool {
        self.effective().any()
    }

    pub fn has_full(&self) -> bool {
        self.effective() == TradeRestriction::Full
    }

    /// `restriction_tier_allows_feature?(type:)`
    /// (packages/management_tools/app/models/user/trade_controls_dependency.rb:122-133).
    /// Only `:repository` has a tier rule: tier_0 allows it.
    pub fn allows_repository_feature(&self) -> bool {
        if !self.has_any() {
            return true;
        }
        if self.kind == TradeOwnerKind::Organization && self.has_full() {
            return false;
        }
        self.effective() == TradeRestriction::Tier0
    }
}

/// Facts about a repository needed for trade rules.
#[derive(Clone, Copy, Debug)]
pub struct TradeRepo {
    /// `public?`; private and internal are both not public.
    pub public: bool,
    pub owner: TradeOwner,
    /// Root owner of the fork network, if different.
    pub network_owner: Option<TradeOwner>,
    /// The plan owner (owner, or its business) is an organization with full
    /// restrictions (repository/trade_controls_dependency.rb:41-55).
    pub plan_owner_org_fully_restricted: bool,
}

impl TradeRepo {
    /// `trade_restricted_by_owner?` (packages/repositories/app/models/repository.rb:1888-1896).
    pub fn restricted_by_owner(&self) -> bool {
        if let Some(n) = self.network_owner {
            if !n.allows_repository_feature() {
                return true;
            }
        }
        !self.owner.allows_repository_feature()
    }

    /// `trade_controls_read_only?` (repository/trade_controls_dependency.rb:29-39):
    /// a public repo whose plan owner org is fully restricted is read-only.
    /// `becoming_public` models the `new_visibility:` argument.
    pub fn read_only(&self, becoming_public: bool) -> bool {
        (self.public || becoming_public) && self.plan_owner_org_fully_restricted
    }

    /// `trade_restricted?` (repository.rb:1905-1907).
    pub fn restricted(&self) -> bool {
        (!self.public && self.restricted_by_owner()) || self.read_only(false)
    }

    /// Migrations API gate `ofac_restricted?` (app/api/migrations.rb:346-348).
    pub fn migration_restricted(&self) -> bool {
        !self.public && self.owner.has_any()
    }
}

/// What enforcement does when a restriction is applied
/// (restriction.rb:256-269). Listed as data; the effects themselves belong
/// to other services.
pub const ENFORCEMENT_EFFECTS: &[&str] = &[
    "suspend_subscription",
    "destroy_migrations",
    "unpublish_private_pages",
    "schedule_downgrade",
    "set_ofac_flagged_notice",
];
