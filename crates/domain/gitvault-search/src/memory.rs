//! In-memory `SearchBackend` for tests. It evaluates the filter structure
//! exactly and approximates text relevance with case-insensitive substring
//! matching (no scoring: `_score` sorts keep insertion order).

use std::cmp::Ordering;
use std::sync::RwLock;

use serde_json::Value;

use crate::backend::{SearchBackend, SearchHits, SearchRequest, SortKey, SortOrder};
use crate::documents::{Document, Index};
use crate::error::SearchError;
use crate::filter::{Filter, RangeBounds, RangeValue};

#[derive(Default)]
pub struct MemorySearchBackend {
    docs: RwLock<Vec<Document>>,
}

impl MemorySearchBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add or replace a document (by index and id).
    pub fn index(&self, doc: Document) {
        let mut docs = self.docs.write().expect("lock");
        docs.retain(|d| !(d.index == doc.index && d.id == doc.id && d.doc_type == doc.doc_type));
        docs.push(doc);
    }

    pub fn remove(&self, index: Index, id: &str) {
        self.docs.write().expect("lock").retain(|d| !(d.index == index && d.id == id));
    }

    /// Removes every document of `index` that `stale` matches and adds
    /// `doc`, in one step (searches never see neither or both).
    pub fn replace_where(&self, index: Index, stale: impl Fn(&Document) -> bool, doc: Option<Document>) {
        let mut docs = self.docs.write().expect("lock");
        docs.retain(|d| !(d.index == index && stale(d)));
        if let Some(doc) = doc {
            docs.retain(|d| !(d.index == doc.index && d.id == doc.id && d.doc_type == doc.doc_type));
            docs.push(doc);
        }
    }

    /// A copy of every document of `index`.
    pub fn documents(&self, index: Index) -> Vec<Document> {
        self.docs.read().expect("lock").iter().filter(|d| d.index == index).cloned().collect()
    }

    pub fn len(&self) -> usize {
        self.docs.read().expect("lock").len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

fn values_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(_), _) | (_, Value::Number(_)) => match (num(a), num(b)) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        },
        (Value::Bool(x), Value::String(s)) | (Value::String(s), Value::Bool(x)) => s == &x.to_string(),
        _ => a == b,
    }
}

fn cmp_bound(doc: &Value, bound: &RangeValue) -> Option<Ordering> {
    match bound {
        RangeValue::Number(n) => num(doc)?.partial_cmp(n),
        RangeValue::Date { value, .. } => {
            let d = doc.as_str()?;
            // Rounded and partial dates compare on the same-length prefix.
            let prefix: String = d.chars().take(value.chars().count()).collect();
            Some(prefix.as_str().cmp(value.as_str()))
        }
    }
}

fn in_range(doc: &Value, b: &RangeBounds) -> bool {
    let ok = |bound: &Option<RangeValue>, accept: &[Ordering]| match bound {
        None => true,
        Some(r) => cmp_bound(doc, r).is_some_and(|o| accept.contains(&o)),
    };
    ok(&b.gt, &[Ordering::Greater])
        && ok(&b.gte, &[Ordering::Greater, Ordering::Equal])
        && ok(&b.lt, &[Ordering::Less])
        && ok(&b.lte, &[Ordering::Less, Ordering::Equal])
}

pub fn matches(doc: &Document, f: &Filter) -> bool {
    match f {
        Filter::Term { field, value } => doc.values(field).iter().any(|v| values_equal(v, value)),
        Filter::Terms { field, values } => {
            doc.values(field).iter().any(|v| values.iter().any(|w| values_equal(v, w)))
        }
        Filter::Range { field, bounds } => doc.values(field).iter().any(|v| in_range(v, bounds)),
        Filter::Exists { field } => !doc.values(field).is_empty(),
        Filter::Prefix { field, value } => {
            doc.values(field).iter().any(|v| v.as_str().is_some_and(|s| s.starts_with(value.as_str())))
        }
        Filter::Match { field, text } => doc
            .values(field)
            .iter()
            .any(|v| v.as_str().is_some_and(|s| s.to_lowercase().contains(text.as_str()))),
        Filter::Bool { must, must_not, should } => {
            must.iter().all(|m| matches(doc, m))
                && !must_not.iter().any(|m| matches(doc, m))
                && (should.is_empty() || should.iter().any(|s| matches(doc, s)))
        }
        Filter::MatchAll => true,
        Filter::MatchNone => false,
    }
}

/// Words and quoted phrases of the free text; `NOT x` excludes `x`.
fn text_terms(raw: &str) -> (Vec<String>, Vec<String>) {
    let mut include = vec![];
    let mut exclude = vec![];
    let mut tokens = vec![];
    let mut cur = String::new();
    let mut quoted = false;
    for c in raw.chars() {
        match c {
            '"' => {
                if quoted || !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
                quoted = !quoted;
            }
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    let mut negate = false;
    for t in tokens {
        match t.as_str() {
            "AND" | "OR" | "&&" | "||" | "" => {}
            "NOT" => negate = true,
            _ => {
                let (neg, word) = match t.strip_prefix('-') {
                    Some(w) if !w.is_empty() => (true, w.to_string()),
                    _ => (false, t.clone()),
                };
                if negate || neg {
                    exclude.push(word.to_lowercase());
                } else {
                    include.push(word.to_lowercase());
                }
                negate = false;
            }
        }
    }
    (include, exclude)
}

fn base_field(f: &str) -> String {
    let f = f.split('^').next().unwrap_or(f);
    for suffix in [".camel", ".ngram", ".plain"] {
        if let Some(b) = f.strip_suffix(suffix) {
            return b.to_string();
        }
    }
    f.to_string()
}

fn text_matches(doc: &Document, req: &SearchRequest) -> bool {
    if req.text.is_empty() {
        return true;
    }
    let (include, exclude) = text_terms(&req.raw_text);
    let haystack: Vec<String> = req
        .fields
        .iter()
        .map(|f| base_field(f))
        .flat_map(|f| doc.values(&f))
        .filter_map(|v| v.as_str().map(str::to_lowercase))
        .collect();
    let has = |w: &String| haystack.iter().any(|h| h.contains(w.as_str()));
    include.iter().all(has) && !exclude.iter().any(has)
}

fn sort_value(doc: &Document, field: &str) -> Option<Value> {
    doc.values(field).into_iter().next()
}

fn cmp_values(a: &Value, b: &Value) -> Ordering {
    match (num(a), num(b)) {
        (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(Ordering::Equal),
        _ => a.as_str().unwrap_or_default().cmp(b.as_str().unwrap_or_default()),
    }
}

impl SearchBackend for MemorySearchBackend {
    fn search(&self, req: &SearchRequest) -> Result<SearchHits, SearchError> {
        let docs = self.docs.read().map_err(|_| SearchError::Backend("lock poisoned".into()))?;
        let mut hits: Vec<&Document> = docs
            .iter()
            .filter(|d| d.index == req.index)
            .filter(|d| matches(d, &req.visibility))
            .filter(|d| matches(d, &req.filter))
            .filter(|d| text_matches(d, req))
            .collect();
        hits.sort_by(|a, b| {
            for key in &req.sort {
                let SortKey::Field(field, order) = key else { continue };
                let o = match (sort_value(a, field), sort_value(b, field)) {
                    (Some(x), Some(y)) => {
                        let o = cmp_values(&x, &y);
                        if *order == SortOrder::Desc { o.reverse() } else { o }
                    }
                    // Missing values sort last either way.
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => Ordering::Equal,
                };
                if o != Ordering::Equal {
                    return o;
                }
            }
            Ordering::Equal
        });
        let total = hits.len() as u64;
        let documents = hits.into_iter().skip(req.offset).take(req.size).cloned().collect();
        Ok(SearchHits { total, timed_out: false, shard_failures: false, documents })
    }
}
