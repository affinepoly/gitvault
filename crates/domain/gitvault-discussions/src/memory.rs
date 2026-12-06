//! In-memory `DiscussionStore`. One `Mutex` over all state makes every
//! method atomic.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::{ready, Future};
use std::sync::Mutex;

use crate::category::{slug_for_name, too_many_message, Category, CategorySpec};
use crate::comment::Comment;
use crate::discussion::Discussion;
use crate::error::DiscussionError;
use crate::ids::{CategoryId, CommentId, DiscussionId, IssueNumber, OrgId, PollId, PollOptionId, RepoId, UserId};
use crate::poll::{Poll, PollOption, PollSpec};
use crate::store::DiscussionStore;

type R<T> = Result<T, DiscussionError>;

#[derive(Default)]
struct State {
    next_id: u64,
    categories: BTreeMap<CategoryId, Category>,
    discussions: BTreeMap<DiscussionId, Discussion>,
    comments: BTreeMap<CommentId, Comment>,
    upvotes: BTreeSet<(DiscussionId, UserId)>,
    polls: BTreeMap<DiscussionId, Poll>,
    poll_votes: BTreeSet<(DiscussionId, UserId)>,
    category_pins: BTreeMap<DiscussionId, CategoryId>,
    spotlights: Vec<(RepoId, DiscussionId)>,
    org_repos: HashMap<OrgId, RepoId>,
}

impl State {
    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
}

#[derive(Default)]
pub struct MemDiscussionStore(Mutex<State>);

impl MemDiscussionStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn with<T>(&self, f: impl FnOnce(&mut State) -> R<T>) -> impl Future<Output = R<T>> + Send + 'static
    where
        T: Send + 'static,
    {
        let mut s = self.0.lock().expect("store lock");
        ready(f(&mut s))
    }
}

fn taken(field: &'static str) -> DiscussionError {
    DiscussionError::invalid(field, "has already been taken")
}

fn apply_spec(c: &mut Category, spec: CategorySpec) {
    c.slug = slug_for_name(&spec.name);
    c.name = spec.name;
    c.emoji = spec.emoji;
    c.description = spec.description;
    c.supports_mark_as_answer = spec.supports_mark_as_answer;
    c.supports_announcements = spec.supports_announcements;
    c.supports_polls = spec.supports_polls;
}

fn slug_clash(s: &State, repo: RepoId, slug: &str, except: Option<CategoryId>) -> bool {
    s.categories
        .values()
        .any(|c| c.repo == repo && Some(c.id) != except && c.slug.to_lowercase() == slug.to_lowercase())
}

impl DiscussionStore for MemDiscussionStore {
    fn create_category<'a>(&'a self, repo: RepoId, spec: CategorySpec, max: usize, now: i64) -> impl Future<Output = R<Category>> + Send + 'a {
        self.with(move |s| {
            if s.categories.values().filter(|c| c.repo == repo).count() >= max {
                return Err(DiscussionError::invalid("repository", too_many_message(max)));
            }
            if slug_clash(s, repo, &slug_for_name(&spec.name), None) {
                return Err(taken("slug"));
            }
            let mut c = Category {
                id: CategoryId(s.id()),
                repo,
                name: String::new(),
                slug: String::new(),
                emoji: String::new(),
                description: None,
                supports_mark_as_answer: false,
                supports_announcements: false,
                supports_polls: false,
                deleting: false,
                created_at: now,
                updated_at: now,
            };
            apply_spec(&mut c, spec);
            s.categories.insert(c.id, c.clone());
            Ok(c)
        })
    }

    fn update_category<'a>(&'a self, id: CategoryId, spec: CategorySpec, now: i64) -> impl Future<Output = R<Category>> + Send + 'a {
        self.with(move |s| {
            let repo = s.categories.get(&id).ok_or(DiscussionError::NotFound)?.repo;
            if slug_clash(s, repo, &slug_for_name(&spec.name), Some(id)) {
                return Err(taken("slug"));
            }
            let c = s.categories.get_mut(&id).expect("checked");
            apply_spec(c, spec);
            c.updated_at = now;
            Ok(c.clone())
        })
    }

    fn delete_category<'a>(&'a self, id: CategoryId) -> impl Future<Output = R<()>> + Send + 'a {
        self.with(move |s| {
            s.categories.remove(&id).ok_or(DiscussionError::NotFound)?;
            s.category_pins.retain(|_, c| *c != id);
            Ok(())
        })
    }

    fn category<'a>(&'a self, id: CategoryId) -> impl Future<Output = R<Option<Category>>> + Send + 'a {
        self.with(move |s| Ok(s.categories.get(&id).cloned()))
    }

    fn list_categories<'a>(&'a self, repo: RepoId) -> impl Future<Output = R<Vec<Category>>> + Send + 'a {
        self.with(move |s| Ok(s.categories.values().filter(|c| c.repo == repo).cloned().collect()))
    }

    fn insert_discussion<'a>(&'a self, mut d: Discussion) -> impl Future<Output = R<Discussion>> + Send + 'a {
        self.with(move |s| {
            if s.discussions.values().any(|x| x.repo == d.repo && x.number == d.number) {
                return Err(taken("number"));
            }
            d.id = DiscussionId(s.id());
            s.discussions.insert(d.id, d.clone());
            Ok(d)
        })
    }

    fn discussion<'a>(&'a self, repo: RepoId, number: IssueNumber) -> impl Future<Output = R<Option<Discussion>>> + Send + 'a {
        self.with(move |s| Ok(s.discussions.values().find(|d| d.repo == repo && d.number == number).cloned()))
    }

    fn discussion_by_id<'a>(&'a self, id: DiscussionId) -> impl Future<Output = R<Option<Discussion>>> + Send + 'a {
        self.with(move |s| Ok(s.discussions.get(&id).cloned()))
    }

    fn save_discussion<'a>(&'a self, d: &'a Discussion) -> impl Future<Output = R<()>> + Send + 'a {
        let d = d.clone();
        self.with(move |s| {
            let slot = s.discussions.get_mut(&d.id).ok_or(DiscussionError::NotFound)?;
            *slot = d;
            Ok(())
        })
    }

    fn list_discussions<'a>(&'a self, repo: RepoId) -> impl Future<Output = R<Vec<Discussion>>> + Send + 'a {
        self.with(move |s| {
            let mut v: Vec<Discussion> = s.discussions.values().filter(|d| d.repo == repo).cloned().collect();
            v.sort_by_key(|d| (d.created_at, d.id));
            Ok(v)
        })
    }

    fn delete_discussion<'a>(&'a self, id: DiscussionId) -> impl Future<Output = R<()>> + Send + 'a {
        self.with(move |s| {
            s.discussions.remove(&id).ok_or(DiscussionError::NotFound)?;
            s.comments.retain(|_, c| c.discussion != id);
            s.upvotes.retain(|(d, _)| *d != id);
            s.polls.remove(&id);
            s.poll_votes.retain(|(d, _)| *d != id);
            s.category_pins.remove(&id);
            s.spotlights.retain(|(_, d)| *d != id);
            Ok(())
        })
    }

    fn insert_comment<'a>(&'a self, mut c: Comment) -> impl Future<Output = R<Comment>> + Send + 'a {
        self.with(move |s| {
            let d = s.discussions.get_mut(&c.discussion).ok_or(DiscussionError::NotFound)?;
            d.comment_count += 1;
            c.id = CommentId(s.id());
            if let Some(p) = c.parent.and_then(|p| s.comments.get_mut(&p)) {
                p.reply_count += 1;
            }
            s.comments.insert(c.id, c.clone());
            Ok(c)
        })
    }

    fn comment<'a>(&'a self, id: CommentId) -> impl Future<Output = R<Option<Comment>>> + Send + 'a {
        self.with(move |s| Ok(s.comments.get(&id).cloned()))
    }

    fn save_comment<'a>(&'a self, c: &'a Comment) -> impl Future<Output = R<()>> + Send + 'a {
        let c = c.clone();
        self.with(move |s| {
            let slot = s.comments.get_mut(&c.id).ok_or(DiscussionError::NotFound)?;
            *slot = c;
            Ok(())
        })
    }

    fn list_comments<'a>(&'a self, discussion: DiscussionId) -> impl Future<Output = R<Vec<Comment>>> + Send + 'a {
        self.with(move |s| {
            let mut v: Vec<Comment> = s.comments.values().filter(|c| c.discussion == discussion).cloned().collect();
            v.sort_by_key(|c| (c.created_at, c.id));
            Ok(v)
        })
    }

    fn delete_comment<'a>(&'a self, id: CommentId) -> impl Future<Output = R<()>> + Send + 'a {
        self.with(move |s| {
            let c = s.comments.remove(&id).ok_or(DiscussionError::NotFound)?;
            let replies: Vec<CommentId> = s.comments.values().filter(|r| r.parent == Some(id)).map(|r| r.id).collect();
            for r in &replies {
                s.comments.remove(r);
            }
            if let Some(p) = c.parent.and_then(|p| s.comments.get_mut(&p)) {
                p.reply_count = p.reply_count.saturating_sub(1);
            }
            if let Some(d) = s.discussions.get_mut(&c.discussion) {
                d.comment_count = d.comment_count.saturating_sub(1 + replies.len() as u64);
            }
            Ok(())
        })
    }

    fn set_upvote<'a>(&'a self, discussion: DiscussionId, user: UserId, on: bool) -> impl Future<Output = R<bool>> + Send + 'a {
        self.with(move |s| {
            let changed = if on { s.upvotes.insert((discussion, user)) } else { s.upvotes.remove(&(discussion, user)) };
            let count = s.upvotes.iter().filter(|(d, _)| *d == discussion).count() as u64;
            s.discussions.get_mut(&discussion).ok_or(DiscussionError::NotFound)?.upvote_count = count;
            Ok(changed)
        })
    }

    fn has_upvoted<'a>(&'a self, discussion: DiscussionId, user: UserId) -> impl Future<Output = R<bool>> + Send + 'a {
        self.with(move |s| Ok(s.upvotes.contains(&(discussion, user))))
    }

    fn insert_poll<'a>(&'a self, discussion: DiscussionId, spec: PollSpec) -> impl Future<Output = R<Poll>> + Send + 'a {
        self.with(move |s| {
            if s.polls.contains_key(&discussion) {
                return Err(taken("poll"));
            }
            let id = PollId(s.id());
            let options = spec
                .options
                .into_iter()
                .map(|o| PollOption { id: PollOptionId(s.id()), option: o, vote_count: 0 })
                .collect();
            let p = Poll { id, discussion, question: spec.question, options, total_vote_count: 0 };
            s.polls.insert(discussion, p.clone());
            Ok(p)
        })
    }

    fn poll<'a>(&'a self, discussion: DiscussionId) -> impl Future<Output = R<Option<Poll>>> + Send + 'a {
        self.with(move |s| Ok(s.polls.get(&discussion).cloned()))
    }

    fn add_poll_vote<'a>(&'a self, discussion: DiscussionId, option: PollOptionId, user: UserId) -> impl Future<Output = R<Poll>> + Send + 'a {
        self.with(move |s| {
            let p = s.polls.get_mut(&discussion).ok_or(DiscussionError::NotFound)?;
            let o = p.options.iter_mut().find(|o| o.id == option).ok_or(DiscussionError::NotFound)?;
            if s.poll_votes.contains(&(discussion, user)) {
                return Err(DiscussionError::invalid("user", "has already voted on this poll"));
            }
            o.vote_count += 1;
            p.total_vote_count += 1;
            s.poll_votes.insert((discussion, user));
            Ok(p.clone())
        })
    }

    fn pin_to_category<'a>(&'a self, discussion: DiscussionId, category: CategoryId) -> impl Future<Output = R<()>> + Send + 'a {
        self.with(move |s| {
            if s.category_pins.get(&discussion) == Some(&category) {
                return Err(DiscussionError::invalid("discussion", "is already pinned to this category"));
            }
            s.category_pins.insert(discussion, category);
            Ok(())
        })
    }

    fn unpin_from_category<'a>(&'a self, discussion: DiscussionId) -> impl Future<Output = R<bool>> + Send + 'a {
        self.with(move |s| Ok(s.category_pins.remove(&discussion).is_some()))
    }

    fn category_pins<'a>(&'a self, category: CategoryId) -> impl Future<Output = R<Vec<DiscussionId>>> + Send + 'a {
        self.with(move |s| Ok(s.category_pins.iter().filter(|(_, c)| **c == category).map(|(d, _)| *d).collect()))
    }

    fn spotlight<'a>(&'a self, repo: RepoId, discussion: DiscussionId, limit: usize) -> impl Future<Output = R<()>> + Send + 'a {
        self.with(move |s| {
            if s.spotlights.iter().any(|(_, d)| *d == discussion) {
                return Err(taken("discussion"));
            }
            if s.spotlights.iter().filter(|(r, _)| *r == repo).count() >= limit {
                return Err(DiscussionError::invalid("other_repo_spotlights_count", format!("must be less than {limit}")));
            }
            s.spotlights.push((repo, discussion));
            Ok(())
        })
    }

    fn unspotlight<'a>(&'a self, discussion: DiscussionId) -> impl Future<Output = R<bool>> + Send + 'a {
        self.with(move |s| {
            let before = s.spotlights.len();
            s.spotlights.retain(|(_, d)| *d != discussion);
            Ok(s.spotlights.len() != before)
        })
    }

    fn spotlights<'a>(&'a self, repo: RepoId) -> impl Future<Output = R<Vec<DiscussionId>>> + Send + 'a {
        self.with(move |s| Ok(s.spotlights.iter().filter(|(r, _)| *r == repo).map(|(_, d)| *d).collect()))
    }

    fn set_org_repo<'a>(&'a self, org: OrgId, repo: RepoId) -> impl Future<Output = R<()>> + Send + 'a {
        self.with(move |s| {
            if s.org_repos.contains_key(&org) {
                return Err(taken("organization"));
            }
            if s.org_repos.values().any(|r| *r == repo) {
                return Err(taken("repository"));
            }
            s.org_repos.insert(org, repo);
            Ok(())
        })
    }

    fn org_repo<'a>(&'a self, org: OrgId) -> impl Future<Output = R<Option<RepoId>>> + Send + 'a {
        self.with(move |s| Ok(s.org_repos.get(&org).copied()))
    }
}
