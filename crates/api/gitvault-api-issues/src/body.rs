//! Response bodies (`app/api/serializer/issues_dependency.rb`) and list
//! pagination.

use std::collections::HashMap;

use axum::http::{header, StatusCode};
use axum::response::Response;
use serde::Serialize;
use serde_json::Value;

use gitvault_api::encode::legacy_encode;
use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::response::json_response;
use gitvault_api::shared::node_id::repo_scoped_node_id;
use gitvault_api::shared::request;
use gitvault_authz::RepoRole;
use gitvault_core::auth::{Action, Principal};
use gitvault_core::ids::RepoId;
use gitvault_core::ports::{RepoDirectory, RepoInfo};
use gitvault_issues::ids::{IssueId, LabelId, MilestoneId};
use gitvault_issues::milestone::DueOn;
use gitvault_issues::{Issue, IssueKind, IssueState, IssueStore, Label, Milestone, SubIssueGraph};

use crate::error::{internal, Result};
use crate::IssuesBackend;

pub fn repo_path(repo: &RepoInfo) -> String {
    format!("{}/{}", repo.owner_login, repo.name)
}

// ------------------------------------------------------------- labels

/// `label_hash` (issues_dependency.rb:871-889) and `graphql_label_hash`
/// (:914-939): the same fields in the same order.
#[derive(Serialize)]
pub struct LabelBody {
    id: u64,
    node_id: String,
    url: String,
    name: String,
    color: String,
    default: bool,
    description: Option<String>,
}

pub fn label_body(api: &str, repo: &RepoInfo, l: &Label) -> LabelBody {
    LabelBody {
        id: l.id.0,
        // `[0, repo_id, label_id]` as "LA" (app/platform/objects/label.rb:24).
        node_id: repo_scoped_node_id("LA", repo.id, l.id.0),
        url: format!("{api}/repos/{}/labels/{}", repo_path(repo), legacy_encode(&l.name)),
        name: l.name.clone(),
        color: l.color.clone(),
        default: l.is_default(),
        description: l.description.clone(),
    }
}

// ------------------------------------------------------------- milestones

/// `milestone_hash` (issues_dependency.rb:621-647).
#[derive(Serialize)]
pub struct MilestoneBody {
    url: String,
    html_url: String,
    labels_url: String,
    id: u64,
    node_id: String,
    number: u64,
    title: String,
    description: Option<String>,
    creator: Value,
    open_issues: u64,
    closed_issues: u64,
    state: &'static str,
    created_at: Option<String>,
    updated_at: Option<String>,
    due_on: Option<String>,
    closed_at: Option<String>,
}

/// `time(due_on)`: midnight UTC of the stored date (milestone.rb:250-256).
pub fn due_on_time(d: DueOn) -> String {
    format!("{:04}-{:02}-{:02}T00:00:00Z", d.year, d.month, d.day)
}

pub fn milestone_body<B: IssuesBackend>(b: &B, repo: &RepoInfo, m: &Milestone) -> MilestoneBody {
    let api = &b.config().api_base;
    let path = repo_path(repo);
    let api_path = format!("{api}/repos/{path}/milestones/{}", m.number);
    MilestoneBody {
        labels_url: format!("{api_path}/labels"),
        url: api_path,
        html_url: format!("{}/{path}/milestone/{}", b.web_base(), m.number),
        id: m.id.0,
        // `[0, repo_id, milestone_id]` as "MI" (app/platform/objects/milestone.rb:12).
        node_id: repo_scoped_node_id("MI", repo.id, m.id.0),
        number: m.number,
        title: m.title.clone(),
        description: m.description.clone(),
        creator: b.user_json(m.created_by),
        open_issues: m.open_issues,
        closed_issues: m.closed_issues,
        state: m.state.as_str(),
        // Not stored by the domain model yet (see the crate report).
        created_at: None,
        updated_at: None,
        due_on: m.due_on.map(due_on_time),
        closed_at: None,
    }
}

// ------------------------------------------------------------- issues

#[derive(Serialize)]
struct SubIssuesSummary {
    total: u64,
    completed: u64,
    percent_completed: u64,
}

#[derive(Serialize)]
struct DependenciesSummary {
    blocked_by: u64,
    total_blocked_by: u64,
    blocking: u64,
    total_blocking: u64,
}

#[derive(Serialize)]
struct PullRequestLinks {
    url: String,
    html_url: String,
    diff_url: String,
    patch_url: String,
    merged_at: Option<String>,
}

/// `reactions_rollup` (reactions_dependency.rb:33-45), `Emotion.all` order.
#[derive(Serialize)]
struct Reactions {
    url: String,
    total_count: u64,
    #[serde(rename = "+1")]
    plus_one: u64,
    #[serde(rename = "-1")]
    minus_one: u64,
    laugh: u64,
    hooray: u64,
    confused: u64,
    heart: u64,
    rocket: u64,
    eyes: u64,
}

/// `issue_hash` (issues_dependency.rb:956-1100), default media type.
#[derive(Serialize)]
pub struct IssueBody {
    url: String,
    repository_url: String,
    labels_url: String,
    comments_url: String,
    events_url: String,
    html_url: String,
    id: u64,
    node_id: String,
    number: u64,
    title: String,
    user: Value,
    labels: Vec<LabelBody>,
    state: &'static str,
    locked: bool,
    assignees: Vec<Value>,
    milestone: Option<MilestoneBody>,
    comments: u64,
    created_at: Option<String>,
    updated_at: Option<String>,
    closed_at: Option<String>,
    assignee: Value,
    author_association: &'static str,
    active_lock_reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    draft: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sub_issues_summary: Option<SubIssuesSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent_issue_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    issue_dependencies_summary: Option<DependenciesSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    repository: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pull_request: Option<PullRequestLinks>,
    body: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    closed_by: Option<Value>,
    reactions: Reactions,
    timeline_url: String,
    performed_via_gitvault_app: Value,
    state_reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pinned_comment: Option<Value>,
}

/// Serializer options used by the routes.
#[derive(Clone, Copy, Default)]
pub struct IssueOpts {
    /// `full: true`: adds `closed_by`.
    pub full: bool,
    /// `repositories: true`: adds `repository`.
    pub repositories: bool,
}

/// What rendering issues of one repository needs, loaded once per request.
pub struct Renderer {
    labels: HashMap<LabelId, Label>,
    milestones: HashMap<MilestoneId, Milestone>,
    graph: SubIssueGraph,
    principal: Principal,
}

impl Renderer {
    pub async fn load<B: IssuesBackend>(b: &B, repo: &RepoInfo, principal: &Principal) -> Result<Self> {
        let store = b.issues();
        let labels = store.list_labels(repo.id).await.map_err(internal)?.into_iter().map(|l| (l.id, l)).collect();
        let milestones =
            store.list_milestones(repo.id).await.map_err(internal)?.into_iter().map(|m| (m.id, m)).collect();
        let graph = store.sub_issue_graph().await.map_err(internal)?;
        Ok(Self { labels, milestones, graph, principal: principal.clone() })
    }

    /// Labels of an issue in its stored order.
    pub fn issue_labels(&self, issue: &Issue) -> Vec<Label> {
        issue.labels.iter().filter_map(|id| self.labels.get(id).cloned()).collect()
    }

    pub async fn issue<B: IssuesBackend>(&self, b: &B, repo: &RepoInfo, issue: &Issue, opts: IssueOpts) -> Result<IssueBody> {
        let api = &b.config().api_base;
        let path = repo_path(repo);
        let issue_path = format!("{api}/repos/{path}/issues/{}", issue.number.0);
        let html_url = format!("{}/{path}/issues/{}", b.web_base(), issue.number.0);
        let is_pr = issue.is_pull_request();

        let (sub_issues_summary, parent_issue_url, issue_dependencies_summary) = if is_pr {
            (None, None, None)
        } else {
            let children = self.graph.children(issue.id);
            let mut completed = 0;
            for c in &children {
                if let Some(ci) = b.issues().issue_by_id(*c).await.map_err(internal)? {
                    if ci.state == IssueState::Closed {
                        completed += 1;
                    }
                }
            }
            let total = children.len() as u64;
            let summary = SubIssuesSummary {
                total,
                completed,
                percent_completed: (completed * 100).checked_div(total).unwrap_or(0),
            };
            let parent_url = self.parent_url(b, issue.id).await?;
            // Issue dependencies are not modelled: always empty.
            let deps = DependenciesSummary { blocked_by: 0, total_blocked_by: 0, blocking: 0, total_blocking: 0 };
            (Some(summary), parent_url, Some(deps))
        };

        let pull_request = match issue.kind {
            IssueKind::PullRequest(_) => {
                let pr_url = format!("{}/{path}/pull/{}", b.web_base(), issue.number.0);
                Some(PullRequestLinks {
                    url: format!("{api}/repos/{path}/pulls/{}", issue.number.0),
                    diff_url: format!("{pr_url}.diff"),
                    patch_url: format!("{pr_url}.patch"),
                    html_url: pr_url,
                    merged_at: None,
                })
            }
            IssueKind::Issue => None,
        };

        let author_role = b.repo_role(&Principal::actor(issue.author.0), repo.id);
        Ok(IssueBody {
            url: issue_path.clone(),
            repository_url: format!("{api}/repos/{path}"),
            labels_url: format!("{issue_path}/labels{{/name}}"),
            comments_url: format!("{issue_path}/comments"),
            events_url: format!("{issue_path}/events"),
            html_url,
            id: issue.id.0,
            // `[0, repo_id, issue_id]` as "I" (app/platform/objects/issue.rb:25).
            node_id: repo_scoped_node_id("I", repo.id, issue.id.0),
            number: issue.number.0,
            title: issue.title.clone(),
            user: b.user_json(issue.author),
            labels: self.issue_labels(issue).iter().map(|l| label_body(api, repo, l)).collect(),
            state: issue.state.as_str(),
            locked: issue.locked,
            assignees: issue.assignees.iter().map(|u| b.user_json(*u)).collect(),
            milestone: issue.milestone.and_then(|m| self.milestones.get(&m)).map(|m| milestone_body(b, repo, m)),
            comments: 0,
            created_at: None,
            updated_at: None,
            closed_at: None,
            assignee: issue.assignees.first().map_or(Value::Null, |u| b.user_json(*u)),
            author_association: match author_role {
                Some(r) if r >= RepoRole::Write => "COLLABORATOR",
                _ => "NONE",
            },
            // `active_lock_reason.downcase.dasherize`: "too heated" stays as is.
            active_lock_reason: issue.lock_reason.map(|r| r.as_str()),
            draft: if is_pr { Some(false) } else { None },
            sub_issues_summary,
            parent_issue_url,
            issue_dependencies_summary,
            repository: opts.repositories.then(|| b.repository_json(repo)),
            pull_request,
            body: issue.body.clone(),
            closed_by: opts.full.then(|| issue.closed_by.map_or(Value::Null, |u| b.user_json(u))),
            reactions: Reactions {
                url: format!("{issue_path}/reactions"),
                total_count: 0,
                plus_one: 0,
                minus_one: 0,
                laugh: 0,
                hooray: 0,
                confused: 0,
                heart: 0,
                rocket: 0,
                eyes: 0,
            },
            timeline_url: format!("{issue_path}/timeline"),
            performed_via_gitvault_app: Value::Null,
            state_reason: issue.effective_state_reason().map(|r| r.as_str()),
            pinned_comment: if is_pr { None } else { Some(Value::Null) },
        })
    }

    /// `parent_issue_url` when the parent's repository is readable by the viewer.
    async fn parent_url<B: IssuesBackend>(&self, b: &B, child: IssueId) -> Result<Option<String>> {
        let Some(pid) = self.graph.parent(child) else { return Ok(None) };
        let Some(parent) = b.issues().issue_by_id(pid).await.map_err(internal)? else { return Ok(None) };
        let Some(prepo) = visible_repo(b, &self.principal, parent.repo).await else { return Ok(None) };
        Ok(Some(format!("{}/repos/{}/issues/{}", b.config().api_base, repo_path(&prepo), parent.number.0)))
    }
}

/// The repository, if the principal can read it.
pub async fn visible_repo<B: IssuesBackend>(b: &B, p: &Principal, id: RepoId) -> Option<RepoInfo> {
    let repo = b.directory().get(id).await?;
    request::allowed(b, p, Action::ReadRefs, repo.id).then_some(repo)
}

// ------------------------------------------------------------- responses

pub fn ok<T: Serialize>(status: StatusCode, body: &T) -> Response {
    json_response(status, body)
}

pub fn empty(status: StatusCode) -> Response {
    let mut res = Response::new(axum::body::Body::empty());
    *res.status_mut() = status;
    res
}

/// `paginate_rel` over an in-memory list plus `set_pagination_headers`.
pub struct Page {
    pub pager: Paginator,
}

impl Page {
    pub fn new(query: &HashMap<String, String>, total: usize) -> Self {
        let mut pager = Paginator::new(query.get("page").map(String::as_str), query.get("per_page").map(String::as_str));
        pager.collection_size = Some(total as u64);
        Self { pager }
    }

    pub fn slice<'a, T>(&self, items: &'a [T]) -> &'a [T] {
        let start = (self.pager.offset() as usize).min(items.len());
        let end = start.saturating_add(self.pager.per_page as usize).min(items.len());
        &items[start..end]
    }

    /// Adds the `Link` header for `url` (no query) and the raw request query.
    pub fn respond<T: Serialize>(&self, body: &T, url: String, raw_query: Option<&str>) -> Response {
        let mut res = json_response(StatusCode::OK, body);
        let mut links = LinkCollection::new(url, raw_query);
        self.pager.add_links(&mut links, false);
        if let Some(v) = links.to_header() {
            res.headers_mut().insert(header::LINK, v);
        }
        res
    }
}
