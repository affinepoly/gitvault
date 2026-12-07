//! Events that start runs: pushes of branches and tags (`push`), and pull
//! requests opened, reopened or updated by a push to their head branch
//! (`pull_request` with `opened`, `reopened`, `synchronize`).
//! [`ActionsTriggers`] is a consumer of the in-process outbox relay
//! (`mount::collab::outbox`), wrapped in its processed-id log so an event
//! starts its runs once.
//!
//! Workflow files are read from the git repository at the event's commit:
//! `*.yml` and `*.yaml` directly in `.gitvault/workflows/` or
//! `.github/workflows/`, at most [`WorkflowFiles::MAX_FILES`] files of at
//! most [`WorkflowFiles::MAX_BYTES`] each. Nothing a workflow names (no
//! URL, no action repository) is fetched by the server.
//!
//! Pull requests: the run is for the head commit (`refs/pull/<n>/merge`
//! names the ref; no test merge commit is built), with the workflow files
//! of that commit, read from the head repository. A pull request whose
//! head repository is not its base repository is a fork pull request: the
//! engine then sends no secrets, gives a read-only token and holds the run
//! for an approval when its author cannot write to the base repository.
//! `pull_request_target` is not started.
//!
//! Pushes to the default branch also record the repository's workflows, so
//! they are listed (and can be dispatched) before their first run.

use serde_json::{json, Value};

use gitvault_actions_engine::model::{PullRequestFacts, WorkflowRecord};
use gitvault_actions_engine::planner::{EventFacts, Planner};
use gitvault_actions_engine::ports::{ActionsSettings, EngineHost, RepoFacts};
use gitvault_actions_engine::store::{EngineStore, Sequence};
use gitvault_api_pulls::PullQueries;
use gitvault_core::ids::RepoId;
use gitvault_core::outbox::{HandlerError, IssueAction, OutboxHandler, OutboxPayload, OutboxRecord};
use gitvault_core::ports::RefReader;
use gitvault_core::refs::Oid;
use gitvault_git::objects::{Lookup, ObjectReader};
use gitvault_pulls::model::PullRequest;
use gitvault_workflows::TriggerEvent;

use super::host::HostLookups;
use crate::state::Full;

/// Reads workflow files from the repositories.
pub struct WorkflowFiles;

impl WorkflowFiles {
    /// The largest workflow file read, in bytes.
    pub const MAX_BYTES: u64 = 512 * 1024;
    /// The most workflow files read at one commit.
    pub const MAX_FILES: usize = 100;

    /// A ref name or a short branch or tag name, resolved.
    ///
    /// # Parameters:
    /// - `full`: the application.
    /// - `repo`: the repository id.
    /// - `name`: `refs/...`, or a branch, or a tag name (branches first).
    ///
    /// # Returns
    /// The full ref name and its object id, or `None`.
    pub async fn resolve_ref(full: &Full, repo: u64, name: &str) -> Option<(String, String)> {
        let id = RepoId::new(repo)?;
        let candidates = if name.starts_with("refs/") {
            vec![name.to_owned()]
        } else {
            vec![format!("refs/heads/{name}"), format!("refs/tags/{name}")]
        };
        for c in candidates {
            let refs = full.core.git.list_refs(id, &c).await.ok()?;
            if let Some(r) = refs.into_iter().find(|r| r.name.as_str() == c) {
                return Some((c, r.oid.as_str().to_owned()));
            }
        }
        None
    }

    /// A blob's text, when it is small enough and UTF-8.
    async fn text(full: &Full, repo: RepoId, blob: &Oid) -> Option<String> {
        match full.core.git.read_blob(repo, blob, Self::MAX_BYTES).await.ok()? {
            Lookup::Found(b) if b.size <= Self::MAX_BYTES && b.data.len() as u64 == b.size => String::from_utf8(b.data).ok(),
            _ => None,
        }
    }

    /// One workflow file at a commit.
    ///
    /// # Parameters:
    /// - `full`: the application.
    /// - `repo`: the repository id.
    /// - `sha`: the commit.
    /// - `path`: the workflow path (anything else is not read).
    ///
    /// # Returns
    /// The file's text, or `None`.
    pub async fn one(full: &Full, repo: u64, sha: &str, path: &str) -> Option<String> {
        if !Planner::is_workflow_path(path) {
            return None;
        }
        let id = RepoId::new(repo)?;
        let oid = Oid::new(sha)?;
        let blob = full.core.git.blob_at(id, &oid, path).await.ok()??;
        Self::text(full, id, &blob).await
    }

    /// Every workflow file at a commit.
    ///
    /// # Parameters:
    /// - `full`: the application.
    /// - `repo`: the repository id.
    /// - `sha`: the commit.
    ///
    /// # Returns
    /// `(path, text)` pairs, by path; unreadable files are left out.
    pub async fn all(full: &Full, repo: u64, sha: &str) -> Vec<(String, String)> {
        let (Some(id), Some(oid)) = (RepoId::new(repo), Oid::new(sha)) else { return Vec::new() };
        let dirs: Vec<&str> = gitvault_actions_engine::planner::WORKFLOW_DIRS.iter().map(|d| d.trim_end_matches('/')).collect();
        let Ok(mut files) = full.core.git.files_under(id, &oid, &dirs).await else { return Vec::new() };
        files.retain(|(p, _)| Planner::is_workflow_path(p));
        files.sort_by(|a, b| a.0.cmp(&b.0));
        let mut out = Vec::new();
        for (path, blob) in files.into_iter().take(Self::MAX_FILES) {
            if let Some(text) = Self::text(full, id, &blob).await {
                out.push((path, text));
            }
        }
        out
    }
}

/// The outbox consumer that starts runs (see the module docs).
pub struct ActionsTriggers<'a> {
    /// The application the runs start in.
    pub full: &'a Full,
}

impl ActionsTriggers<'_> {
    /// The repository's facts and settings, when Actions run there.
    async fn context(&self, repo: u64) -> Option<(RepoFacts, ActionsSettings)> {
        let facts = HostLookups::facts(self.full, repo)?;
        let settings = EngineHost::settings(self.full, &facts).await;
        settings.enabled.then_some((facts, settings))
    }

    /// Whether the workflow at `path` was disabled through the API.
    async fn disabled(&self, repo: u64, path: &str) -> bool {
        let rows = self.full.repo.actions.engine.store().workflows(repo).await.unwrap_or_default();
        rows.iter()
            .find(|w| w.path == path)
            .and_then(|w| self.full.repo.actions.store.workflow(repo, w.id))
            .is_some_and(|w| w.workflow.disabled())
    }

    /// Plans every workflow file for the event and creates the runs.
    async fn start(&self, repo: &RepoFacts, settings: &ActionsSettings, files: &[(String, String)], facts: &EventFacts) {
        let full = self.full;
        let vars = EngineHost::job_variables(full, repo, None).await.unwrap_or_default();
        let planner = Planner::default();
        for (path, source) in files {
            if self.disabled(repo.id, path).await {
                continue;
            }
            match planner.plan(repo, settings, &vars, path, source, facts) {
                Ok(Some(new)) => {
                    if let Err(e) = full.repo.actions.engine.create_run(full, new).await {
                        eprintln!("gitvault-app: actions: {} {path}: run not created: {}", repo.full_name(), e.public_message());
                    }
                }
                Ok(None) => {}
                Err(e) => eprintln!("gitvault-app: actions: {} {path}: {}", repo.full_name(), e.public_message()),
            }
        }
    }

    /// Records the workflows of a default-branch commit.
    async fn register(&self, repo: u64, files: &[(String, String)]) {
        let store = self.full.repo.actions.engine.store();
        let known = store.workflows(repo).await.unwrap_or_default();
        let now = self.full.now();
        for (path, source) in files {
            if known.iter().any(|w| &w.path == path) {
                continue;
            }
            let name = gitvault_workflows::Workflow::parse(source, &Default::default()).ok().and_then(|w| w.name).unwrap_or_else(|| path.clone());
            let Ok(id) = store.next_id(Sequence::Workflow).await else { return };
            let row = WorkflowRecord { id, repository_id: repo, path: path.clone(), name, created_at: now, updated_at: now };
            let _ = store.upsert_workflow(row).await;
        }
    }

    /// `{id, name, full_name, owner}` of a repository.
    fn repository_json(repo: &RepoFacts) -> Value {
        json!({ "id": repo.id, "name": repo.name, "full_name": repo.full_name(), "owner": { "login": repo.owner_login, "id": repo.owner_id } })
    }

    /// A push of a branch or tag.
    async fn push(&self, repo: u64, actor: Option<u64>, ref_name: &str, before: &Oid, after: &Oid) {
        let full = self.full;
        if after.is_zero() || !(ref_name.starts_with("refs/heads/") || ref_name.starts_with("refs/tags/")) {
            return;
        }
        // A push no user made (a system ref move) starts nothing.
        let Some(actor) = actor else { return };
        let branch = ref_name.strip_prefix("refs/heads/");
        if let Some(b) = branch {
            self.synchronize(repo, actor, b, after).await;
        }
        let Some((facts, settings)) = self.context(repo).await else { return };
        let files = WorkflowFiles::all(full, repo, after.as_str()).await;
        if branch == Some(facts.default_branch.as_str()) {
            self.register(repo, &files).await;
        }
        if files.is_empty() {
            return;
        }
        let message = match RepoId::new(repo) {
            Some(id) => match full.core.git.read_commit(id, after).await {
                Ok(Lookup::Found(c)) => c.message,
                _ => String::new(),
            },
            None => String::new(),
        };
        let title = message.lines().next().unwrap_or_default().to_owned();
        let login = EngineHost::user_login(full, actor).unwrap_or_default();
        let event = EventFacts {
            event: "push".into(),
            trigger: TriggerEvent::Push { ref_name: ref_name.to_owned(), changed_paths: None },
            git_ref: ref_name.to_owned(),
            head_sha: after.as_str().to_owned(),
            head_branch: branch.map(str::to_owned),
            actor_id: actor,
            triggering_actor_id: actor,
            head_repository_id: repo,
            pull_request: None,
            payload: json!({
                "ref": ref_name,
                "before": before.as_str(),
                "after": after.as_str(),
                "repository": Self::repository_json(&facts),
                "pusher": { "name": login },
                "sender": { "login": login, "id": actor },
                "head_commit": { "id": after.as_str(), "message": message },
            }),
            inputs: serde_json::Map::new(),
            workflow_sha: after.as_str().to_owned(),
            title,
        };
        self.start(&facts, &settings, &files, &event).await;
    }

    /// Open pull requests whose head branch moved (`synchronize`), in the
    /// repository itself and in its parent.
    async fn synchronize(&self, repo: u64, actor: u64, branch: &str, after: &Oid) {
        let full = self.full;
        let Some(id) = RepoId::new(repo) else { return };
        let mut bases = vec![id];
        if let Some(parent) = super::super::repo_row(full, id).and_then(|r| r.parent_id) {
            bases.push(parent);
        }
        for base in bases {
            let pulls = full.collab.pulls.list(base).await.unwrap_or_default();
            for pr in pulls.iter().filter(|p| p.is_open() && p.head.repo == Some(id) && p.head.ref_short() == branch) {
                self.pull_request(pr, "synchronize", after.as_str(), actor).await;
            }
        }
    }

    /// A pull request event.
    async fn pull_request(&self, pr: &PullRequest, action: &str, head_sha: &str, actor: u64) {
        let full = self.full;
        let base = pr.repo.get();
        let Some((facts, settings)) = self.context(base).await else { return };
        let head_repo = pr.head.repo.map_or(base, RepoId::get);
        let from_fork = head_repo != base;
        if from_fork && !settings.fork_runs {
            return;
        }
        let files = WorkflowFiles::all(full, head_repo, head_sha).await;
        if files.is_empty() {
            return;
        }
        let (head_ref, base_ref) = (pr.head.ref_short().to_owned(), pr.base.ref_short().to_owned());
        let number = pr.number.0;
        let login = EngineHost::user_login(full, actor).unwrap_or_default();
        let head_json = HostLookups::facts(full, head_repo).map_or(Value::Null, |f| Self::repository_json(&f));
        let event = EventFacts {
            event: "pull_request".into(),
            trigger: TriggerEvent::PullRequest { target: false, action: action.to_owned(), base_ref: base_ref.clone(), changed_paths: None },
            git_ref: format!("refs/pull/{number}/merge"),
            head_sha: head_sha.to_owned(),
            head_branch: Some(head_ref.clone()),
            actor_id: actor,
            triggering_actor_id: actor,
            head_repository_id: head_repo,
            pull_request: Some(PullRequestFacts {
                number,
                head_ref: head_ref.clone(),
                base_ref: base_ref.clone(),
                head_sha: head_sha.to_owned(),
                from_fork,
            }),
            payload: json!({
                "action": action,
                "number": number,
                "pull_request": {
                    "number": number,
                    "title": pr.title,
                    "head": { "ref": head_ref, "sha": head_sha, "repo": head_json },
                    "base": { "ref": base_ref, "sha": pr.base.sha.as_str(), "repo": Self::repository_json(&facts) },
                },
                "repository": Self::repository_json(&facts),
                "sender": { "login": login, "id": actor },
            }),
            inputs: serde_json::Map::new(),
            workflow_sha: head_sha.to_owned(),
            title: pr.title.clone(),
        };
        self.start(&facts, &settings, &files, &event).await;
    }

    /// A pull request opened or reopened.
    async fn pull_request_event(&self, repo: RepoId, issue_id: u64, action: IssueAction, actor: Option<u64>) {
        let action = match action {
            IssueAction::Opened => "opened",
            IssueAction::Reopened => "reopened",
            _ => return,
        };
        let pulls = self.full.collab.pulls.list(repo).await.unwrap_or_default();
        let Some(pr) = pulls.iter().find(|p| p.issue_id.0 == issue_id && p.is_open()) else { return };
        let actor = actor.unwrap_or(pr.author.0);
        self.pull_request(pr, action, pr.head.sha.as_str(), actor).await;
    }
}

impl OutboxHandler for ActionsTriggers<'_> {
    fn name(&self) -> &'static str {
        "actions"
    }

    /// Never asks for a retry: a failure to start a run is logged, and the
    /// event is not offered again (a retry could start runs twice).
    async fn handle<'a>(&'a self, record: &'a OutboxRecord) -> Result<(), HandlerError> {
        let env = &record.envelope;
        match &env.payload {
            OutboxPayload::RefUpdated { ref_name, before, after, .. } => {
                self.push(env.repo.get(), env.actor, ref_name.as_str(), before, after).await;
            }
            OutboxPayload::IssueEvent { issue_id, pull_request: true, action, .. } => {
                self.pull_request_event(env.repo, *issue_id, *action, env.actor).await;
            }
            _ => {}
        }
        Ok(())
    }
}
