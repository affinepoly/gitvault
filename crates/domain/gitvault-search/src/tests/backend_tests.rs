//! End to end through the in-memory backend, plus documents and responses.

use std::collections::BTreeMap;

use serde_json::json;

use super::fixtures::*;
use crate::backend::{search, SearchBackend, SearchHits, SearchRequest};
use crate::documents::*;
use crate::error::SearchError;
use crate::memory::MemorySearchBackend;
use crate::query::{SearchInput, SearchType};
use crate::response::*;
use crate::visibility::{ScopeOptions, Viewer};

fn world_backend(w: &World) -> MemorySearchBackend {
    let b = MemorySearchBackend::new();
    let mut i1 = issue(w, 1, 100, "Crash on start");
    i1.labels = vec!["Bug".into()];
    i1.comments = vec![CommentInput { id: 9, comment_type: "issue".into(), body: "seen it".into(), author_id: HUBOT, ..Default::default() }];
    b.index(issue_document(&i1).unwrap());
    let mut i2 = issue(w, 2, 101, "Crash in secret service");
    i2.state = "closed".into();
    i2.closed_at = Some("2020-03-01T00:00:00Z".into());
    b.index(issue_document(&i2).unwrap());
    let mut i3 = issue(w, 3, 104, "Crash in evil plans");
    i3.author_id = EVIL;
    b.index(issue_document(&i3).unwrap());
    let i4 = issue(w, 4, 103, "Dear diary");
    b.index(issue_document(&i4).unwrap());
    let pr = PullRequestInput {
        id: 50,
        issue_id: 5,
        title: "Fix crash".into(),
        repo: repo_facts(w, 100),
        searchable: true,
        state: "closed".into(),
        number: 5,
        head_ref: "Fix/Crash".into(),
        base_ref: "main".into(),
        created_at: "2020-01-20T00:00:00Z".into(),
        updated_at: "2020-01-21T00:00:00Z".into(),
        merged_at: Some("2020-01-21T00:00:00Z".into()),
        merge_commit_sha: Some("abc".into()),
        author_id: HUBOT,
        reviewer_ids: vec![MONA],
        ..Default::default()
    };
    b.index(pull_request_document(&pr).unwrap());
    for id in [100, 101, 102, 103, 104] {
        b.index(repository_document(&repository(w, id)).unwrap());
    }
    for (id, login) in [(MONA, "mona"), (HUBOT, "hubot"), (OCTO_ORG, "octo")] {
        b.index(
            user_document(&UserInput {
                id,
                login: login.into(),
                organization: id == OCTO_ORG,
                followers: id * 3,
                location: Some(if id == MONA { "San Francisco".into() } else { "Mars".into() }),
                created_at: "2015-01-01T00:00:00Z".into(),
                searchable: true,
                ..Default::default()
            })
            .unwrap(),
        );
    }
    b
}

fn run(w: &World, b: &dyn SearchBackend, t: SearchType, phrase: &str, viewer: Option<&Viewer>) -> Result<SearchResponse<String>, SearchError> {
    let input = SearchInput {
        phrase,
        viewer,
        sort: None,
        pagination: Pagination::default(),
        directory: w,
        access: w,
        scope: ScopeOptions::default(),
    };
    search(b, t, &input, |d| Some(d.id.clone()))
}

fn ids(r: &SearchResponse<String>) -> Vec<String> {
    r.items.iter().map(|i| i.item.clone()).collect()
}

#[test]
fn anonymous_issue_search_sees_public_only() {
    let w = World::new();
    let b = world_backend(&w);
    let r = run(&w, &b, SearchType::Issues, "crash", None).unwrap();
    assert_eq!(ids(&r), vec!["1", "50"]);
    assert_eq!(r.total_count, 2);
    assert!(!r.incomplete_results);
}

#[test]
fn signed_in_issue_search_adds_readable_private() {
    let w = World::new();
    let b = world_backend(&w);
    let v = w.mona();
    let r = run(&w, &b, SearchType::Issues, "crash", Some(&v)).unwrap();
    assert_eq!(ids(&r), vec!["1", "2", "50"]);
    let h = w.hubot();
    assert_eq!(ids(&run(&w, &b, SearchType::Issues, "crash", Some(&h)).unwrap()), vec!["1", "50"]);
}

#[test]
fn qualifiers_filter_results() {
    let w = World::new();
    let b = world_backend(&w);
    let v = w.mona();
    let q = |p: &str| ids(&run(&w, &b, SearchType::Issues, p, Some(&v)).unwrap());
    assert_eq!(q("crash is:issue"), vec!["1", "2"]);
    assert_eq!(q("crash is:pr"), vec!["50"]);
    assert_eq!(q("crash is:closed"), vec!["2", "50"]);
    assert_eq!(q("label:bug"), vec!["1"]);
    assert_eq!(q("crash -label:bug"), vec!["2", "50"]);
    assert_eq!(q("is:merged"), vec!["50"]);
    assert_eq!(q("author:hubot"), vec!["50"]);
    assert_eq!(q("commenter:hubot"), vec!["1"]);
    assert_eq!(q("reviewed-by:@me"), vec!["50"]);
    assert_eq!(q("involves:hubot"), vec!["50", "1"]);
    assert_eq!(q("head:fix/"), vec!["50"]);
    assert_eq!(q("repo:octo/secret"), vec!["2"]);
    assert_eq!(q("org:mona"), vec!["4"]);
    assert_eq!(q("closed:2020-03"), vec!["2"]);
    assert_eq!(q("created:<2020-01-03"), vec!["1"]);
    assert_eq!(q("created:2020-01-02..2020-01-03"), vec!["2", "1"]);
    assert_eq!(q("comments:>=1"), vec!["1"]);
    assert_eq!(q("crash in:comments"), Vec::<String>::new());
    assert_eq!(q("seen in:comments"), vec!["1"]);
    assert_eq!(q("crash NOT secret"), vec!["1", "50"]);
}

#[test]
fn sorting() {
    let w = World::new();
    let b = world_backend(&w);
    let v = w.mona();
    let q = |p: &str| ids(&run(&w, &b, SearchType::Issues, p, Some(&v)).unwrap());
    // Default for qualifier-only queries: newest first.
    assert_eq!(q("is:issue author:mona"), vec!["4", "2", "1"]);
    assert_eq!(q("is:issue author:mona sort:created-asc"), vec!["1", "2", "4"]);
}

#[test]
fn evil_private_issue_never_leaks() {
    let w = World::new();
    let b = world_backend(&w);
    for v in [None, Some(w.mona()), Some(w.hubot())] {
        for p in ["crash", "evil", "author:evil", "user:evil crash", "repo:evil/hidden crash", "is:issue"] {
            match run(&w, &b, SearchType::Issues, p, v.as_ref()) {
                Ok(r) => assert!(!ids(&r).contains(&"3".to_string()), "{p} leaked"),
                Err(SearchError::Invalid(_)) => {}
                Err(e) => panic!("{e:?}"),
            }
        }
    }
}

#[test]
fn repository_search() {
    let w = World::new();
    let b = world_backend(&w);
    let v = w.mona();
    let q = |p: &str, v: Option<&Viewer>| ids(&run(&w, &b, SearchType::Repositories, p, v).unwrap());
    assert_eq!(q("stars:>=1", None), vec!["102", "100"]);
    assert_eq!(q("stars:>=1", Some(&v)), vec!["103", "102", "101", "100"]);
    assert_eq!(q("secret", Some(&v)), vec!["101"]);
    assert_eq!(q("secret", None), Vec::<String>::new());
    assert_eq!(q("user:mona stars:>0", Some(&v)), vec!["103", "102"]);
    assert_eq!(q("is:private stars:>0", Some(&v)), vec!["103", "101"]);
}

#[test]
fn user_search() {
    let w = World::new();
    let b = world_backend(&w);
    let q = |p: &str| ids(&run(&w, &b, SearchType::Users, p, None).unwrap());
    assert_eq!(q("type:user"), vec!["2", "1"]);
    assert_eq!(q("type:org"), vec!["10"]);
    assert_eq!(q("location:francisco"), vec!["1"]);
    assert_eq!(q("followers:>4"), vec!["10", "2"]);
    assert_eq!(q("mon"), vec!["1"]);
}

#[test]
fn pagination_and_totals() {
    let w = World::new();
    let b = world_backend(&w);
    let v = w.mona();
    let input = SearchInput {
        phrase: "crash",
        viewer: Some(&v),
        sort: None,
        pagination: Pagination { page: 2, per_page: 2 },
        directory: &w,
        access: &w,
        scope: ScopeOptions::default(),
    };
    let r = search(&b, SearchType::Issues, &input, |d| Some(d.id.clone())).unwrap();
    assert_eq!(r.total_count, 3);
    assert_eq!(ids(&r), vec!["50"]);
}

struct Failing(SearchError);

impl SearchBackend for Failing {
    fn search(&self, _: &SearchRequest) -> Result<SearchHits, SearchError> {
        Err(self.0.clone())
    }
}

#[test]
fn backend_failures_give_empty_results() {
    let w = World::new();
    let r = run(&w, &Failing(SearchError::Unavailable), SearchType::Issues, "crash", None).unwrap();
    assert_eq!((r.total_count, r.incomplete_results, r.items.len()), (0, true, 0));
    let r = run(&w, &Failing(SearchError::Backend("boom".into())), SearchType::Issues, "crash", None).unwrap();
    assert_eq!((r.total_count, r.incomplete_results), (0, false));
}

#[test]
fn response_shape() {
    let r = SearchResponse::new(5, false, true, vec![json!({"id": 1})]);
    assert_eq!(
        serde_json::to_value(&r).unwrap(),
        json!({"total_count": 5, "incomplete_results": true, "items": [{"id": 1, "score": 1.0}]})
    );
    assert_eq!(SearchResponse::<()>::new(5000, false, false, vec![]).capped(1000).total_count, 1000);
}

#[test]
fn pagination_params() {
    assert_eq!(Pagination::from_params(None, None), Pagination { page: 1, per_page: 30 });
    assert_eq!(Pagination::from_params(Some("0"), Some("0")), Pagination { page: 1, per_page: 30 });
    assert_eq!(Pagination::from_params(Some("-3"), Some("-1")), Pagination { page: 1, per_page: 30 });
    assert_eq!(Pagination::from_params(Some("abc"), Some("x")), Pagination { page: 1, per_page: 30 });
    assert_eq!(Pagination::from_params(Some("4"), Some("500")), Pagination { page: 4, per_page: 100 });
    assert_eq!(Pagination::from_params(Some(" 2 "), Some("50")), Pagination { page: 2, per_page: 50 });
}

#[test]
fn code_search_result_cap() {
    assert!(Pagination { page: 10, per_page: 100 }.check_result_limit(CODE_SEARCH_RESULT_LIMIT).is_ok());
    assert_eq!(
        Pagination { page: 11, per_page: 100 }.check_result_limit(CODE_SEARCH_RESULT_LIMIT),
        Err(SearchError::MaxOffset("Cannot access beyond the first 1000 results".into()))
    );
    // ceil(1000 / 30) = 34
    assert!(Pagination { page: 34, per_page: 30 }.check_result_limit(1000).is_ok());
    assert!(Pagination { page: 35, per_page: 30 }.check_result_limit(1000).is_err());
}

#[test]
fn bigint_pagination() {
    let p = Pagination { page: usize::MAX / 2, per_page: 100 };
    assert_eq!(
        p.check_bigint().unwrap_err().message(),
        "Pagination exceeds maximum limit of 9223372036854775807"
    );
}

#[test]
fn error_bodies() {
    let b = invalid_query_body("bad");
    assert_eq!(b["message"], "Validation Failed");
    assert_eq!(b["errors"][0], json!({"resource": "Search", "field": "q", "code": "invalid", "message": "bad"}));
    assert_eq!(SearchError::Invalid("x".into()).kind(), gitvault_core::ErrorKind::Client);
}

#[test]
fn repository_document_fields() {
    let w = World::new();
    let mut r = repository(&w, 100);
    r.public_fork_count = 10;
    r.stargazer_count = 100;
    r.topics = vec!["rust".into()];
    r.language = Some(Language { name: "Rust".into(), linguist_id: 327 });
    r.custom_properties = Some(vec![("team".into(), vec!["Core".into()])]);
    let d = repository_document(&r).unwrap();
    assert_eq!(d.doc_type, "repository");
    assert_eq!(d.fields["name_sort"], json!("public-app"));
    assert_eq!(d.fields["followers"], json!(100));
    assert_eq!(d.fields["pushed_at"], json!("2019-05-01T00:00:00Z"), "falls back to created_at");
    assert_eq!(d.fields["num_topics"], json!(1));
    assert_eq!(d.fields["ranked_hashtags"], json!([{"applied": "rust", "rank": 0.5}]));
    assert_eq!(d.fields["custom_property_values"], json!(["team:core"]));
    assert_eq!(d.fields["language_id"], json!(327));
    let rank = d.fields["rank"].as_f64().unwrap();
    assert!((rank - (1.0 + 10f64.ln() + 2.0)).abs() < 1e-9);
    r.fork = true;
    let forked = repository_document(&r).unwrap().fields["rank"].as_f64().unwrap();
    assert!((forked - rank * 0.8).abs() < 1e-9);
    r.searchable = false;
    assert!(repository_document(&r).is_none());
}

#[test]
fn issue_document_rules() {
    let w = World::new();
    let mut i = issue(&w, 7, 100, "T");
    assert!(!issue_document(&i).unwrap().fields.contains_key("labels"), "empty labels are dropped");
    i.labels = vec!["Help Wanted".into()];
    i.reactions = BTreeMap::from([("+1".into(), 2), ("heart".into(), 1)]);
    i.milestone = Some(MilestoneInput { number: 3, title: "V1".into(), priority: Some(2) });
    i.blocking = vec![IssueRef { reference: "o/r#1".into(), open: true }, IssueRef { reference: "o/r#2".into(), open: false }];
    let d = issue_document(&i).unwrap();
    assert_eq!(d.routing, Some(100));
    assert_eq!(d.fields["labels"], json!(["help wanted"]));
    assert_eq!(d.fields["num_reactions"], json!(3));
    assert_eq!(d.fields["num_interactions"], json!(3));
    assert_eq!(d.fields["milestone_title"], json!("v1"));
    assert_eq!(d.fields["milestone_prio"], json!(2));
    assert_eq!(d.fields["open_blocking_count"], json!(1));
    assert_eq!(d.fields["language"], json!("Rust"));
    i.pull_request_id = Some(1);
    assert!(issue_document(&i).is_none());
    i.pull_request_id = None;
    i.spammy = true;
    assert!(issue_document(&i).is_none());
    i.spammy = false;
    i.repo.has_issues = false;
    assert!(issue_document(&i).is_none());
}

#[test]
fn pull_request_document_fields() {
    let w = World::new();
    let p = PullRequestInput {
        id: 1,
        repo: repo_facts(&w, 100),
        searchable: true,
        head_ref: "Feature/X".into(),
        merge_commit_sha: Some("abc".into()),
        total_comments: 4,
        stack_id: Some(9),
        ..Default::default()
    };
    let d = pull_request_document(&p).unwrap();
    assert_eq!(d.doc_type, "pull_request");
    assert_eq!(d.fields["head_ref"], json!("feature/x"));
    assert_eq!(d.fields["merged"], json!(false));
    assert_eq!(d.fields["merge_commit"], json!(null), "only set when merged");
    assert_eq!(d.fields["stacked"], json!(true));
    assert_eq!(d.fields["stack_id"], json!(9));
    assert_eq!(d.fields["num_comments"], json!(4));
}

#[test]
fn user_document_fields() {
    let u = UserInput {
        id: 1,
        login: "mona".into(),
        profile_email: Some("m@x".into()),
        emails: vec!["a@x".into(), "m@x".into()],
        gravatar_email: Some("g@x".into()),
        followers: 100,
        public_repositories: 10,
        organization_ids: vec![5],
        searchable: true,
        ..Default::default()
    };
    let d = user_document(&u).unwrap();
    assert_eq!(d.fields["all_emails"], json!(["a@x", "m@x", "g@x"]));
    assert_eq!(d.fields["all_org_ids"], json!([5]));
    assert!((d.fields["rank"].as_f64().unwrap() - 6.0).abs() < 1e-9);
    let org = user_document(&UserInput { organization: true, ..u.clone() }).unwrap();
    assert!(!org.fields.contains_key("all_org_ids"));
}
