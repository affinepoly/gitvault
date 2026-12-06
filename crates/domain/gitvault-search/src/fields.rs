//! Per-field filters built from qualifiers. Ports of the legacy filter
//! classes the issue, repository and user queries use:
//!
//! - `Search::Filter` and `#build_term_filter` (packages/search/app/models/search/filter.rb:10-214)
//! - `Search::Filters::TermFilter` (filters/term_filter.rb)
//! - `Search::Filters::EnumeratedTermFilter` (filters/enumerated_term_filter.rb)
//! - `Search::Filters::RangeFilter` / `DateRangeFilter` mapping (filters/range_filter.rb:72-83)
//! - `Search::Filters::UserFilter` (filters/user_filter.rb)
//! - `Search::Filters::MilestoneFilter` and `StateReasonFilter` (packages/issues)
//! - `Search::Filters::BoolFilter` (filters/bool_filter.rb) as [`combine`]

use serde_json::Value;

use crate::filter::Filter;
use crate::qualifiers::{BoolCollection, Qualifiers, Val};
use crate::range::{range_filter_for, RangeKind};

/// Lookups the filters need from other domains. Unknown names return `None`.
pub trait Directory {
    /// The user id for a lowercased display login (`app/<slug>` for apps).
    /// Must exclude spammy accounts and accounts the viewer may not search,
    /// as legacy `UserFilter#display_logins` does.
    fn user_id(&self, login: &str) -> Option<i64>;

    /// Linguist id for a language alias (lowercase, spaces as `-`). `None`
    /// drops the value, as legacy `Linguist::Language[...]` returning nil does.
    fn language_id(&self, _alias: &str) -> Option<i64> {
        None
    }
}

/// One entry of a legacy `filter_hash`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FieldFilter {
    pub name: String,
    pub must: Vec<Filter>,
    pub must_not: Vec<Filter>,
    pub should: Vec<Filter>,
    pub valid: bool,
    pub invalid_reason: Option<String>,
    /// Legacy `blank?`: the underlying collection had no values.
    pub blank: bool,
}

impl FieldFilter {
    fn new(name: &str) -> Self {
        Self { name: name.to_string(), valid: true, ..Self::default() }
    }

    fn invalid(mut self, reason: &str) -> Self {
        self.valid = false;
        self.invalid_reason = Some(reason.to_string());
        self
    }

    /// Legacy `filters.delete_if { |_, f| f.nil? || (f.valid? && f.blank?) }`.
    pub fn keep(&self) -> bool {
        !(self.valid && self.blank)
    }
}

pub fn val_json(v: &Val) -> Value {
    match v {
        Val::Str(s) => Value::String(s.clone()),
        Val::Bool(b) => Value::Bool(*b),
        Val::Int(i) => Value::from(*i),
        Val::Float(f) => serde_json::json!(f),
        Val::Missing => Value::String("missing".into()),
        Val::Exists => Value::String("exists".into()),
    }
}

/// Merge the collections for `keys` (legacy `Filter#bool_collection`).
pub fn collect(q: &Qualifiers, keys: &[&str]) -> BoolCollection {
    let mut bc = BoolCollection::default();
    for k in keys {
        if let Some(c) = q.get(k) {
            bc.merge(c);
        }
    }
    bc
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Execution {
    #[default]
    Plain,
    And,
}

/// Options of a legacy `TermFilter`.
#[derive(Clone, Copy, Debug, Default)]
pub struct TermOpts {
    pub singular: bool,
    pub execution: Execution,
    /// `EnumeratedTermFilter`: and_should groups become OR terms.
    pub enumerated: bool,
}

/// Legacy `Filter#build_term_filter`.
fn build_term(field: &str, values: &[Val], execution: Execution) -> Option<Filter> {
    match values {
        [] => None,
        [v] => Some(Filter::term(field, val_json(v))),
        vs if execution == Execution::And => Some(Filter::all(vs.iter().map(|v| Filter::term(field, val_json(v))).collect())),
        vs => Some(Filter::terms(field, vs.iter().map(val_json).collect())),
    }
}

/// Legacy `TermFilter#map_bool_collection` (term_filter.rb): uniq, map,
/// intersect, then `-x:missing` means exists and `-x:exists` means missing.
fn map_term_collection(bc: &mut BoolCollection, map: Option<&dyn Fn(Val) -> Option<Val>>) {
    bc.uniq();
    if let Some(f) = map {
        bc.map_all(f);
    }
    bc.intersect();
    if let Some(i) = bc.must_not.iter().position(|v| *v == Val::Missing) {
        bc.must_not.remove(i);
        bc.must.push(Val::Exists);
    }
    if let Some(i) = bc.must_not.iter().position(|v| *v == Val::Exists) {
        bc.must_not.remove(i);
        bc.must.push(Val::Missing);
    }
}

fn term_from_collection(name: &str, field: &str, bc: &BoolCollection, opts: TermOpts) -> FieldFilter {
    let mut f = FieldFilter::new(name);
    f.blank = bc.blank();

    // must (TermFilter#build)
    let base = if bc.must.contains(&Val::Missing) {
        Some(Filter::missing(field))
    } else if bc.must.contains(&Val::Exists) {
        Some(Filter::exists(field))
    } else if opts.singular {
        bc.must.first().map(|v| Filter::term(field, val_json(v)))
    } else {
        build_term(field, &bc.must, opts.execution)
    };
    f.must.extend(base);

    // must_not (TermFilter#must_not)
    match bc.must_not.as_slice() {
        [] => {}
        [v, ..] if bc.must_not.len() == 1 || opts.singular => f.must_not.push(Filter::term(field, val_json(v))),
        vs => f.must_not.extend(vs.iter().map(|v| Filter::term(field, val_json(v)))),
    }

    if opts.enumerated {
        // EnumeratedTermFilter#should / #must
        match bc.and_should.as_slice() {
            [] => {}
            [g] => f.should.push(Filter::terms(field, g.iter().map(val_json).collect())),
            groups => f.must.push(Filter::all(
                groups.iter().map(|g| Filter::any(vec![Filter::terms(field, g.iter().map(val_json).collect())])).collect(),
            )),
        }
    } else if bc.should_p() {
        f.should.extend(build_term(field, &bc.should, opts.execution));
    }
    f
}

/// Legacy `builder.term_filter(field, *keys, &block)`.
pub fn term_filter(
    q: &Qualifiers,
    field: &str,
    keys: &[&str],
    opts: TermOpts,
    map: Option<&dyn Fn(Val) -> Option<Val>>,
) -> FieldFilter {
    let keys: Vec<&str> = if keys.is_empty() { vec![field] } else { keys.to_vec() };
    let mut bc = collect(q, &keys);
    map_term_collection(&mut bc, map);
    term_from_collection(field, field, &bc, opts)
}

/// Legacy `builder.label_filter` / `enumerated_term_filter` with a downcase map.
pub fn enumerated_filter(q: &Qualifiers, field: &str, keys: &[&str], execution: Execution, downcase: bool) -> FieldFilter {
    let lower = |v: Val| Some(match v {
        Val::Str(s) => Val::Str(s.to_lowercase()),
        o => o,
    });
    term_filter(
        q,
        field,
        keys,
        TermOpts { enumerated: true, execution, singular: false },
        if downcase { Some(&lower) } else { None },
    )
}

/// Legacy `builder.range_filter` / `date_range_filter`.
pub fn range_filter(q: &Qualifiers, field: &str, keys: &[&str], kind: RangeKind) -> FieldFilter {
    let keys: Vec<&str> = if keys.is_empty() { vec![field] } else { keys.to_vec() };
    let mut bc = collect(q, &keys);
    let mut f = FieldFilter::new(field);
    f.blank = bc.blank();
    bc.uniq();
    let mut error = None;
    let mut map = |vals: Vec<Val>| -> Vec<Filter> {
        let mut out = vec![];
        for v in vals {
            if error.is_some() {
                break;
            }
            let s = match &v {
                Val::Str(s) => s.clone(),
                other => val_json(other).to_string(),
            };
            match range_filter_for(field, &s, kind) {
                Ok(Some(flt)) => out.push(flt),
                Ok(None) => {}
                Err(e) => error = Some(e),
            }
        }
        out
    };
    let must = map(std::mem::take(&mut bc.must));
    let must_not = map(std::mem::take(&mut bc.must_not));
    if let Some(e) = error {
        return f.invalid(&e);
    }
    let must: Vec<Filter> = must.into_iter().filter(|x| !must_not.contains(x)).collect();
    let build = |v: Vec<Filter>| -> Option<Filter> {
        match v.len() {
            0 => None,
            1 => v.into_iter().next(),
            _ => Some(Filter::any(v)),
        }
    };
    f.must.extend(build(must));
    f.must_not.extend(build(must_not));
    f
}

/// Legacy `UserFilter::INVALID_REASON` (filters/user_filter.rb).
pub const USER_INVALID_REASON: &str =
    "The listed users cannot be searched either because the users do not exist or you do not have permission to view the users.";

/// Legacy `builder.user_filter(field, *keys)` (filters/user_filter.rb).
/// `@me` must already be replaced by the viewer's login.
pub fn user_filter(q: &Qualifiers, field: &str, keys: &[&str], dir: &dyn Directory) -> FieldFilter {
    let mut bc = collect(q, keys);
    let must_flag = bc.must_p();
    let must_not_flag = bc.must_not_p();
    bc.map_all(|v| match v {
        Val::Str(login) => {
            let mut key = login.to_lowercase();
            if key != crate::MACRO_ME {
                key = key.strip_prefix('@').map(str::to_string).unwrap_or(key);
            }
            dir.user_id(&key).map(Val::Int)
        }
        other => Some(other),
    });
    bc.uniq();
    let valid = must_flag == bc.must_p() && must_not_flag == bc.must_not_p();
    map_term_collection(&mut bc, None);
    let mut f = term_from_collection(field, field, &bc, TermOpts::default());
    if !valid {
        f = f.invalid(USER_INVALID_REASON);
    }
    f
}

/// Legacy `builder.prefix_filter` with a downcase block.
pub fn prefix_filter(q: &Qualifiers, field: &str, keys: &[&str]) -> FieldFilter {
    let mut bc = collect(q, keys);
    bc.uniq();
    bc.map_all(|v| Some(match v {
        Val::Str(s) => Val::Str(s.to_lowercase()),
        o => o,
    }));
    bc.intersect();
    let mut f = FieldFilter::new(field);
    f.blank = bc.blank();
    let p = |v: &Val| Filter::Prefix { field: field.to_string(), value: v.as_str().unwrap_or_default().to_string() };
    match bc.must.len() {
        0 => {}
        1 => f.must.push(p(&bc.must[0])),
        _ => f.must.push(Filter::any(bc.must.iter().map(p).collect())),
    }
    f.must_not.extend(bc.must_not.iter().map(p));
    f
}

/// Legacy `builder.query_filter` (filters/query_filter.rb): text match with
/// a downcase block.
pub fn match_filter(q: &Qualifiers, field: &str, keys: &[&str]) -> FieldFilter {
    let mut bc = collect(q, keys);
    bc.uniq();
    bc.intersect();
    let mut f = FieldFilter::new(field);
    f.blank = bc.blank();
    let m = |v: &Val| Filter::Match { field: field.to_string(), text: v.as_str().unwrap_or_default().to_lowercase() };
    f.must.extend(bc.must.iter().map(m));
    f.must_not.extend(bc.must_not.iter().map(m));
    f
}

/// Legacy `builder.language_filter(:language_id, :language_id, :language, :lang)`.
pub fn language_filter(q: &Qualifiers, dir: &dyn Directory) -> FieldFilter {
    let map = |v: Val| match v {
        Val::Str(s) => {
            let alias: String = s.to_lowercase().chars().map(|c| if c.is_whitespace() { '-' } else { c }).collect();
            dir.language_id(&alias).map(Val::Int)
        }
        o => Some(o),
    };
    let mut bc = collect(q, &["language", "lang"]);
    let blank = bc.blank();
    map_term_collection(&mut bc, Some(&map));
    let mut f = term_from_collection("language_id", "language_id", &bc, TermOpts { enumerated: true, ..TermOpts::default() });
    // Legacy `blank?` is evaluated after mapping; a language that does not
    // resolve leaves the filter blank and it is dropped.
    f.blank = bc.blank() || blank;
    f
}

const MUST_EXIST: [&str; 2] = ["*", "any"];

/// Legacy `MilestoneFilter` (packages/issues/.../filters/milestone_filter.rb).
pub fn milestone_filter(q: &Qualifiers) -> FieldFilter {
    let mut f = FieldFilter::new("milestone");
    let Some(bc) = q.get("milestone") else {
        f.blank = true;
        return f;
    };
    f.blank = bc.blank();
    let mut musts: Vec<Filter> = vec![];
    let mut shoulds: Vec<Filter> = vec![];
    let classify = |quals: &[Val]| -> Option<Filter> {
        if quals.iter().any(|v| *v == Val::Exists || v.as_str().is_some_and(|s| MUST_EXIST.contains(&s))) {
            Some(Filter::exists("milestone_num"))
        } else if quals.iter().any(|v| *v == Val::Missing || v.as_str().is_some_and(|s| s == "none" || s == "no")) {
            Some(Filter::missing("milestone_num"))
        } else {
            None
        }
    };
    let title = |v: &Val| Value::String(v.as_str().unwrap_or_default().to_lowercase());
    if !bc.must.is_empty() {
        musts.push(classify(&bc.must).unwrap_or_else(|| Filter::term("milestone_title", title(&bc.must[0]))));
    }
    if !bc.must_not.is_empty() {
        musts.push(classify(&bc.must_not).unwrap_or_else(|| Filter::negate(Filter::term("milestone_title", title(&bc.must_not[0])))));
    }
    if !bc.should.is_empty() {
        let fl = classify(&bc.should).unwrap_or_else(|| {
            if bc.should.len() == 1 {
                Filter::term("milestone_title", title(&bc.should[0]))
            } else {
                Filter::terms("milestone_title", bc.should.iter().map(title).collect())
            }
        });
        if classify(&bc.should).is_some() {
            musts.push(fl);
        } else {
            shoulds.push(fl);
        }
    }
    // Legacy `must` returns only the first entry.
    f.must.extend(musts.into_iter().next());
    f.should.extend(shoulds.into_iter().next());
    f
}

/// ActiveSupport `parameterize.underscore` for state reasons.
fn parameterize_underscore(s: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in s.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            if dash && !out.is_empty() {
                out.push('_');
            }
            dash = false;
            out.push(c);
        } else {
            dash = true;
        }
    }
    out
}

/// Legacy `StateReasonFilter` with `accept_multiple_reasons: false`.
pub fn state_reason_filter(q: &Qualifiers) -> FieldFilter {
    let mut f = FieldFilter::new("state_reason");
    let Some(bc) = q.get("reason") else {
        f.blank = true;
        return f;
    };
    f.blank = bc.blank();
    let state = if let Some(Val::Str(s)) = q.get("state").and_then(|s| s.must.first()) {
        s.clone()
    } else if let Some(Val::Str(s)) = q.get("state").and_then(|s| s.must_not.first()) {
        if s == "closed" { "open".into() } else { "closed".into() }
    } else {
        "all".into()
    };
    let fragment = |reason: &str, negated: bool| -> Filter {
        let completed = reason == "completed";
        if (state == "closed" || state == "all") && completed {
            if negated {
                if state == "all" {
                    Filter::any(vec![Filter::exists("state_reason"), Filter::term("state", "open")])
                } else {
                    Filter::all(vec![Filter::exists("state_reason")])
                }
            } else {
                Filter::Bool {
                    must: vec![Filter::term("state", "closed")],
                    must_not: vec![Filter::exists("state_reason")],
                    should: vec![],
                }
            }
        } else if negated {
            Filter::negate(Filter::term("state_reason", parameterize_underscore(reason)))
        } else {
            Filter::term("state_reason", parameterize_underscore(reason))
        }
    };
    let mut musts = vec![];
    for (vals, neg) in [(&bc.must, false), (&bc.must_not, true), (&bc.should, false)] {
        if let Some(Val::Str(r)) = vals.first() {
            musts.push(fragment(r, neg));
        }
    }
    f.must.extend(musts.into_iter().next());
    f
}

/// Legacy `Search::Filters::BoolFilter#build` over a filter hash.
pub fn combine(filters: &[FieldFilter]) -> Filter {
    let mut must = vec![];
    let mut must_not = vec![];
    let mut should = vec![];
    for f in filters {
        must.extend(f.must.iter().cloned());
        must_not.extend(f.must_not.iter().cloned());
        should.extend(f.should.iter().cloned());
    }
    if must.is_empty() && must_not.is_empty() && should.is_empty() {
        return Filter::MatchAll;
    }
    Filter::Bool { must, must_not, should }
}
