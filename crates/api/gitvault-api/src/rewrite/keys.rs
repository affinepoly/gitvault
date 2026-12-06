//! The lookups the rewrite needs, as one port. Every method mirrors the
//! ActiveRecord query the legacy router makes; logins, names and slugs
//! compare case-insensitively, as the MySQL collation does.
//!
//! Methods for things this workspace does not model yet (gists, enterprise
//! teams) default to "not found", which is what legacy does for a missing
//! row: the path gets id `0` and the request falls through to a 404.

use std::future::{ready, Future};

use gitvault_core::ids::RepoId;

/// An account found by login (`User.find_by_login`, any account type).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyAccount {
    pub id: u64,
    /// `user?`: a user, not an organization or bot.
    pub is_user: bool,
}

/// A team row: its id and `organization_id`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyTeam {
    pub id: u64,
    pub org: u64,
}

pub trait NaturalKeys: Send + Sync + 'static {
    /// `User.find_by_login(login)`: users, organizations and bots.
    fn account(&self, login: &str) -> impl Future<Output = Option<KeyAccount>> + Send;

    /// `Organization.find_by_login(login)`.
    fn organization(&self, login: &str) -> impl Future<Output = Option<u64>> + Send;

    /// `Repository.where(owner_login:, name:, active: true).last`
    /// (`Repository.with_name_with_owner`, repository.rb:371-403), without
    /// following redirects.
    fn repository(&self, owner: &str, name: &str) -> impl Future<Output = Option<RepoId>> + Send;

    /// `Repository.find_by(id:)`.
    fn repository_exists(&self, id: RepoId) -> impl Future<Output = bool> + Send;

    /// `repo.heads[name].sha`: the branch `refs/heads/<name>`.
    fn branch_sha(&self, repo: RepoId, name: &str) -> impl Future<Output = Option<String>> + Send;

    /// `Team.find_by(organization_id:, slug:)`.
    fn team_by_slug(&self, _org: u64, _slug: &str) -> impl Future<Output = Option<u64>> + Send {
        ready(None)
    }

    /// `Team.find_by(id:)`.
    fn team(&self, _id: u64) -> impl Future<Output = Option<KeyTeam>> + Send {
        ready(None)
    }

    /// `Integration.find_by(slug:)`.
    fn app_by_slug(&self, _slug: &str) -> impl Future<Output = Option<u64>> + Send {
        ready(None)
    }

    /// `Business.find_by(slug:) || Business.find_by(id:)`.
    fn enterprise(&self, _slug_or_id: &str) -> impl Future<Output = Option<u64>> + Send {
        ready(None)
    }

    /// `business.enterprise_teams.find_by(slug:) || find_by(id:)`.
    fn enterprise_team(&self, _enterprise: u64, _slug_or_id: &str) -> impl Future<Output = Option<u64>> + Send {
        ready(None)
    }

    /// `Gist.with_name_with_owner(login, name)`.
    fn gist(&self, _owner: &str, _name: &str) -> impl Future<Output = Option<u64>> + Send {
        ready(None)
    }

    /// `Gist.find_by(repo_name:)`.
    fn gist_by_repo_name(&self, _name: &str) -> impl Future<Output = Option<u64>> + Send {
        ready(None)
    }
}
