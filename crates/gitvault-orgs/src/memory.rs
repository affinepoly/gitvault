//! In-memory `OrgStore` for tests. One mutex makes each write atomic.

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Mutex;

use gitvault_core::StorageError;

use crate::business::{validate_slug, Business};
use crate::error::OrgError;
use crate::ids::{BusinessId, OrgId, TeamId};
use crate::org::Organization;
use crate::store::OrgStore;
use crate::team::{validate, Team};

#[derive(Default)]
struct State {
    orgs: BTreeMap<OrgId, Organization>,
    teams: BTreeMap<TeamId, Team>,
    businesses: BTreeMap<BusinessId, Business>,
}

#[derive(Default)]
pub struct MemOrgStore {
    state: Mutex<State>,
    fail_next: Mutex<Option<StorageError>>,
}

impl MemOrgStore {
    /// The next call fails with `err` and changes nothing.
    pub fn fail_next(&self, err: StorageError) {
        *self.fail_next.lock().unwrap() = Some(err);
    }

    fn run<T>(&self, f: impl FnOnce(&mut State) -> Result<T, OrgError>) -> Result<T, OrgError> {
        if let Some(e) = self.fail_next.lock().unwrap().take() {
            return Err(e.into());
        }
        f(&mut self.state.lock().unwrap())
    }

    fn save_team(&self, mut team: Team, creating: bool) -> Result<Team, OrgError> {
        self.run(|s| {
            if !s.orgs.contains_key(&team.org) {
                return Err(OrgError::OrgNotFound(team.org));
            }
            let siblings: Vec<Team> = s
                .teams
                .values()
                .filter(|t| t.org == team.org)
                .cloned()
                .collect();
            let name_changed = match s.teams.get(&team.id) {
                Some(_) if creating => return Err(StorageError::Conflict { table: "teams" }.into()),
                Some(old) => old.name != team.name,
                None if !creating => return Err(OrgError::TeamNotFound(team.id)),
                None => true,
            };
            team.assign_slug(name_changed, &siblings);
            validate(&team, &siblings).map_err(OrgError::InvalidTeam)?;
            s.teams.insert(team.id, team.clone());
            Ok(team)
        })
    }
}

fn ready<T>(v: T) -> impl Future<Output = T> + Send
where
    T: Send,
{
    std::future::ready(v)
}

impl OrgStore for MemOrgStore {
    fn create_org<'a>(
        &'a self,
        org: &'a Organization,
    ) -> impl Future<Output = Result<(), OrgError>> + Send + 'a {
        ready(self.run(|s| {
            let login = org.login.to_lowercase();
            if s.orgs.contains_key(&org.id)
                || s.orgs.values().any(|o| o.login.to_lowercase() == login)
            {
                return Err(StorageError::Conflict { table: "users" }.into());
            }
            s.orgs.insert(org.id, org.clone());
            Ok(())
        }))
    }

    fn get_org(
        &self,
        id: OrgId,
    ) -> impl Future<Output = Result<Organization, OrgError>> + Send + '_ {
        ready(self.run(|s| s.orgs.get(&id).cloned().ok_or(OrgError::OrgNotFound(id))))
    }

    fn update_org<'a>(
        &'a self,
        org: &'a Organization,
    ) -> impl Future<Output = Result<(), OrgError>> + Send + 'a {
        ready(self.run(|s| match s.orgs.get_mut(&org.id) {
            Some(slot) => {
                *slot = org.clone();
                Ok(())
            }
            None => Err(OrgError::OrgNotFound(org.id)),
        }))
    }

    fn list_teams(
        &self,
        org: OrgId,
    ) -> impl Future<Output = Result<Vec<Team>, OrgError>> + Send + '_ {
        ready(self.run(|s| Ok(s.teams.values().filter(|t| t.org == org).cloned().collect())))
    }

    fn get_team(&self, id: TeamId) -> impl Future<Output = Result<Team, OrgError>> + Send + '_ {
        ready(self.run(|s| s.teams.get(&id).cloned().ok_or(OrgError::TeamNotFound(id))))
    }

    fn create_team(&self, team: Team) -> impl Future<Output = Result<Team, OrgError>> + Send + '_ {
        ready(self.save_team(team, true))
    }

    fn update_team(&self, team: Team) -> impl Future<Output = Result<Team, OrgError>> + Send + '_ {
        ready(self.save_team(team, false))
    }

    fn create_business<'a>(
        &'a self,
        b: &'a Business,
    ) -> impl Future<Output = Result<(), OrgError>> + Send + 'a {
        ready(self.run(|s| {
            validate_slug(&b.slug)?;
            let slug = b.slug.to_lowercase();
            if s.businesses.values().any(|o| o.slug.to_lowercase() == slug) {
                return Err(OrgError::BusinessSlugTaken);
            }
            if s.businesses.contains_key(&b.id) {
                return Err(StorageError::Conflict {
                    table: "businesses",
                }
                .into());
            }
            s.businesses.insert(b.id, b.clone());
            Ok(())
        }))
    }

    fn get_business(
        &self,
        id: BusinessId,
    ) -> impl Future<Output = Result<Business, OrgError>> + Send + '_ {
        ready(self.run(|s| {
            s.businesses
                .get(&id)
                .cloned()
                .ok_or(OrgError::BusinessNotFound(id))
        }))
    }

    fn update_business<'a>(
        &'a self,
        b: &'a Business,
    ) -> impl Future<Output = Result<(), OrgError>> + Send + 'a {
        ready(self.run(|s| {
            validate_slug(&b.slug)?;
            let slug = b.slug.to_lowercase();
            if s.businesses
                .values()
                .any(|o| o.id != b.id && o.slug.to_lowercase() == slug)
            {
                return Err(OrgError::BusinessSlugTaken);
            }
            match s.businesses.get_mut(&b.id) {
                Some(slot) => {
                    *slot = b.clone();
                    Ok(())
                }
                None => Err(OrgError::BusinessNotFound(b.id)),
            }
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::TeamValidationError;
    use crate::ids::UserId;
    use crate::org::MemberRole;
    use crate::team::TeamPrivacy;
    use gitvault_core::ErrorKind;

    const O: OrgId = OrgId(1);

    async fn store() -> MemOrgStore {
        let s = MemOrgStore::default();
        s.create_org(&Organization::new(O, "acme", UserId(1)))
            .await
            .unwrap();
        s
    }

    #[tokio::test]
    async fn org_roundtrip_and_login_conflict() {
        let s = store().await;
        let dup = Organization::new(OrgId(2), "ACME", UserId(1));
        assert_eq!(
            s.create_org(&dup).await.unwrap_err().kind(),
            ErrorKind::Conflict
        );
        let mut o = s.get_org(O).await.unwrap();
        o.add_member(UserId(2), MemberRole::Member).unwrap();
        s.update_org(&o).await.unwrap();
        assert_eq!(
            s.get_org(O).await.unwrap().member_role(UserId(2)),
            Some(MemberRole::Member)
        );
        assert_eq!(
            s.get_org(OrgId(9)).await.unwrap_err().kind(),
            ErrorKind::NotFound
        );
    }

    #[tokio::test]
    async fn team_slugs_and_rename() {
        let s = store().await;
        let a = s
            .create_team(Team::new(TeamId(1), O, "Ruby Team"))
            .await
            .unwrap();
        assert_eq!(a.slug, "ruby-team");
        let err = s
            .create_team(Team::new(TeamId(2), O, "ruby team"))
            .await
            .unwrap_err();
        assert_eq!(
            err,
            OrgError::InvalidTeam(vec![TeamValidationError::NameTaken])
        );
        let b = s
            .create_team(Team::new(TeamId(2), O, "ruby-team!"))
            .await
            .unwrap();
        assert_eq!(b.slug, "ruby-team-1");
        let mut a2 = a.clone();
        a2.name = "Go".into();
        assert_eq!(s.update_team(a2).await.unwrap().slug, "go");
        assert_eq!(s.list_teams(O).await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn team_hierarchy_through_store() {
        let s = store().await;
        s.create_team(Team::new(TeamId(1), O, "a")).await.unwrap();
        let mut b = Team::new(TeamId(2), O, "b");
        b.parent = Some(TeamId(1));
        s.create_team(b).await.unwrap();
        let mut a = s.get_team(TeamId(1)).await.unwrap();
        a.parent = Some(TeamId(2));
        assert_eq!(
            s.update_team(a.clone()).await.unwrap_err(),
            OrgError::InvalidTeam(vec![TeamValidationError::ParentCycle])
        );
        a.parent = None;
        a.privacy = TeamPrivacy::Secret;
        assert_eq!(
            s.update_team(a).await.unwrap_err(),
            OrgError::InvalidTeam(vec![TeamValidationError::SecretParent])
        );
        let missing = Team::new(TeamId(9), OrgId(77), "x");
        assert_eq!(
            s.create_team(missing).await.unwrap_err(),
            OrgError::OrgNotFound(OrgId(77))
        );
    }

    #[tokio::test]
    async fn business_slug_unique_ci_and_injected_failure() {
        let s = MemOrgStore::default();
        let b = Business::new(BusinessId(1), "Acme", "acme", UserId(1)).unwrap();
        s.create_business(&b).await.unwrap();
        let dup = Business::new(BusinessId(2), "Acme", "ACME", UserId(1)).unwrap();
        assert_eq!(
            s.create_business(&dup).await,
            Err(OrgError::BusinessSlugTaken)
        );
        s.fail_next(StorageError::Deadlock);
        assert_eq!(
            s.get_business(BusinessId(1)).await.unwrap_err().kind(),
            ErrorKind::Retryable
        );
        assert!(s.get_business(BusinessId(1)).await.is_ok());
    }
}
