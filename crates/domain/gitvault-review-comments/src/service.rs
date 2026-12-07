//! Creating, replying to, editing and deleting review comments, and
//! reacting to them.
//!
//! Creation follows `Api::PullComments#create_pull_request_review_comment`
//! (app/api/pull_comments.rb:79-127) with the `prx_comment_outside_the_diff`
//! flag off: a single-comment review is built for the commented commit, the
//! thread (or reply) and comment are validated, then all three are saved and
//! the review is submitted as `COMMENTED` (`review.comment!`).

use gitvault_core::refs::Oid;
use gitvault_issues::ids::UserId;
use gitvault_pulls::model::{PullRequest, BODY_BYTESIZE_LIMIT};
use gitvault_pulls::ports::PullStore;
use gitvault_pulls::reviews::{Review, ReviewState};
use gitvault_timeline::reaction::Emotion;

use crate::error::ReviewCommentError;
use crate::model::{
    Comment, CommentState, Invalid, Reaction, ReactionId, Resource, ReviewCommentId, Thread, ReviewThreadId, UnixTime,
};
use crate::placement::{place, Request};
use crate::ports::{CommentStore, DiffSource};

/// Facts about the commenter that other domains own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Actor {
    pub user: UserId,
    /// `repository.pushable_by?(user)`: lets the user comment on a locked
    /// conversation (`validate_pull_request_lock`).
    pub can_push: bool,
    /// `pull_request.blocked_from_reviewing?(user)`.
    pub blocked: bool,
}

/// What the caller is commenting on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A new thread at this place.
    New(Request),
    /// A reply into the thread of this comment.
    Reply(Comment),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewComment {
    pub actor: Actor,
    pub body: String,
    /// `data["commit_id"]`; the pull request head when absent.
    pub commit_id: Option<Oid>,
    pub target: Target,
    /// The backing issue is locked.
    pub conversation_locked: bool,
    pub now: UnixTime,
}

/// `validates_presence_of :body` and the bytesize limit
/// (pull_request_review_comment.rb:156,158).
fn body_errors(body: &str, out: &mut Vec<Invalid>) {
    if body.trim().is_empty() {
        out.push(Invalid::new(Resource::Comment, "body", "can't be blank"));
    }
    if body.len() > BODY_BYTESIZE_LIMIT {
        out.push(Invalid::new(
            Resource::Comment,
            "body",
            format!("is too long (maximum is {} characters)", BODY_BYTESIZE_LIMIT / 4),
        ));
    }
}

/// Comment create validations in declaration order
/// (pull_request_review_comment.rb:156-205). The review is always the new
/// pending one, so `validate_review_is_pending` never fails here.
/// `reply_thread` is `(published, thread review author)`.
fn comment_errors(n: &NewComment, reply_thread: Option<(bool, UserId)>) -> Vec<Invalid> {
    let mut out = Vec::new();
    body_errors(&n.body, &mut out);
    if n.conversation_locked && !n.actor.can_push {
        out.push(Invalid::new(Resource::Comment, "base", "lock prevents comment"));
    }
    if n.actor.blocked {
        out.push(Invalid::new(Resource::Comment, "user", "is blocked"));
    }
    // validate_reply_relations (:1097-1111).
    if let Some((published, author)) = reply_thread {
        if !published && author != n.actor.user {
            out.push(Invalid::new(
                Resource::Comment,
                "pull_request_review_thread_id",
                "must be published or must have review with same author as comment",
            ));
        }
    }
    out
}

/// Review create validations (pull_request_review.rb:62-76).
fn review_errors(n: &NewComment, reviews: &[Review], pull: &PullRequest) -> Vec<Invalid> {
    let mut out = Vec::new();
    // one_pending_review_per_user_and_pull_request (:1833).
    if reviews.iter().any(|r| r.pull == pull.id && r.user == n.actor.user && r.state == ReviewState::Pending) {
        out.push(Invalid::new(Resource::Review, "user_id", "can only have one pending review per pull request"));
    }
    // validate_pull_request_lock (:1861).
    if n.conversation_locked && !n.actor.can_push {
        out.push(Invalid::new(Resource::Review, "base", "lock prevents review"));
    }
    // ensure_creator_is_not_blocked (:1895).
    if n.actor.blocked {
        out.push(Invalid::new(Resource::Review, "user", "is blocked"));
    }
    out
}

/// The first record with errors wins (pull_comments.rb:322-326).
fn first_failing(groups: [Vec<Invalid>; 3]) -> Result<(), ReviewCommentError> {
    match groups.into_iter().find(|g| !g.is_empty()) {
        Some(g) => Err(ReviewCommentError::Invalid(g)),
        None => Ok(()),
    }
}

/// Creates a thread with its first comment, or a reply.
pub async fn create<P, C, D>(
    pulls: &P,
    store: &C,
    diffs: &D,
    pull: &PullRequest,
    n: NewComment,
) -> Result<(Thread, Comment), ReviewCommentError>
where
    P: PullStore,
    C: CommentStore,
    D: DiffSource,
{
    let repo = pull.repo;
    let end = n.commit_id.clone().unwrap_or_else(|| pull.head.sha.clone());
    // PullRequest::Comparison.find(start: merge_base, end: end_commit_oid).
    if end != pull.head.sha && !diffs.commits(repo, &pull.base.sha, &pull.head.sha).await?.contains(&end) {
        return Err(ReviewCommentError::CommitNotInPull);
    }
    let merge_base = diffs.merge_base(repo, &pull.base.sha, &end).await?.ok_or(ReviewCommentError::CommitNotInPull)?;
    let reviews = pulls.reviews(pull.id).await?;

    let (thread, reply_to, thread_errors, reply_thread) = match &n.target {
        Target::New(req) => {
            let diff = diffs.diff(repo, &merge_base, &end).await?;
            let (placement, errors) = match place(&diff, req) {
                Ok(p) => (p, Vec::new()),
                Err(e) => (Default::default(), e),
            };
            let line = placement.line;
            let thread = Thread {
                id: ReviewThreadId(0),
                repo,
                pull: pull.id,
                pull_number: pull.number,
                review: None,
                subject_type: placement.subject_type,
                path: placement.path,
                commit_id: end.clone(),
                original_commit_id: end.clone(),
                original_base_commit_id: Some(merge_base.clone()),
                position: placement.position,
                original_position: placement.position,
                diff_hunk: placement.diff_hunk,
                left_blob: placement.left_blob,
                line,
                original_line: line,
                start_line: placement.start_line,
                original_start_line: placement.start_line,
                start_side: placement.start_side,
                start_position_offset: placement.start_position_offset,
                resolved: false,
                outdated: false,
            };
            (Some(thread), None, errors, None)
        }
        Target::Reply(parent) => {
            let thread = store.thread(parent.thread).await?.ok_or(ReviewCommentError::NotFound)?;
            // build_reply: replies point at the thread's first comment
            // (pull_request_review_thread.rb:191, comment.rb:934).
            let first = store.thread_comments(thread.id).await?.into_iter().next().ok_or(ReviewCommentError::NotFound)?;
            // Legacy threads (no review) skip the reply check.
            let reply = thread
                .review
                .and_then(|id| reviews.iter().find(|r| r.id == id))
                .map(|r| (r.state != ReviewState::Pending, r.user));
            (None, Some(first.id), Vec::new(), reply)
        }
    };

    first_failing([comment_errors(&n, reply_thread), thread_errors, review_errors(&n, &reviews, pull)])?;

    let mut review = Review {
        id: store.next_review_id().await?,
        pull: pull.id,
        user: n.actor.user,
        state: ReviewState::Pending,
        body: None,
        head_sha: end,
        merge_base_sha: Some(merge_base),
        comment_count: 0,
    };
    let thread = thread.map(|mut t| {
        t.review = Some(review.id);
        t
    });
    let comment = Comment {
        id: ReviewCommentId(0),
        repo,
        pull: pull.id,
        thread: match &n.target {
            Target::Reply(p) => p.thread,
            Target::New(_) => ReviewThreadId(0),
        },
        review: review.id,
        user: n.actor.user,
        body: n.body,
        state: CommentState::Submitted,
        reply_to,
        created_at: n.now,
        updated_at: n.now,
        user_hidden: false,
    };
    let saved = store.create(thread, comment).await?;
    // review.comment! submits the single-comment review.
    review.state = ReviewState::Commented;
    review.comment_count = 1;
    pulls.save_review(&review).await?;
    Ok(saved)
}

impl NewComment {
    /// Adds this comment as a new thread of an existing review: the
    /// `comments` of pulls/create-review (pull_request_reviews.rb:29,
    /// `build_review_comments`).
    ///
    /// # Parameters:
    /// - `store`: the review comment store.
    /// - `diffs`: git reads for placing the thread.
    /// - `pull`: the pull request.
    /// - `review`: the review, already saved.
    ///
    /// # Note
    /// The comment is pending while the review is (published by
    /// [`Comment::submit_pending`]), submitted otherwise. Validations are the
    /// comment's and the thread's; the review was validated when it was
    /// built. Replies are not part of create-review.
    ///
    /// # Returns
    /// Ok() and the saved thread and comment on success, Err() otherwise.
    ///
    /// # Errors
    /// `Invalid` when the comment or its place is invalid, `CommitNotInPull`
    /// for a commit outside the pull request, `NotFound` for a reply target,
    /// and storage or git failures.
    pub async fn add_to_review<C, D>(
        self,
        store: &C,
        diffs: &D,
        pull: &PullRequest,
        review: &Review,
    ) -> Result<(Thread, Comment), ReviewCommentError>
    where
        C: CommentStore,
        D: DiffSource,
    {
        let n = self;
        let Target::New(req) = &n.target else { return Err(ReviewCommentError::NotFound) };
        let repo = pull.repo;
        let end = n.commit_id.clone().unwrap_or_else(|| review.head_sha.clone());
        if end != pull.head.sha && !diffs.commits(repo, &pull.base.sha, &pull.head.sha).await?.contains(&end) {
            return Err(ReviewCommentError::CommitNotInPull);
        }
        let merge_base = diffs.merge_base(repo, &pull.base.sha, &end).await?.ok_or(ReviewCommentError::CommitNotInPull)?;
        let diff = diffs.diff(repo, &merge_base, &end).await?;
        let (placement, thread_errors) = match place(&diff, req) {
            Ok(p) => (p, Vec::new()),
            Err(e) => (Default::default(), e),
        };
        first_failing([comment_errors(&n, None), thread_errors, Vec::new()])?;
        let line = placement.line;
        let thread = Thread {
            id: ReviewThreadId(0),
            repo,
            pull: pull.id,
            pull_number: pull.number,
            review: Some(review.id),
            subject_type: placement.subject_type,
            path: placement.path,
            commit_id: end.clone(),
            original_commit_id: end,
            original_base_commit_id: Some(merge_base),
            position: placement.position,
            original_position: placement.position,
            diff_hunk: placement.diff_hunk,
            left_blob: placement.left_blob,
            line,
            original_line: line,
            start_line: placement.start_line,
            original_start_line: placement.start_line,
            start_side: placement.start_side,
            start_position_offset: placement.start_position_offset,
            resolved: false,
            outdated: false,
        };
        let state = if review.state == ReviewState::Pending { CommentState::Pending } else { CommentState::Submitted };
        let comment = Comment {
            id: ReviewCommentId(0),
            repo,
            pull: pull.id,
            thread: ReviewThreadId(0),
            review: review.id,
            user: n.actor.user,
            body: n.body,
            state,
            reply_to: None,
            created_at: n.now,
            updated_at: n.now,
            user_hidden: false,
        };
        Ok(store.create(Some(thread), comment).await?)
    }
}

impl Comment {
    /// Publishes a review's pending comments when the review is submitted
    /// (`PullRequestReview#submit` → `comments.each(&:submit)`).
    ///
    /// # Parameters:
    /// - `store`: the review comment store.
    /// - `pull`: the pull request.
    /// - `review`: the submitted review.
    /// - `now`: the new timestamps of the published comments.
    ///
    /// # Returns
    /// Ok() and how many comments were published on success, Err() otherwise.
    ///
    /// # Errors
    /// When the store fails.
    pub async fn submit_pending<C: CommentStore>(
        store: &C,
        pull: &PullRequest,
        review: &Review,
        now: UnixTime,
    ) -> Result<usize, ReviewCommentError> {
        let mut n = 0;
        for mut c in store.pull_comments(pull.id).await?.into_iter().filter(|c| c.review == review.id && c.is_pending()) {
            c.state = CommentState::Submitted;
            c.created_at = now;
            c.updated_at = now;
            store.update_comment(c).await?;
            n += 1;
        }
        Ok(n)
    }
}

/// `update_body` with the update validations (body presence and size).
/// `updated_at` moves only when the body changes.
pub async fn update_body<C: CommentStore>(
    store: &C,
    mut comment: Comment,
    body: String,
    now: UnixTime,
) -> Result<Comment, ReviewCommentError> {
    if body == comment.body {
        return Ok(comment);
    }
    let mut errors = Vec::new();
    body_errors(&body, &mut errors);
    if !errors.is_empty() {
        return Err(ReviewCommentError::Invalid(errors));
    }
    comment.body = body;
    comment.updated_at = now;
    store.update_comment(comment.clone()).await?;
    Ok(comment)
}

/// `comment.destroy`.
pub async fn delete<C: CommentStore>(store: &C, comment: &Comment) -> Result<(), ReviewCommentError> {
    if store.delete_comment(comment.id).await? {
        Ok(())
    } else {
        Err(ReviewCommentError::NotFound)
    }
}

/// `Reaction.react`: the existing row when the user already reacted with
/// this emotion (`exists?`), else a new one (`created?`).
pub async fn react<C: CommentStore>(
    store: &C,
    comment: ReviewCommentId,
    user: UserId,
    emotion: Emotion,
    now: UnixTime,
) -> Result<(Reaction, bool), ReviewCommentError> {
    let r = Reaction { id: ReactionId(0), comment, user, emotion, created_at: now, user_hidden: false };
    Ok(store.react(r).await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::{Diff, DiffEntry};
    use crate::memory::{MemComments, MemDiffs};
    use crate::model::Side;
    use gitvault_core::ids::RepoId;
    use gitvault_issues::ids::{IssueId, IssueNumber, PullRequestId};
    use gitvault_pulls::memory::MemPullStore;
    use gitvault_pulls::model::{BranchSide, ReviewableState};

    fn oid(c: char) -> Oid {
        Oid::new(&c.to_string().repeat(40)).unwrap()
    }

    fn pull() -> PullRequest {
        let side = |sha, r: &str| BranchSide {
            repo: RepoId::new(1),
            owner_login: Some("octo".into()),
            ref_name: r.into(),
            sha,
        };
        PullRequest {
            id: PullRequestId(7),
            issue_id: IssueId(70),
            number: IssueNumber(3),
            repo: RepoId::new(1).unwrap(),
            author: UserId(1),
            title: "t".into(),
            body: None,
            base: side(oid('a'), "main"),
            head: side(oid('c'), "topic"),
            reviewable_state: ReviewableState::Ready,
            issue_open: true,
            merged: None,
            fork_collab_allowed: false,
            mergeable: None,
            merge_commit_sha: None,
        }
    }

    fn setup() -> (MemPullStore, MemComments, MemDiffs, PullRequest) {
        let p = pull();
        let diffs = MemDiffs::default();
        let repo = p.repo;
        diffs.set_commits(repo, &oid('a'), &oid('c'), vec![oid('b'), oid('c')]);
        diffs.set_merge_base(repo, &oid('a'), &oid('c'), oid('a'));
        diffs.set_merge_base(repo, &oid('a'), &oid('b'), oid('a'));
        diffs.set_diff(repo, Diff {
            base: oid('a'),
            head: oid('c'),
            entries: vec![DiffEntry::from_patch("a.txt", None, Some("@@ -1,2 +1,3 @@\n one\n+new\n two"))],
        });
        (MemPullStore::default(), MemComments::default(), diffs, p)
    }

    fn new(user: u64, target: Target) -> NewComment {
        NewComment {
            actor: Actor { user: UserId(user), can_push: false, blocked: false },
            body: "looks good".into(),
            commit_id: None,
            target,
            conversation_locked: false,
            now: 100,
        }
    }

    fn line(n: i64) -> Target {
        Target::New(Request::Line { path: Some("a.txt".into()), line: n, side: Side::Right, start: None })
    }

    #[tokio::test]
    async fn creates_a_thread_and_a_submitted_review() {
        let (pulls, store, diffs, p) = setup();
        let (t, c) = create(&pulls, &store, &diffs, &p, new(2, line(2))).await.unwrap();
        assert_eq!((t.position, t.line, t.diff_hunk.as_deref()), (Some(2), Some(2), Some("@@ -1,2 +1,3 @@\n one\n+new")));
        assert_eq!(c.state, CommentState::Submitted);
        let reviews = pulls.reviews(p.id).await.unwrap();
        assert_eq!(reviews.len(), 1);
        assert_eq!((reviews[0].state, reviews[0].comment_count), (ReviewState::Commented, 1));
        assert_eq!(t.review, Some(reviews[0].id));
        // The comparison the thread was placed on: merge base to head.
        assert_eq!((t.original_base_commit_id.clone(), t.original_commit_id.clone()), (Some(oid('a')), p.head.sha.clone()));
    }

    #[tokio::test]
    async fn commit_outside_the_pull_is_refused() {
        let (pulls, store, diffs, p) = setup();
        let mut n = new(2, line(2));
        n.commit_id = Some(oid('d'));
        assert_eq!(create(&pulls, &store, &diffs, &p, n).await, Err(ReviewCommentError::CommitNotInPull));
    }

    #[tokio::test]
    async fn comment_errors_hide_thread_errors() {
        let (pulls, store, diffs, p) = setup();
        let mut n = new(2, line(9));
        n.body = " ".into();
        let Err(ReviewCommentError::Invalid(e)) = create(&pulls, &store, &diffs, &p, n).await else { panic!() };
        assert_eq!(e, vec![Invalid::new(Resource::Comment, "body", "can't be blank")]);
        let Err(ReviewCommentError::Invalid(e)) = create(&pulls, &store, &diffs, &p, new(2, line(9))).await else {
            panic!()
        };
        assert_eq!(e[0], Invalid::new(Resource::Thread, "line", "must be part of the diff"));
    }

    #[tokio::test]
    async fn a_pending_review_blocks_the_shortcut() {
        let (pulls, store, diffs, p) = setup();
        pulls
            .save_review(&Review {
                id: gitvault_pulls::reviews::ReviewId(50),
                pull: p.id,
                user: UserId(2),
                state: ReviewState::Pending,
                body: None,
                head_sha: oid('c'),
                merge_base_sha: None,
                comment_count: 0,
            })
            .await
            .unwrap();
        let Err(ReviewCommentError::Invalid(e)) = create(&pulls, &store, &diffs, &p, new(2, line(2))).await else {
            panic!()
        };
        assert_eq!(e, vec![Invalid::new(Resource::Review, "user_id", "can only have one pending review per pull request")]);
    }

    #[tokio::test]
    async fn replies_point_at_the_root_and_deleting_the_root_reparents() {
        let (pulls, store, diffs, p) = setup();
        let (_, root) = create(&pulls, &store, &diffs, &p, new(2, line(2))).await.unwrap();
        let (_, r1) = create(&pulls, &store, &diffs, &p, new(3, Target::Reply(root.clone()))).await.unwrap();
        let (_, r2) = create(&pulls, &store, &diffs, &p, new(4, Target::Reply(r1.clone()))).await.unwrap();
        assert_eq!((r1.reply_to, r2.reply_to), (Some(root.id), Some(root.id)));
        delete(&store, &root).await.unwrap();
        let left = store.comments();
        assert_eq!(left.iter().map(|c| c.reply_to).collect::<Vec<_>>(), vec![None, Some(r1.id)]);
        delete(&store, &r1).await.unwrap();
        delete(&store, &r2).await.unwrap();
        assert!(store.threads().is_empty());
    }

    #[tokio::test]
    async fn locked_conversations_need_push() {
        let (pulls, store, diffs, p) = setup();
        let mut n = new(2, line(2));
        n.conversation_locked = true;
        let Err(ReviewCommentError::Invalid(e)) = create(&pulls, &store, &diffs, &p, n.clone()).await else { panic!() };
        assert_eq!(e, vec![Invalid::new(Resource::Comment, "base", "lock prevents comment")]);
        n.actor.can_push = true;
        assert!(create(&pulls, &store, &diffs, &p, n).await.is_ok());
    }

    #[tokio::test]
    async fn edits_and_reactions() {
        let (pulls, store, diffs, p) = setup();
        let (_, c) = create(&pulls, &store, &diffs, &p, new(2, line(2))).await.unwrap();
        let same = update_body(&store, c.clone(), c.body.clone(), 500).await.unwrap();
        assert_eq!(same.updated_at, 100);
        let e = update_body(&store, c.clone(), "".into(), 500).await.unwrap_err();
        assert_eq!(e, ReviewCommentError::Invalid(vec![Invalid::new(Resource::Comment, "body", "can't be blank")]));
        assert_eq!(update_body(&store, c.clone(), "new".into(), 500).await.unwrap().updated_at, 500);
        let (r, created) = react(&store, c.id, UserId(3), Emotion::Heart, 1).await.unwrap();
        assert!(created);
        let (again, created) = react(&store, c.id, UserId(3), Emotion::Heart, 2).await.unwrap();
        assert!(!created);
        assert_eq!(again.id, r.id);
    }
}
