//! Index documents for repositories, issues, pull requests and users.
//!
//! Field names, presence rules and derived values follow the legacy
//! Elastomer adapters:
//! - repositories: lib/elastomer/adapters/repository.rb:37-99 (mapping lib/elastomer/indexes/repos.rb:31-104)
//! - issues: lib/elastomer/adapters/issue.rb:56-230
//! - pull requests: lib/elastomer/adapters/pull_request.rb:72-270
//! - users: lib/elastomer/adapters/user.rb:31-99
//!
//! Inputs are plain structs; callers resolve associations (labels, topics,
//! languages) and sanitize bodies (`Search.clean_and_sanitize`) first.
//! Timestamps are RFC 3339 strings in UTC.

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};

/// The index a document belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Index {
    Repos,
    /// Issues and pull requests (`_type` tells them apart).
    Issues,
    Users,
}

/// A document: `_id`, `_type` and fields.
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    pub index: Index,
    pub id: String,
    pub doc_type: &'static str,
    pub routing: Option<i64>,
    pub fields: Map<String, Value>,
}

impl Document {
    pub fn get(&self, field: &str) -> Option<&Value> {
        match field {
            "_id" => None,
            _ => {
                // Dotted paths (`comments.author_id`, `reactions.+1`).
                let mut parts = field.splitn(2, '.');
                let head = parts.next()?;
                let v = self.fields.get(head)?;
                match parts.next() {
                    None => Some(v),
                    Some(rest) => match v {
                        Value::Object(m) => m.get(rest),
                        _ => None,
                    },
                }
            }
        }
    }

    /// All values at a path, flattening arrays of objects
    /// (`comments.author_id`).
    pub fn values(&self, field: &str) -> Vec<Value> {
        if field == "_type" {
            return vec![Value::String(self.doc_type.to_string())];
        }
        if field == "_id" {
            return vec![Value::String(self.id.clone())];
        }
        let mut parts = field.splitn(2, '.');
        let head = parts.next().unwrap_or_default();
        let Some(v) = self.fields.get(head) else { return vec![] };
        let flat = |v: &Value| -> Vec<Value> {
            match v {
                Value::Array(a) => a.clone(),
                Value::Null => vec![],
                o => vec![o.clone()],
            }
        };
        match parts.next() {
            None => flat(v),
            Some(rest) => match v {
                Value::Object(m) => m.get(rest).map(flat).unwrap_or_default(),
                Value::Array(items) => items
                    .iter()
                    .filter_map(|i| i.as_object().and_then(|m| m.get(rest)))
                    .flat_map(flat)
                    .collect(),
                _ => vec![],
            },
        }
    }
}

/// Primary language from Linguist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Language {
    pub name: String,
    pub linguist_id: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RepositoryInput {
    pub id: i64,
    pub name: String,
    pub name_with_owner: String,
    pub description: Option<String>,
    /// README as plain text (legacy renders markup and takes `text.squish`).
    pub readme: Option<String>,
    pub network_id: i64,
    pub license_id: Option<i64>,
    pub disk_usage: i64,
    pub public_fork_count: i64,
    pub fork: bool,
    pub stargazer_count: i64,
    pub owner_id: i64,
    pub pushed_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub public: bool,
    pub internal_visibility_business_id: Option<i64>,
    /// `public`, `private` or `internal`.
    pub visibility: String,
    pub mirror: bool,
    pub template: bool,
    pub sponsorable: bool,
    pub has_funding_file: bool,
    pub archived: bool,
    pub topics: Vec<String>,
    pub help_wanted_issues_count: i64,
    pub good_first_issue_issues_count: i64,
    pub language: Option<Language>,
    /// Custom property values for organization-owned repositories
    /// (`None` for user-owned).
    pub custom_properties: Option<Vec<(String, Vec<String>)>>,
    /// Legacy `repo_is_searchable?`.
    pub searchable: bool,
}

/// Legacy readme size cap (repository.rb:114): 512 KB.
pub const README_MAX_CHARS: usize = 512 * 1024;

/// Legacy repository `rank` (repository.rb:88-92).
pub fn repository_rank(forks: i64, followers: i64, fork: bool) -> f64 {
    let mut rank = 1.0;
    if forks > 0 {
        rank += (forks as f64).ln();
    }
    if followers > 0 {
        rank += (followers as f64).log10();
    }
    if fork {
        rank *= 0.8;
    }
    rank
}

fn obj(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

/// Legacy `Elastomer::Adapters::Repository#to_hash`. `None` when the
/// repository is not searchable.
pub fn repository_document(r: &RepositoryInput) -> Option<Document> {
    if !r.searchable {
        return None;
    }
    let readme = r.readme.as_ref().filter(|s| !s.is_empty() && s.chars().count() <= README_MAX_CHARS);
    let mut f = obj(json!({
        "name": r.name,
        "name_sort": r.name.to_lowercase(),
        "name_with_owner": r.name_with_owner,
        "description": r.description,
        "readme": readme,
        "repo_id": r.id,
        "network_id": r.network_id,
        "license_id": r.license_id,
        "size": r.disk_usage,
        "forks": r.public_fork_count,
        "fork": r.fork,
        "followers": r.stargazer_count,
        "owner_id": r.owner_id,
        "pushed_at": r.pushed_at.clone().unwrap_or_else(|| r.created_at.clone()),
        "created_at": r.created_at,
        "updated_at": r.updated_at,
        "public": r.public,
        "business_id": r.internal_visibility_business_id,
        "visibility": r.visibility,
        "mirror": r.mirror,
        "template": r.template,
        "sponsorable": r.sponsorable,
        "has_funding_file": r.has_funding_file,
        "archived": r.archived,
        "num_topics": r.topics.len(),
        "applied_topics": r.topics,
        "ranked_hashtags": r.topics.iter().map(|t| json!({"applied": t, "rank": 0.5})).collect::<Vec<_>>(),
        "help_wanted_issues_count": r.help_wanted_issues_count,
        "good_first_issue_issues_count": r.good_first_issue_issues_count,
    }));
    if let Some(l) = &r.language {
        f.insert("language".into(), json!(l.name));
        f.insert("language_id".into(), json!(l.linguist_id));
    }
    f.insert("rank".into(), json!(repository_rank(r.public_fork_count, r.stargazer_count, r.fork)));
    if let Some(props) = &r.custom_properties {
        let vals: Vec<String> = props
            .iter()
            .flat_map(|(name, vs)| vs.iter().map(move |v| format!("{name}:{}", v.to_lowercase())))
            .collect();
        f.insert("custom_property_values".into(), json!(vals));
    }
    Some(Document { index: Index::Repos, id: r.id.to_string(), doc_type: "repository", routing: None, fields: f })
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CommentInput {
    pub id: i64,
    /// `issue`, `review` or `review_body`.
    pub comment_type: String,
    pub body: String,
    pub author_id: i64,
    pub created_at: String,
    pub updated_at: String,
    pub reactions: BTreeMap<String, i64>,
    /// Pull request review comments only: outdated (`!live?`).
    pub dead: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MilestoneInput {
    pub number: i64,
    pub title: String,
    pub priority: Option<i64>,
}

/// The repository facts every issue and pull request document copies.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RepoFacts {
    pub id: i64,
    pub network_id: i64,
    pub public: bool,
    pub internal_visibility_business_id: Option<i64>,
    pub archived: bool,
    pub has_issues: bool,
    pub language: Option<Language>,
}

/// A referenced issue for parent / sub-issue / dependency fields: its
/// `name_with_display_owner_reference` (`owner/repo#12`) and state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IssueRef {
    pub reference: String,
    pub open: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct IssueInput {
    pub id: i64,
    pub title: String,
    /// Sanitized body.
    pub body: String,
    pub author_id: i64,
    pub repo: RepoFacts,
    pub spammy: bool,
    /// Set when this issue row backs a pull request (not indexed as issue).
    pub pull_request_id: Option<i64>,
    pub state: String,
    pub number: i64,
    pub labels: Vec<String>,
    pub issue_type_name: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub closed_at: Option<String>,
    pub locked_at: Option<String>,
    pub locked: bool,
    pub assignee_ids: Vec<i64>,
    pub project_ids: Vec<i64>,
    pub memex_project_ids: Vec<i64>,
    pub mentioned_user_ids: Vec<i64>,
    pub mentioned_team_ids: Vec<i64>,
    pub has_closing_reference: bool,
    pub reactions: BTreeMap<String, i64>,
    pub pending_suggestions_count: i64,
    pub milestone: Option<MilestoneInput>,
    /// Non-spammy comments, oldest first.
    pub comments: Vec<CommentInput>,
    pub state_reason: Option<String>,
    pub parent: Option<IssueRef>,
    pub sub_issues: Vec<IssueRef>,
    pub blocking: Vec<IssueRef>,
    pub blocked_by: Vec<IssueRef>,
    pub relates_to: Vec<IssueRef>,
}

/// Legacy `DEFAULT_MAX_BYTESIZE` (issue.rb:12): 10 MB of body and comments.
pub const DEFAULT_MAX_BYTESIZE: usize = 10 * 1024 * 1024;
/// Legacy `Issue::COMMENT_LIMIT` (packages/issues/app/models/issue.rb:482).
pub const COMMENT_LIMIT: usize = 2500;

/// Legacy `String#truncate(max, separator: " ", omission: "")` on bytes.
fn truncate_bytes(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    let cut = &s[..end];
    match cut.rfind(' ') {
        Some(i) => cut[..i].to_string(),
        None => cut.to_string(),
    }
}

fn comment_hash(c: &CommentInput) -> Value {
    let mut m = obj(json!({
        "comment_id": c.id,
        "comment_type": c.comment_type,
        "body": c.body,
        "author_id": c.author_id,
        "created_at": c.created_at,
        "updated_at": c.updated_at,
        "reactions": c.reactions,
    }));
    if let Some(d) = c.dead {
        m.insert("dead".into(), json!(d));
    }
    Value::Object(m)
}

/// Comments until the running byte estimate passes the cap
/// (issue.rb:184-205).
fn comments_within(comments: &[CommentInput], mut estimate: usize, max: usize) -> Vec<Value> {
    let mut out = vec![];
    for c in comments.iter().take(COMMENT_LIMIT) {
        estimate += c.body.len();
        if estimate > max {
            break;
        }
        out.push(comment_hash(c));
    }
    out
}

fn put_nonempty_ids(f: &mut Map<String, Value>, key: &str, ids: &[i64]) {
    if !ids.is_empty() {
        f.insert(key.into(), json!(ids));
    }
}

fn put_language_and_milestone(f: &mut Map<String, Value>, repo: &RepoFacts, milestone: &Option<MilestoneInput>) {
    if let Some(l) = &repo.language {
        f.insert("language".into(), json!(l.name));
        f.insert("language_id".into(), json!(l.linguist_id));
    }
    if let Some(m) = milestone {
        f.insert("milestone_num".into(), json!(m.number));
        f.insert("milestone_title".into(), json!(m.title.to_lowercase()));
        if let Some(p) = m.priority {
            f.insert("milestone_prio".into(), json!(p));
        }
    }
}

/// Legacy `Elastomer::Adapters::Issue#to_hash`. `None` when issues are
/// disabled, the issue is spammy, or it backs a pull request.
pub fn issue_document(i: &IssueInput) -> Option<Document> {
    if !i.repo.has_issues || i.spammy || i.pull_request_id.is_some() {
        return None;
    }
    let body = truncate_bytes(&i.body, DEFAULT_MAX_BYTESIZE);
    let num_reactions: i64 = i.reactions.values().sum();
    let mut f = obj(json!({
        "title": i.title,
        "body": body,
        "issue_id": i.id,
        "author_id": i.author_id,
        "repo_id": i.repo.id,
        "network_id": i.repo.network_id,
        "public": i.repo.public,
        "business_id": i.repo.internal_visibility_business_id,
        "archived": i.repo.archived,
        "state": i.state,
        "number": i.number,
        "language": null,
        "language_id": null,
        "created_at": i.created_at,
        "updated_at": i.updated_at,
        "closed_at": i.closed_at,
        "locked_at": i.locked_at,
        "locked": i.locked,
        "assignee_id": i.assignee_ids,
        "has_closing_reference": i.has_closing_reference,
        "reactions": i.reactions,
        "num_reactions": num_reactions,
        "pending_suggestions_count": i.pending_suggestions_count,
    }));
    if !i.labels.is_empty() {
        f.insert("labels".into(), json!(i.labels.iter().map(|l| l.to_lowercase()).collect::<Vec<_>>()));
    }
    if let Some(t) = i.issue_type_name.as_ref().filter(|t| !t.is_empty()) {
        f.insert("issue_type_name".into(), json!(t.to_lowercase()));
    }
    put_nonempty_ids(&mut f, "project_ids", &i.project_ids);
    put_nonempty_ids(&mut f, "memex_project_ids", &i.memex_project_ids);
    put_nonempty_ids(&mut f, "mentioned_user_ids", &i.mentioned_user_ids);
    put_nonempty_ids(&mut f, "mentioned_team_ids", &i.mentioned_team_ids);
    put_language_and_milestone(&mut f, &i.repo, &i.milestone);
    let comments = comments_within(&i.comments, body.len(), DEFAULT_MAX_BYTESIZE);
    let num_comments = i.comments.len() as i64;
    f.insert("comments".into(), json!(comments));
    f.insert("num_comments".into(), json!(num_comments));
    f.insert("num_interactions".into(), json!(num_comments + num_reactions));
    f.insert("state_reason".into(), json!(i.state_reason));
    if let Some(p) = &i.parent {
        f.insert("parent_issue".into(), json!(p.reference));
    }
    if !i.sub_issues.is_empty() {
        f.insert("sub_issue".into(), json!(i.sub_issues.iter().map(|s| &s.reference).collect::<Vec<_>>()));
    }
    if !i.blocking.is_empty() {
        f.insert("blocking".into(), json!(i.blocking.iter().map(|s| &s.reference).collect::<Vec<_>>()));
        f.insert("open_blocking_count".into(), json!(i.blocking.iter().filter(|s| s.open).count()));
    }
    if !i.blocked_by.is_empty() {
        f.insert("blocked_by".into(), json!(i.blocked_by.iter().map(|s| &s.reference).collect::<Vec<_>>()));
        f.insert("open_blocked_by_count".into(), json!(i.blocked_by.iter().filter(|s| s.open).count()));
    }
    if !i.relates_to.is_empty() {
        let mut refs: Vec<&String> = vec![];
        for r in &i.relates_to {
            if !refs.contains(&&r.reference) {
                refs.push(&r.reference);
            }
        }
        f.insert("relates_to".into(), json!(refs));
    }
    Some(Document { index: Index::Issues, id: i.id.to_string(), doc_type: "issue", routing: Some(i.repo.id), fields: f })
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PullRequestInput {
    pub id: i64,
    pub issue_id: i64,
    pub title: String,
    pub body: String,
    pub author_id: i64,
    pub repo: RepoFacts,
    /// Legacy `is_searchable?`.
    pub searchable: bool,
    pub archived: bool,
    pub state: String,
    pub number: i64,
    pub labels: Vec<String>,
    pub head_ref: String,
    pub base_ref: String,
    pub created_at: String,
    pub updated_at: String,
    pub closed_at: Option<String>,
    pub locked: bool,
    pub assignee_ids: Vec<i64>,
    pub project_ids: Vec<i64>,
    pub memex_project_ids: Vec<i64>,
    pub merged_at: Option<String>,
    pub merge_commit_sha: Option<String>,
    /// Combined commit status state.
    pub status: Option<String>,
    pub draft: bool,
    pub reviewable_state: String,
    pub review_status: Vec<String>,
    pub mentioned_user_ids: Vec<i64>,
    pub mentioned_team_ids: Vec<i64>,
    pub has_closing_reference: bool,
    pub reactions: BTreeMap<String, i64>,
    pub requested_reviewer_ids: Vec<i64>,
    pub requested_reviewer_team_ids: Vec<i64>,
    pub reviewer_team_ids: Vec<i64>,
    pub reviewer_ids: Vec<i64>,
    pub queued: bool,
    pub stack_id: Option<i64>,
    pub milestone: Option<MilestoneInput>,
    /// Issue comments then review comments and review bodies.
    pub comments: Vec<CommentInput>,
    /// Legacy `total_comments`.
    pub total_comments: i64,
    /// Linked commit oids (up to 1000); `None` when git was unavailable.
    pub commits: Option<Vec<String>>,
}

/// Legacy `Elastomer::Adapters::PullRequest#to_hash`.
pub fn pull_request_document(p: &PullRequestInput) -> Option<Document> {
    if !p.searchable {
        return None;
    }
    let merged = p.merged_at.is_some();
    let num_reactions: i64 = p.reactions.values().sum();
    let mut f = obj(json!({
        "commits": p.commits,
        "title": p.title,
        "body": p.body,
        "issue_id": p.issue_id,
        "author_id": p.author_id,
        "repo_id": p.repo.id,
        "network_id": p.repo.network_id,
        "public": p.repo.public,
        "archived": p.repo.archived,
        "pr_archived": p.archived,
        "state": p.state,
        "number": p.number,
        "head_ref": p.head_ref.to_lowercase(),
        "base_ref": p.base_ref.to_lowercase(),
        "created_at": p.created_at,
        "updated_at": p.updated_at,
        "closed_at": p.closed_at,
        "locked": p.locked,
        "assignee_id": p.assignee_ids,
        "merged": merged,
        "merged_at": p.merged_at,
        "merge_commit": if merged { json!(p.merge_commit_sha) } else { Value::Null },
        "status": p.status,
        "draft": p.draft,
        "reviewable_state": p.reviewable_state,
        "review_status": p.review_status,
        "has_closing_reference": p.has_closing_reference,
        "reactions": p.reactions,
        "requested_reviewer_ids": p.requested_reviewer_ids,
        "requested_reviewer_team_ids": p.requested_reviewer_team_ids,
        "reviewer_team_ids": p.reviewer_team_ids,
        "reviewer_ids": p.reviewer_ids,
        "queued": p.queued,
        "stacked": p.stack_id.is_some(),
        "num_reactions": num_reactions,
    }));
    if let Some(s) = p.stack_id {
        f.insert("stack_id".into(), json!(s));
    }
    if !p.labels.is_empty() {
        f.insert("labels".into(), json!(p.labels.iter().map(|l| l.to_lowercase()).collect::<Vec<_>>()));
    }
    put_nonempty_ids(&mut f, "project_ids", &p.project_ids);
    put_nonempty_ids(&mut f, "memex_project_ids", &p.memex_project_ids);
    put_nonempty_ids(&mut f, "mentioned_user_ids", &p.mentioned_user_ids);
    put_nonempty_ids(&mut f, "mentioned_team_ids", &p.mentioned_team_ids);
    put_language_and_milestone(&mut f, &p.repo, &p.milestone);
    let estimate = Value::Object(f.clone()).to_string().len();
    f.insert("comments".into(), json!(comments_within(&p.comments, estimate, DEFAULT_MAX_BYTESIZE)));
    f.insert("num_comments".into(), json!(p.total_comments));
    f.insert("num_interactions".into(), json!(p.total_comments + num_reactions));
    Some(Document {
        index: Index::Issues,
        id: p.id.to_string(),
        doc_type: "pull_request",
        routing: Some(p.repo.id),
        fields: f,
    })
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct UserInput {
    pub id: i64,
    pub login: String,
    pub profile_email: Option<String>,
    /// Registered emails; profile, gravatar and billing emails are added.
    pub emails: Vec<String>,
    pub gravatar_email: Option<String>,
    pub organization_billing_email: Option<String>,
    pub followers: i64,
    pub public_repositories: i64,
    pub display_name: Option<String>,
    pub location: Option<String>,
    pub organization: bool,
    pub created_at: String,
    pub updated_at: String,
    pub profile_bio: Option<String>,
    pub suspended_at: Option<String>,
    pub sponsorable: bool,
    /// Users only.
    pub organization_ids: Vec<i64>,
    pub public_organization_ids: Vec<i64>,
    /// Enterprise managed business, if any.
    pub business_id: Option<i64>,
    pub language: Option<Language>,
    /// Legacy `searchable?`.
    pub searchable: bool,
}

/// Legacy user `rank` (user.rb:68-72).
pub fn user_rank(repos: i64, followers: i64) -> f64 {
    let mut rank = 1.0;
    if repos > 0 {
        rank += (repos as f64).log10();
    }
    if followers > 0 {
        rank += 2.0 * (followers as f64).log10();
    }
    rank
}

/// Legacy `Elastomer::Adapters::User#to_hash`.
pub fn user_document(u: &UserInput) -> Option<Document> {
    if !u.searchable {
        return None;
    }
    let mut all_emails: Vec<String> = vec![];
    for e in u
        .emails
        .iter()
        .chain(u.profile_email.iter())
        .chain(u.gravatar_email.iter())
        .chain(u.organization_billing_email.iter())
    {
        if !all_emails.contains(e) {
            all_emails.push(e.clone());
        }
    }
    let mut f = obj(json!({
        "login": u.login,
        "email": u.profile_email,
        "all_emails": all_emails,
        "user_id": u.id,
        "followers": u.followers,
        "repos": u.public_repositories,
        "name": u.display_name,
        "location": u.location,
        "organization": u.organization,
        "created_at": u.created_at,
        "updated_at": u.updated_at,
        "profile_bio": u.profile_bio,
        "suspended_at": u.suspended_at,
        "sponsorable": u.sponsorable,
    }));
    if !u.organization {
        f.insert("all_org_ids".into(), json!(u.organization_ids));
        f.insert("public_org_ids".into(), json!(u.public_organization_ids));
    }
    if let Some(b) = u.business_id {
        f.insert("business_id".into(), json!(b));
    }
    if let Some(l) = &u.language {
        f.insert("language".into(), json!(l.name));
        f.insert("language_id".into(), json!(l.linguist_id));
    }
    f.insert("rank".into(), json!(user_rank(u.public_repositories, u.followers)));
    Some(Document { index: Index::Users, id: u.id.to_string(), doc_type: "user", routing: None, fields: f })
}
