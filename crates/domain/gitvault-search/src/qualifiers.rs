//! Qualifier collections: legacy `Search::ParsedQuery::BoolCollection` and
//! the instance side of `Search::ParsedQuery`
//! (packages/search/app/models/search/parsed_query.rb:342-722).

use std::collections::BTreeMap;

use crate::parser::{parse, Component, ParseOptions, TermValue};

/// A qualifier value. Legacy values are Strings until the query classes
/// rewrite them into booleans or the `:missing` / `:exists` symbols.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Str(String),
    Bool(bool),
    Int(i64),
    Float(f64),
    /// Legacy `Search::Filter::MISSING`.
    Missing,
    /// Legacy `Search::Filter::EXISTS`.
    Exists,
}

impl Val {
    pub fn s(v: &str) -> Self {
        Val::Str(v.to_string())
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Val::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn is_symbol(&self) -> bool {
        matches!(self, Val::Missing | Val::Exists)
    }
}

/// must / must_not / should / and_should (parsed_query.rb:426-722). `None`
/// and empty are distinct in legacy only for `nil` checks; `must?` etc. treat
/// them alike, and so does this type.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BoolCollection {
    pub must: Vec<Val>,
    pub must_not: Vec<Val>,
    pub should: Vec<Val>,
    pub and_should: Vec<Vec<Val>>,
}

fn uniq(v: &mut Vec<Val>) {
    let mut out: Vec<Val> = Vec::with_capacity(v.len());
    for x in v.drain(..) {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    *v = out;
}

impl BoolCollection {
    pub fn must_p(&self) -> bool {
        !self.must.is_empty()
    }
    pub fn must_not_p(&self) -> bool {
        !self.must_not.is_empty()
    }
    pub fn should_p(&self) -> bool {
        !self.should.is_empty()
    }
    pub fn and_should_p(&self) -> bool {
        !self.and_should.is_empty()
    }

    pub fn blank(&self) -> bool {
        !(self.must_p() || self.must_not_p() || self.should_p() || self.and_should_p())
    }

    pub fn clear(&mut self) -> &mut Self {
        *self = Self::default();
        self
    }

    pub fn add_must(&mut self, v: Val) -> &mut Self {
        self.must.push(v);
        self
    }

    pub fn add_must_not(&mut self, v: Val) -> &mut Self {
        self.must_not.push(v);
        self
    }

    /// Legacy `uniq!` (parsed_query.rb:469-476): and_should groups are sorted
    /// and deduplicated.
    pub fn uniq(&mut self) {
        uniq(&mut self.must);
        uniq(&mut self.must_not);
        uniq(&mut self.should);
        let mut groups: Vec<Vec<Val>> = Vec::new();
        for mut g in std::mem::take(&mut self.and_should) {
            g.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
            if !groups.contains(&g) {
                groups.push(g);
            }
        }
        self.and_should = groups;
    }

    /// Legacy `merge!` (parsed_query.rb:485-496).
    pub fn merge(&mut self, other: &BoolCollection) {
        self.must.extend(other.must.iter().cloned());
        self.must_not.extend(other.must_not.iter().cloned());
        self.should.extend(other.should.iter().cloned());
        self.and_should.extend(other.and_should.iter().cloned());
    }

    /// Every value from every component (legacy `all`).
    pub fn all(&self) -> Vec<Val> {
        let mut v = self.must.clone();
        v.extend(self.must_not.iter().cloned());
        v.extend(self.should.iter().cloned());
        v.extend(self.and_should.iter().flatten().cloned());
        v
    }

    /// Legacy `map_all!` with `compact`: `None` drops the value.
    pub fn map_all(&mut self, mut f: impl FnMut(Val) -> Option<Val>) {
        self.must = std::mem::take(&mut self.must).into_iter().filter_map(&mut f).collect();
        self.must_not = std::mem::take(&mut self.must_not).into_iter().filter_map(&mut f).collect();
        self.should = std::mem::take(&mut self.should).into_iter().filter_map(&mut f).collect();
        self.and_should = std::mem::take(&mut self.and_should)
            .into_iter()
            .map(|g| g.into_iter().filter_map(&mut f).collect())
            .collect();
    }

    /// Legacy `intersect!` (parsed_query.rb:684-690).
    pub fn intersect(&mut self) {
        if self.must_not.is_empty() {
            return;
        }
        let not = self.must_not.clone();
        self.must.retain(|v| !not.contains(v));
        self.should.retain(|v| !not.contains(v));
        for g in &mut self.and_should {
            g.retain(|v| !not.contains(v));
        }
    }
}

/// Qualifiers keyed by name (legacy `Hash.new { BoolCollection.new(k) }`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Qualifiers(pub BTreeMap<String, BoolCollection>);

impl Qualifiers {
    pub fn get(&self, key: &str) -> Option<&BoolCollection> {
        self.0.get(key)
    }

    /// Legacy `qualifiers[key]` (auto-vivifying).
    pub fn entry(&mut self, key: &str) -> &mut BoolCollection {
        self.0.entry(key.to_string()).or_default()
    }

    /// Legacy `qualifiers.key?(key)`.
    pub fn has(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    pub fn must(&self, key: &str) -> Vec<Val> {
        self.get(key).map(|b| b.must.clone()).unwrap_or_default()
    }

    pub fn must_p(&self, key: &str) -> bool {
        self.get(key).is_some_and(BoolCollection::must_p)
    }

    pub fn blank(&self, key: &str) -> bool {
        self.get(key).is_none_or(BoolCollection::blank)
    }

    pub fn remove(&mut self, key: &str) -> Option<BoolCollection> {
        self.0.remove(key)
    }
}

/// Legacy `Search::ParsedQuery` instance: free-text query plus qualifiers.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedQuery {
    pub phrase: String,
    pub query: String,
    pub qualifiers: Qualifiers,
    /// Enterprise `environment:` qualifier.
    pub environment: Option<String>,
}

impl ParsedQuery {
    /// Legacy `ParsedQuery#parse` (parsed_query.rb:385-411). `repo` and
    /// `user` are always added (`include_legacy_qualifiers: true`).
    pub fn new(phrase: &str, opts: &ParseOptions) -> Self {
        let mut opts = opts.clone();
        for t in ["repo", "user"] {
            if !opts.has_term(t) {
                opts.terms.push(t.to_string());
            }
        }
        let mut query: Vec<String> = Vec::new();
        let mut qualifiers = Qualifiers::default();
        let mut environment = None;
        for c in parse(phrase, &opts) {
            match c {
                Component::Text(s) => query.push(s),
                Component::Term(t) => {
                    if t.key == "environment" {
                        environment = t.value.as_str().map(str::to_string);
                        continue;
                    }
                    let q = qualifiers.entry(&t.key);
                    match (t.value, t.negated) {
                        (TermValue::One(v), true) => q.must_not.push(Val::Str(v)),
                        (TermValue::List(l), true) => q.must_not.extend(l.into_iter().map(Val::Str)),
                        (TermValue::One(v), false) => q.must.push(Val::Str(v)),
                        (TermValue::List(l), false) => q.and_should.push(l.into_iter().map(Val::Str).collect()),
                        (TermValue::Bool(b), true) => q.must_not.push(Val::Bool(b)),
                        (TermValue::Bool(b), false) => q.must.push(Val::Bool(b)),
                    }
                }
            }
        }
        Self { phrase: phrase.to_string(), query: query.join(" "), qualifiers, environment }
    }
}
