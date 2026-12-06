//! Deployment environment and mode, and the guards on destructive and
//! development-only actions.

use crate::outcome::SetupError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Environment {
    Development,
    Test,
    Staging,
    Production,
}

impl Environment {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "development" => Some(Self::Development),
            "test" => Some(Self::Test),
            "staging" => Some(Self::Staging),
            "production" => Some(Self::Production),
            _ => None,
        }
    }

    /// Legacy `db:protect` treats `production` and `staging` alike
    /// (lib/tasks/setup.rake:28-33).
    pub fn is_production(self) -> bool {
        matches!(self, Self::Staging | Self::Production)
    }
}

/// `GitVault.enterprise?`: selects the trusted OAuth-apps owner login and
/// whether the staff actor exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeploymentMode {
    Dotcom,
    Enterprise,
}

/// Proof that a destructive reset was asked for explicitly and is allowed.
///
/// Legacy `db:protect` (lib/tasks/setup.rake:28-33) refuses in
/// production/staging unless the install is an enterprise appliance. The
/// rewrite is stricter: a reset needs both the explicit `--reset` flag and a
/// non-production environment, whatever the mode.
#[derive(Debug)]
pub struct ResetAuthorization(());

impl ResetAuthorization {
    pub fn check(reset_requested: bool, env: Environment) -> Result<Self, SetupError> {
        if !reset_requested {
            return Err(SetupError::Refused("a reset needs the explicit --reset flag".into()));
        }
        if env.is_production() {
            return Err(SetupError::Refused(format!(
                "refusing to reset in a {env:?} environment (legacy db:protect)"
            )));
        }
        Ok(Self(()))
    }
}

/// Proof that development-only seeding is allowed. Legacy seeds the
/// development fixtures only under `Rails.env.development?` (db/seeds.rb:7).
#[derive(Debug)]
pub struct DevAuthorization(());

impl DevAuthorization {
    pub fn check(env: Environment) -> Result<Self, SetupError> {
        if env.is_production() {
            return Err(SetupError::Refused(format!(
                "--dev seeds a user with a known token; refused in a {env:?} environment"
            )));
        }
        Ok(Self(()))
    }
}
