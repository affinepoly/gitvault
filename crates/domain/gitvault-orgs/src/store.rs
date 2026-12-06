//! The `OrgStore` port.
//!
//! Team writes are validated by the store, under the same lock or transaction
//! as the write, because slug generation and name/slug uniqueness read sibling
//! rows (team.rb:795-818, :2562-2571). The membership invariants live on the
//! domain types and the caller saves the result.

use std::future::Future;

use crate::business::Business;
use crate::error::OrgError;
use crate::ids::{BusinessId, OrgId, TeamId};
use crate::org::Organization;
use crate::team::Team;

pub trait OrgStore {
    /// Fails with `Storage(Conflict)` if the id or login (case-insensitive) is taken.
    fn create_org<'a>(
        &'a self,
        org: &'a Organization,
    ) -> impl Future<Output = Result<(), OrgError>> + Send + 'a;

    fn get_org(
        &self,
        id: OrgId,
    ) -> impl Future<Output = Result<Organization, OrgError>> + Send + '_;

    /// Replaces a stored org. `OrgNotFound` if it does not exist.
    fn update_org<'a>(
        &'a self,
        org: &'a Organization,
    ) -> impl Future<Output = Result<(), OrgError>> + Send + 'a;

    /// Every team row of the org, soft-deleted included, ordered by id.
    fn list_teams(
        &self,
        org: OrgId,
    ) -> impl Future<Output = Result<Vec<Team>, OrgError>> + Send + '_;

    fn get_team(&self, id: TeamId) -> impl Future<Output = Result<Team, OrgError>> + Send + '_;

    /// Generates the slug, validates, and inserts. Returns the stored team.
    /// `OrgNotFound` if the org is missing; `InvalidTeam` on validation.
    fn create_team(&self, team: Team) -> impl Future<Output = Result<Team, OrgError>> + Send + '_;

    /// Regenerates the slug if the name changed (or the slug is empty),
    /// validates, and replaces the row.
    fn update_team(&self, team: Team) -> impl Future<Output = Result<Team, OrgError>> + Send + '_;

    /// Fails with `BusinessSlugTaken` if the slug is used, case-insensitive,
    /// soft-deleted businesses included.
    fn create_business<'a>(
        &'a self,
        business: &'a Business,
    ) -> impl Future<Output = Result<(), OrgError>> + Send + 'a;

    fn get_business(
        &self,
        id: BusinessId,
    ) -> impl Future<Output = Result<Business, OrgError>> + Send + '_;

    fn update_business<'a>(
        &'a self,
        business: &'a Business,
    ) -> impl Future<Output = Result<(), OrgError>> + Send + 'a;
}
