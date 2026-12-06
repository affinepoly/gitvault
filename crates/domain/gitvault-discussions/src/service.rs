//! The rules, applied over the store and the shared number sequence. Every
//! write returns the webhook events it implies.

use gitvault_issues::Issue;

use crate::category::{self, initial_categories, slug_for_name, Category, CategorySpec, GENERAL_NAME, MAX_CATEGORIES_PER_REPO};
use crate::comment::{self, disallow_marking, disallow_unmarking, Comment, NewComment};
use crate::convert;
use crate::discussion::{self, CloseReason, Discussion, DiscussionState, NewDiscussion, StateReason};
use crate::error::DiscussionError;
use crate::events::{CommentEvent, CommentEventAction, DiscussionEvent, DiscussionEventAction as A, EditChanges, Event};
use crate::ids::{CategoryId, CommentId, IssueNumber, OrgId, PollOptionId, RepoId};
use crate::permissions::{can, can_category, Access, CategoryAction, DiscussionAction as D};
use crate::poll::{self, Poll, PollSpec};
use crate::sequence::NumberSequence;
use crate::store::DiscussionStore;
use crate::validation::BLANK;

/// `DiscussionSpotlight::LIMIT_PER_REPOSITORY` (discussion_spotlight.rb:60).
pub const SPOTLIGHT_LIMIT_PER_REPOSITORY: usize = 4;

/// Fields to change in `update_discussion`; `None` keeps the value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiscussionEdit {
    pub title: Option<String>,
    pub body: Option<String>,
    pub category: Option<CategoryId>,
}

pub type Out<T> = Result<(T, Vec<Event>), DiscussionError>;

pub struct DiscussionService<S, Q> {
    pub store: S,
    pub sequence: Q,
}

fn ev(action: A, d: &Discussion, access: &Access) -> Event {
    Event::Discussion(DiscussionEvent::new(action, d.id, access.user))
}

fn comment_ev(action: CommentEventAction, c: &Comment, access: &Access, old_body: Option<String>) -> Event {
    Event::Comment(CommentEvent { action, comment: c.id, discussion: c.discussion, actor: access.user, old_body })
}

fn ensure(ok: bool) -> Result<(), DiscussionError> {
    if ok {
        Ok(())
    } else {
        Err(DiscussionError::Forbidden)
    }
}

impl<S: DiscussionStore, Q: NumberSequence> DiscussionService<S, Q> {
    pub fn new(store: S, sequence: Q) -> Self {
        Self { store, sequence }
    }

    // ---- lookups ---------------------------------------------------------

    async fn category_in(&self, repo: RepoId, id: CategoryId) -> Result<Category, DiscussionError> {
        match self.store.category(id).await? {
            Some(c) if c.repo == repo => Ok(c),
            Some(_) => Err(DiscussionError::invalid("category", "must belong to the same repository")),
            None => Err(DiscussionError::NotFound),
        }
    }

    /// The discussion and its category.
    pub async fn load(&self, repo: RepoId, number: IssueNumber) -> Result<(Discussion, Category), DiscussionError> {
        let d = self.store.discussion(repo, number).await?.ok_or(DiscussionError::NotFound)?;
        let c = self.store.category(d.category).await?.ok_or(DiscussionError::NotFound)?;
        Ok((d, c))
    }

    async fn load_comment(&self, id: CommentId) -> Result<(Comment, Discussion, Category), DiscussionError> {
        let c = self.store.comment(id).await?.ok_or(DiscussionError::NotFound)?;
        let d = self.store.discussion_by_id(c.discussion).await?.ok_or(DiscussionError::NotFound)?;
        let cat = self.store.category(d.category).await?.ok_or(DiscussionError::NotFound)?;
        Ok((c, d, cat))
    }

    // ---- categories ------------------------------------------------------

    /// Seeds `initial_categories` when discussions are first enabled.
    pub async fn enable(&self, repo: RepoId, now: i64) -> Result<Vec<Category>, DiscussionError> {
        if !self.store.list_categories(repo).await?.is_empty() {
            return self.store.list_categories(repo).await;
        }
        let mut out = Vec::new();
        for spec in initial_categories() {
            out.push(self.store.create_category(repo, spec, MAX_CATEGORIES_PER_REPO, now).await?);
        }
        Ok(out)
    }

    pub async fn create_category(&self, access: &Access, repo: RepoId, spec: CategorySpec, now: i64) -> Result<Category, DiscussionError> {
        ensure(can_category(access, CategoryAction::Create))?;
        let spec = category::validate(&CategorySpec { seeding: false, ..spec })?;
        self.store.create_category(repo, spec, MAX_CATEGORIES_PER_REPO, now).await
    }

    pub async fn update_category(&self, access: &Access, repo: RepoId, id: CategoryId, spec: CategorySpec, now: i64) -> Result<Category, DiscussionError> {
        self.category_in(repo, id).await?;
        ensure(can_category(access, CategoryAction::Edit))?;
        let spec = category::validate(&CategorySpec { seeding: false, ..spec })?;
        self.store.update_category(id, spec, now).await
    }

    /// `CategoriesController#destroy` (app/controllers/discussions/categories_controller.rb:165-197):
    /// the last category cannot go; discussions move to `new_category`,
    /// which must not add poll support.
    pub async fn delete_category(&self, access: &Access, repo: RepoId, id: CategoryId, new_category: CategoryId, now: i64) -> Result<(), DiscussionError> {
        let cat = self.category_in(repo, id).await?;
        ensure(can_category(access, CategoryAction::Delete))?;
        let others = self.store.list_categories(repo).await?.into_iter().filter(|c| c.id != id && !c.deleting).count();
        if others == 0 {
            return Err(DiscussionError::invalid("base", format!("The last category \"{}\" cannot be deleted.", cat.name)));
        }
        if new_category == id {
            return Err(DiscussionError::NotFound);
        }
        let target = self.category_in(repo, new_category).await?;
        if !cat.supports_polls && target.supports_polls {
            return Err(DiscussionError::NotFound);
        }
        for mut d in self.store.list_discussions(repo).await? {
            if d.category == id {
                d.category = new_category;
                d.updated_at = now;
                self.store.save_discussion(&d).await?;
            }
        }
        self.store.delete_category(id).await
    }

    /// `fallback_discussion_category!`: General, else the first category.
    pub async fn fallback_category(&self, repo: RepoId) -> Result<Category, DiscussionError> {
        let cats = self.store.list_categories(repo).await?;
        let general = slug_for_name(GENERAL_NAME);
        cats.iter()
            .find(|c| c.slug == general)
            .or_else(|| cats.first())
            .cloned()
            .ok_or(DiscussionError::NotFound)
    }

    // ---- discussions -----------------------------------------------------

    /// Validates (discussion.rb:163-180), takes a number from the shared
    /// sequence (:1807-1811) and inserts. A poll is created when the
    /// category supports polls.
    pub async fn create_discussion(&self, access: &Access, new: NewDiscussion, poll: Option<PollSpec>, now: i64) -> Out<Discussion> {
        let cat = self.category_in(new.repo, new.category).await?;
        let title = discussion::validate_fields(&new.title, &new.body, new.repo, &cat, true)?;
        // category_is_accessible (discussion.rb:1770-1780)
        if cat.supports_announcements && !can_category(access, CategoryAction::CreateAnnouncement) {
            return Err(DiscussionError::invalid("category", "is not accessible to the actor"));
        }
        let poll = match (cat.supports_polls, poll) {
            (true, Some(p)) => Some(poll::validate(&p)?),
            _ => None,
        };
        let number = self.sequence.allocate(new.repo).await?;
        let d = Discussion {
            id: crate::ids::DiscussionId(0),
            repo: new.repo,
            number,
            category: cat.id,
            author: Some(new.author),
            title,
            body: new.body,
            state: DiscussionState::Open,
            state_reason: None,
            closed_by: None,
            locked_at: None,
            allow_reactions: false,
            chosen_comment: None,
            chosen_by: None,
            chosen_at: None,
            issue: None,
            comment_count: 0,
            upvote_count: 0,
            created_at: now,
            updated_at: now,
        };
        let d = self.store.insert_discussion(d).await?;
        if let Some(p) = poll {
            self.store.insert_poll(d.id, p).await?;
        }
        let e = ev(A::Created, &d, access);
        Ok((d, vec![e]))
    }

    /// Edits title, body and category. A category change emits
    /// `category_changed`; title/body changes emit `edited` with `changes`.
    pub async fn update_discussion(
        &self,
        access: &Access,
        repo: RepoId,
        number: IssueNumber,
        edit: DiscussionEdit,
        now: i64,
    ) -> Out<Discussion> {
        let DiscussionEdit { title, body, category } = edit;
        let (mut d, cat) = self.load(repo, number).await?;
        let mut events = Vec::new();
        let mut changes = EditChanges::default();
        if title.is_some() || body.is_some() {
            ensure(can(access, D::EditTitleBody, &d, &cat))?;
            let t = title.clone().unwrap_or_else(|| d.title.clone());
            let b = body.clone().unwrap_or_else(|| d.body.clone());
            let t = discussion::validate_fields(&t, &b, repo, &cat, false)?;
            if t != d.title {
                changes.title = Some(std::mem::replace(&mut d.title, t));
            }
            if b != d.body {
                changes.body = Some(std::mem::replace(&mut d.body, b));
            }
        }
        if let Some(new_cat) = category.filter(|c| *c != d.category) {
            ensure(can(access, D::ChangeCategory, &d, &cat))?;
            let to = self.category_in(repo, new_cat).await?;
            discussion::validate_category_change(&cat, &to)?;
            if to.deleting {
                return Err(DiscussionError::invalid("category", "is being deleted"));
            }
            if to.supports_announcements && !can_category(access, CategoryAction::CreateAnnouncement) {
                return Err(DiscussionError::invalid("category", "is not accessible to the actor"));
            }
            // A new category without answers drops the chosen answer.
            if !to.supports_mark_as_answer {
                d.chosen_comment = None;
                d.chosen_by = None;
                d.chosen_at = None;
            }
            let old = d.category;
            d.category = new_cat;
            changes.category_id = Some(old);
            let mut e = DiscussionEvent::new(A::CategoryChanged, d.id, access.user);
            e.old_category = Some(old);
            events.push(Event::Discussion(e));
        }
        if changes.title.is_some() || changes.body.is_some() {
            let mut e = DiscussionEvent::new(A::Edited, d.id, access.user);
            e.changes = Some(EditChanges { category_id: None, ..changes.clone() });
            events.insert(0, Event::Discussion(e));
        }
        if !events.is_empty() {
            d.updated_at = now;
            self.store.save_discussion(&d).await?;
        }
        Ok((d, events))
    }

    pub async fn delete_discussion(&self, access: &Access, repo: RepoId, number: IssueNumber) -> Out<()> {
        let (d, cat) = self.load(repo, number).await?;
        ensure(can(access, D::Delete, &d, &cat))?;
        // before_destroy :generate_webhook_payload (discussion.rb:252)
        let e = ev(A::Deleted, &d, access);
        self.store.delete_discussion(d.id).await?;
        Ok(((), vec![e]))
    }

    /// `close` (discussion/state_dependency.rb:48-82). Closing again with
    /// the same reason is a no-op.
    pub async fn close(&self, access: &Access, repo: RepoId, number: IssueNumber, reason: CloseReason, now: i64) -> Out<Discussion> {
        let (mut d, cat) = self.load(repo, number).await?;
        ensure(can(access, D::Close, &d, &cat))?;
        let reason = StateReason::from(reason);
        if d.state == DiscussionState::Closed && d.state_reason == Some(reason) {
            return Ok((d, vec![]));
        }
        d.state = DiscussionState::Closed;
        d.state_reason = Some(reason);
        d.closed_by = Some(access.user);
        d.updated_at = now;
        self.store.save_discussion(&d).await?;
        let e = ev(A::Closed, &d, access);
        Ok((d, vec![e]))
    }

    /// `reopen` (state_dependency.rb:84-113).
    pub async fn reopen(&self, access: &Access, repo: RepoId, number: IssueNumber, now: i64) -> Out<Discussion> {
        let (mut d, cat) = self.load(repo, number).await?;
        ensure(can(access, D::Reopen, &d, &cat))?;
        if d.state != DiscussionState::Closed {
            return Ok((d, vec![]));
        }
        d.state = DiscussionState::Open;
        d.state_reason = Some(StateReason::Reopened);
        d.closed_by = None;
        d.updated_at = now;
        self.store.save_discussion(&d).await?;
        let e = ev(A::Reopened, &d, access);
        Ok((d, vec![e]))
    }

    /// `lock` (locking_dependency.rb:91-116).
    pub async fn lock(&self, access: &Access, repo: RepoId, number: IssueNumber, allow_reactions: bool, now: i64) -> Out<Discussion> {
        let (mut d, cat) = self.load(repo, number).await?;
        ensure(can(access, D::Lock, &d, &cat))?;
        if d.locked() {
            return Ok((d, vec![]));
        }
        d.locked_at = Some(now);
        d.allow_reactions = allow_reactions;
        self.store.save_discussion(&d).await?;
        let e = ev(A::Locked, &d, access);
        Ok((d, vec![e]))
    }

    /// `unlock` (locking_dependency.rb:118-143); `unlockable_by?` is `lockable_by?`.
    pub async fn unlock(&self, access: &Access, repo: RepoId, number: IssueNumber) -> Out<Discussion> {
        let (mut d, cat) = self.load(repo, number).await?;
        ensure(can(access, D::Lock, &d, &cat))?;
        if !d.locked() {
            return Ok((d, vec![]));
        }
        d.locked_at = None;
        d.allow_reactions = false;
        self.store.save_discussion(&d).await?;
        let e = ev(A::Unlocked, &d, access);
        Ok((d, vec![e]))
    }

    /// Upvote or remove the upvote (discussion_vote.rb, votable.rb).
    pub async fn set_upvote(&self, access: &Access, repo: RepoId, number: IssueNumber, on: bool) -> Result<Discussion, DiscussionError> {
        let (d, cat) = self.load(repo, number).await?;
        if !can(access, D::Upvote, &d, &cat) {
            return Err(DiscussionError::invalid("user", "can't vote at this time"));
        }
        self.store.set_upvote(d.id, access.user, on).await?;
        self.store.discussion_by_id(d.id).await?.ok_or(DiscussionError::NotFound)
    }

    /// discussion_poll_vote.rb:192-203.
    pub async fn vote(&self, access: &Access, repo: RepoId, number: IssueNumber, option: PollOptionId) -> Result<Poll, DiscussionError> {
        let (d, _) = self.load(repo, number).await?;
        if d.locked() {
            return Err(DiscussionError::invalid("poll", "cannot be voted in because the discussion is locked"));
        }
        self.store.add_poll_vote(d.id, option, access.user).await
    }

    /// Pin within the discussion's category (discussion_category_pin.rb).
    pub async fn pin_to_category(&self, access: &Access, repo: RepoId, number: IssueNumber) -> Result<(), DiscussionError> {
        let (d, cat) = self.load(repo, number).await?;
        ensure(can(access, D::PinToCategory, &d, &cat))?;
        self.store.pin_to_category(d.id, d.category).await
    }

    pub async fn unpin_from_category(&self, access: &Access, repo: RepoId, number: IssueNumber) -> Result<bool, DiscussionError> {
        let (d, cat) = self.load(repo, number).await?;
        ensure(can(access, D::PinToCategory, &d, &cat))?;
        self.store.unpin_from_category(d.id).await
    }

    /// Pin to the repository (spotlight, discussion_spotlight.rb:60,98,107);
    /// the webhook `pinned` action.
    pub async fn pin(&self, access: &Access, repo: RepoId, number: IssueNumber) -> Out<()> {
        let (d, cat) = self.load(repo, number).await?;
        ensure(can(access, D::Spotlight, &d, &cat))?;
        self.store.spotlight(repo, d.id, SPOTLIGHT_LIMIT_PER_REPOSITORY).await?;
        Ok(((), vec![ev(A::Pinned, &d, access)]))
    }

    pub async fn unpin(&self, access: &Access, repo: RepoId, number: IssueNumber) -> Out<()> {
        let (d, cat) = self.load(repo, number).await?;
        ensure(can(access, D::Spotlight, &d, &cat))?;
        let events = if self.store.unspotlight(d.id).await? { vec![ev(A::Unpinned, &d, access)] } else { vec![] };
        Ok(((), events))
    }

    // ---- comments --------------------------------------------------------

    /// Top-level comment or reply (discussion_comment.rb:103-116).
    pub async fn add_comment(&self, access: &Access, repo: RepoId, number: IssueNumber, body: String, parent: Option<CommentId>, now: i64) -> Out<Comment> {
        let (mut d, cat) = self.load(repo, number).await?;
        ensure(can(access, D::Comment, &d, &cat))?;
        let new = NewComment { discussion: d.id, author: access.user, parent, body };
        let parent_row = match parent {
            Some(p) => self.store.comment(p).await?,
            None => None,
        };
        comment::validate_new(&new, parent_row.as_ref())?;
        let c = Comment {
            id: CommentId(0),
            repo,
            discussion: d.id,
            author: Some(access.user),
            parent,
            body: new.body,
            hidden: false,
            wiped: false,
            reply_count: 0,
            upvote_count: 0,
            created_at: now,
            updated_at: now,
        };
        let c = self.store.insert_comment(c).await?;
        // bump the discussion's updated_at like a new comment does
        if let Some(fresh) = self.store.discussion_by_id(d.id).await? {
            d = fresh;
            d.updated_at = now;
            self.store.save_discussion(&d).await?;
        }
        let e = comment_ev(CommentEventAction::Created, &c, access, None);
        Ok((c, vec![e]))
    }

    pub async fn update_comment(&self, access: &Access, id: CommentId, body: String, now: i64) -> Out<Comment> {
        let (mut c, d, _) = self.load_comment(id).await?;
        let author = c.author == Some(access.user);
        let locked_for = d.locked() && !access.writer();
        ensure((author && !locked_for) || access.at_least(gitvault_authz::RepoRole::Triage))?;
        if body.trim().is_empty() {
            return Err(DiscussionError::invalid("body", BLANK));
        }
        if body == c.body {
            return Ok((c, vec![]));
        }
        let old = std::mem::replace(&mut c.body, body);
        c.updated_at = now;
        self.store.save_comment(&c).await?;
        let e = comment_ev(CommentEventAction::Edited, &c, access, Some(old));
        Ok((c, vec![e]))
    }

    /// Deletes a comment; a chosen answer is unmarked first without an
    /// `answer_unmarked` event (`unmark_answer_on_deletion`, :1098-1101).
    pub async fn delete_comment(&self, access: &Access, id: CommentId) -> Out<()> {
        let (c, mut d, _) = self.load_comment(id).await?;
        ensure(c.author == Some(access.user) || access.at_least(gitvault_authz::RepoRole::Triage))?;
        if d.chosen_comment == Some(c.id) {
            d.chosen_comment = None;
            d.chosen_by = None;
            d.chosen_at = None;
            self.store.save_discussion(&d).await?;
        }
        let e = comment_ev(CommentEventAction::Deleted, &c, access, None);
        self.store.delete_comment(c.id).await?;
        Ok(((), vec![e]))
    }

    /// `mark_as_answer` (discussion_comment.rb:1063-1096) gated by
    /// `can_mark_as_answer?` (:872-885).
    pub async fn mark_answer(&self, access: &Access, id: CommentId, now: i64) -> Out<Discussion> {
        let (c, mut d, cat) = self.load_comment(id).await?;
        ensure(can(access, D::ToggleAnswer, &d, &cat))?;
        if let Some(r) = disallow_marking(&c, &d, &cat) {
            return Err(DiscussionError::invalid("comment", r.message()));
        }
        d.chosen_comment = Some(c.id);
        d.chosen_by = Some(access.user);
        d.chosen_at = Some(now);
        self.store.save_discussion(&d).await?;
        let mut e = DiscussionEvent::new(A::Answered, d.id, access.user);
        e.answer = Some(c.id);
        Ok((d, vec![Event::Discussion(e)]))
    }

    /// `unmark_as_answer` (:1108-1140) gated by `can_unmark_as_answer?`.
    pub async fn unmark_answer(&self, access: &Access, id: CommentId) -> Out<Discussion> {
        let (c, mut d, cat) = self.load_comment(id).await?;
        ensure(can(access, D::ToggleAnswer, &d, &cat))?;
        if let Some(r) = disallow_unmarking(&c, &d, &cat) {
            return Err(DiscussionError::invalid("comment", r.message()));
        }
        d.chosen_comment = None;
        d.chosen_by = None;
        d.chosen_at = None;
        self.store.save_discussion(&d).await?;
        let mut e = DiscussionEvent::new(A::Unanswered, d.id, access.user);
        e.answer = Some(c.id);
        Ok((d, vec![Event::Discussion(e)]))
    }

    // ---- conversion ------------------------------------------------------

    /// Creates the discussion for an issue (`prepare_for_conversion` +
    /// `do_finish_conversion`, issue_to_discussion_converter.rb:41-150).
    /// The caller copies comments, reactions, labels and subscriptions,
    /// then locks the issue and marks it converted (closing it) through the
    /// issues crate, and deletes this discussion if that fails.
    pub async fn convert_issue(&self, access: &Access, issue: &Issue, category: Option<CategoryId>, comment_count: u64, now: i64) -> Out<Discussion> {
        ensure(convert::can_convert(access, issue))?;
        let cat = match category {
            Some(id) => self.category_in(issue.repo, id).await?,
            None => self.fallback_category(issue.repo).await?,
        };
        if cat.supports_announcements && !can_category(access, CategoryAction::CreateAnnouncement) {
            return Err(DiscussionError::invalid("category", "is not accessible to the actor"));
        }
        let number = self.sequence.allocate(issue.repo).await?;
        let d = convert::discussion_from_issue(issue, number, cat.id, comment_count, now);
        let d = self.store.insert_discussion(d).await?;
        let e = ev(A::Created, &d, access);
        Ok((d, vec![e]))
    }

    // ---- organization discussions ----------------------------------------

    /// Designates `repo` as the organization's discussions repository and
    /// enables discussions there (`enable_repository_discussions`,
    /// organization_discussion_config.rb:30-37).
    pub async fn configure_org(&self, org: OrgId, repo: RepoId, now: i64) -> Result<(), DiscussionError> {
        self.store.set_org_repo(org, repo).await?;
        self.enable(repo, now).await?;
        Ok(())
    }

    pub async fn org_repo(&self, org: OrgId) -> Result<Option<RepoId>, DiscussionError> {
        self.store.org_repo(org).await
    }
}
