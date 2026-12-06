//! The `DiscussionStore` port. Adapters must make every method atomic.
//! Rules live in the service; the store enforces only uniqueness and limits
//! that need a consistent read (slug uniqueness, the category count,
//! one vote per user, one pin per category, the spotlight limit).

use std::future::Future;

use crate::category::{Category, CategorySpec};
use crate::comment::Comment;
use crate::discussion::Discussion;
use crate::error::DiscussionError;
use crate::ids::{CategoryId, CommentId, DiscussionId, IssueNumber, OrgId, PollOptionId, RepoId, UserId};
use crate::poll::{Poll, PollSpec};

type R<T> = Result<T, DiscussionError>;

pub trait DiscussionStore: Send + Sync {
    // ---- categories ------------------------------------------------------

    /// Inserts a validated spec. Fails with `repository` "can only have a
    /// maximum of N categories" at `max`, and `slug` "has already been taken"
    /// on a case-insensitive slug clash (discussion_category.rb:30,370-384).
    fn create_category<'a>(&'a self, repo: RepoId, spec: CategorySpec, max: usize, now: i64) -> impl Future<Output = R<Category>> + Send + 'a;
    fn update_category<'a>(&'a self, id: CategoryId, spec: CategorySpec, now: i64) -> impl Future<Output = R<Category>> + Send + 'a;
    /// Deletes a category with no discussions left.
    fn delete_category<'a>(&'a self, id: CategoryId) -> impl Future<Output = R<()>> + Send + 'a;
    fn category<'a>(&'a self, id: CategoryId) -> impl Future<Output = R<Option<Category>>> + Send + 'a;
    fn list_categories<'a>(&'a self, repo: RepoId) -> impl Future<Output = R<Vec<Category>>> + Send + 'a;

    // ---- discussions -----------------------------------------------------

    /// Inserts with a new id; `d.id` is ignored, `d.number` must be allocated.
    fn insert_discussion<'a>(&'a self, d: Discussion) -> impl Future<Output = R<Discussion>> + Send + 'a;
    fn discussion<'a>(&'a self, repo: RepoId, number: IssueNumber) -> impl Future<Output = R<Option<Discussion>>> + Send + 'a;
    fn discussion_by_id<'a>(&'a self, id: DiscussionId) -> impl Future<Output = R<Option<Discussion>>> + Send + 'a;
    fn save_discussion<'a>(&'a self, d: &'a Discussion) -> impl Future<Output = R<()>> + Send + 'a;
    /// Oldest first (`oldest_first`, app/api/discussions.rb:32).
    fn list_discussions<'a>(&'a self, repo: RepoId) -> impl Future<Output = R<Vec<Discussion>>> + Send + 'a;
    /// Deletes the discussion with its comments, votes, poll and pins.
    fn delete_discussion<'a>(&'a self, id: DiscussionId) -> impl Future<Output = R<()>> + Send + 'a;

    // ---- comments --------------------------------------------------------

    /// Inserts and bumps the discussion's `comment_count` and the parent's
    /// `reply_count`.
    fn insert_comment<'a>(&'a self, c: Comment) -> impl Future<Output = R<Comment>> + Send + 'a;
    fn comment<'a>(&'a self, id: CommentId) -> impl Future<Output = R<Option<Comment>>> + Send + 'a;
    fn save_comment<'a>(&'a self, c: &'a Comment) -> impl Future<Output = R<()>> + Send + 'a;
    /// All comments of a discussion, oldest first (discussion.rb:119-121).
    fn list_comments<'a>(&'a self, discussion: DiscussionId) -> impl Future<Output = R<Vec<Comment>>> + Send + 'a;
    /// Deletes a comment and its replies, fixing the counters.
    fn delete_comment<'a>(&'a self, id: CommentId) -> impl Future<Output = R<()>> + Send + 'a;

    // ---- upvotes ---------------------------------------------------------

    /// Sets or clears the user's upvote; returns whether it changed and
    /// keeps `upvote_count` in step (discussion_vote.rb:11,67-71).
    fn set_upvote<'a>(&'a self, discussion: DiscussionId, user: UserId, on: bool) -> impl Future<Output = R<bool>> + Send + 'a;
    fn has_upvoted<'a>(&'a self, discussion: DiscussionId, user: UserId) -> impl Future<Output = R<bool>> + Send + 'a;

    // ---- polls -----------------------------------------------------------

    fn insert_poll<'a>(&'a self, discussion: DiscussionId, spec: PollSpec) -> impl Future<Output = R<Poll>> + Send + 'a;
    fn poll<'a>(&'a self, discussion: DiscussionId) -> impl Future<Output = R<Option<Poll>>> + Send + 'a;
    /// Records a vote. A second vote by the same user fails with `user`
    /// "has already voted on this poll" (discussion_poll_vote.rb:192).
    fn add_poll_vote<'a>(&'a self, discussion: DiscussionId, option: PollOptionId, user: UserId) -> impl Future<Output = R<Poll>> + Send + 'a;

    // ---- pins ------------------------------------------------------------

    /// Pins to the discussion's category; "is already pinned to this
    /// category" on repeat (discussion_category_pin.rb:16).
    fn pin_to_category<'a>(&'a self, discussion: DiscussionId, category: CategoryId) -> impl Future<Output = R<()>> + Send + 'a;
    fn unpin_from_category<'a>(&'a self, discussion: DiscussionId) -> impl Future<Output = R<bool>> + Send + 'a;
    fn category_pins<'a>(&'a self, category: CategoryId) -> impl Future<Output = R<Vec<DiscussionId>>> + Send + 'a;
    /// Repository spotlight (discussion_spotlight.rb). Fails with
    /// `other_repo_spotlights_count` "must be less than N" at `limit`, and
    /// `discussion` "has already been taken" on repeat (:98,107).
    fn spotlight<'a>(&'a self, repo: RepoId, discussion: DiscussionId, limit: usize) -> impl Future<Output = R<()>> + Send + 'a;
    fn unspotlight<'a>(&'a self, discussion: DiscussionId) -> impl Future<Output = R<bool>> + Send + 'a;
    fn spotlights<'a>(&'a self, repo: RepoId) -> impl Future<Output = R<Vec<DiscussionId>>> + Send + 'a;

    // ---- organization discussions ----------------------------------------

    /// `OrganizationDiscussionConfig`: one repository per organization and
    /// one organization per repository (organization_discussion_config.rb:15-16,
    /// "has already been taken").
    fn set_org_repo<'a>(&'a self, org: OrgId, repo: RepoId) -> impl Future<Output = R<()>> + Send + 'a;
    fn org_repo<'a>(&'a self, org: OrgId) -> impl Future<Output = R<Option<RepoId>>> + Send + 'a;
}
