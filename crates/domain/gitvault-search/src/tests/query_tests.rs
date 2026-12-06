//! Compilation and validation (query.rb, issue_query.rb, repo_query.rb,
//! user_query.rb).

use serde_json::json;

use super::fixtures::*;
use crate::backend::{SortKey, SortOrder};
use crate::error::SearchError;
use crate::filter::Filter;
use crate::query::*;
use crate::response::Pagination;
use crate::visibility::{ScopeOptions, Viewer, GENERIC_INVALID_REASON};

fn input<'a>(w: &'a World, phrase: &'a str, viewer: Option<&'a Viewer>) -> SearchInput<'a> {
    SearchInput {
        phrase,
        viewer,
        sort: None,
        pagination: Pagination::default(),
        directory: w,
        access: w,
        scope: ScopeOptions::default(),
    }
}

fn invalid(t: SearchType, phrase: &str) -> String {
    let w = World::new();
    let v = w.mona();
    match compile(t, &input(&w, phrase, Some(&v))) {
        Err(SearchError::Invalid(m)) => m,
        other => panic!("expected invalid for {phrase:?}, got {other:?}"),
    }
}

fn contains(f: &Filter, needle: &Filter) -> bool {
    if f == needle {
        return true;
    }
    match f {
        Filter::Bool { must, must_not, should } => {
            must.iter().chain(must_not).chain(should).any(|x| contains(x, needle))
        }
        _ => false,
    }
}

#[test]
fn clean_query_drops_unmatched_quote() {
    assert_eq!(clean_query("this is an \"unmatched quote", false), "this is an unmatched quote");
    assert_eq!(clean_query("this is an \\\"escaped quote", false), "this is an \\\"escaped quote");
    assert_eq!(clean_query("\"\"\"", false), "");
    assert_eq!(clean_query("\"a\" \"b", false), "\"a\" b");
}

#[test]
fn quote_words_wraps_each_word() {
    assert_eq!(quote_each_word("foo bar"), "\"foo\" \"bar\"");
    assert_eq!(quote_each_word("foo"), "foo");
    assert_eq!(quote_each_word("foo 123"), "\"foo\" 123");
    assert_eq!(quote_each_word("foo AND bar"), "foo AND bar");
    assert_eq!(quote_each_word("\"a b\" c"), "\"a b\" \"c\"");
}

#[test]
fn escaping() {
    assert_eq!(escape_characters("a+b:c"), "a\\+b\\:c");
    assert_eq!(escape_characters("\\\""), "\\\"");
    assert_eq!(escape_characters("a\\b"), "a\\\\b");
    assert_eq!(escape_query("<script>"), " script ");
    assert_eq!(escape_query("\"\" "), "");
}

#[test]
fn text_validation_messages() {
    assert_eq!(validate_text(&"a".repeat(257)), Err(REASON_TOO_LONG.into()));
    assert!(validate_text(&"a".repeat(256)).is_ok());
    assert_eq!(validate_text("a AND b OR c AND d OR e AND f NOT g"), Err(REASON_TOO_MANY_OPERATORS.into()));
    assert!(validate_text("a AND b OR c AND d OR e AND f").is_ok());
    assert_eq!(validate_text("AND OR"), Err(REASON_ONLY_OPERATORS.into()));
    assert_eq!(validate_text("NOT"), Err(REASON_ONLY_OPERATORS.into()));
    assert!(validate_text("NOT foo").is_ok());
}

#[test]
fn adjacent_operators_share_whitespace() {
    // The trailing \s+ of one match eats the leading whitespace of the next.
    assert!(validate_text("x AND AND AND AND AND AND AND y").is_ok());
}

#[test]
fn long_query_is_rejected_after_quoting() {
    // 128 two-letter words: 383 chars once quoted.
    let phrase = vec!["ab"; 86].join(" ");
    assert_eq!(phrase.len(), 257);
    assert_eq!(invalid(SearchType::Issues, &phrase), REASON_TOO_LONG);
    let phrase = vec!["ab"; 60].join(" ");
    // 60 words → 60*4 + 59 = 299 > 256 once quoted.
    assert_eq!(invalid(SearchType::Issues, &phrase), REASON_TOO_LONG);
}

#[test]
fn empty_issue_query_is_rejected() {
    assert_eq!(invalid(SearchType::Issues, "sort:updated"), REASON_EMPTY_QUERY);
    assert_eq!(invalid(SearchType::Issues, "is:issue"), REASON_EMPTY_QUERY);
}

#[test]
fn empty_repo_and_user_queries_are_rejected() {
    assert_eq!(invalid(SearchType::Repositories, "fork:true"), REASON_EMPTY_QUERY);
    assert_eq!(invalid(SearchType::Users, "sort:followers"), REASON_EMPTY_QUERY);
}

#[test]
fn qualifier_only_queries_are_fine() {
    let w = World::new();
    let v = w.mona();
    assert!(compile(SearchType::Issues, &input(&w, "is:open label:bug", Some(&v))).is_ok());
    assert!(compile(SearchType::Repositories, &input(&w, "stars:>10", Some(&v))).is_ok());
    assert!(compile(SearchType::Repositories, &input(&w, "topic:rust", Some(&v))).is_ok());
    assert!(compile(SearchType::Users, &input(&w, "followers:>10", Some(&v))).is_ok());
}

#[test]
fn range_errors_surface() {
    assert_eq!(
        invalid(SearchType::Repositories, "stars:lots"),
        "\"lots\" is not a numeric value - please provide an integer value"
    );
    assert_eq!(
        invalid(SearchType::Issues, "created:yesterday"),
        "\"yesterday\" is not a recognized date/time format. Please provide an ISO 8601 date/time value, such as YYYY-MM-DD."
    );
    assert_eq!(
        invalid(SearchType::Issues, "comments:10..1"),
        "the lower bound of the range (10 .. 1) is greater than the upper bound"
    );
}

#[test]
fn unknown_user_is_rejected() {
    assert_eq!(invalid(SearchType::Issues, "author:nobody"), crate::fields::USER_INVALID_REASON);
    assert_eq!(invalid(SearchType::Issues, "foo -assignee:nobody"), crate::fields::USER_INVALID_REASON);
}

#[test]
fn unknown_repo_is_rejected() {
    assert_eq!(invalid(SearchType::Issues, "repo:nope/nope bug"), GENERIC_INVALID_REASON);
    assert_eq!(invalid(SearchType::Issues, "user:nobody bug"), GENERIC_INVALID_REASON);
}

#[test]
fn private_repo_without_access_is_rejected() {
    assert_eq!(invalid(SearchType::Issues, "repo:evil/hidden bug"), GENERIC_INVALID_REASON);
}

#[test]
fn linked_validation() {
    // Without text the empty-query check runs first.
    assert_eq!(invalid(SearchType::Issues, "linked:commit"), REASON_EMPTY_QUERY);
    assert_eq!(invalid(SearchType::Issues, "bug linked:commit"), REASON_LINKED_TYPE);
    assert_eq!(invalid(SearchType::Issues, "bug linked:issue type:issue"), REASON_LINKED_SAME_TYPE);
    // Legacy compares raw values: `pr` is not `pull-request`, so this passes.
    let w = World::new();
    let v = w.mona();
    assert!(compile(SearchType::Issues, &input(&w, "bug linked:pr type:pr", Some(&v))).is_ok());
}

#[test]
fn max_offset_messages() {
    let w = World::new();
    let v = w.mona();
    let mut i = input(&w, "bug", Some(&v));
    i.pagination = Pagination { page: 11, per_page: 100 };
    assert_eq!(
        compile(SearchType::Issues, &i),
        Err(SearchError::MaxOffset("Only the first 1000 search results are available".into()))
    );
    i.pagination = Pagination { page: 10, per_page: 100 };
    assert!(compile(SearchType::Issues, &i).is_ok());
    assert_eq!(
        check_offset(9_950, 100, 50_000, 10_000),
        Err(SearchError::MaxOffset("The requested page includes results above the 10000 limit".into()))
    );
}

#[test]
fn me_macro_resolves_viewer() {
    let w = World::new();
    let v = w.mona();
    let r = compile(SearchType::Issues, &input(&w, "author:@me", Some(&v))).unwrap();
    assert!(contains(&r.filter, &Filter::term("author_id", MONA)));
}

#[test]
fn me_macro_without_viewer_is_unknown_user() {
    let w = World::new();
    match compile(SearchType::Issues, &input(&w, "author:@me", None)) {
        Err(SearchError::Invalid(m)) => assert_eq!(m, crate::fields::USER_INVALID_REASON),
        o => panic!("{o:?}"),
    }
}

#[test]
fn is_qualifiers_map_to_fields() {
    let w = World::new();
    let v = w.mona();
    let r = compile(SearchType::Issues, &input(&w, "is:pr is:closed is:merged is:locked", Some(&v))).unwrap();
    assert!(contains(&r.filter, &Filter::term("_type", "pull_request")));
    assert!(contains(&r.filter, &Filter::term("state", "closed")));
    assert!(contains(&r.filter, &Filter::term("merged", true)));
    assert!(contains(&r.filter, &Filter::term("locked", true)));
}

#[test]
fn unknown_is_value_becomes_label() {
    let w = World::new();
    let v = w.mona();
    let r = compile(SearchType::Issues, &input(&w, "is:Bug", Some(&v))).unwrap();
    assert!(contains(&r.filter, &Filter::term("labels", "bug")));
}

#[test]
fn labels_are_anded_and_lowercased() {
    let w = World::new();
    let v = w.mona();
    let r = compile(SearchType::Issues, &input(&w, "label:Bug label:UI", Some(&v))).unwrap();
    assert!(contains(&r.filter, &Filter::all(vec![Filter::term("labels", "bug"), Filter::term("labels", "ui")])));
}

#[test]
fn label_comma_list_is_or() {
    let w = World::new();
    let v = w.mona();
    let r = compile(SearchType::Issues, &input(&w, "label:a,b", Some(&v))).unwrap();
    let Filter::Bool { should, .. } = &r.filter else { panic!() };
    assert_eq!(should, &vec![Filter::terms("labels", vec![json!("a"), json!("b")])]);
}

#[test]
fn no_and_missing_qualifiers() {
    let w = World::new();
    let v = w.mona();
    let r = compile(SearchType::Issues, &input(&w, "no:assignee no:label no:milestone", Some(&v))).unwrap();
    assert!(contains(&r.filter, &Filter::missing("assignee_id")));
    assert!(contains(&r.filter, &Filter::missing("labels")));
    assert!(contains(&r.filter, &Filter::missing("milestone_num")));
}

#[test]
fn assignee_wildcard_means_exists() {
    let w = World::new();
    let v = w.mona();
    let r = compile(SearchType::Issues, &input(&w, "assignee:*", Some(&v))).unwrap();
    assert!(contains(&r.filter, &Filter::exists("assignee_id")));
}

#[test]
fn state_reason_completed() {
    let w = World::new();
    let v = w.mona();
    let r = compile(SearchType::Issues, &input(&w, "reason:completed", Some(&v))).unwrap();
    assert!(contains(
        &r.filter,
        &Filter::Bool { must: vec![Filter::term("state", "closed")], must_not: vec![Filter::exists("state_reason")], should: vec![] }
    ));
    let r = compile(SearchType::Issues, &input(&w, "reason:\"not planned\"", Some(&v))).unwrap();
    assert!(contains(&r.filter, &Filter::term("state_reason", "not_planned")));
}

#[test]
fn language_resolution() {
    let w = World::new();
    let v = w.mona();
    let r = compile(SearchType::Repositories, &input(&w, "language:\"C Sharp\"", Some(&v))).unwrap();
    assert!(contains(&r.filter, &Filter::term("language_id", 42)));
    // An unknown language drops the filter; the query is then empty.
    assert_eq!(invalid(SearchType::Repositories, "language:klingon"), REASON_EMPTY_QUERY);
}

#[test]
fn repo_fork_default_and_options() {
    let w = World::new();
    let v = w.mona();
    let r = compile(SearchType::Repositories, &input(&w, "foo", Some(&v))).unwrap();
    assert!(contains(&r.filter, &Filter::term("fork", false)));
    let r = compile(SearchType::Repositories, &input(&w, "foo fork:only", Some(&v))).unwrap();
    assert!(contains(&r.filter, &Filter::term("fork", true)));
    let r = compile(SearchType::Repositories, &input(&w, "foo fork:true", Some(&v))).unwrap();
    assert!(!contains(&r.filter, &Filter::term("fork", false)));
}

#[test]
fn repo_is_visibility() {
    let w = World::new();
    let v = w.mona();
    let r = compile(SearchType::Repositories, &input(&w, "foo is:private", Some(&v))).unwrap();
    assert!(contains(&r.filter, &Filter::term("visibility", "private")));
}

#[test]
fn user_type_filter() {
    let w = World::new();
    let r = compile(SearchType::Users, &input(&w, "type:org", None)).unwrap();
    assert!(contains(&r.filter, &Filter::term("organization", true)));
    assert_eq!(r.visibility, Filter::MatchAll);
}

#[test]
fn sort_from_qualifier_and_default() {
    let w = World::new();
    let v = w.mona();
    let r = compile(SearchType::Issues, &input(&w, "bug sort:comments-asc", Some(&v))).unwrap();
    assert_eq!(r.sort, vec![SortKey::Field("num_comments".into(), SortOrder::Asc), SortKey::Score]);
    let r = compile(SearchType::Issues, &input(&w, "label:x", Some(&v))).unwrap();
    assert_eq!(r.sort, vec![SortKey::Field("created_at".into(), SortOrder::Desc), SortKey::Score]);
    let r = compile(SearchType::Issues, &input(&w, "bug", Some(&v))).unwrap();
    assert_eq!(r.sort, vec![SortKey::Score]);
    let r = compile(SearchType::Repositories, &input(&w, "stars:>1", Some(&v))).unwrap();
    assert_eq!(r.sort, vec![SortKey::Field("followers".into(), SortOrder::Desc), SortKey::Score]);
}

#[test]
fn sort_multiple_and_unknown() {
    let w = World::new();
    let v = w.mona();
    let r = compile(SearchType::Issues, &input(&w, "bug sort:bogus,updated-asc", Some(&v))).unwrap();
    assert_eq!(r.sort, vec![SortKey::Field("updated_at".into(), SortOrder::Asc), SortKey::Score]);
}

#[test]
fn api_sort_expression() {
    assert_eq!(sort_expression(SearchType::Repositories, Some("stars"), Some("asc")), Some(("stars".into(), "asc".into())));
    assert_eq!(sort_expression(SearchType::Repositories, Some("stars"), Some("sideways")), Some(("stars".into(), "desc".into())));
    assert_eq!(sort_expression(SearchType::Repositories, Some("comments"), None), None);
    assert_eq!(sort_expression(SearchType::Users, Some("joined"), None), Some(("joined".into(), "desc".into())));
}

#[test]
fn api_sort_overrides_qualifier() {
    let w = World::new();
    let v = w.mona();
    let mut i = input(&w, "bug sort:comments", Some(&v));
    i.sort = Some(("updated".into(), "asc".into()));
    let r = compile(SearchType::Issues, &i).unwrap();
    assert_eq!(r.sort, vec![SortKey::Field("updated_at".into(), SortOrder::Asc), SortKey::Score]);
}

#[test]
fn in_qualifier_selects_fields() {
    let w = World::new();
    let v = w.mona();
    let r = compile(SearchType::Issues, &input(&w, "crash in:title", Some(&v))).unwrap();
    assert_eq!(r.fields, vec!["title^1.5".to_string()]);
    let r = compile(SearchType::Users, &input(&w, "mona in:login,email", None)).unwrap();
    assert_eq!(r.fields, vec!["login^10", "login.ngram^0.8", "email", "email.plain"]);
}

#[test]
fn head_and_base_are_prefixes() {
    let w = World::new();
    let v = w.mona();
    let r = compile(SearchType::Issues, &input(&w, "head:Feature/", Some(&v))).unwrap();
    assert!(contains(&r.filter, &Filter::Prefix { field: "head_ref".into(), value: "feature/".into() }));
}

#[test]
fn involves_spans_fields() {
    let w = World::new();
    let v = w.mona();
    let r = compile(SearchType::Issues, &input(&w, "involves:hubot", Some(&v))).unwrap();
    assert!(contains(&r.filter, &Filter::terms("reviewer_ids", vec![json!(HUBOT)])));
    assert!(contains(&r.filter, &Filter::terms("comments.author_id", vec![json!(HUBOT)])));
}
