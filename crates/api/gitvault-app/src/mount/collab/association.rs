//! Author association badges (`OWNER`, `MEMBER`, `COLLABORATOR`, ...) for
//! issues, pull requests, reviews and comments, from the application's
//! stores. The rules are `gitvault_timeline::association` (a port of
//! `CommentAuthorAssociation`); this module only gathers the facts.
//!
//! What the stores cannot tell, and how it is approximated:
//!
//! - Contributors (`CommitContributorCheck`, the `commit_contributions`
//!   table): not stored, so CONTRIBUTOR is never shown and FIRST_TIMER /
//!   FIRST_TIME_CONTRIBUTOR treat every author as a non-contributor.
//! - Organization membership visibility (`visible_user_ids_for`): public
//!   memberships are not modelled, so an organization member is visible
//!   (MEMBER) only to viewers who are members of that organization
//!   themselves; other viewers see what follows (COLLABORATOR, ...).
//! - `repository.member?`: any role on the repository from the ability
//!   store (direct, team, organization base permission or ownership).
//! - Mannequins and bots are not modelled (never MANNEQUIN; bots are
//!   treated as users).

use gitvault_authz::store::AbilityStore;
use gitvault_core::ids::RepoId;
use gitvault_repos::model::AccountKind;
use gitvault_repos::store::AccountLookup;
use gitvault_timeline::association::{author_association, Associable, AssociationFacts};

use gitvault_api::app::RepoAbilities;

use super::{repo_row, user_role};
use crate::state::Full;

/// The facts for `author` (None: a deleted account) on `repo`, seen by
/// `viewer` (None: anonymous).
pub fn facts(full: &Full, repo: RepoId, author: Option<u64>, viewer: Option<u64>) -> AssociationFacts {
    let Some(row) = repo_row(full, repo) else { return AssociationFacts::default() };
    let org = (row.owner_kind == AccountKind::Organization).then_some(row.owner_id);
    let abilities = RepoAbilities { repos: full.core.repos.clone(), abilities: full.core.abilities.clone() };
    let org_member = |user: u64| org.is_some_and(|o| abilities.org_role(user, o).ok().flatten().is_some());
    let author_present = author.is_some_and(|a| full.core.accounts.by_id(a).is_some());
    let author_role = author.and_then(|a| user_role(full, a, repo));
    let viewer_is_org_member = viewer.is_some_and(org_member);
    let (open_in_repo, sitewide) = match author {
        Some(a) => full.collab.pulls.inner.all().iter().filter(|p| p.author.0 == a).fold((0, 0), |(open, all), p| {
            (open + u64::from(p.repo == repo && p.issue_open), all + 1)
        }),
        None => (0, 0),
    };
    AssociationFacts {
        author_present,
        author_is_mannequin: false,
        author_is_bot: false,
        repo_owned_by_org: org.is_some(),
        author_is_repo_admin: author_role == Some(gitvault_authz::RepoRole::Admin),
        // Visible to the viewer: see the module docs.
        author_is_visible_org_member: author.is_some_and(org_member) && viewer_is_org_member,
        author_is_repo_owner: author.is_some_and(|a| a == row.owner_id),
        author_is_repo_member: author_role.is_some(),
        author_is_contributor: false,
        author_open_pr_count_in_repo: open_in_repo,
        author_pr_count_sitewide: sitewide,
        viewer_present: viewer.is_some(),
        viewer_is_repo_owner: viewer.is_some_and(|v| v == row.owner_id),
        viewer_is_org_member,
        viewer_is_repo_member: viewer.is_some_and(|v| user_role(full, v, repo).is_some()),
    }
}

/// `author_association_symbol(viewer)`, upcased.
pub fn badge(full: &Full, on: Associable, repo: RepoId, author: Option<u64>, viewer: Option<u64>) -> &'static str {
    author_association(on, &facts(full, repo, author, viewer)).as_str()
}
