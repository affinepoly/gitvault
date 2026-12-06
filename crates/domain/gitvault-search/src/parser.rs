//! The search query language parser.
//!
//! Port of `Search::ParsedQuery.parse`, `.stringify`, `.encode_value` and
//! `.filter_terms` (packages/search/app/models/search/parsed_query.rb:45-273).
//! The legacy parser is a `StringScanner` loop over regular expressions; this
//! is a hand-written scanner with the same branch order and the same
//! backtracking results, so every input splits the same way.
//!
//! `StringScanner` without `fixed_anchor` treats the scan position as the
//! start of the string, so `^` in the legacy patterns matches at the current
//! position. The scanner below follows that.

/// One parsed component: free text or a `key:value` qualifier term.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Component {
    Text(String),
    Term(Term),
}

impl Component {
    pub fn text(s: &str) -> Self {
        Component::Text(s.to_string())
    }

    pub fn term(key: &str, value: &str) -> Self {
        Component::Term(Term { key: key.to_string(), value: TermValue::One(value.to_string()), negated: false })
    }

    pub fn not_term(key: &str, value: &str) -> Self {
        Component::Term(Term { key: key.to_string(), value: TermValue::One(value.to_string()), negated: true })
    }

    pub fn list(key: &str, values: &[&str]) -> Self {
        Component::Term(Term {
            key: key.to_string(),
            value: TermValue::List(values.iter().map(|s| s.to_string()).collect()),
            negated: false,
        })
    }

    pub fn as_term(&self) -> Option<&Term> {
        match self {
            Component::Term(t) => Some(t),
            Component::Text(_) => None,
        }
    }
}

/// A qualifier term: legacy `[key, value]` or `[key, value, true]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Term {
    pub key: String,
    pub value: TermValue,
    pub negated: bool,
}

/// A term value. `List` only comes from enumerable terms (`label:a,b`); `Bool`
/// only from normalization (`is:draft` becomes `draft:true`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TermValue {
    One(String),
    List(Vec<String>),
    Bool(bool),
}

impl TermValue {
    /// The value as legacy `value.to_s` would render it for a single value.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            TermValue::One(s) => Some(s),
            _ => None,
        }
    }
}

/// Options for [`parse`]; mirrors the keyword arguments of the legacy method.
#[derive(Clone, Debug, Default)]
pub struct ParseOptions {
    /// Qualifier names, tried in order. Literal names only: the legacy regex
    /// fragments (custom property names) are not supported.
    pub terms: Vec<String>,
    /// Terms whose comma lists become [`TermValue::List`].
    pub enumerable_terms: Vec<String>,
    /// The viewer's display login, for `@me`.
    pub viewer_login: Option<String>,
    pub replace_me: bool,
    /// `Some("YYYY-MM-DD")` enables `@today` replacement with that date.
    pub today: Option<String>,
    /// Strip quotes from quoted values (legacy default `true`).
    pub normalize_quotes: bool,
}

impl ParseOptions {
    pub fn new(terms: &[&str]) -> Self {
        Self {
            terms: terms.iter().map(|s| s.to_string()).collect(),
            normalize_quotes: true,
            ..Self::default()
        }
    }

    pub fn enumerable(mut self, terms: &[&str]) -> Self {
        self.enumerable_terms = terms.iter().map(|s| s.to_string()).collect();
        self
    }

    pub fn has_term(&self, t: &str) -> bool {
        self.terms.iter().any(|x| x == t)
    }
}

/// Ruby `\s`.
pub(crate) fn is_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{0b}' | '\u{0c}' | '\r')
}

/// Ruby `\w` (ASCII).
fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Ruby `String#strip`.
pub(crate) fn rstrip(s: &str) -> &str {
    s.trim_matches(|c: char| is_ws(c) || c == '\0')
}

/// Ruby `String#blank?`.
pub(crate) fn blank(s: &str) -> bool {
    s.chars().all(char::is_whitespace)
}

struct Scanner {
    s: Vec<char>,
    pos: usize,
}

impl Scanner {
    fn at(&self, i: usize) -> Option<char> {
        self.s.get(i).copied()
    }

    fn starts_with(&self, i: usize, lit: &str) -> bool {
        lit.chars().enumerate().all(|(k, c)| self.at(i + k) == Some(c))
    }

    fn slice(&self, a: usize, b: usize) -> String {
        self.s[a..b].iter().collect()
    }

    /// Candidate starts for `(?:^|\s)`: the position itself, then one
    /// whitespace character later.
    fn lead_starts(&self) -> Vec<usize> {
        let mut v = vec![self.pos];
        if self.at(self.pos).is_some_and(is_ws) {
            v.push(self.pos + 1);
        }
        v
    }

    /// `(?:^|\s)(-?)(terms):`
    fn term_start(&self, terms: &[String]) -> Option<(usize, bool, String)> {
        for start in self.lead_starts() {
            let (p, neg) = if self.at(start) == Some('-') { (start + 1, true) } else { (start, false) };
            for t in terms {
                if !t.is_empty() && self.starts_with(p, t) && self.at(p + t.chars().count()) == Some(':') {
                    return Some((p + t.chars().count() + 1, neg, t.clone()));
                }
            }
        }
        None
    }

    /// `(?:(?<=\\)"|[^"])*"` starting at `start`; returns the index of the
    /// closing quote, with the regex's backtracking.
    fn quoted_body(&self, start: usize) -> Option<usize> {
        let n = self.s.len();
        let mut j = start;
        while j < n && (self.s[j] != '"' || (j > 0 && self.s[j - 1] == '\\')) {
            j += 1;
        }
        if j < n {
            return Some(j);
        }
        // No unescaped quote: give back characters until an (escaped) quote
        // can serve as the closing one.
        (start..j).rev().find(|&k| self.s[k] == '"')
    }

    /// `((?:>=|<=|<|>)?"…"(?:\.\."…")?)` at the position.
    fn quoted_value(&self, p: usize) -> Option<usize> {
        let q = if self.starts_with(p, ">=") || self.starts_with(p, "<=") {
            p + 2
        } else if matches!(self.at(p), Some('<') | Some('>')) {
            p + 1
        } else {
            p
        };
        if self.at(q) != Some('"') {
            return None;
        }
        let close = self.quoted_body(q + 1)?;
        let end = close + 1;
        if self.starts_with(end, "..\"") {
            if let Some(close2) = self.quoted_body(end + 3) {
                return Some(close2 + 1);
            }
        }
        Some(end)
    }

    /// `([^, ]+)`
    fn unquoted_value(&self, p: usize) -> Option<usize> {
        let mut j = p;
        while let Some(c) = self.at(j) {
            if c == ',' || c == ' ' {
                break;
            }
            j += 1;
        }
        (j > p).then_some(j)
    }

    /// `[\w\-]+` (or with `.` when `dot`), returning the end.
    fn word_run(&self, p: usize, dot: bool) -> Option<usize> {
        let mut j = p;
        while let Some(c) = self.at(j) {
            if is_word(c) || c == '-' || (dot && c == '.') {
                j += 1;
            } else {
                break;
            }
        }
        (j > p).then_some(j)
    }

    fn followed_by_ws_or_end(&self, j: usize) -> bool {
        match self.at(j) {
            None => true,
            Some(c) => is_ws(c),
        }
    }

    /// `(?:^|\s)(-?)@([\w\-]+\/[\w\-.]+)(?=\s|$)`
    fn at_repo(&self) -> Option<(usize, bool, String)> {
        for start in self.lead_starts() {
            let (p, neg) = if self.at(start) == Some('-') { (start + 1, true) } else { (start, false) };
            if self.at(p) != Some('@') {
                continue;
            }
            let Some(owner_end) = self.word_run(p + 1, false) else { continue };
            if self.at(owner_end) != Some('/') {
                continue;
            }
            let Some(end) = self.word_run(owner_end + 1, true) else { continue };
            if self.followed_by_ws_or_end(end) {
                return Some((end, neg, self.slice(p + 1, end)));
            }
        }
        None
    }

    /// `(?:^|\s)(-?)@([\w\-]+)(?=\s|$)`
    fn at_user(&self) -> Option<(usize, bool, String)> {
        for start in self.lead_starts() {
            let (p, neg) = if self.at(start) == Some('-') { (start + 1, true) } else { (start, false) };
            if self.at(p) != Some('@') {
                continue;
            }
            let Some(end) = self.word_run(p + 1, false) else { continue };
            if self.followed_by_ws_or_end(end) {
                return Some((end, neg, self.slice(p + 1, end)));
            }
        }
        None
    }

    /// `(?:^|\s)(-?)#([\w\-]+)`
    fn hash_topic(&self) -> Option<(usize, bool, String)> {
        for start in self.lead_starts() {
            let (p, neg) = if self.at(start) == Some('-') { (start + 1, true) } else { (start, false) };
            if self.at(p) != Some('#') {
                continue;
            }
            if let Some(end) = self.word_run(p + 1, false) {
                return Some((end, neg, self.slice(p + 1, end)));
            }
        }
        None
    }

    /// `scan_until(/(^|[^\\])"/)` from the position: the end of the match.
    fn until_closing_quote(&self) -> Option<usize> {
        let n = self.s.len();
        let start = self.pos;
        for m in start..n {
            if m == start && self.s[m] == '"' {
                return Some(m + 1);
            }
            if self.s[m] != '\\' && self.at(m + 1) == Some('"') {
                return Some(m + 2);
            }
        }
        None
    }

    /// `scan_until(/\s|$/)`: the end of the match.
    fn until_ws(&self) -> usize {
        let n = self.s.len();
        (self.pos..n).find(|&m| is_ws(self.s[m])).map_or(n, |m| m + 1)
    }
}

fn apply_me(value: String, opts: &ParseOptions) -> String {
    match (&opts.viewer_login, opts.replace_me) {
        (Some(login), true) if value.eq_ignore_ascii_case(crate::MACRO_ME) => login.clone(),
        _ => value,
    }
}

fn apply_today(value: String, opts: &ParseOptions) -> String {
    match &opts.today {
        Some(date) if value.contains(crate::MACRO_TODAY) => value.replace(crate::MACRO_TODAY, date),
        _ => value,
    }
}

fn map_value(v: TermValue, f: impl Fn(String) -> String) -> TermValue {
    match v {
        TermValue::One(s) => TermValue::One(f(s)),
        TermValue::List(l) => TermValue::List(l.into_iter().map(f).collect()),
        b => b,
    }
}

/// Parse a search phrase into components (legacy `ParsedQuery.parse`,
/// parsed_query.rb:45-204).
pub fn parse(input: &str, opts: &ParseOptions) -> Vec<Component> {
    let s = rstrip(input);
    let mut sc = Scanner { s: s.chars().collect(), pos: 0 };
    let mut ary: Vec<Component> = Vec::new();
    let mut query = String::new();

    let flush = |query: &mut String, ary: &mut Vec<Component>| {
        if !blank(query) {
            ary.push(Component::Text(rstrip(query).to_string()));
        }
        query.clear();
    };

    while sc.pos < sc.s.len() {
        if let Some((p, negated, key)) = (!opts.terms.is_empty()).then(|| sc.term_start(&opts.terms)).flatten() {
            flush(&mut query, &mut ary);
            sc.pos = p;
            let mut components: Vec<String> = Vec::new();
            loop {
                if let Some(end) = sc.quoted_value(sc.pos) {
                    let raw = sc.slice(sc.pos, end);
                    sc.pos = end;
                    let c = if opts.normalize_quotes {
                        let t = raw.strip_prefix('"').unwrap_or(&raw);
                        let t = t.strip_suffix('"').unwrap_or(t);
                        t.replace("\\\"", "\"")
                    } else {
                        raw
                    };
                    components.push(c);
                } else if let Some(end) = sc.unquoted_value(sc.pos) {
                    components.push(sc.slice(sc.pos, end));
                    sc.pos = end;
                }
                if sc.at(sc.pos) == Some(',') {
                    sc.pos += 1;
                } else {
                    break;
                }
            }
            let enumerable = opts.enumerable_terms.contains(&key);
            let mut value = if components.len() > 1 && enumerable {
                TermValue::List(components)
            } else {
                TermValue::One(components.join(","))
            };
            value = map_value(value, |v| apply_me(v, opts));
            value = map_value(value, |v| apply_today(v, opts));
            ary.push(Component::Term(Term { key, value, negated }));
        } else if sc.at(sc.pos) == Some('\\') {
            query.push('\\');
            sc.pos += 1;
            if let Some(c) = sc.at(sc.pos) {
                query.push(c);
                sc.pos += 1;
            }
        } else if let Some((end, negated, value)) = opts.has_term("repo").then(|| sc.at_repo()).flatten() {
            flush(&mut query, &mut ary);
            sc.pos = end;
            ary.push(Component::Term(Term { key: "repo".into(), value: TermValue::One(value), negated }));
        } else if let Some((end, negated, value)) = opts.has_term("user").then(|| sc.at_user()).flatten() {
            flush(&mut query, &mut ary);
            sc.pos = end;
            let value = apply_me(value, opts);
            ary.push(Component::Term(Term { key: "user".into(), value: TermValue::One(value), negated }));
        } else if let Some((end, negated, value)) = opts.has_term("topic").then(|| sc.hash_topic()).flatten() {
            flush(&mut query, &mut ary);
            sc.pos = end;
            ary.push(Component::Term(Term { key: "topic".into(), value: TermValue::One(value), negated }));
        } else if sc.at(sc.pos) == Some('"') {
            query.push('"');
            sc.pos += 1;
            if let Some(end) = sc.until_closing_quote() {
                query.push_str(&sc.slice(sc.pos, end));
                sc.pos = end;
            }
        } else {
            let end = sc.until_ws();
            if end == sc.pos {
                query.push(sc.s[sc.pos]);
                sc.pos += 1;
            } else {
                query.push_str(&sc.slice(sc.pos, end));
                sc.pos = end;
            }
        }
    }
    flush(&mut query, &mut ary);
    ary
}

/// Legacy `ParsedQuery.encode_value` (parsed_query.rb:247-254).
pub fn encode_value(value: &str) -> String {
    if value.chars().any(|c| is_ws(c) || c == '"') {
        format!("\"{}\"", value.replace('"', "\\\""))
    } else {
        value.to_string()
    }
}

/// Legacy `ParsedQuery.stringify` (parsed_query.rb:216-233).
pub fn stringify(components: &[Component]) -> String {
    components
        .iter()
        .map(|c| match c {
            Component::Text(s) => s.clone(),
            Component::Term(t) => {
                let v = match &t.value {
                    TermValue::One(s) => encode_value(s),
                    TermValue::List(l) => l.iter().map(|v| encode_value(v)).collect::<Vec<_>>().join(","),
                    TermValue::Bool(b) => b.to_string(),
                };
                format!("{}{}:{}", if t.negated { "-" } else { "" }, t.key, v)
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Legacy `ParsedQuery.filter_terms` (parsed_query.rb:264-273): keeps text,
/// asks `keep` about each term from right to left, returns original order.
pub fn filter_terms(components: Vec<Component>, mut keep: impl FnMut(&Term) -> bool) -> Vec<Component> {
    let mut out: Vec<Component> = components
        .into_iter()
        .rev()
        .filter(|c| match c {
            Component::Term(t) => keep(t),
            Component::Text(_) => true,
        })
        .collect();
    out.reverse();
    out
}

/// Legacy `Search::Query.normalize` (packages/search/app/models/search/query.rb:157-172):
/// drops duplicate unique fields, keeping the right-most. `no:x` counts as `x`.
pub fn normalize(components: Vec<Component>, unique_fields: &[&str]) -> Vec<Component> {
    let mut seen: std::collections::HashSet<String> = Default::default();
    filter_terms(components, |t| {
        let mut key = t.key.clone();
        if key == "no" {
            if let TermValue::One(v) = &t.value {
                key = v.clone();
            }
        }
        if let Some(k) = key.strip_prefix('-') {
            key = k.to_string();
        }
        if unique_fields.contains(&key.as_str()) && seen.contains(&key) {
            false
        } else {
            seen.insert(key);
            true
        }
    })
}
