//! Repository permission scope (repository_filter.rb).

use serde_json::json;

use super::fixtures::*;
use crate::filter::Filter;
use crate::parser::ParseOptions;
use crate::qualifiers::ParsedQuery;
use crate::query::SearchType;
use crate::visibility::*;

fn scope(w: &World, phrase: &str, viewer: Option<&Viewer>) -> RepositoryScope {
    let pq = ParsedQuery::new(phrase, &SearchType::Issues.parse_options());
    RepositoryScope::build(&pq.qualifiers, viewer, w, &ScopeOptions::default())
}

#[test]
fn anonymous_sees_public_only() {
    let w = World::new();
    let s = scope(&w, "bug", None);
    assert!(s.valid && s.global());
    assert_eq!(s.filter(), Filter::all(vec![Filter::term("public", true)]));
}

#[test]
fn signed_in_adds_private_repos_as_should() {
    let w = World::new();
    let v = w.mona();
    let s = scope(&w, "bug", Some(&v));
    assert_eq!(s.should, vec![101, 103]);
    assert_eq!(
        s.filter(),
        Filter::all(vec![Filter::any(vec![
            Filter::term("public", true),
            Filter::terms("repo_id", vec![json!(101), json!(103)])
        ])])
    );
}

#[test]
fn token_without_repo_scope_sees_public_only() {
    let w = World::new();
    let v = w.mona_public_token();
    let s = scope(&w, "bug", Some(&v));
    assert!(s.should.is_empty());
    assert!(scope(&w, "repo:octo/secret", Some(&v)).invalid_reason().is_some());
}

#[test]
fn is_public_drops_private_repos() {
    let w = World::new();
    let v = w.mona();
    let pq = ParsedQuery::new("bug is:public", &ParseOptions::new(&["is"]));
    let s = RepositoryScope::build(&pq.qualifiers, Some(&v), &w, &ScopeOptions::default());
    assert!(s.should.is_empty());
}

#[test]
fn single_repo_fast_path() {
    let w = World::new();
    let v = w.mona();
    assert_eq!(scope(&w, "repo:octo/secret", Some(&v)).must, vec![101]);
    assert_eq!(scope(&w, "repo:octo/public-app", None).must, vec![100]);
}

#[test]
fn unreadable_private_repo_is_invalid() {
    let w = World::new();
    let v = w.hubot();
    let s = scope(&w, "repo:octo/secret", Some(&v));
    assert!(!s.valid);
    assert_eq!(s.invalid_reason(), Some(GENERIC_INVALID_REASON));
    assert_eq!(s.filter(), Filter::MatchNone);
}

#[test]
fn owner_qualifiers_include_readable_private() {
    let w = World::new();
    let v = w.mona();
    assert_eq!(scope(&w, "org:octo", Some(&v)).must, vec![100, 101]);
    let h = w.hubot();
    assert_eq!(scope(&w, "org:octo", Some(&h)).must, vec![100]);
    assert_eq!(scope(&w, "user:evil", Some(&h)).must, Vec::<i64>::new());
    assert!(!scope(&w, "user:evil", Some(&h)).valid);
}

#[test]
fn enumerable_org_list() {
    let w = World::new();
    let v = w.mona();
    let s = scope(&w, "org:octo,mona", Some(&v));
    assert_eq!(s.must, vec![100, 102, 101, 103]);
    assert!(s.should.is_empty(), "scoped queries do not add associated repos");
}

#[test]
fn negated_repo_excluded() {
    let w = World::new();
    let v = w.mona();
    let s = scope(&w, "bug -repo:octo/secret", Some(&v));
    assert_eq!(s.must_not, vec![101]);
    assert_eq!(s.should, vec![103]);
    let Filter::Bool { must_not, .. } = s.filter() else { panic!() };
    assert_eq!(must_not, vec![Filter::term("repo_id", 101)]);
}

#[test]
fn negated_owner_with_positive_owner() {
    let w = World::new();
    let v = w.mona();
    let s = scope(&w, "user:mona -repo:mona/diary", Some(&v));
    assert_eq!(s.must, vec![102]);
}

#[test]
fn conditional_access_protected_repos_are_removed() {
    let mut w = World::new();
    w.protected.push((MONA, 101));
    let v = w.mona();
    assert_eq!(scope(&w, "bug", Some(&v)).should, vec![103]);
    assert_eq!(scope(&w, "org:octo", Some(&v)).must, vec![100]);
    // The single-repo fast path refuses it too, and nothing else admits it.
    assert!(!scope(&w, "repo:octo/secret", Some(&v)).valid);
}

#[test]
fn explicit_repo_id_wins() {
    let w = World::new();
    let pq = ParsedQuery::new("org:mona", &SearchType::Issues.parse_options());
    let s = RepositoryScope::build(&pq.qualifiers, None, &w, &ScopeOptions { repo_id: Some(101), ..Default::default() });
    assert_eq!(s.must, vec![101]);
}

#[test]
fn limit_to_repo_ids() {
    let w = World::new();
    let v = w.mona();
    let pq = ParsedQuery::new("bug", &SearchType::Issues.parse_options());
    let s = RepositoryScope::build(&pq.qualifiers, Some(&v), &w, &ScopeOptions { limit_to_repo_ids: Some(vec![103]), ..Default::default() });
    assert_eq!(s.must, vec![103]);
    let s = RepositoryScope::build(&pq.qualifiers, Some(&v), &w, &ScopeOptions { limit_to_repo_ids: Some(vec![]), ..Default::default() });
    assert!(!s.valid);
}

#[test]
fn filter_size_cap() {
    struct Many;
    impl RepoAccess for Many {
        fn repo_by_nwo(&self, _: &str) -> Option<RepoRef> {
            None
        }
        fn searchable_owner_ids(&self, _: &[String], _: Option<&Viewer>) -> Vec<i64> {
            vec![]
        }
        fn public_repo_ids_owned_by(&self, _: &[i64]) -> Vec<i64> {
            vec![]
        }
        fn readable_private_repo_ids_owned_by(&self, _: &Viewer, _: &[i64]) -> Vec<i64> {
            vec![]
        }
        fn readable_repo_ids(&self, _: &Viewer, _: &[i64]) -> Vec<i64> {
            vec![]
        }
        fn associated_repo_ids(&self, _: &Viewer, _: bool) -> Vec<i64> {
            (0..5000).collect()
        }
        fn protected_repo_ids(&self, _: &Viewer) -> Vec<i64> {
            vec![]
        }
    }
    let w = World::new();
    let v = w.mona();
    let pq = ParsedQuery::new("bug", &SearchType::Issues.parse_options());
    let s = RepositoryScope::build(&pq.qualifiers, Some(&v), &Many, &ScopeOptions::default());
    assert_eq!(s.should.len(), MAX_REPO_FILTER_SIZE);
    assert!(s.hit_max_repo_filter_limit);
}

#[test]
fn accessible_repository_check() {
    let w = World::new();
    let v = w.mona();
    let s = scope(&w, "bug", Some(&v));
    assert!(s.accessible_repository(100, true, None));
    assert!(s.accessible_repository(101, false, None));
    assert!(!s.accessible_repository(104, false, None));
}
