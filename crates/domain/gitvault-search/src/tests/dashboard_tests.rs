//! The qualifiers the issues dashboard sends (legacy `IssueQuery`), and the
//! outbox consumer that feeds the issues index.

use std::collections::BTreeMap;
use std::sync::Mutex;

use gitvault_core::ids::RepoId;
use gitvault_core::outbox::{
    EventId, IssueAction, IssueChange, OutboxEnvelope, OutboxHandler, OutboxPayload, OutboxRecord, UnixMillis,
};

use super::fixtures::*;
use crate::backend::search;
use crate::consumer::{IssueDocuments, IssueIndexWriter, IssueIndexer};
use crate::documents::*;
use crate::memory::MemorySearchBackend;
use crate::query::{sort_expression, SearchInput, SearchType};
use crate::response::Pagination;
use crate::visibility::{ScopeOptions, Viewer};

/// In octo/public-app: mona's open PR (60), hubot's draft PR (61, mona
/// requested and assigned), mona's merged (62) and closed unmerged (63,
/// archived repository facts) PRs, an issue that mentions hubot (10); in
/// octo/secret an issue (11) only mona may read.
fn dashboard(w: &World) -> MemorySearchBackend {
    let b = MemorySearchBackend::new();
    let pr = |id: i64, issue_id: i64, author: i64, state: &str| PullRequestInput {
        id,
        issue_id,
        title: format!("pull {id}"),
        author_id: author,
        repo: repo_facts(w, 100),
        searchable: true,
        state: state.into(),
        number: issue_id,
        head_ref: format!("topic-{id}"),
        base_ref: "main".into(),
        created_at: format!("2021-01-{:02}T00:00:00Z", id - 50),
        updated_at: format!("2021-02-{:02}T00:00:00Z", 70 - id),
        reviewable_state: "ready".into(),
        ..Default::default()
    };
    let mut open = pr(60, 6, MONA, "open");
    open.total_comments = 3;
    open.reactions = BTreeMap::from([("+1".into(), 2)]);
    b.index(pull_request_document(&open).unwrap());
    let mut draft = pr(61, 7, HUBOT, "open");
    draft.draft = true;
    draft.reviewable_state = "draft".into();
    draft.requested_reviewer_ids = vec![MONA];
    draft.assignee_ids = vec![MONA];
    draft.labels = vec!["Needs Review".into()];
    draft.total_comments = 1;
    b.index(pull_request_document(&draft).unwrap());
    let mut merged = pr(62, 8, MONA, "closed");
    merged.merged_at = Some("2021-01-30T00:00:00Z".into());
    merged.closed_at = merged.merged_at.clone();
    b.index(pull_request_document(&merged).unwrap());
    let mut unmerged = pr(63, 9, MONA, "closed");
    unmerged.closed_at = Some("2021-01-29T00:00:00Z".into());
    unmerged.repo.archived = true;
    b.index(pull_request_document(&unmerged).unwrap());
    let mut mention = issue(w, 10, 100, "Ping");
    mention.mentioned_user_ids = vec![HUBOT];
    b.index(issue_document(&mention).unwrap());
    let secret = issue(w, 11, 101, "Secret thing");
    b.index(issue_document(&secret).unwrap());
    b
}

fn run(w: &World, b: &MemorySearchBackend, phrase: &str, viewer: Option<&Viewer>, sort: Option<(&str, &str)>) -> Vec<String> {
    let input = SearchInput {
        phrase,
        viewer,
        sort: sort.and_then(|(s, o)| sort_expression(SearchType::Issues, Some(s), Some(o))),
        pagination: Pagination::default(),
        directory: w,
        access: w,
        scope: ScopeOptions::default(),
    };
    let r = search(b, SearchType::Issues, &input, |d| Some(d.id.clone())).expect("search");
    r.items.into_iter().map(|i| i.item).collect()
}

#[test]
fn dashboard_qualifiers() {
    let w = World::new();
    let b = dashboard(&w);
    let v = w.mona();
    let q = |p: &str| run(&w, &b, p, Some(&v), None);
    // The dashboard's "Created" tab.
    assert_eq!(q("is:pr is:open author:mona"), vec!["60"]);
    assert_eq!(q("is:open is:pr author:@me archived:false"), vec!["60"]);
    assert_eq!(q("type:pr state:open author:mona"), vec!["60"]);
    assert_eq!(q("is:pr is:closed author:mona"), vec!["63", "62"]);
    assert_eq!(q("is:pr is:merged"), vec!["62"]);
    assert_eq!(q("is:pr is:unmerged"), vec!["63", "61", "60"]);
    assert_eq!(q("is:pr -is:merged is:closed"), vec!["63"]);
    assert_eq!(q("is:pr is:draft"), vec!["61"]);
    assert_eq!(q("is:pr -is:draft is:open"), vec!["60"]);
    // "Assigned", "Mentioned", "Review requests".
    assert_eq!(q("is:open assignee:mona"), vec!["61"]);
    assert_eq!(q("is:open mentions:hubot"), vec!["10"]);
    assert_eq!(q("is:open review-requested:mona"), vec!["61"]);
    assert_eq!(q("is:open review-requested:@me"), vec!["61"]);
    assert_eq!(q("is:open involves:hubot"), vec!["61", "10"]);
    assert_eq!(q("is:issue is:open"), vec!["11", "10"]);
    assert_eq!(q("type:issue state:open"), vec!["11", "10"]);
    assert_eq!(q("label:\"needs review\""), vec!["61"]);
    // Repository scope.
    assert_eq!(q("is:issue repo:octo/public-app"), vec!["10"]);
    assert_eq!(q("is:issue user:octo"), vec!["11", "10"]);
    assert_eq!(q("is:issue org:octo is:private"), vec!["11"]);
    assert_eq!(q("is:issue org:octo is:public"), vec!["10"]);
    assert_eq!(q("is:pr archived:true"), vec!["63"]);
    assert_eq!(q("is:pr archived:false is:closed"), vec!["62"]);
}

#[test]
fn dashboard_private_results_need_access() {
    let w = World::new();
    let b = dashboard(&w);
    // hubot cannot read octo/secret; anonymous sees public only; a token
    // without `repo` sees public only.
    let h = w.hubot();
    assert_eq!(run(&w, &b, "is:issue is:open", Some(&h), None), vec!["10"]);
    assert_eq!(run(&w, &b, "is:issue is:open", None, None), vec!["10"]);
    let t = w.mona_public_token();
    assert_eq!(run(&w, &b, "is:issue is:open", Some(&t), None), vec!["10"]);
}

#[test]
fn dashboard_sorting() {
    let w = World::new();
    let b = dashboard(&w);
    let v = w.mona();
    let q = |p: &str, sort: Option<(&str, &str)>| run(&w, &b, p, Some(&v), sort);
    assert_eq!(q("is:pr is:open", None), vec!["61", "60"]);
    assert_eq!(q("is:pr is:open sort:created-asc", None), vec!["60", "61"]);
    assert_eq!(q("is:pr base:main sort:updated", None), vec!["60", "61", "62", "63"]);
    assert_eq!(q("is:pr base:main sort:updated-asc", None), vec!["63", "62", "61", "60"]);
    assert_eq!(q("is:pr is:open sort:comments-desc", None), vec!["60", "61"]);
    assert_eq!(q("is:pr is:open sort:reactions", None), vec!["60", "61"]);
    assert_eq!(q("is:pr is:open sort:reactions-+1-asc", None), vec!["60", "61"]);
    // The REST `sort` / `order` parameters win over `sort:`.
    assert_eq!(q("is:pr is:open sort:created-desc", Some(("comments", "asc"))), vec!["61", "60"]);
    assert_eq!(q("is:pr is:open", Some(("created", "asc"))), vec!["60", "61"]);
    // An unknown `sort` parameter is ignored (default order).
    assert_eq!(q("is:pr is:open", Some(("stars", "asc"))), vec!["61", "60"]);
}

// ------------------------------------------------------------- consumer

/// The source of truth: documents by issue id, and repositories' issues.
#[derive(Default)]
struct Source {
    docs: Mutex<BTreeMap<u64, Document>>,
    repos: Mutex<BTreeMap<u64, Vec<u64>>>,
    fail: Mutex<bool>,
}

impl IssueDocuments for Source {
    async fn issue_document(&self, issue_id: u64) -> Result<Option<Document>, String> {
        if *self.fail.lock().unwrap() {
            return Err("database down".into());
        }
        Ok(self.docs.lock().unwrap().get(&issue_id).cloned())
    }
    async fn repository_issue_ids(&self, repo: RepoId) -> Result<Vec<u64>, String> {
        Ok(self.repos.lock().unwrap().get(&repo.get()).cloned().unwrap_or_default())
    }
}

fn record(id: u64, repo: u64, payload: OutboxPayload) -> OutboxRecord {
    OutboxRecord {
        id: EventId(id),
        envelope: OutboxEnvelope { repo: RepoId::new(repo).unwrap(), occurred_at: UnixMillis(0), actor: None, payload },
    }
}

fn opened(issue_id: u64, pull_request: bool) -> OutboxPayload {
    OutboxPayload::IssueEvent { issue_id, pull_request, action: IssueAction::Opened, body: None, previous_body: None }
}

#[tokio::test]
async fn consumer_reindexes_from_the_source() {
    let w = World::new();
    let source = Source::default();
    let index = MemorySearchBackend::new();
    let indexer = IssueIndexer { source: &source, index: &index };

    // A pull request's backing issue is indexed as an issue first ...
    let as_issue = issue(&w, 5, 100, "pull five");
    source.docs.lock().unwrap().insert(5, issue_document(&as_issue).unwrap());
    indexer.handle(&record(1, 100, opened(5, false))).await.unwrap();
    assert_eq!(index.documents(Index::Issues).len(), 1);

    // ... and replaced by the pull request document once it is one.
    let pr = PullRequestInput {
        id: 70,
        issue_id: 5,
        title: "pull five".into(),
        author_id: MONA,
        repo: repo_facts(&w, 100),
        searchable: true,
        state: "open".into(),
        number: 5,
        created_at: "2021-01-01T00:00:00Z".into(),
        updated_at: "2021-01-01T00:00:00Z".into(),
        ..Default::default()
    };
    source.docs.lock().unwrap().insert(5, pull_request_document(&pr).unwrap());
    indexer.handle(&record(2, 100, opened(5, true))).await.unwrap();
    let docs = index.documents(Index::Issues);
    assert_eq!(docs.len(), 1);
    assert_eq!((docs[0].doc_type, docs[0].id.as_str()), ("pull_request", "70"));
    let v = w.mona();
    assert_eq!(run(&w, &index, "is:pr is:open author:mona", Some(&v), None), vec!["70"]);

    // State changes are read from the source, not the event: an older
    // event delivered again converges to the current state.
    let mut closed = pr.clone();
    closed.state = "closed".into();
    closed.merged_at = Some("2021-01-02T00:00:00Z".into());
    source.docs.lock().unwrap().insert(5, pull_request_document(&closed).unwrap());
    let change = OutboxPayload::IssueChanged { issue_id: 5, pull_request: true, change: IssueChange::Merged };
    indexer.handle(&record(3, 100, change)).await.unwrap();
    indexer.handle(&record(2, 100, opened(5, true))).await.unwrap();
    assert!(run(&w, &index, "is:pr is:open author:mona", Some(&v), None).is_empty());
    assert_eq!(run(&w, &index, "is:pr is:merged author:mona", Some(&v), None), vec!["70"]);

    // Gone at the source: removed from the index.
    source.docs.lock().unwrap().remove(&5);
    let deleted = OutboxPayload::IssueChanged { issue_id: 5, pull_request: true, change: IssueChange::Deleted };
    indexer.handle(&record(4, 100, deleted)).await.unwrap();
    assert!(index.documents(Index::Issues).is_empty());
}

#[tokio::test]
async fn consumer_reindexes_a_repository_and_retries_on_failure() {
    let w = World::new();
    let source = Source::default();
    let index = MemorySearchBackend::new();
    let indexer = IssueIndexer { source: &source, index: &index };
    for id in [1, 2] {
        source.docs.lock().unwrap().insert(id, issue_document(&issue(&w, id as i64, 100, "x")).unwrap());
        indexer.handle(&record(id, 100, opened(id, false))).await.unwrap();
    }
    let v = w.mona();
    assert_eq!(run(&w, &index, "is:issue is:public", Some(&v), None).len(), 2);

    // The repository went private: every document is rebuilt.
    source.repos.lock().unwrap().insert(100, vec![1, 2]);
    for id in [1, 2] {
        let mut i = issue(&w, id as i64, 100, "x");
        i.repo.public = false;
        source.docs.lock().unwrap().insert(id, issue_document(&i).unwrap());
    }
    indexer.handle(&record(3, 100, OutboxPayload::RepositoryChanged)).await.unwrap();
    assert!(run(&w, &index, "is:issue is:public", Some(&v), None).is_empty());

    // Deleted repository: the source lists nothing, the index forgets it.
    source.repos.lock().unwrap().remove(&100);
    source.docs.lock().unwrap().clear();
    indexer.handle(&record(4, 100, OutboxPayload::RepositoryChanged)).await.unwrap();
    assert!(index.indexed_issue_ids(RepoId::new(100).unwrap()).unwrap().is_empty());

    // A failing source is retryable, never a silent drop.
    *source.fail.lock().unwrap() = true;
    let err = indexer.handle(&record(5, 100, opened(1, false))).await.unwrap_err();
    assert!(matches!(err, gitvault_core::outbox::HandlerError::Retryable(_)));
}
