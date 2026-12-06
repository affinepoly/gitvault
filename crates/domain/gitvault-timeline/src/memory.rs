//! In-memory adapters. Thread-safe; ids are assigned sequentially from 1.

use std::collections::BTreeMap;
use std::future::{ready, Future};
use std::sync::Mutex;

use crate::comment::{edits_for_body_change, CommentEdit, IssueComment, Minimized, NewComment};
use crate::error::TimelineError;
use crate::event::{truncate_ref, EventPayload, IssueEvent, NewEvent};
use crate::ids::{CommentEditId, CommentId, IssueEventId, IssueId, ReactionId, Timestamp, UserId};
use crate::ports::{CommentStore, EventStore, ReactionStore};
use crate::reaction::{Emotion, ReactStatus, Reaction, ReactionSubject};

#[derive(Default)]
struct Comments {
    rows: BTreeMap<CommentId, IssueComment>,
    edits: Vec<CommentEdit>,
    next: u64,
    next_edit: u64,
}

#[derive(Default)]
pub struct MemComments(Mutex<Comments>);

impl CommentStore for MemComments {
    fn insert<'a>(&'a self, c: &'a NewComment) -> impl Future<Output = Result<IssueComment, TimelineError>> + Send + 'a {
        let mut g = self.0.lock().unwrap();
        g.next += 1;
        let row = IssueComment {
            id: CommentId(g.next),
            issue_id: c.issue_id,
            repo_id: c.repo_id,
            user_id: Some(c.user_id),
            body: c.body.clone(),
            created_at: c.at,
            updated_at: c.at,
            minimized: Minimized::default(),
        };
        g.rows.insert(row.id, row.clone());
        ready(Ok(row))
    }

    fn get(&self, id: CommentId) -> impl Future<Output = Result<IssueComment, TimelineError>> + Send + '_ {
        ready(self.0.lock().unwrap().rows.get(&id).cloned().ok_or(TimelineError::NotFound))
    }

    fn list_for_issue(&self, issue: IssueId) -> impl Future<Output = Result<Vec<IssueComment>, TimelineError>> + Send + '_ {
        ready(Ok(self.0.lock().unwrap().rows.values().filter(|c| c.issue_id == issue).cloned().collect()))
    }

    fn update_body<'a>(
        &'a self,
        id: CommentId,
        body: &'a str,
        editor: Option<UserId>,
        now: Timestamp,
    ) -> impl Future<Output = Result<IssueComment, TimelineError>> + Send + 'a {
        let mut g = self.0.lock().unwrap();
        let res = (|| {
            let current = g.rows.get(&id).cloned().ok_or(TimelineError::NotFound)?;
            let has_history = g.edits.iter().any(|e| e.comment_id == id);
            for (editor_id, edited_at, diff) in edits_for_body_change(&current, has_history, body, editor, now) {
                g.next_edit += 1;
                let eid = CommentEditId(g.next_edit);
                g.edits.push(CommentEdit {
                    id: eid,
                    comment_id: id,
                    editor_id,
                    edited_at,
                    diff,
                    deleted_at: None,
                    deleted_by: None,
                });
            }
            let row = g.rows.get_mut(&id).expect("checked above");
            row.body = body.to_owned();
            row.updated_at = now;
            Ok(row.clone())
        })();
        ready(res)
    }

    fn edits(&self, id: CommentId) -> impl Future<Output = Result<Vec<CommentEdit>, TimelineError>> + Send + '_ {
        ready(Ok(self.0.lock().unwrap().edits.iter().filter(|e| e.comment_id == id).cloned().collect()))
    }

    fn set_minimized(&self, id: CommentId, m: Minimized) -> impl Future<Output = Result<(), TimelineError>> + Send + '_ {
        let mut g = self.0.lock().unwrap();
        ready(match g.rows.get_mut(&id) {
            Some(r) => {
                r.minimized = m;
                Ok(())
            }
            None => Err(TimelineError::NotFound),
        })
    }
}

#[derive(Default)]
struct Reactions {
    rows: Vec<Reaction>,
    next: u64,
}

#[derive(Default)]
pub struct MemReactions(Mutex<Reactions>);

impl MemReactions {
    /// Marks a user's reactions as `user_hidden` (spammy).
    pub fn hide_user(&self, user: UserId) {
        for r in self.0.lock().unwrap().rows.iter_mut().filter(|r| r.user_id == user) {
            r.user_hidden = true;
        }
    }
}

impl ReactionStore for MemReactions {
    fn react(
        &self,
        subject: ReactionSubject,
        user: UserId,
        emotion: Emotion,
        now: Timestamp,
    ) -> impl Future<Output = Result<(Reaction, ReactStatus), TimelineError>> + Send + '_ {
        let mut g = self.0.lock().unwrap();
        if let Some(r) = g.rows.iter().find(|r| r.subject == subject && r.user_id == user && r.emotion == emotion) {
            return ready(Ok((r.clone(), ReactStatus::Exists)));
        }
        g.next += 1;
        let r = Reaction { id: ReactionId(g.next), subject, user_id: user, emotion, created_at: now, user_hidden: false };
        g.rows.push(r.clone());
        ready(Ok((r, ReactStatus::Created)))
    }

    fn unreact(
        &self,
        subject: ReactionSubject,
        user: UserId,
        emotion: Emotion,
    ) -> impl Future<Output = Result<ReactStatus, TimelineError>> + Send + '_ {
        self.0.lock().unwrap().rows.retain(|r| !(r.subject == subject && r.user_id == user && r.emotion == emotion));
        ready(Ok(ReactStatus::Deleted))
    }

    fn list(&self, subject: ReactionSubject) -> impl Future<Output = Result<Vec<Reaction>, TimelineError>> + Send + '_ {
        ready(Ok(self.0.lock().unwrap().rows.iter().filter(|r| r.subject == subject).cloned().collect()))
    }
}

#[derive(Default)]
struct Events {
    rows: Vec<IssueEvent>,
    next: u64,
}

#[derive(Default)]
pub struct MemEvents(Mutex<Events>);

impl EventStore for MemEvents {
    fn append<'a>(&'a self, e: &'a NewEvent) -> impl Future<Output = Result<IssueEvent, TimelineError>> + Send + 'a {
        let mut g = self.0.lock().unwrap();
        g.next += 1;
        let mut payload = e.payload.clone();
        // before_save :truncate_ref_utf8 (issue_event_detail.rb:37).
        match &mut payload {
            EventPayload::Ref { ref_name: Some(r), .. } | EventPayload::Deployment { ref_name: Some(r), .. } => {
                *r = truncate_ref(r);
            }
            _ => {}
        }
        let row = IssueEvent {
            id: IssueEventId(g.next),
            issue_id: e.issue_id,
            repo_id: e.repo_id,
            actor_id: e.actor_id,
            event: e.event,
            commit_id: e.commit_id.clone(),
            commit_repo_id: e.commit_repo_id,
            created_at: e.at,
            payload,
        };
        g.rows.push(row.clone());
        ready(Ok(row))
    }

    fn list_for_issue(&self, issue: IssueId) -> impl Future<Output = Result<Vec<IssueEvent>, TimelineError>> + Send + '_ {
        ready(Ok(self.0.lock().unwrap().rows.iter().filter(|e| e.issue_id == issue).cloned().collect()))
    }
}
