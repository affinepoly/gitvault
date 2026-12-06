//! Commit comment reactions (legacy `CommitCommentReaction`, the
//! `commit_comment_reactions` table; `has_many :reactions`, cc.rb:45).
//!
//! The emotion set, labels and rollup shape are the issue domain's:
//! [`gitvault_timeline::reaction::Emotion`] and
//! [`gitvault_timeline::reaction::ReactionCounts`].

use std::collections::BTreeMap;

pub use gitvault_timeline::ids::ReactionId;
pub use gitvault_timeline::reaction::{Emotion, ReactStatus, ReactionCounts, Rollup};
use gitvault_timeline::ids::UserId;

use crate::model::CommitCommentId;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitCommentReaction {
    pub id: ReactionId,
    pub comment: CommitCommentId,
    pub user: UserId,
    pub emotion: Emotion,
    /// Unix seconds.
    pub created_at: i64,
    /// `user_hidden`: the reacting user is spammy (`not_spammy` scope,
    /// app/api/repository_commit_comment_reactions.rb:20).
    pub user_hidden: bool,
}

/// `reactions_count` (packages/issues/app/models/reaction/summary.rb:27-41):
/// spammy users' reactions are left out when the spamminess check is on.
pub fn counts<'a>(reactions: impl IntoIterator<Item = &'a CommitCommentReaction>, spamminess_check: bool) -> ReactionCounts {
    let mut m = BTreeMap::new();
    for r in reactions {
        if spamminess_check && r.user_hidden {
            continue;
        }
        *m.entry(r.emotion).or_insert(0) += 1;
    }
    ReactionCounts(m)
}

/// The list endpoint's rows: not spammy, ordered by id, optionally only one
/// emotion (`reorder("id ASC")`, `where(content:)`,
/// repository_commit_comment_reactions.rb:20-23).
pub fn listed(mut all: Vec<CommitCommentReaction>, only: Option<Emotion>) -> Vec<CommitCommentReaction> {
    all.retain(|r| !r.user_hidden && only.is_none_or(|e| r.emotion == e));
    all.sort_by_key(|r| r.id);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(id: u64, e: Emotion, hidden: bool) -> CommitCommentReaction {
        CommitCommentReaction {
            id: ReactionId(id),
            comment: CommitCommentId(1),
            user: UserId(id),
            emotion: e,
            created_at: 0,
            user_hidden: hidden,
        }
    }

    #[test]
    fn rollup_and_listing() {
        let all = vec![r(3, Emotion::Heart, false), r(1, Emotion::ThumbsUp, false), r(2, Emotion::Heart, true)];
        let c = counts(&all, true);
        let roll = c.rollup("u").to_json();
        assert_eq!(
            roll,
            r#"{"url":"u","total_count":2,"+1":1,"-1":0,"laugh":0,"hooray":0,"confused":0,"heart":1,"rocket":0,"eyes":0}"#
        );
        assert_eq!(counts(&all, false).0[&Emotion::Heart], 2);
        let ids: Vec<u64> = listed(all.clone(), None).iter().map(|r| r.id.0).collect();
        assert_eq!(ids, vec![1, 3]);
        let ids: Vec<u64> = listed(all, Some(Emotion::Heart)).iter().map(|r| r.id.0).collect();
        assert_eq!(ids, vec![3]);
    }
}
