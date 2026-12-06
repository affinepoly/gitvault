//! Parser behaviour, expected values derived from the legacy scanner
//! (parsed_query.rb:45-204).

use crate::parser::*;
use crate::query::{normalize_issue_query, SearchType};
use crate::qualifiers::{ParsedQuery, Val};

fn p(s: &str, terms: &[&str]) -> Vec<Component> {
    parse(s, &ParseOptions::new(terms))
}

fn t(k: &str, v: &str) -> Component {
    Component::term(k, v)
}

fn n(k: &str, v: &str) -> Component {
    Component::not_term(k, v)
}

fn x(s: &str) -> Component {
    Component::text(s)
}

#[test]
fn doc_example() {
    assert_eq!(
        p("parser label:search author:TwP", &["label", "author"]),
        vec![x("parser"), t("label", "search"), t("author", "TwP")]
    );
}

#[test]
fn empty_and_whitespace() {
    assert!(p("", &["label"]).is_empty());
    assert!(p("   \t ", &["label"]).is_empty());
}

#[test]
fn text_only_keeps_inner_whitespace_normalized_at_edges() {
    assert_eq!(p("  hello world  ", &["label"]), vec![x("hello world")]);
}

#[test]
fn text_between_terms_splits() {
    assert_eq!(
        p("a label:x b c label:y d", &["label"]),
        vec![x("a"), t("label", "x"), x("b c"), t("label", "y"), x("d")]
    );
}

#[test]
fn unknown_qualifier_is_text() {
    assert_eq!(p("foo:bar label:x", &["label"]), vec![x("foo:bar"), t("label", "x")]);
}

#[test]
fn no_terms_means_everything_is_text() {
    assert_eq!(p("label:x", &[]), vec![x("label:x")]);
}

#[test]
fn negation() {
    assert_eq!(p("-label:bug", &["label"]), vec![n("label", "bug")]);
    assert_eq!(p("foo -label:bug", &["label"]), vec![x("foo"), n("label", "bug")]);
}

#[test]
fn dash_inside_word_is_not_negation() {
    assert_eq!(p("foo-label:bug", &["label"]), vec![x("foo-label:bug")]);
}

#[test]
fn quoted_value() {
    assert_eq!(p("label:\"help wanted\"", &["label"]), vec![t("label", "help wanted")]);
}

#[test]
fn quoted_value_with_escaped_quote() {
    assert_eq!(p(r#"milestone:"1.0 \"big\"""#, &["milestone"]), vec![t("milestone", "1.0 \"big\"")]);
}

#[test]
fn quoted_value_without_normalization() {
    let mut o = ParseOptions::new(&["label"]);
    o.normalize_quotes = false;
    assert_eq!(parse("label:\"a b\"", &o), vec![t("label", "\"a b\"")]);
}

#[test]
fn quoted_comparator_value_keeps_operator() {
    // delete_prefix('"') does nothing when the value starts with `>=`.
    assert_eq!(p("created:>=\"2020-01-01\"", &["created"]), vec![t("created", ">=\"2020-01-01")]);
}

#[test]
fn quoted_range_value() {
    assert_eq!(p("milestone:\"Sprint 1\"..\"Sprint 6\"", &["milestone"]), vec![t("milestone", "Sprint 1\"..\"Sprint 6")]);
}

#[test]
fn unterminated_quote_value_falls_back_to_unquoted() {
    assert_eq!(p("label:\"abc", &["label"]), vec![t("label", "\"abc")]);
}

#[test]
fn comma_values_join_for_non_enumerable() {
    assert_eq!(p("label:a,b", &["label"]), vec![t("label", "a,b")]);
}

#[test]
fn comma_values_list_for_enumerable() {
    let o = ParseOptions::new(&["label"]).enumerable(&["label"]);
    assert_eq!(parse("label:a,b", &o), vec![Component::list("label", &["a", "b"])]);
    // A single value stays a string.
    assert_eq!(parse("label:a", &o), vec![t("label", "a")]);
}

#[test]
fn comma_list_with_quoted_member() {
    let o = ParseOptions::new(&["label"]).enumerable(&["label"]);
    assert_eq!(parse("label:a,\"b c\",d", &o), vec![Component::list("label", &["a", "b c", "d"])]);
}

#[test]
fn trailing_comma_value() {
    // The comma is consumed but no second value follows.
    assert_eq!(p("label:a, b", &["label"]), vec![t("label", "a"), x("b")]);
}

#[test]
fn empty_value() {
    assert_eq!(p("label: foo", &["label"]), vec![t("label", ""), x("foo")]);
}

#[test]
fn term_order_prefers_first_matching_alternative() {
    // `is` must not swallow `issue_type:`.
    assert_eq!(p("issue_type:bug", &["is", "issue_type"]), vec![t("issue_type", "bug")]);
}

#[test]
fn ranges_are_plain_values() {
    assert_eq!(p("stars:>=10 forks:1..5 created:*..2020", &["stars", "forks", "created"]), vec![
        t("stars", ">=10"),
        t("forks", "1..5"),
        t("created", "*..2020"),
    ]);
}

#[test]
fn tab_in_value_is_kept() {
    // The unquoted value pattern only stops at commas and spaces.
    assert_eq!(p("label:a\tb", &["label"]), vec![t("label", "a\tb")]);
}

#[test]
fn escaped_characters_stay_in_text() {
    assert_eq!(p(r"foo\:bar label:x", &["label"]), vec![x(r"foo\:bar"), t("label", "x")]);
}

#[test]
fn backslash_inside_word_is_not_an_escape() {
    // The word scan runs to the space, so the escape branch never sees it.
    assert_eq!(p(r"a\ label:x", &["label"]), vec![x(r"a\"), t("label", "x")]);
    // At the scan position a backslash takes the next character.
    assert_eq!(p(r"\label:x", &["label"]), vec![x(r"\label:x")]);
}

#[test]
fn quoted_text_is_literal() {
    assert_eq!(p("\"label:x y\" z", &["label"]), vec![x("\"label:x y\" z")]);
}

#[test]
fn unterminated_text_quote() {
    assert_eq!(p("\"abc label:x", &["label"]), vec![x("\"abc"), t("label", "x")]);
}

#[test]
fn empty_quoted_text() {
    assert_eq!(p("\"\" foo", &["label"]), vec![x("\"\" foo")]);
}

#[test]
fn at_user_and_repo_shorthand() {
    let terms = ["repo", "user"];
    assert_eq!(p("@octo/hello", &terms), vec![t("repo", "octo/hello")]);
    assert_eq!(p("@octo", &terms), vec![t("user", "octo")]);
    assert_eq!(p("-@octo", &terms), vec![n("user", "octo")]);
    assert_eq!(p("-@octo/hello.js", &terms), vec![n("repo", "octo/hello.js")]);
    assert_eq!(p("fix @octo bug", &terms), vec![x("fix"), t("user", "octo"), x("bug")]);
}

#[test]
fn at_user_needs_word_boundary() {
    let terms = ["repo", "user"];
    assert_eq!(p("@octo!", &terms), vec![x("@octo!")]);
    assert_eq!(p("mail@octo", &terms), vec![x("mail@octo")]);
}

#[test]
fn at_shorthand_only_when_term_enabled() {
    assert_eq!(p("@octo/hello", &["user"]), vec![x("@octo/hello")]);
    assert_eq!(p("@octo", &["repo"]), vec![x("@octo")]);
}

#[test]
fn hash_topic() {
    assert_eq!(p("#rust -#go", &["topic"]), vec![t("topic", "rust"), n("topic", "go")]);
    assert_eq!(p("#rust", &["label"]), vec![x("#rust")]);
}

#[test]
fn me_macro() {
    let mut o = ParseOptions::new(&["author"]);
    o.viewer_login = Some("mona".into());
    assert_eq!(parse("author:@me", &o), vec![t("author", "@me")]);
    o.replace_me = true;
    assert_eq!(parse("author:@ME", &o), vec![t("author", "mona")]);
}

#[test]
fn today_macro() {
    let mut o = ParseOptions::new(&["created"]);
    o.today = Some("2026-12-06".into());
    assert_eq!(parse("created:>=@today", &o), vec![t("created", ">=2026-12-06")]);
}

#[test]
fn input_is_stripped() {
    assert_eq!(p("\n label:x \n", &["label"]), vec![t("label", "x")]);
}

#[test]
fn newline_separates_text() {
    assert_eq!(p("a\nlabel:x", &["label"]), vec![x("a"), t("label", "x")]);
}

#[test]
fn unicode_text() {
    assert_eq!(p("héllo label:ünï", &["label"]), vec![x("héllo"), t("label", "ünï")]);
}

#[test]
fn stringify_roundtrip() {
    let c = vec![x("parser"), t("label", "search"), n("author", "TwP")];
    assert_eq!(stringify(&c), "parser label:search -author:TwP");
}

#[test]
fn stringify_encodes_spaces_and_quotes() {
    assert_eq!(encode_value("1.0.0: \"The Big One\""), "\"1.0.0: \\\"The Big One\\\"\"");
    assert_eq!(stringify(&[t("label", "help wanted")]), "label:\"help wanted\"");
    assert_eq!(stringify(&[Component::list("label", &["a", "b c"])]), "label:a,\"b c\"");
}

#[test]
fn filter_terms_keeps_order() {
    let c = vec![t("a", "1"), x("q"), t("b", "2")];
    let out = filter_terms(c, |t| t.key == "b");
    assert_eq!(out, vec![x("q"), t("b", "2")]);
}

#[test]
fn normalize_keeps_rightmost_unique() {
    let c = p("author:a foo author:b label:x label:y", &["author", "label"]);
    assert_eq!(normalize(c, &["author"]), vec![x("foo"), t("author", "b"), t("label", "x"), t("label", "y")]);
}

#[test]
fn normalize_no_counts_as_field() {
    let c = p("milestone:v1 no:milestone", &["milestone", "no"]);
    assert_eq!(normalize(c, &["milestone"]), vec![t("no", "milestone")]);
}

#[test]
fn issue_normalize_state_and_type_to_is() {
    let o = SearchType::Issues.parse_options();
    let c = parse("state:open type:issue", &o);
    assert_eq!(normalize_issue_query(c), vec![t("is", "open"), t("is", "issue")]);
}

#[test]
fn issue_normalize_default_order() {
    let o = SearchType::Issues.parse_options();
    assert_eq!(normalize_issue_query(parse("is:issue is:open", &o)), vec![t("is", "open"), t("is", "issue")]);
    assert_eq!(normalize_issue_query(parse("is:pr is:open", &o)), vec![t("is", "open"), t("is", "pr")]);
}

#[test]
fn issue_normalize_rightmost_is_per_group() {
    let o = SearchType::Issues.parse_options();
    let c = parse("is:open is:issue is:closed is:pr", &o);
    assert_eq!(normalize_issue_query(c), vec![t("is", "closed"), t("is", "pr")]);
}

#[test]
fn issue_normalize_drops_unknown_is() {
    let o = SearchType::Issues.parse_options();
    assert_eq!(normalize_issue_query(parse("is:bogus is:open", &o)), vec![t("is", "open")]);
}

#[test]
fn issue_normalize_draft() {
    let o = SearchType::Issues.parse_options();
    let c = normalize_issue_query(parse("is:draft", &o));
    assert_eq!(stringify(&c), "draft:true");
    let c = normalize_issue_query(parse("-is:draft", &o));
    assert_eq!(stringify(&c), "draft:false");
}

#[test]
fn issue_normalize_org_and_repo() {
    let o = SearchType::Issues.parse_options();
    let c = normalize_issue_query(parse("org:octo repo:hello bug", &o));
    assert_eq!(c, vec![t("repo", "octo/hello"), x("bug")]);
    let c = normalize_issue_query(parse("org:octo repo:other/hello", &o));
    assert_eq!(c, vec![t("org", "octo"), t("repo", "other/hello")]);
}

#[test]
fn issue_normalize_label_vs_no_label() {
    let o = SearchType::Issues.parse_options();
    let c = normalize_issue_query(parse("label:a no:label", &o));
    assert_eq!(c, vec![t("no", "label")]);
    let c = normalize_issue_query(parse("no:label label:a label:b", &o));
    assert_eq!(c, vec![t("label", "a"), t("label", "b")]);
}

#[test]
fn issue_normalize_review_request_incompatible() {
    let o = SearchType::Issues.parse_options();
    let c = normalize_issue_query(parse("review-requested:a user-review-requested:b", &o));
    assert_eq!(c, vec![t("user-review-requested", "b")]);
}

#[test]
fn parsed_query_collects_qualifiers() {
    let pq = ParsedQuery::new("fix label:bug -label:wontfix label:a,b crash", &SearchType::Issues.parse_options());
    assert_eq!(pq.query, "fix crash");
    let l = pq.qualifiers.get("label").unwrap();
    assert_eq!(l.must, vec![Val::s("bug")]);
    assert_eq!(l.must_not, vec![Val::s("wontfix")]);
    assert_eq!(l.and_should, vec![vec![Val::s("a"), Val::s("b")]]);
}

#[test]
fn parsed_query_always_has_repo_and_user() {
    let pq = ParsedQuery::new("repo:a/b user:c", &ParseOptions::new(&[]));
    assert_eq!(pq.qualifiers.must("repo"), vec![Val::s("a/b")]);
    assert_eq!(pq.qualifiers.must("user"), vec![Val::s("c")]);
}

#[test]
fn parsed_query_negated_list_goes_to_must_not() {
    let pq = ParsedQuery::new("-label:a,b", &SearchType::Issues.parse_options());
    assert_eq!(pq.qualifiers.get("label").unwrap().must_not, vec![Val::s("a"), Val::s("b")]);
}

#[test]
fn environment_qualifier() {
    let pq = ParsedQuery::new("environment:local foo", &ParseOptions::new(&["environment"]));
    assert_eq!(pq.environment.as_deref(), Some("local"));
    assert!(!pq.qualifiers.has("environment"));
}
