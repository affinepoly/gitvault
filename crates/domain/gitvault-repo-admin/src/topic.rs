//! Repository topics.
//!
//! Legacy: `Repository::TopicsDependency#update_topics`
//! (packages/repositories/app/models/repository/topics_dependency.rb:38),
//! `RepositoryTopic.replace` (repository_topic.rb:214) and `Topic`
//! (packages/repositories/app/models/topic.rb).

use std::future::Future;

use gitvault_core::error::StorageError;
use gitvault_core::RepoId;

use crate::events::{AdminEvent, AdminEvents};

/// `Topic::MAX_NAME_LENGTH` (topic.rb:17).
pub const MAX_NAME_LENGTH: usize = 50;
/// `RepositoryTopic::LIMIT_PER_REPOSITORY` (repository_topic.rb:15).
pub const LIMIT_PER_REPOSITORY: usize = 20;

/// The `update_topics` error for an invalid name (topics_dependency.rb:41).
pub fn invalid_name_message() -> String {
    format!(
        "must start with a lowercase letter or number, consist of {MAX_NAME_LENGTH} characters or less, and can include hyphens."
    )
}

/// The `update_topics` error for too many topics (topics_dependency.rb:50).
pub fn too_many_message() -> String {
    format!("A repository cannot have more than {LIMIT_PER_REPOSITORY} topics.")
}

/// `Topic.valid_name?` (topic.rb:296): present, at most 50 characters,
/// `NAME_REGEX = /\A[a-z0-9][a-z0-9-]*\Z/` (a final newline is allowed by `\Z`).
pub fn valid_name(name: &str) -> bool {
    if name.trim().is_empty() || name.chars().count() > MAX_NAME_LENGTH {
        return false;
    }
    let body = name.strip_suffix('\n').unwrap_or(name);
    let b = body.as_bytes();
    !b.is_empty()
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b[1..].iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// `Topic.normalize` (topic.rb:290): squish, downcase, spaces and
/// underscores to hyphens.
pub fn normalize(name: &str) -> String {
    let squished = name.split_whitespace().collect::<Vec<_>>().join(" ");
    squished.to_lowercase().replace([' ', '_'], "-")
}

/// Why a replace was refused. Each carries the legacy messages and the
/// offending names (`invalid_topic_names`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TopicError {
    Invalid { messages: Vec<String>, names: Vec<String> },
    Storage(StorageError),
}

impl From<StorageError> for TopicError {
    fn from(e: StorageError) -> Self {
        TopicError::Storage(e)
    }
}

/// Applied topics of a repository, in the order they were applied.
pub trait TopicStore: Send + Sync {
    fn list(&self, repo: RepoId) -> impl Future<Output = Result<Vec<String>, StorageError>> + Send + '_;
    /// Replaces the applied topics.
    fn set<'a>(&'a self, repo: RepoId, names: &'a [String]) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;
}

/// Checks done by `update_topics` before anything is written.
pub fn check(names: &[String]) -> Result<(), TopicError> {
    let invalid: Vec<String> = names.iter().filter(|n| !valid_name(n)).cloned().collect();
    if !invalid.is_empty() {
        return Err(TopicError::Invalid { messages: vec![invalid_name_message()], names: invalid });
    }
    if names.len() > LIMIT_PER_REPOSITORY {
        return Err(TopicError::Invalid { messages: vec![too_many_message()], names: names[LIMIT_PER_REPOSITORY..].to_vec() });
    }
    Ok(())
}

/// `update_topics` then `RepositoryTopic.replace`: topics left out are
/// removed, kept ones keep their position, new ones are appended. Names are
/// normalised and de-duplicated. Returns the applied topics.
pub async fn replace<S: TopicStore, E: AdminEvents>(
    store: &S,
    events: &E,
    repo: RepoId,
    names: &[String],
    actor_id: u64,
) -> Result<Vec<String>, TopicError> {
    check(names)?;
    let old = store.list(repo).await?;
    let mut wanted: Vec<String> = Vec::new();
    for n in names {
        let n = normalize(n);
        if valid_name(&n) && !wanted.contains(&n) {
            wanted.push(n);
        }
    }
    let mut applied: Vec<String> = old.iter().filter(|t| wanted.contains(t)).cloned().collect();
    for n in wanted {
        if !applied.contains(&n) {
            applied.push(n);
        }
    }
    store.set(repo, &applied).await?;
    if applied != old {
        events.emit(AdminEvent::TopicsReplaced { repo, actor_id });
    }
    Ok(applied)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::{MemTopics, RecordingEvents};

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| (*x).to_owned()).collect()
    }

    #[test]
    fn names() {
        assert!(valid_name("node-js-6"));
        assert!(!valid_name("-x"));
        assert!(!valid_name("Rust"));
        assert!(!valid_name(&"a".repeat(51)));
        assert_eq!(normalize("  Foo  Bar_baz "), "foo-bar-baz");
    }

    #[tokio::test]
    async fn replace_keeps_order_and_dedupes() {
        let (t, e) = (MemTopics::default(), RecordingEvents::default());
        let r = RepoId::new(1).unwrap();
        assert_eq!(replace(&t, &e, r, &s(&["b", "a"]), 1).await.unwrap(), s(&["b", "a"]));
        assert_eq!(replace(&t, &e, r, &s(&["c", "a", "a"]), 1).await.unwrap(), s(&["a", "c"]));
        assert_eq!(replace(&t, &e, r, &[], 1).await.unwrap(), Vec::<String>::new());
    }

    #[test]
    fn limits() {
        let many: Vec<String> = (0..21).map(|i| format!("t{i}")).collect();
        assert_eq!(check(&many), Err(TopicError::Invalid { messages: vec![too_many_message()], names: s(&["t20"]) }));
        assert_eq!(check(&s(&["ok", "Bad"])), Err(TopicError::Invalid { messages: vec![invalid_name_message()], names: s(&["Bad"]) }));
    }
}
