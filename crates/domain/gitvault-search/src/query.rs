//! Turning a search phrase into a backend request.
//!
//! Port of the Rails side of `Search::Query`
//! (packages/search/app/models/search/query.rb) and of the three query types
//! the REST search API uses for issues, repositories and users:
//! `Search::Queries::IssueQuery` (packages/issues/app/models/search/queries/issue_query.rb),
//! `Search::Queries::RepoQuery` (packages/search_repositories/app/public/search/queries/repo_query.rb),
//! `Search::Queries::UserQuery` (packages/users/app/models/search/queries/user_query.rb).

use crate::backend::{SearchRequest, SortKey, SortOrder};
use crate::documents::Index;
use crate::error::SearchError;
use crate::fields::{self, Directory, Execution, FieldFilter, TermOpts};
use crate::filter::Filter;
use crate::parser::{self, ParseOptions};
use crate::qualifiers::{ParsedQuery, Qualifiers, Val};
use crate::range::RangeKind;
use crate::response::Pagination;
use crate::visibility::{RepoAccess, RepositoryScope, ScopeOptions, Viewer};

/// Legacy `Search::Query::REASON_EMPTY_QUERY` (query.rb:1366).
pub const REASON_EMPTY_QUERY: &str = "None of the search qualifiers apply to this search type.";
pub const REASON_TOO_LONG: &str = "The search is longer than 256 characters.";
pub const REASON_TOO_MANY_OPERATORS: &str = "More than five AND / OR / NOT operators were used.";
pub const REASON_ONLY_OPERATORS: &str = "The search contains only logical operators (AND / OR / NOT) without any search terms. Logical operators only apply to text, not to qualifiers.";
pub const REASON_LINKED_TYPE: &str = "Unsupported type for the closing reference filter.";
pub const REASON_LINKED_SAME_TYPE: &str = "Cannot search for the closing reference for the same type as the type filter.";

/// Legacy `Search::Query.max_offset_default` (query.rb:39-41).
pub const MAX_OFFSET: usize = 1000;
/// Legacy `Search::Query.max_offset_window_default` (query.rb:25-27).
pub const MAX_OFFSET_WINDOW: usize = 10_000;

/// Legacy `USERNAME_SEARCH_FIELDS` (query.rb:62-76): qualifiers where `@me`
/// means the viewer.
pub const USERNAME_SEARCH_FIELDS: [&str; 13] = [
    "user",
    "org",
    "owner",
    "author",
    "assignee",
    "mentions",
    "commenter",
    "involves",
    "reviewed-by",
    "review-requested",
    "user-review-requested",
    "team-review-requested-user",
    "review-involves",
];

/// Legacy `OPERATORS` (query.rb:1664).
const OPERATORS: [&str; 5] = ["AND", "OR", "NOT", "||", "&&"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchType {
    Issues,
    Repositories,
    Users,
}

impl SearchType {
    /// Legacy `field_list` per query class.
    pub fn field_list(self) -> &'static [&'static str] {
        match self {
            SearchType::Issues => &[
                "in", "sort", "author", "assignee", "team-review-requested", "mentions", "commenter", "involves",
                "milestone", "label", "lang", "language", "team", "user", "org", "owner", "repo", "created",
                "updated", "merged", "closed", "comments", "type", "state", "is", "has", "no", "status",
                "issue_type", "field", "head", "base", "reactions", "interactions", "project",
                "user-review-requested", "review", "reviewed-by", "review-requested", "archived", "draft", "linked",
                "reviewable-state", "reason", "parent-issue", "sub-issue", "team-review-requested-user",
                "review-involves", "suggestions",
            ],
            SearchType::Repositories => &[
                "in", "sort", "size", "forks", "fork", "pushed", "user", "org", "owner", "repo", "lang", "language",
                "license", "created", "followers", "stars", "mirror", "template", "is", "topic", "topics",
                "archived", "help-wanted-issues", "good-first-issues", "has", "visibility", "sponsorable", "no",
                "contributed-by", "admin", "deployed", "deployable", "runtime-risk",
            ],
            SearchType::Users => &[
                "in", "sort", "fullname", "repos", "location", "lang", "language", "user", "org", "created",
                "followers", "type", "is",
            ],
        }
    }

    /// Legacy `enumerable_terms` (issue_query.rb:253-255; others none).
    pub fn enumerable_terms(self) -> &'static [&'static str] {
        match self {
            SearchType::Issues => &["label", "parent-issue", "sub-issue", "org"],
            _ => &[],
        }
    }

    /// Legacy `SORT_MAPPINGS`.
    pub fn sort_mappings(self) -> &'static [(&'static str, &'static [&'static str])] {
        match self {
            SearchType::Issues => &[
                ("comments", &["num_comments"]),
                ("created", &["created_at"]),
                ("updated", &["updated_at"]),
                ("reactions", &["num_reactions"]),
                ("reactions-+1", &["reactions.+1"]),
                ("reactions--1", &["reactions.-1"]),
                ("reactions-smile", &["reactions.smile"]),
                ("reactions-thinking_face", &["reactions.thinking_face"]),
                ("reactions-heart", &["reactions.heart"]),
                ("reactions-tada", &["reactions.tada"]),
                ("reactions-rocket", &["reactions.rocket"]),
                ("reactions-eyes", &["reactions.eyes"]),
                ("interactions", &["num_interactions"]),
                ("suggestions", &["pending_suggestions_count"]),
                ("relevance", &[]),
                ("issue_id", &["issue_id"]),
                ("milestone_prio", &["milestone_prio"]),
            ],
            SearchType::Repositories => &[
                ("stars", &["followers"]),
                ("forks", &["forks"]),
                ("updated", &["pushed_at"]),
                ("help-wanted-issues", &["help_wanted_issues_count"]),
                ("name", &["name_sort"]),
                ("topics", &["num_topics"]),
                ("size", &["size"]),
                ("language", &["language"]),
                ("license", &["license_id"]),
            ],
            SearchType::Users => {
                &[("followers", &["followers"]), ("joined", &["created_at"]), ("repositories", &["repos"])]
            }
        }
    }

    /// Legacy `DEFAULT_SORT`.
    pub fn default_sort(self) -> (&'static str, &'static str) {
        match self {
            SearchType::Issues => ("created", "desc"),
            SearchType::Repositories => ("stars", "desc"),
            SearchType::Users => ("followers", "desc"),
        }
    }

    /// Legacy `unique_field_list` (issue_query.rb:24-29).
    pub fn unique_field_list(self) -> &'static [&'static str] {
        match self {
            SearchType::Issues => &[
                "assignee", "author", "linked", "milestone", "mentions", "review", "team-review-requested",
                "user-review-requested", "review-requested", "reviewed-by", "team-review-requested-user",
                "review-involves", "sort", "state", "type", "status", "reason",
            ],
            _ => &[],
        }
    }

    pub fn index(self) -> Index {
        match self {
            SearchType::Issues => Index::Issues,
            SearchType::Repositories => Index::Repos,
            SearchType::Users => Index::Users,
        }
    }

    pub fn parse_options(self) -> ParseOptions {
        ParseOptions::new(self.field_list()).enumerable(self.enumerable_terms())
    }
}

/// Everything [`compile`] needs.
pub struct SearchInput<'a> {
    pub phrase: &'a str,
    pub viewer: Option<&'a Viewer>,
    /// The REST `sort` / `order` parameters, already checked against
    /// [`SearchType::sort_mappings`] (legacy `sort_expression_for`).
    pub sort: Option<(String, String)>,
    pub pagination: Pagination,
    pub directory: &'a dyn Directory,
    pub access: &'a dyn RepoAccess,
    pub scope: ScopeOptions,
}

/// Legacy `Api::Search::Helpers#sort_expression_for` (app/api/search.rb:55-68).
pub fn sort_expression(search_type: SearchType, sort: Option<&str>, order: Option<&str>) -> Option<(String, String)> {
    let sort = sort.filter(|s| !s.trim().is_empty())?;
    let direction = if order == Some("asc") { "asc" } else { "desc" };
    search_type.sort_mappings().iter().any(|(k, _)| *k == sort).then(|| (sort.to_string(), direction.to_string()))
}

// ---------------------------------------------------------------------------
// Free-text handling (query.rb:538-560, 1668-1691, lib/search.rb:195-201)

/// Legacy `Query#query=`: drop an unmatched trailing quote, then quote words.
pub fn clean_query(value: &str, quote_words: bool) -> String {
    let mut q = parser::rstrip(value).to_string();
    if !q.is_empty() && q.chars().all(|c| c == '"') {
        return String::new();
    }
    let s: Vec<char> = q.chars().collect();
    // quote_count = scan(/(?=^"|[^\\]")/)
    let count = (0..s.len())
        .filter(|&i| (i == 0 && s[0] == '"') || (s[i] != '\\' && s.get(i + 1) == Some(&'"')))
        .count();
    if count % 2 == 1 {
        if let Some(qpos) = last_unmatched_quote(&s) {
            let mut t = s.clone();
            t.remove(qpos);
            q = t.into_iter().collect();
        }
    }
    if quote_words {
        q = quote_each_word(&q);
    }
    q
}

/// The quote `sub!(/(^|[^\\])"(?!.*[^\\]")/, '\1')` removes.
fn last_unmatched_quote(s: &[char]) -> Option<usize> {
    let later_unescaped = |q: usize| {
        let mut j = q + 1;
        while j + 1 < s.len() {
            if s[j] != '\\' && s[j + 1] == '"' {
                return true;
            }
            if s[j] == '\n' {
                return false;
            }
            j += 1;
        }
        false
    };
    for i in 0..s.len() {
        if i == 0 && s[0] == '"' && !later_unescaped(0) {
            return Some(0);
        }
        if s[i] != '\\' && s.get(i + 1) == Some(&'"') && !later_unescaped(i + 1) {
            return Some(i + 1);
        }
    }
    None
}

/// Legacy `Query#quote_words` (query.rb:1668-1691).
pub fn quote_each_word(value: &str) -> String {
    let words: Vec<&str> = value.split_whitespace().collect();
    if words.len() <= 1 || words.iter().any(|w| OPERATORS.contains(w)) {
        return value.to_string();
    }
    let mut total = 0;
    words
        .iter()
        .map(|w| {
            let n = w.matches('"').count();
            total += n;
            if n > 0 || (!w.is_empty() && w.chars().all(|c| c.is_ascii_digit())) || total % 2 == 1 {
                w.to_string()
            } else {
                format!("\"{w}\"")
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Legacy `Search.escape_characters(text)` (lib/search.rb:195-201).
pub fn escape_characters(text: &str) -> String {
    let s: Vec<char> = text.chars().collect();
    let mut out = String::new();
    for (i, &c) in s.iter().enumerate() {
        if "+-&|/!()[]{}^~*?:".contains(c) || (c == '\\' && s.get(i + 1) != Some(&'"')) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Legacy `Query#escaped_query=` (query.rb:555-558).
pub fn escape_query(query: &str) -> String {
    let q: String = escape_characters(query).chars().map(|c| if c == '<' || c == '>' { ' ' } else { c }).collect();
    let s: Vec<char> = q.chars().collect();
    let in_class = |c: char| c == '"' || c == '\\' || parser::is_ws(c);
    // /^["\s\\]*$/ against any line.
    let blankish = (0..=s.len()).filter(|&p| p == 0 || s[p - 1] == '\n').any(|p| {
        let mut r = p;
        while r < s.len() && in_class(s[r]) {
            r += 1;
        }
        r == s.len() || s[p..r].contains(&'\n')
    });
    if blankish {
        String::new()
    } else {
        q
    }
}

/// Count of `(?:^|\s+)(NOT|AND|OR|&&|\|\|)(?:\s+|$)` matches.
fn operator_count(q: &str) -> usize {
    let s: Vec<char> = q.chars().collect();
    let n = s.len();
    let op_at = |p: usize| -> Option<usize> {
        for op in ["NOT", "AND", "OR", "&&", "||"] {
            let oc: Vec<char> = op.chars().collect();
            if p + oc.len() <= n && s[p..p + oc.len()] == oc[..] {
                let mut e = p + oc.len();
                if e == n || s[e] == '\n' {
                    return Some(e);
                }
                if parser::is_ws(s[e]) {
                    while e < n && parser::is_ws(s[e]) {
                        e += 1;
                    }
                    return Some(e);
                }
            }
        }
        None
    };
    let match_at = |p: usize| -> Option<usize> {
        if p == 0 || s[p - 1] == '\n' {
            if let Some(e) = op_at(p) {
                return Some(e);
            }
        }
        if parser::is_ws(s[p]) {
            let mut q = p;
            while q < n && parser::is_ws(s[q]) {
                q += 1;
            }
            return op_at(q);
        }
        None
    };
    let mut count = 0;
    let mut cur = 0;
    while let Some(e) = (cur..n).find_map(match_at) {
        count += 1;
        cur = e;
    }
    count
}

/// Legacy `Query#valid_query?` text checks (query.rb:1335-1350).
pub fn validate_text(query: &str) -> Result<(), String> {
    if query.chars().count() > 256 {
        return Err(REASON_TOO_LONG.into());
    }
    if operator_count(query) > 5 {
        return Err(REASON_TOO_MANY_OPERATORS.into());
    }
    let parts: Vec<&str> = query.split(parser::is_ws).filter(|p| !p.is_empty()).collect();
    let leading_empty = query.starts_with(parser::is_ws);
    if !parts.is_empty() && !leading_empty && parts.iter().all(|p| OPERATORS.contains(p)) {
        return Err(REASON_ONLY_OPERATORS.into());
    }
    Ok(())
}

/// Legacy `Query#sort` from `sort:` qualifiers (query.rb:434-457).
pub fn sort_from_qualifiers(q: &mut Qualifiers, query: &str, default: (&str, &str)) -> Vec<(String, String)> {
    let values: Vec<String> = q
        .remove("sort")
        .map(|b| b.must.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let parts: Vec<String> = values
        .iter()
        .flat_map(|s| s.split([',', ' ', '\t', '\n']).map(str::to_string).collect::<Vec<_>>())
        .collect();
    if parts.is_empty() {
        return if query.is_empty() || query == "\"\"" {
            vec![(default.0.to_string(), default.1.to_string())]
        } else {
            vec![]
        };
    }
    parts
        .iter()
        .filter(|p| !p.is_empty())
        .map(|p| {
            let p = p.to_lowercase();
            for dir in ["asc", "desc"] {
                if let Some(field) = p.strip_suffix(&format!("-{dir}")) {
                    if !field.is_empty() {
                        return (field.to_string(), dir.to_string());
                    }
                }
            }
            (p, "desc".to_string())
        })
        .collect()
}

/// Legacy `build_sort_section(sort, "_score", MAPPINGS)` (query.rb:1237-1248).
pub fn build_sort(search_type: SearchType, sort: &[(String, String)]) -> Vec<SortKey> {
    let mut out = vec![];
    for (field, dir) in sort {
        if let Some((_, targets)) = search_type.sort_mappings().iter().find(|(k, _)| k == field) {
            for t in targets.iter() {
                out.push(SortKey::Field(t.to_string(), if dir == "asc" { SortOrder::Asc } else { SortOrder::Desc }));
            }
        }
    }
    out.push(SortKey::Score);
    out
}

/// Legacy `search_in` (query.rb:1313-1323): the `in:` qualifier, removed.
fn search_in(q: &mut Qualifiers) -> Vec<String> {
    q.remove("in")
        .map(|b| {
            b.must
                .iter()
                .filter_map(|v| v.as_str())
                .flat_map(|s| s.split([',', ' ']).map(|x| x.to_lowercase()).collect::<Vec<_>>())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// Legacy `Query#qualifiers=` `@me` replacement (query.rb:565-588).
fn apply_me(q: &mut Qualifiers, viewer: Option<&Viewer>) {
    let Some(v) = viewer else { return };
    for term in USERNAME_SEARCH_FIELDS {
        if let Some(b) = q.0.get_mut(term) {
            b.map_all(|val| match val {
                Val::Str(s) if s.eq_ignore_ascii_case(crate::MACRO_ME) => Some(Val::Str(v.login.clone())),
                o => Some(o),
            });
        }
    }
}

// ---------------------------------------------------------------------------
// Issues

fn lower(v: Val) -> Option<Val> {
    Some(match v {
        Val::Str(s) => Val::Str(s.to_lowercase()),
        o => o,
    })
}

fn truthy(v: Val) -> Option<Val> {
    Some(Val::Bool(match v {
        Val::Bool(b) => b,
        Val::Str(s) => s.to_lowercase().contains("true"),
        _ => false,
    }))
}

fn strs(vals: &[Val]) -> Vec<String> {
    vals.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()
}

/// Legacy `IssueQuery#qualifiers=` (issue_query.rb:338-522).
pub fn issue_qualifiers(q: &mut Qualifiers) {
    if let Some(t) = q.get("type").cloned() {
        for v in strs(&t.must_not) {
            let (types, issue_types): (Vec<String>, Vec<String>) =
                v.to_lowercase().split(',').map(str::to_string).partition(|x| x == "issue" || x == "pr");
            if !types.is_empty() {
                q.entry("type").must_not = types.into_iter().map(Val::Str).collect();
            }
            q.entry("issue_type").must_not.extend(issue_types.into_iter().map(Val::Str));
        }
        for v in strs(&t.must) {
            let (types, issue_types): (Vec<String>, Vec<String>) =
                v.to_lowercase().split(',').map(str::to_string).partition(|x| x == "issue" || x == "pr");
            if !types.is_empty() {
                q.entry("type").must = types.into_iter().map(Val::Str).collect();
            }
            if issue_types.len() > 1 {
                q.entry("issue_type").and_should.push(issue_types.into_iter().map(Val::Str).collect());
            } else {
                q.entry("issue_type").must.extend(issue_types.into_iter().map(Val::Str));
            }
        }
    }

    for v in strs(&q.must("is")) {
        let set = |q: &mut Qualifiers, k: &str, val: Val| {
            q.entry(k).clear().add_must(val);
        };
        match v.to_lowercase().as_str() {
            "issue" => set(q, "type", Val::s("issue")),
            "pr" | "pull-request" => set(q, "type", Val::s("pull-request")),
            "open" => set(q, "state", Val::s("open")),
            "closed" => set(q, "state", Val::s("closed")),
            "locked" => set(q, "locked", Val::Bool(true)),
            "unlocked" => set(q, "locked", Val::Bool(false)),
            "merged" => set(q, "merged_state", Val::Bool(true)),
            "unmerged" => set(q, "merged_state", Val::Bool(false)),
            "queued" => set(q, "queued", Val::Bool(true)),
            "archived" => set(q, "pr_archived", Val::Bool(true)),
            "public" => set(q, "public", Val::Bool(true)),
            "private" => set(q, "public", Val::Bool(false)),
            // `reviewable_state_searching_enabled?` is a per-user flag; the
            // default path is ported.
            "draft" => set(q, "draft", Val::Bool(true)),
            _ => {
                q.entry("label").add_must(Val::Str(v.clone()));
            }
        }
    }

    if let Some(b) = q.0.get_mut("assignee") {
        b.map_all(|v| Some(if v == Val::s("*") { Val::Exists } else { v }));
    }

    let is_not: Vec<String> = q.get("is").map(|b| strs(&b.must_not)).unwrap_or_default();
    for v in is_not {
        match v.to_lowercase().as_str() {
            "draft" => {
                q.entry("draft").clear().add_must(Val::Bool(false));
            }
            "queued" => {
                q.entry("queued").clear().add_must_not(Val::Bool(true));
            }
            "archived" => {
                q.entry("pr_archived").clear().add_must_not(Val::Bool(true));
            }
            "merged" => {
                q.entry("merged_state").clear().add_must_not(Val::Bool(true));
            }
            "unmerged" => {
                q.entry("merged_state").clear().add_must_not(Val::Bool(false));
            }
            _ => {}
        }
    }

    for v in strs(&q.must("no")) {
        let key = match v.to_lowercase().as_str() {
            "label" | "labels" => "label",
            "milestone" | "milestones" => "milestone",
            "project" => "project",
            "assignee" => "assignee",
            "review-requested" => "review-requested",
            "reviewed-by" => "reviewed-by",
            "parent-issue" => "parent-issue",
            "sub-issue" | "sub-issues" => "sub-issue",
            _ => continue,
        };
        q.entry(key).clear().add_must(Val::Missing);
    }

    for v in strs(&q.must("review")) {
        let norm = match v.to_lowercase().as_str() {
            "changes_requested" | "changes-requested" => "changes_requested",
            "approved" | "approval" => "approved",
            "rejected" => "rejected",
            "none" => "none",
            _ => continue,
        };
        q.entry("review").clear().add_must(Val::s(norm));
    }

    // `linked:` needs a type (issue_query.rb:489-521).
    let linked = q.get("linked").cloned();
    if let Some(l) = linked {
        for (vals, negative) in [(&l.must, false), (&l.must_not, true)] {
            for v in strs(vals) {
                let (value, other) = match v.as_str() {
                    "issue" => ("issue", "pull-request"),
                    "pr" | "pull-request" => ("pull-request", "issue"),
                    _ => continue,
                };
                let e = q.entry("linked");
                e.clear();
                if negative {
                    e.add_must_not(Val::s(value));
                } else {
                    e.add_must(Val::s(value));
                }
                if !q.must_p("type") {
                    q.entry("type").clear().add_must(Val::s(other));
                }
            }
        }
    }
}

/// Legacy `IssueQuery#filter_hash` (issue_query.rb:934-1100), in order.
fn issue_filters(q: &Qualifiers, dir: &dyn Directory, scope: &RepositoryScope) -> Vec<FieldFilter> {
    let t = TermOpts::default();
    let singular = TermOpts { singular: true, ..TermOpts::default() };
    let mut f = vec![
        fields::term_filter(q, "state", &[], t, None),
        fields::term_filter(q, "status", &[], t, None),
        fields::term_filter(q, "merged", &["merged_state"], t, None),
        fields::term_filter(q, "draft", &[], t, Some(&truthy)),
        fields::term_filter(q, "public", &[], t, None),
        fields::term_filter(q, "locked", &[], t, None),
        fields::enumerated_filter(q, "labels", &["label"], Execution::And, true),
        fields::term_filter(q, "queued", &[], t, None),
        fields::term_filter(q, "reviewable_state", &["reviewable-state"], t, None),
        fields::term_filter(q, "archived", &[], singular, Some(&truthy)),
        fields::term_filter(q, "pr_archived", &[], singular, Some(&truthy)),
        fields::term_filter(q, "has_closing_reference", &["linked"], singular, Some(&|v: Val| match v {
            Val::Str(s) if s.to_lowercase().contains("issue") || s.to_lowercase().contains("pull-request") => {
                Some(Val::Bool(true))
            }
            _ => None,
        })),
        fields::prefix_filter(q, "head_ref", &["head"]),
        fields::prefix_filter(q, "base_ref", &["base"]),
        fields::user_filter(q, "author_id", &["author"], dir),
        fields::user_filter(q, "assignee_id", &["assignee"], dir),
        fields::user_filter(q, "requested_reviewer_ids", &["review-requested"], dir),
        fields::user_filter(q, "reviewer_ids", &["reviewed-by"], dir),
        fields::term_filter(q, "review_status", &["review"], t, None),
        fields::user_filter(q, "comments.author_id", &["commenter"], dir),
        fields::user_filter(q, "mentioned_user_ids", &["mentions"], dir),
        fields::range_filter(q, "created_at", &["created"], RangeKind::Date),
        fields::range_filter(q, "updated_at", &["updated"], RangeKind::Date),
        fields::range_filter(q, "merged_at", &["merged"], RangeKind::Date),
        fields::range_filter(q, "closed_at", &["closed"], RangeKind::Date),
        fields::range_filter(q, "num_comments", &["comments"], RangeKind::Numeric),
        fields::range_filter(q, "num_reactions", &["reactions"], RangeKind::Numeric),
        fields::range_filter(q, "num_interactions", &["interactions"], RangeKind::Numeric),
        fields::range_filter(q, "pending_suggestions_count", &["suggestions"], RangeKind::Numeric),
        fields::milestone_filter(q),
        fields::language_filter(q, dir),
        fields::state_reason_filter(q),
    ];
    if !q.blank("issue_type") {
        f.push(fields::enumerated_filter(q, "issue_type_name", &["issue_type"], Execution::Plain, true));
    }
    let mut parent = fields::enumerated_filter(q, "parent_issue", &["parent-issue"], Execution::Plain, true);
    parent.name = "parent_issue".into();
    f.push(parent);
    f.push(fields::enumerated_filter(q, "sub_issue", &["sub-issue"], Execution::Plain, true));
    f.push(involves_filter(q, dir));
    // Index choice in legacy (`search_type_for_param`) is a `_type` filter here.
    let mut ty = fields::term_filter(q, "_type", &["type"], t, Some(&|v: Val| match v.as_str().map(str::to_lowercase).as_deref() {
        Some("issue") => Some(Val::s("issue")),
        Some("pr") | Some("pull-request") => Some(Val::s("pull_request")),
        _ => None,
    }));
    ty.blank = ty.must.is_empty() && ty.must_not.is_empty();
    f.push(ty);
    f.push(scope_filter(scope));
    f
}

/// Legacy `builder.involves_filter` (filter_builder.rb): a user matches if
/// any of the involvement fields holds them.
fn involves_filter(q: &Qualifiers, dir: &dyn Directory) -> FieldFilter {
    let fields_list = ["author_id", "assignee_id", "mentioned_user_ids", "requested_reviewer_ids", "reviewer_ids", "comments.author_id"];
    let mut f = fields::user_filter(q, "involves", &["involves"], dir);
    let expand = |flt: &Filter| -> Filter {
        let ids: Vec<serde_json::Value> = match flt {
            Filter::Term { value, .. } => vec![value.clone()],
            Filter::Terms { values, .. } => values.clone(),
            _ => vec![],
        };
        Filter::any(fields_list.iter().map(|fl| Filter::terms(fl, ids.clone())).collect())
    };
    f.must = f.must.iter().map(expand).collect();
    f.must_not = f.must_not.iter().map(expand).collect();
    f
}

fn scope_filter(scope: &RepositoryScope) -> FieldFilter {
    FieldFilter {
        name: "repo_id".into(),
        must: vec![scope.filter()],
        valid: scope.valid,
        invalid_reason: scope.invalid_reason().map(str::to_string),
        ..FieldFilter::default()
    }
}

// ---------------------------------------------------------------------------
// Repositories

/// Legacy `RepoQuery#qualifiers=` (repo_query.rb:140-169).
pub fn repo_qualifiers(q: &mut Qualifiers) {
    let is = q.must("is");
    if !is.is_empty() {
        q.entry("visibility").clear();
        for v in strs(&is) {
            match v.to_lowercase().as_str() {
                "private" => {
                    q.entry("visibility").add_must(Val::s("private"));
                }
                "public" => {
                    q.entry("visibility").add_must(Val::s("public"));
                }
                "internal" => {
                    q.entry("visibility").add_must(Val::s("internal"));
                }
                "sponsorable" => {
                    q.entry("sponsorable").clear().add_must(Val::Bool(true));
                }
                _ => {}
            }
        }
    }
    for v in strs(&q.must("has")) {
        if v.to_lowercase() == "funding-file" {
            q.entry("has_funding_file").clear().add_must(Val::Bool(true));
        }
    }
}

fn exact_true(v: Val) -> Option<Val> {
    Some(Val::Bool(match v {
        Val::Bool(b) => b,
        Val::Str(s) => s.eq_ignore_ascii_case("true"),
        _ => false,
    }))
}

/// Legacy `RepoQuery#filter_hash` (repo_query.rb:386-534), default path
/// (`filter:repository`).
fn repo_filters(q: &mut Qualifiers, dir: &dyn Directory, scope: &RepositoryScope) -> Vec<FieldFilter> {
    if !q.must_p("fork") {
        q.entry("fork").add_must(Val::Bool(false));
    }
    let t = TermOpts::default();
    let singular = TermOpts { singular: true, ..TermOpts::default() };
    let q: &Qualifiers = q;
    let mut visibility = fields::enumerated_filter(q, "visibility", &[], Execution::Plain, true);
    visibility.name = "visibility".into();
    vec![
        fields::term_filter(q, "public", &[], t, None),
        fields::language_filter(q, dir),
        fields::term_filter(q, "license_id", &["license"], t, Some(&lower)),
        visibility,
        fields::term_filter(q, "fork", &[], singular, Some(&|v: Val| match v {
            Val::Str(s) if s.eq_ignore_ascii_case("true") => None,
            Val::Str(s) if s.eq_ignore_ascii_case("only") => Some(Val::Bool(true)),
            _ => Some(Val::Bool(false)),
        })),
        fields::term_filter(q, "mirror", &[], singular, Some(&exact_true)),
        fields::term_filter(q, "template", &[], singular, Some(&exact_true)),
        fields::term_filter(q, "archived", &[], singular, Some(&exact_true)),
        fields::term_filter(q, "sponsorable", &[], singular, Some(&exact_true)),
        fields::range_filter(q, "forks", &[], RangeKind::Numeric),
        fields::range_filter(q, "size", &[], RangeKind::Numeric),
        fields::range_filter(q, "followers", &["followers", "stars"], RangeKind::Numeric),
        fields::range_filter(q, "created_at", &["created"], RangeKind::Date),
        fields::range_filter(q, "pushed_at", &["pushed"], RangeKind::Date),
        scope_filter(scope),
        fields::range_filter(q, "num_topics", &["topics"], RangeKind::Numeric),
        fields::term_filter(q, "has_funding_file", &[], t, None),
        fields::range_filter(q, "help_wanted_issues_count", &["help-wanted-issues"], RangeKind::Numeric),
        fields::range_filter(q, "good_first_issue_issues_count", &["good-first-issues"], RangeKind::Numeric),
        topic_filter(q),
    ]
}

/// `topic:` qualifiers as a filter on `applied_topics` (legacy builds this
/// into the query part with `topic_query_for`).
fn topic_filter(q: &Qualifiers) -> FieldFilter {
    let mut f = fields::enumerated_filter(q, "applied_topics", &["topic"], Execution::And, true);
    f.name = "topic".into();
    f
}

// ---------------------------------------------------------------------------
// Users

/// Legacy `UserQuery#filter_hash` (user_query.rb:173-211).
fn user_filters(q: &mut Qualifiers, dir: &dyn Directory) -> Vec<FieldFilter> {
    for v in strs(&q.must("is")) {
        if v.eq_ignore_ascii_case("sponsorable") {
            q.entry("sponsorable").clear().add_must(Val::Bool(true));
        }
    }
    let q: &Qualifiers = q;
    let mut f = vec![
        fields::term_filter(q, "sponsorable", &[], TermOpts::default(), None),
        fields::language_filter(q, dir),
        fields::match_filter(q, "location", &["location"]),
        fields::match_filter(q, "name", &["fullname"]),
        fields::user_filter(q, "user_id", &["user", "org"], dir),
        fields::range_filter(q, "followers", &[], RangeKind::Numeric),
        fields::range_filter(q, "repos", &[], RangeKind::Numeric),
        fields::range_filter(q, "created_at", &["created"], RangeKind::Date),
    ];
    if q.must_p("type") {
        let mut ty = fields::term_filter(
            q,
            "organization",
            &["type"],
            TermOpts { singular: true, ..TermOpts::default() },
            Some(&|v: Val| match v.as_str().map(str::to_lowercase).as_deref() {
                Some("user") => Some(Val::Bool(false)),
                Some("org") | Some("organization") => Some(Val::Bool(true)),
                _ => None,
            }),
        );
        ty.name = "type".into();
        f.push(ty);
    }
    f
}

// ---------------------------------------------------------------------------

/// Legacy `Query#offset` (query.rb:887-900).
pub fn check_offset(offset: usize, per_page: usize, max_offset: usize, max_window: usize) -> Result<usize, SearchError> {
    if offset >= max_offset {
        return Err(SearchError::MaxOffset(format!("Only the first {max_offset} search results are available")));
    }
    if offset + per_page > max_window {
        return Err(SearchError::MaxOffset(format!(
            "The requested page includes results above the {max_window} limit"
        )));
    }
    Ok(offset)
}

/// Parse, validate and compile a search. Errors carry the legacy 422
/// messages (legacy `results_for`, app/api/search.rb:28-47).
pub fn compile(search_type: SearchType, input: &SearchInput<'_>) -> Result<SearchRequest, SearchError> {
    let pq = if input.phrase.is_empty() {
        ParsedQuery { phrase: String::new(), query: String::new(), qualifiers: Qualifiers::default(), environment: None }
    } else {
        ParsedQuery::new(input.phrase, &search_type.parse_options())
    };
    let query = clean_query(&pq.query, true);
    let escaped = escape_query(&query);
    let mut q = pq.qualifiers;
    apply_me(&mut q, input.viewer);

    let sort = match &input.sort {
        Some(s) => {
            q.remove("sort");
            vec![s.clone()]
        }
        None => sort_from_qualifiers(&mut q, &query, search_type.default_sort()),
    };
    let search_in = search_in(&mut q);

    let (filters, scope) = match search_type {
        SearchType::Issues => {
            issue_qualifiers(&mut q);
            let scope = RepositoryScope::build(&q, input.viewer, input.access, &input.scope);
            (issue_filters(&q, input.directory, &scope), Some(scope))
        }
        SearchType::Repositories => {
            repo_qualifiers(&mut q);
            let scope = RepositoryScope::build(&q, input.viewer, input.access, &input.scope);
            (repo_filters(&mut q, input.directory, &scope), Some(scope))
        }
        SearchType::Users => (user_filters(&mut q, input.directory), None),
    };
    let filters: Vec<FieldFilter> = filters.into_iter().filter(FieldFilter::keep).collect();

    validate_text(&query).map_err(SearchError::Invalid)?;
    if let Some(bad) = filters.iter().find(|f| !f.valid) {
        return Err(SearchError::Invalid(bad.invalid_reason.clone().unwrap_or_default()));
    }
    let names = |except: &[&str]| filters.iter().filter(|f| !except.contains(&f.name.as_str())).count();
    match search_type {
        SearchType::Issues => {
            if scope.as_ref().is_some_and(RepositoryScope::global) && escaped.is_empty() && names(&["repo_id", "_type"]) == 0 {
                return Err(SearchError::Invalid(REASON_EMPTY_QUERY.into()));
            }
            if let Some(l) = q.get("linked") {
                let all = strs(&l.all());
                if !all.iter().any(|v| v == "issue" || v == "pull-request") {
                    return Err(SearchError::Invalid(REASON_LINKED_TYPE.into()));
                }
                if q.must_p("type") && all == strs(&q.must("type")) {
                    return Err(SearchError::Invalid(REASON_LINKED_SAME_TYPE.into()));
                }
            }
        }
        SearchType::Repositories => {
            let topics = q.get("topic").is_some_and(|b| b.must_p() || b.and_should_p() || b.must_not_p());
            if scope.as_ref().is_some_and(RepositoryScope::global)
                && escaped.is_empty()
                && !topics
                && names(&["repo_id", "owner_id", "fork"]) == 0
            {
                return Err(SearchError::Invalid(REASON_EMPTY_QUERY.into()));
            }
        }
        SearchType::Users => {
            if escaped.is_empty() && filters.is_empty() {
                return Err(SearchError::Invalid(REASON_EMPTY_QUERY.into()));
            }
        }
    }

    let mut sort_keys = build_sort(search_type, &sort);
    if search_type == SearchType::Issues && sort_keys == [SortKey::Score] && escaped.is_empty() {
        sort_keys = vec![SortKey::Field("created_at".into(), SortOrder::Desc), SortKey::Score];
    }

    let per_page = input.pagination.per_page;
    let offset = check_offset((input.pagination.page - 1) * per_page, per_page, MAX_OFFSET, MAX_OFFSET_WINDOW)?;

    let visibility = scope.as_ref().map_or(Filter::MatchAll, RepositoryScope::filter);
    let filter = fields::combine(&filters.into_iter().filter(|f| f.name != "repo_id").collect::<Vec<_>>());
    Ok(SearchRequest {
        index: search_type.index(),
        text: escaped,
        raw_text: query,
        fields: query_fields(search_type, &search_in),
        filter,
        visibility,
        sort: sort_keys,
        offset,
        size: per_page,
    })
}

/// Legacy `query_fields` per type, boosts included.
pub fn query_fields(search_type: SearchType, search_in: &[String]) -> Vec<String> {
    let mut out: Vec<&str> = vec![];
    for f in search_in {
        match (search_type, f.as_str()) {
            (SearchType::Issues, "title") => out.push("title^1.5"),
            (SearchType::Issues, "body") => out.push("body"),
            (SearchType::Issues, "comments") => out.push("comments.body^0.8"),
            (SearchType::Repositories, "name") => out.extend(["name^2", "name.camel", "name.ngram^0.8", "name_with_owner"]),
            (SearchType::Repositories, "description") => out.push("description"),
            (SearchType::Repositories, "readme") => out.push("readme"),
            (SearchType::Repositories, "topics") => out.push("applied_topics"),
            (SearchType::Users, "login") => out.extend(["login^10", "login.ngram^0.8"]),
            (SearchType::Users, "email") => out.extend(["email", "email.plain"]),
            (SearchType::Users, "name") => out.push("name^1.2"),
            _ => {}
        }
    }
    if out.is_empty() {
        out = match search_type {
            SearchType::Issues => vec!["title^1.5", "body", "comments.body^0.8"],
            SearchType::Repositories => vec!["name^1.2", "name.camel", "name.ngram^0.8", "description", "applied_topics", "name_with_owner"],
            SearchType::Users => vec!["login^10", "login.ngram^0.8", "email", "email.plain", "name^1.2", "profile_bio"],
        };
    }
    out.into_iter().map(str::to_string).collect()
}

/// Legacy `IssueQuery.normalize` (issue_query.rb:153-245), used to render a
/// canonical query string. Emoji names in `sort:` are not converted.
pub fn normalize_issue_query(components: Vec<parser::Component>) -> Vec<parser::Component> {
    use parser::{Component, Term, TermValue};
    let mut c = parser::normalize(components, SearchType::Issues.unique_field_list());

    // normalize_org_and_repo_qualifiers
    let repos: Vec<usize> = c.iter().enumerate().filter(|(_, x)| x.as_term().is_some_and(|t| t.key == "repo")).map(|(i, _)| i).collect();
    let orgs: Vec<usize> = c.iter().enumerate().filter(|(_, x)| x.as_term().is_some_and(|t| t.key == "org")).map(|(i, _)| i).collect();
    if repos.len() == 1 && orgs.len() == 1 {
        let repo_val = c[repos[0]].as_term().and_then(|t| t.value.as_str()).map(str::to_string);
        let org_val = c[orgs[0]].as_term().and_then(|t| t.value.as_str()).map(str::to_string);
        if let (Some(r), Some(o)) = (repo_val, org_val) {
            if !r.contains('/') {
                let ri = repos[0];
                if let Component::Term(t) = &mut c[ri] {
                    t.value = TermValue::One(format!("{o}/{r}"));
                }
                c.remove(orgs[0]);
            }
        }
    }

    // is:draft -> draft:true / -is:draft -> draft:false; state:/type: -> is:
    let mut c: Vec<Component> = c
        .into_iter()
        .map(|x| match x {
            Component::Term(t) if t.key == "is" && t.value == TermValue::One("draft".into()) => {
                Component::Term(Term { key: "draft".into(), value: TermValue::Bool(!t.negated), negated: false })
            }
            Component::Term(mut t) if t.key == "state" || t.key == "type" => {
                t.key = "is".into();
                Component::Term(t)
            }
            o => o,
        })
        .collect();

    // Right-most is: per group.
    const IS_VALUES: [(&str, &[&str]); 6] = [
        ("type", &["issue", "pr"]),
        ("state", &["open", "closed", "unlocked", "locked"]),
        ("merged_state", &["merged", "unmerged"]),
        ("public", &["public", "private"]),
        ("queued", &["queued"]),
        ("archived", &["archived"]),
    ];
    let mut seen: Vec<&str> = vec![];
    c = parser::filter_terms(c, |t| {
        if t.key != "is" {
            return true;
        }
        let v = t.value.as_str().unwrap_or_default();
        for (group, values) in IS_VALUES {
            if !seen.contains(&group) && values.contains(&v) {
                seen.push(group);
                return true;
            }
        }
        false
    });

    // label vs no:label: the right-most kind wins.
    let mut seen_label: Option<bool> = None;
    c = parser::filter_terms(c, |t| {
        if t.key == "no" && t.value.as_str() == Some("label") {
            if seen_label.is_some() {
                false
            } else {
                seen_label = Some(false);
                true
            }
        } else if t.key == "label" {
            let s = *seen_label.get_or_insert(true);
            s
        } else {
            true
        }
    });

    // INCOMPATIBLE_FIELDS: review_requests.
    let mut seen_rr = false;
    c = parser::filter_terms(c, |t| {
        if t.key == "user-review-requested" || t.key == "review-requested" {
            if seen_rr {
                return false;
            }
            seen_rr = true;
        }
        true
    });

    let open_issue = vec![Component::term("is", "issue"), Component::term("is", "open")];
    let open_pr = vec![Component::term("is", "pr"), Component::term("is", "open")];
    if c == open_issue {
        vec![Component::term("is", "open"), Component::term("is", "issue")]
    } else if c == open_pr {
        vec![Component::term("is", "open"), Component::term("is", "pr")]
    } else {
        c
    }
}
