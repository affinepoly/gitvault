//! `gitvault-api-search`: repository, issue and user search.
//!
//! The index is the domain's in-memory engine. Issues and pull requests
//! are indexed by the outbox consumer `gitvault_search::IssueIndexer`
//! (relayed in process, `super::outbox`), which builds each document from
//! the stores through [`IssueDocuments`] for `Full`; repositories and users
//! are not indexed yet. The permission filter reads the repository store
//! and the authorizer ([`RepoAccess`] for `Full`).
//!
//! - `can_search_private` (legacy `scope?(current_user, "repo")`) is true
//!   only without a narrowing credential: a token's scopes are not visible
//!   from the principal, so tokens search public data only.
//! - Hits render with `repository_hash`, `simple_user_json` and the issues
//!   crate's `issue_hash` (`gitvault_api_issues::issue_search_json`, with a
//!   `pull_request` object for pull requests). An issue hit is checked
//!   against the repository's current visibility again before it renders
//!   (legacy `accessible_repository?`), so a document indexed before a
//!   visibility change never leaks.
//! - Documents carry no commit list, language, status or projects; pull
//!   request comment counts are the conversation's comments (review
//!   comments are not counted yet); bodies are not sanitized.
//! - Repositories the viewer reaches through grants cannot be enumerated
//!   (the ability store lists no grants), so the viewer's associated
//!   repositories are those they own.

use gitvault_api::repos::body::{repository_hash, HashOptions};
use gitvault_api::repos::ReposBackend;
use gitvault_api::shared::request::allowed;
use std::collections::BTreeMap;

use gitvault_api::shared::time::xmlschema;
use gitvault_search::documents::{
    issue_document, pull_request_document, CommentInput, IssueInput, MilestoneInput, PullRequestInput, RepoFacts,
};
use gitvault_search::visibility::RepoRef;
use gitvault_search::{Directory, Document, IssueDocuments, MemorySearchBackend, RepoAccess, SearchType, Viewer};
use gitvault_api_pulls::{PullQueries, ReviewPolicyLookup};
use gitvault_api_search::SearchApiBackend;
use gitvault_core::auth::{Action, Principal};
use gitvault_core::ids::RepoId;
use gitvault_issues::ids::IssueId;
use gitvault_issues::{Issue, IssueKind, IssueStore};
use gitvault_pulls::model::{PullRequest, ReviewableState};
use gitvault_pulls::ports::PullStore;
use gitvault_pulls::review_requests::Reviewer;
use gitvault_pulls::reviews::ReviewState;
use gitvault_repos::model::{AccountKind, Repository};
use gitvault_repos::store::{AccountLookup, RepoStore};
use gitvault_timeline::ports::{CommentStore, ReactionStore};
use gitvault_timeline::reaction::ReactionSubject;

use super::{now_or_never, repo_row};
use crate::mount::people::simple_user_json;
use crate::state::Full;

fn owned(full: &Full, owner: i64) -> Vec<Repository> {
    let Ok(owner) = u64::try_from(owner) else { return Vec::new() };
    now_or_never(full.core.repos.list_by_owner(owner)).and_then(Result::ok).unwrap_or_default()
}

fn public(full: &Full, repo: RepoId) -> bool {
    allowed(full, &Principal::Anonymous, Action::ReadRefs, repo)
}

fn readable(full: &Full, viewer: &Viewer, repo: RepoId) -> bool {
    u64::try_from(viewer.user_id)
        .is_ok_and(|u| viewer.can_search_private && allowed(full, &Principal::actor(u), Action::ReadRefs, repo))
}

fn repo_id(id: i64) -> Option<RepoId> {
    u64::try_from(id).ok().and_then(RepoId::new)
}

impl Directory for Full {
    fn user_id(&self, login: &str) -> Option<i64> {
        self.core.accounts.by_login(login).map(|a| a.id as i64)
    }
}

impl RepoAccess for Full {
    fn repo_by_nwo(&self, nwo: &str) -> Option<RepoRef> {
        let (owner, name) = nwo.split_once('/')?;
        let owner = self.core.accounts.by_login(owner)?;
        let r = now_or_never(self.core.repos.find_by_name(owner.id, name))?.ok()??;
        Some(RepoRef { id: r.id.get() as i64, public: public(self, r.id), owner_id: r.owner_id as i64 })
    }
    fn searchable_owner_ids(&self, logins: &[String], _viewer: Option<&Viewer>) -> Vec<i64> {
        logins.iter().filter_map(|l| self.core.accounts.by_login(l)).map(|a| a.id as i64).collect()
    }
    fn public_repo_ids_owned_by(&self, owner_ids: &[i64]) -> Vec<i64> {
        owner_ids
            .iter()
            .flat_map(|o| owned(self, *o))
            .filter(|r| public(self, r.id))
            .map(|r| r.id.get() as i64)
            .collect()
    }
    fn readable_private_repo_ids_owned_by(&self, viewer: &Viewer, owner_ids: &[i64]) -> Vec<i64> {
        owner_ids
            .iter()
            .flat_map(|o| owned(self, *o))
            .filter(|r| !public(self, r.id) && readable(self, viewer, r.id))
            .map(|r| r.id.get() as i64)
            .collect()
    }
    fn readable_repo_ids(&self, viewer: &Viewer, repo_ids: &[i64]) -> Vec<i64> {
        repo_ids.iter().copied().filter(|id| repo_id(*id).is_some_and(|r| readable(self, viewer, r))).collect()
    }
    fn associated_repo_ids(&self, viewer: &Viewer, exclude_public: bool) -> Vec<i64> {
        owned(self, viewer.user_id)
            .into_iter()
            .filter(|r| readable(self, viewer, r.id) && !(exclude_public && public(self, r.id)))
            .map(|r| r.id.get() as i64)
            .collect()
    }
    fn protected_repo_ids(&self, _viewer: &Viewer) -> Vec<i64> {
        Vec::new()
    }
}

impl SearchApiBackend for Full {
    type Api = Full;
    type Engine = MemorySearchBackend;
    type Directory = Full;
    type Access = Full;

    fn api(&self) -> &Full {
        self
    }
    fn engine(&self) -> &MemorySearchBackend {
        &self.collab.search
    }
    fn directory(&self) -> &Full {
        self
    }
    fn access(&self) -> &Full {
        self
    }
    fn viewer(&self, principal: &Principal) -> Option<Viewer> {
        let id = principal.actor_id()?;
        let account = self.core.accounts.by_id(id)?;
        Some(Viewer {
            user_id: id as i64,
            login: account.login,
            // Sessions, and classic tokens with `repo`.
            can_search_private: principal.has_account_scope(
                &gitvault_core::auth::account::SEARCH_PRIVATE,
                &gitvault_core::auth::AccountFacts { id, is_org: false },
            ),
            bot: matches!(principal, Principal::Installation { .. }),
        })
    }
    fn render(&self, search_type: SearchType, doc: &Document, viewer: Option<&Viewer>) -> Option<String> {
        let id: u64 = doc.id.parse().ok()?;
        match search_type {
            SearchType::Repositories => {
                let r = repo_row(self, RepoId::new(id)?)?;
                let h = repository_hash(<Full as ReposBackend>::repos_config(self), &r, HashOptions::default());
                serde_json::to_string(&h).ok()
            }
            SearchType::Users => {
                let v = simple_user_json(self, id);
                (!v.is_null()).then(|| v.to_string())
            }
            SearchType::Issues => {
                let issue_id = doc.get("issue_id").and_then(|v| v.as_u64())?;
                let issue = now_or_never(self.collab.issues.issue_by_id(IssueId(issue_id)))?.ok()??;
                // Legacy `accessible_repository?` on each result.
                let visible = public(self, issue.repo) || viewer.is_some_and(|v| readable(self, v, issue.repo));
                if !visible {
                    return None;
                }
                let principal = viewer
                    .and_then(|v| u64::try_from(v.user_id).ok())
                    .map_or(Principal::Anonymous, Principal::actor);
                now_or_never(gitvault_api_issues::issue_search_json(self, &principal, &issue))?
            }
        }
    }
}

// ------------------------------------------------------------- documents

fn err<E: std::fmt::Debug>(e: E) -> String {
    format!("{e:?}")
}

/// Timeline timestamps are microseconds.
fn micros_iso(t: i64) -> String {
    xmlschema(t.div_euclid(1_000_000))
}

/// The ids of users `@mentioned` in the texts (legacy `mentioned` issue
/// events, from the body and comments), in first-mention order.
fn mentioned_user_ids<'a>(full: &Full, texts: impl Iterator<Item = &'a str>) -> Vec<i64> {
    let mut ids = Vec::new();
    for text in texts {
        for login in gitvault_notify::mention::mentioned_logins_in(text) {
            let Some(a) = full.core.accounts.by_login(&login) else { continue };
            if a.kind != AccountKind::Organization && !ids.contains(&(a.id as i64)) {
                ids.push(a.id as i64);
            }
        }
    }
    ids
}

/// Legacy `review_merge_states`, from the latest review of each reviewer
/// and the base branch's review requirement.
fn review_status(full: &Full, pull: &PullRequest, latest: &[ReviewState]) -> Vec<String> {
    if latest.contains(&ReviewState::ChangesRequested) {
        return vec!["changes_requested".into()];
    }
    if latest.contains(&ReviewState::Approved) {
        return vec!["approved".into()];
    }
    let mut states = Vec::new();
    if matches!(super::pulls::review_policy(full, pull.repo, &pull.base.ref_name), ReviewPolicyLookup::Required(_)) {
        states.push("required".into());
    }
    if latest.is_empty() {
        states.push("none".into());
    }
    states
}

async fn build_document(full: &Full, issue: Issue) -> Result<Option<Document>, String> {
    let Some(repo) = repo_row(full, issue.repo) else { return Ok(None) };
    if !repo.active {
        return Ok(None);
    }
    let facts = RepoFacts {
        id: repo.id.get() as i64,
        network_id: repo.network_id.0 as i64,
        public: public(full, repo.id),
        internal_visibility_business_id: None,
        archived: repo.archived,
        has_issues: repo.has_issues,
        language: None,
    };
    let store = &full.collab.issues;
    let labels: BTreeMap<_, _> = store.list_labels(repo.id).await.map_err(err)?.into_iter().map(|l| (l.id, l.name)).collect();
    let milestone = match issue.milestone {
        Some(m) => store
            .list_milestones(repo.id)
            .await
            .map_err(err)?
            .into_iter()
            .find(|x| x.id == m)
            .map(|x| MilestoneInput { number: x.number as i64, title: x.title, priority: None }),
        None => None,
    };
    let mut comments = full.collab.timeline.comments.list_for_issue(issue.id).await.map_err(err)?;
    comments.sort_by_key(|c| (c.created_at.0, c.id.0));
    let mut reactions: BTreeMap<String, i64> = BTreeMap::new();
    for r in full.collab.timeline.reactions.list(ReactionSubject::Issue(issue.id)).await.map_err(err)? {
        *reactions.entry(r.emotion.content().to_owned()).or_default() += 1;
    }
    let mentioned = mentioned_user_ids(
        full,
        issue.body.iter().map(String::as_str).chain(comments.iter().map(|c| c.body.as_str())),
    );
    let comment_inputs: Vec<CommentInput> = comments
        .iter()
        .map(|c| CommentInput {
            id: c.id.0 as i64,
            comment_type: "issue".into(),
            body: c.body.clone(),
            author_id: c.user_id.map_or(0, |u| u.0 as i64),
            created_at: micros_iso(c.created_at.0),
            updated_at: micros_iso(c.updated_at.0),
            ..CommentInput::default()
        })
        .collect();
    let label_names: Vec<String> = issue.labels.iter().filter_map(|l| labels.get(l).cloned()).collect();
    let assignee_ids: Vec<i64> = issue.assignees.iter().map(|u| u.0 as i64).collect();

    let pull_id = match issue.kind {
        IssueKind::PullRequest(id) => id,
        IssueKind::Issue => {
            let input = IssueInput {
                id: issue.id.0 as i64,
                title: issue.title.clone(),
                body: issue.body.clone().unwrap_or_default(),
                author_id: issue.author.0 as i64,
                repo: facts,
                state: issue.state.as_str().to_owned(),
                number: issue.number.0 as i64,
                labels: label_names,
                created_at: xmlschema(issue.created_at),
                updated_at: xmlschema(issue.updated_at),
                closed_at: issue.closed_at.map(xmlschema),
                locked: issue.locked,
                assignee_ids,
                mentioned_user_ids: mentioned,
                reactions,
                milestone,
                comments: comment_inputs,
                state_reason: issue.effective_state_reason().map(|r| r.as_str().to_owned()),
                ..IssueInput::default()
            };
            return Ok(issue_document(&input));
        }
    };

    let pulls = &full.collab.pulls;
    let Some(pull) = PullStore::get(pulls, issue.repo, issue.number).await.map_err(err)?.filter(|p| p.id == pull_id) else {
        return Ok(None);
    };
    let meta = pulls.meta(pull.id).await.map_err(err)?;
    let reviews = pulls.reviews(pull.id).await.map_err(err)?;
    let mut reviewer_ids: Vec<i64> = Vec::new();
    let mut latest: BTreeMap<u64, ReviewState> = BTreeMap::new();
    for r in reviews.iter().filter(|r| r.state != ReviewState::Pending) {
        if !reviewer_ids.contains(&(r.user.0 as i64)) {
            reviewer_ids.push(r.user.0 as i64);
        }
        if r.state != ReviewState::Commented {
            latest.insert(r.user.0, r.state);
        }
    }
    let latest: Vec<ReviewState> = latest.into_values().filter(|s| *s != ReviewState::Dismissed).collect();
    let requested_reviewer_ids: Vec<i64> = pulls
        .review_requests(pull.id)
        .await
        .map_err(err)?
        .iter()
        .filter(|r| r.is_pending() && !r.dismissed)
        .filter_map(|r| match r.reviewer {
            Reviewer::User(u) => Some(u.0 as i64),
            _ => None,
        })
        .collect();
    let at = |secs: u64| xmlschema(secs as i64);
    let merged_at = pull.merged.as_ref().map(|_| meta.merged_at.or(meta.closed_at).map_or_else(|| xmlschema(issue.closed_at.unwrap_or(issue.updated_at)), at));
    let closed_at = match issue.state {
        gitvault_issues::IssueState::Closed => Some(meta.closed_at.map_or_else(|| xmlschema(issue.closed_at.unwrap_or(issue.updated_at)), at)),
        gitvault_issues::IssueState::Open => None,
    };
    let created = if meta.created_at > 0 { meta.created_at as i64 } else { issue.created_at };
    let updated = (meta.updated_at as i64).max(issue.updated_at);
    let input = PullRequestInput {
        id: pull.id.0 as i64,
        issue_id: issue.id.0 as i64,
        title: issue.title.clone(),
        body: issue.body.clone().unwrap_or_default(),
        author_id: issue.author.0 as i64,
        repo: facts,
        searchable: true,
        archived: false,
        state: issue.state.as_str().to_owned(),
        number: issue.number.0 as i64,
        labels: label_names,
        head_ref: pull.head.ref_name.clone(),
        base_ref: pull.base.ref_name.clone(),
        created_at: xmlschema(created),
        updated_at: xmlschema(updated),
        closed_at,
        locked: issue.locked || meta.locked,
        assignee_ids,
        merged_at,
        merge_commit_sha: pull.merged.as_ref().map(|m| m.merge_commit_sha.as_str().to_owned()),
        draft: pull.is_draft(),
        reviewable_state: match pull.reviewable_state {
            ReviewableState::Draft => "draft",
            _ => "ready",
        }
        .into(),
        review_status: review_status(full, &pull, &latest),
        mentioned_user_ids: mentioned,
        reactions,
        requested_reviewer_ids,
        reviewer_ids,
        milestone,
        total_comments: issue.comments as i64,
        comments: comment_inputs,
        ..PullRequestInput::default()
    };
    Ok(pull_request_document(&input))
}

/// The source of truth the search consumer rebuilds documents from.
impl IssueDocuments for Full {
    async fn issue_document(&self, issue_id: u64) -> Result<Option<Document>, String> {
        match self.collab.issues.issue_by_id(IssueId(issue_id)).await.map_err(err)? {
            Some(issue) => build_document(self, issue).await,
            None => Ok(None),
        }
    }

    async fn repository_issue_ids(&self, repo: RepoId) -> Result<Vec<u64>, String> {
        Ok(self.collab.issues.list_issues(repo).await.map_err(err)?.iter().map(|i| i.id.0).collect())
    }
}

impl Full {
    /// Rebuilds the in-memory issues index from the persisted issues and
    /// pull requests (the outbox consumer only sees writes made since
    /// start).
    ///
    /// # Note
    /// Call once at startup, before serving. A repository that fails is
    /// reported on stderr and skipped.
    ///
    /// # Returns
    /// The number of repositories reindexed.
    pub async fn reindex_search(&self) -> usize {
        let indexer = gitvault_search::IssueIndexer { source: self, index: &self.collab.search };
        let mut done = 0;
        for repo in self.core.repos.persisted_ids().await {
            match indexer.reindex_repository(repo).await {
                Ok(()) => done += 1,
                Err(e) => eprintln!("gitvault: search reindex of repository {}: {e}", repo.get()),
            }
        }
        done
    }
}
