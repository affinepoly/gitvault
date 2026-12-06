//! Response bodies (app/api/serializer/discussions_dependency.rb). Structs
//! serialize in the legacy key order.

use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use serde_json::Value;

use gitvault_api::shared::node_id::{node_id, repo_scoped_node_id};
use gitvault_api::shared::time::xmlschema;
use gitvault_discussions::{Category, Comment, Discussion};
use gitvault_timeline::reaction::Rollup;

use crate::{DiscussionRepo, DiscussionsBackend, DiscussionsConfig, ReactionTarget, UserView};

/// `reactions_rollup`, keys in legacy order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reactions(pub Rollup);

impl Serialize for Reactions {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(Some(2 + self.0.counts.len()))?;
        m.serialize_entry("url", &self.0.url)?;
        m.serialize_entry("total_count", &self.0.total_count)?;
        for (e, c) in &self.0.counts {
            m.serialize_entry(e.label(), c)?;
        }
        m.end()
    }
}

/// `simple_user_hash` (same shape as the repos module's).
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct UserBody {
    pub login: String,
    pub id: u64,
    pub node_id: String,
    pub avatar_url: String,
    pub gravatar_id: String,
    pub url: String,
    pub html_url: String,
    pub followers_url: String,
    pub following_url: String,
    pub gists_url: String,
    pub starred_url: String,
    pub subscriptions_url: String,
    pub organizations_url: String,
    pub repos_url: String,
    pub events_url: String,
    pub received_events_url: String,
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub user_view_type: &'static str,
    pub site_admin: bool,
}

pub fn user_body(cfg: &DiscussionsConfig, u: &UserView) -> UserBody {
    let base = format!("{}/users/{}", cfg.api.api_base, u.login);
    UserBody {
        login: u.login.clone(),
        id: u.id,
        node_id: node_id(if u.bot { "BOT" } else { "U" }, u.id),
        avatar_url: format!("{}/u/{}?v=4", cfg.avatars_base, u.id),
        gravatar_id: String::new(),
        url: base.clone(),
        html_url: format!("{}/{}", cfg.web_base, u.login),
        followers_url: format!("{base}/followers"),
        following_url: format!("{base}/following{{/other_user}}"),
        gists_url: format!("{base}/gists{{/gist_id}}"),
        starred_url: format!("{base}/starred{{/owner}}{{/repo}}"),
        subscriptions_url: format!("{base}/subscriptions"),
        organizations_url: format!("{base}/orgs"),
        repos_url: format!("{base}/repos"),
        events_url: format!("{base}/events{{/privacy}}"),
        received_events_url: format!("{base}/received_events"),
        kind: if u.bot { "Bot" } else { "User" },
        user_view_type: "public",
        site_admin: false,
    }
}

/// Raw `Time` values (not passed through `time()`) render with
/// milliseconds, as ActiveSupport's JSON encoding does.
fn as_json_time(secs: i64) -> String {
    let s = xmlschema(secs);
    format!("{}.000Z", s.trim_end_matches('Z'))
}

/// `discussion_category_hash`.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct CategoryBody {
    pub id: u64,
    pub node_id: String,
    pub repository_id: u64,
    pub emoji: String,
    pub name: String,
    pub description: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub slug: String,
    pub is_answerable: bool,
}

pub fn category_body(c: &Category) -> CategoryBody {
    CategoryBody {
        id: c.id.0,
        node_id: repo_scoped_node_id("DIC", c.repo, c.id.0),
        repository_id: c.repo.get(),
        emoji: c.emoji.clone(),
        name: c.name.clone(),
        description: c.description.clone(),
        created_at: as_json_time(c.created_at),
        updated_at: as_json_time(c.updated_at),
        slug: c.slug.clone(),
        is_answerable: c.supports_mark_as_answer,
    }
}

/// `discussion_hash`.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct DiscussionBody {
    pub repository_url: String,
    pub category: CategoryBody,
    pub answer_html_url: Option<String>,
    pub answer_chosen_at: Option<String>,
    pub answer_chosen_by: Option<UserBody>,
    pub html_url: String,
    pub id: u64,
    pub node_id: String,
    pub number: u64,
    pub title: String,
    pub user: Option<UserBody>,
    pub labels: Vec<Value>,
    pub state: &'static str,
    pub state_reason: Option<&'static str>,
    pub locked: bool,
    pub comments: u64,
    pub created_at: String,
    pub updated_at: String,
    pub author_association: &'static str,
    pub active_lock_reason: Option<&'static str>,
    pub body: String,
    pub reactions: Reactions,
    pub timeline_url: String,
}

/// `discussion_comment_hash`.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct CommentBody {
    pub id: u64,
    pub node_id: String,
    pub html_url: String,
    pub parent_id: Option<u64>,
    pub child_comment_count: u64,
    /// Legacy puts the `owner/name` path here, not a URL.
    pub repository_url: String,
    pub discussion_id: u64,
    pub author_association: &'static str,
    pub user: Option<UserBody>,
    pub created_at: String,
    pub updated_at: String,
    pub body: String,
    pub reactions: Reactions,
}

fn discussion_html_url(cfg: &DiscussionsConfig, repo: &DiscussionRepo, number: u64) -> String {
    format!("{}/{}/discussions/{number}", cfg.web_base, repo.full_name)
}

async fn user<B: DiscussionsBackend>(b: &B, id: Option<gitvault_discussions::ids::UserId>) -> Option<UserBody> {
    match id {
        Some(id) => b.user(id).await.map(|u| user_body(b.config(), &u)),
        None => None,
    }
}

pub async fn discussion_body<B: DiscussionsBackend>(b: &B, repo: &DiscussionRepo, d: &Discussion, cat: &Category) -> DiscussionBody {
    let cfg = b.config();
    let api = &cfg.api.api_base;
    let path = format!("/repos/{}/discussions/{}", repo.full_name, d.number.0);
    let html = discussion_html_url(cfg, repo, d.number.0);
    let answered = cat.supports_mark_as_answer && d.chosen_comment.is_some();
    DiscussionBody {
        repository_url: format!("{api}/repos/{}", repo.full_name),
        category: category_body(cat),
        answer_html_url: d.chosen_comment.filter(|_| answered).map(|c| format!("{html}#discussioncomment-{}", c.0)),
        answer_chosen_at: d.chosen_at.filter(|_| answered).map(xmlschema),
        answer_chosen_by: if answered { user(b, d.chosen_by).await } else { None },
        html_url: html.clone(),
        id: d.id.0,
        node_id: repo_scoped_node_id("D", d.repo, d.id.0),
        number: d.number.0,
        title: d.title.clone(),
        user: user(b, d.author).await,
        labels: b.labels(d.id).await,
        state: d.api_state(),
        state_reason: d.state_reason.map(|r| r.as_str()),
        locked: d.locked(),
        comments: d.comment_count,
        created_at: xmlschema(d.created_at),
        updated_at: xmlschema(d.updated_at),
        author_association: b.author_association(d.repo, d.author).await,
        active_lock_reason: d.active_lock_reason(),
        body: d.body.clone(),
        reactions: Reactions(b.reactions(ReactionTarget::Discussion(d.id)).await.rollup(format!("{api}{path}/reactions"))),
        timeline_url: format!("{api}{path}/timeline"),
    }
}

pub async fn comment_body<B: DiscussionsBackend>(b: &B, repo: &DiscussionRepo, number: u64, c: &Comment) -> CommentBody {
    let cfg = b.config();
    let api = &cfg.api.api_base;
    CommentBody {
        id: c.id.0,
        node_id: repo_scoped_node_id("DC", c.repo, c.id.0),
        html_url: format!("{}#discussioncomment-{}", discussion_html_url(cfg, repo, number), c.id.0),
        parent_id: c.parent.map(|p| p.0),
        child_comment_count: c.reply_count,
        repository_url: repo.full_name.clone(),
        discussion_id: c.discussion.0,
        author_association: b.author_association(c.repo, c.author).await,
        user: user(b, c.author).await,
        created_at: xmlschema(c.created_at),
        updated_at: xmlschema(c.updated_at),
        body: c.body.clone(),
        reactions: Reactions(
            b.reactions(ReactionTarget::Comment(c.id))
                .await
                .rollup(format!("{api}/repos/{}/discussions/comments/{}/reactions", repo.full_name, c.id.0)),
        ),
    }
}
