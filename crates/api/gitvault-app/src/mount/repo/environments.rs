//! `gitvault-api-environments`: deployment environments, branch and tag
//! policies and custom protection rules, from the in-memory
//! [`MemEnvironments`] (the MySQL adapter is the persistence work's).
//!
//! - Reviewers: users from the core accounts (any user with read access
//!   to the repository may approve), teams from the core organizations (a
//!   closed team of the repository's organization whose grant, or an
//!   ancestor's, reaches the repository).
//! - Custom rules: the apps of the app registry installed on the
//!   repository's owner that subscribe to `deployment_protection_rule`.
//! - Deleting an environment deletes its secrets and variables (the
//!   Actions credential store).
//! - The Actions endpoints find environments here too
//!   ([`gitvault_api_actions::ActionsBackend::environment_id`]).

use std::sync::Arc;

use gitvault_actions::ports::{CredentialKind, CredentialStore};
use gitvault_actions::secrets::SecretOwner;
use gitvault_api::app::{AppAuthz, RepoAbilities, StoreDirectory};
use gitvault_api::stores::{AnyRepos, AnyTokens};
use gitvault_api::ApiConfig;
use gitvault_api_environments::{EnvironmentsBackend, RuleApp, RuleAppInstallation};
use gitvault_auth::TokenAuthenticator;
use gitvault_authz::AbilityStore;
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RepoInfo;
use gitvault_environments::{MemEnvironments, Reviewer, ReviewerKind};
use gitvault_repos::store::AccountLookup;
use gitvault_orgs::{OrgStore, TeamId, TeamPrivacy};

use crate::state::Full;

/// The webhook event an app needs to serve as a custom rule.
const RULE_EVENT: &str = "deployment_protection_rule";

/// The environment store.
#[derive(Default)]
pub struct Stores {
    pub environments: Arc<MemEnvironments>,
}

/// Lookups for [`EnvironmentsBackend`] over the other stores of [`Full`].
pub struct EnvironmentLookups;

impl EnvironmentLookups {
    /// The core grants with repository facts, as the authorizer reads them.
    fn abilities(full: &Full) -> RepoAbilities<AnyRepos> {
        RepoAbilities { repos: full.core.repos.clone(), abilities: full.core.abilities.clone() }
    }

    /// `user_ids_with_privileged_access(min_action: :read)`: the user's
    /// own role on the repository (owner, organization owner, grants).
    ///
    /// # Parameters:
    /// - `full`: the application.
    /// - `user`: the user.
    /// - `repo`: the repository.
    ///
    /// # Returns
    /// Whether the user holds at least read.
    pub fn user_can_read(full: &Full, user: u64, repo: RepoId) -> bool {
        gitvault_authz::effective_permission(&Self::abilities(full), user, repo).ok().and_then(|e| e.role).is_some()
    }

    /// `repository.teams(immediate_only: false).closed.where(organization_id:)`
    /// includes the team: closed, of the repository's organization, and its
    /// grant or an ancestor's reaches the repository.
    ///
    /// # Parameters:
    /// - `full`: the application.
    /// - `team`: the team.
    /// - `repo`: the repository.
    ///
    /// # Returns
    /// `None` when the team does not exist, else whether it may approve.
    pub fn team_can_approve(full: &Full, team: u64, repo: &RepoInfo) -> Option<bool> {
        let t = gitvault_api::stores::wait_now(full.core.orgs.get_team(TeamId(team)))?.ok()?;
        if t.deleted {
            return None;
        }
        let owner = super::repo_row(full, repo.id).map(|r| r.owner_id);
        if t.privacy != TeamPrivacy::Closed || Some(t.org.0) != owner {
            return Some(false);
        }
        let store = Self::abilities(full);
        let mut current = Some(team);
        let mut hops = 0;
        while let Some(id) = current {
            if matches!(store.team_grant(id, repo.id), Ok(Some(_))) {
                return Some(true);
            }
            hops += 1;
            current = if hops > 64 { None } else { store.parent_team(id).ok().flatten() };
        }
        Some(false)
    }

    /// `team_hash` of a team, as JSON text.
    ///
    /// # Parameters:
    /// - `full`: the application.
    /// - `team`: the team.
    ///
    /// # Returns
    /// The JSON, or `None` when the team is gone.
    pub fn team_json(full: &Full, team: u64) -> Option<String> {
        use gitvault_api::repos::ReposBackend;
        use gitvault_api_accounts::AccountDetails;
        let get = |id: u64| gitvault_api::stores::wait_now(full.core.orgs.get_team(TeamId(id)))?.ok();
        let t = get(team)?;
        let org_login = full.core.accounts.by_id(t.org.0).map(|a| a.login).unwrap_or_default();
        let details = &full.people.accounts.details;
        let d = details.team(t.id.0);
        let parent = t.parent.and_then(|p| get(p.0));
        let pd = parent.as_ref().and_then(|p| details.team(p.id.0));
        let h = gitvault_api_accounts::team_hash(
            full.repos_config(),
            &org_login,
            &t,
            d.as_ref(),
            parent.as_ref().map(|p| (p, pd.as_ref())),
            None,
            None,
        );
        Some(h.to_json())
    }

    /// The registry's installations on the repository's owner whose app
    /// subscribes to the rule event, with the app and whether the
    /// installation covers the repository.
    fn installations(full: &Full, repo: &RepoInfo) -> Vec<(RuleAppInstallation, bool)> {
        use gitvault_apps::ports::AppStore;
        use gitvault_apps::RepositorySelection;
        let registry = full.people.apps.directory.registry();
        let Some(owner) = super::repo_row(full, repo.id).map(|r| r.owner_id) else { return Vec::new() };
        registry
            .all_installations()
            .into_iter()
            .filter(|i| i.target.id == owner)
            .filter_map(|i| {
                let app = gitvault_api::stores::wait_now(registry.get_integration(i.integration_id))?.ok()??;
                let on_repository = match &i.repository_selection {
                    RepositorySelection::All => true,
                    RepositorySelection::Selected(ids) => ids.contains(&repo.id),
                };
                let rule_app = RuleApp {
                    id: app.id.0,
                    node_id: gitvault_api_apps::app_node_id(&app),
                    slug: app.slug.clone(),
                };
                let usable = i.events.iter().any(|e| e == RULE_EVENT) && !i.suspended();
                Some((RuleAppInstallation { app: rule_app, on_repository }, usable))
            })
            .collect()
    }
}

impl EnvironmentsBackend for Full {
    type Authn = TokenAuthenticator<AnyTokens>;
    type Authz = AppAuthz;
    type Dir = StoreDirectory<AnyRepos>;
    type Store = MemEnvironments;

    fn authn(&self) -> &Self::Authn {
        &self.core.tokens
    }
    fn authz(&self) -> &AppAuthz {
        &self.core.authz
    }
    fn directory(&self) -> &Self::Dir {
        &self.core.directory
    }
    fn store(&self) -> &MemEnvironments {
        &self.repo.environments.environments
    }
    fn config(&self) -> &ApiConfig {
        self.api_config()
    }
    fn now(&self) -> i64 {
        Full::now(self)
    }
    fn repo_public(&self, repo: RepoId) -> bool {
        super::repo_is_public(self, repo)
    }
    fn reviewer(&self, repo: &RepoInfo, reviewer: Reviewer) -> Option<bool> {
        match reviewer.kind {
            ReviewerKind::User => {
                self.people.accounts.users.store.user_now(reviewer.id)?;
                Some(EnvironmentLookups::user_can_read(self, reviewer.id, repo.id))
            }
            ReviewerKind::Team => EnvironmentLookups::team_can_approve(self, reviewer.id, repo),
        }
    }
    fn reviewer_json(&self, reviewer: Reviewer) -> Option<String> {
        match reviewer.kind {
            ReviewerKind::User => {
                let u = self.people.accounts.users.store.user_now(reviewer.id)?;
                Some(gitvault_api_accounts::simple_user(&self.people.accounts.config.urls, &u).to_json())
            }
            ReviewerKind::Team => EnvironmentLookups::team_json(self, reviewer.id),
        }
    }
    fn rule_apps(&self, repo: &RepoInfo) -> Vec<RuleApp> {
        EnvironmentLookups::installations(self, repo)
            .into_iter()
            .filter(|(i, usable)| *usable && i.on_repository)
            .map(|(i, _)| i.app)
            .collect()
    }
    fn rule_app(&self, integration_id: u64) -> Option<RuleApp> {
        use gitvault_apps::ports::AppStore;
        let app = gitvault_api::stores::wait_now(
            self.people.apps.directory.registry().get_integration(gitvault_apps::IntegrationId(integration_id)),
        )?
        .ok()??;
        Some(RuleApp { id: app.id.0, node_id: gitvault_api_apps::app_node_id(&app), slug: app.slug.clone() })
    }
    fn rule_app_installation(&self, repo: &RepoInfo, integration_id: u64) -> Option<RuleAppInstallation> {
        EnvironmentLookups::installations(self, repo).into_iter().map(|(i, _)| i).find(|i| i.app.id == integration_id)
    }
    async fn environment_deleted(&self, repository_id: u64, environment_id: u64) {
        let owner = SecretOwner::Environment { repository_id, environment_id };
        let creds = &self.repo.actions.credentials;
        for kind in [CredentialKind::Secret, CredentialKind::Variable] {
            for c in creds.list(kind, owner).await.unwrap_or_default() {
                let _ = creds.delete(kind, owner, &c.name).await;
            }
        }
    }
}
