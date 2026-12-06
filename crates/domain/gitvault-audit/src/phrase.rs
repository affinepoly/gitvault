//! The audit log search phrase language.
//!
//! Port of `Search::Queries::AuditLogQuery`
//! (`packages/admin/app/models/search/queries/audit_log_query.rb`), the
//! legacy query that the Driftwood service replaced on cloud and still
//! serves server installs. The phrase is parsed by the shared search parser
//! ([`gitvault_search::ParsedQuery`], legacy `Search::ParsedQuery`): `key:value`
//! terms for the qualifiers in [`FIELD_LIST`], `-key:value` for negation,
//! quoted values, and free text. Free text is ignored: the audit query has
//! no `query_doc`, so it matches everything (`Search::Query#query_doc`,
//! `packages/search/app/models/search/query.rb:1153`).
//!
//! Filters (`filter_hash`, audit_log_query.rb:267-311):
//!
//! - `actor:`, `user:`, `repo:`, `org:`, `staff_actor:`, `operation:` are
//!   exact term filters: any positive value, none of the negated values;
//! - `country:` splits into codes (two letters, upcased) and names
//!   (`reshape_country_qualifiers`, :369-391);
//! - `ip:` / `actor_ip:` apply only when the reader may query by IP
//!   (`can_query_by_ip?`, :229-231), otherwise they are dropped;
//! - `hashed_token:` and `token_id:` match `data.*`, positives only (:452-486);
//! - `action:` is resolved against the log's allowlist with prefix
//!   expansion (`build_action_filter`, :396-437);
//! - `created:` takes a date or range (`2023-01-01`, `>=2023-01`,
//!   `2023-01-01..2023-02-01`, `<2023-02-01T10:00`), parsed by
//!   [`gitvault_search::range::range_filter_for`] (legacy `DateRangeFilter`,
//!   with its error messages) and widened to whole units
//!   (`build_created_filter` / `parse_ranges`, :525-571, :656-751). Without
//!   it the window is the last three months.
//! - Invalidated entries never match (`data._invalid`, :441-449).

use gitvault_search::filter::{Filter, RangeValue};
use gitvault_search::range::{range_filter_for, RangeKind};
use gitvault_search::{ParseOptions, ParsedQuery, Val};

use crate::entry::AuditEntry;
use crate::retention::DEFAULT_QUERY_MONTHS;
use crate::time::{self, Civil, Millis};

/// `AuditLogQuery.field_list` (audit_log_query.rb:16-20).
pub const FIELD_LIST: [&str; 13] = [
    "actor", "action", "user", "created", "country", "repo", "staff_actor", "operation", "ip", "hashed_token",
    "actor_ip", "org", "token_id",
];

/// Why a phrase cannot be run. The REST API answers all of these with 400
/// "The supplied query is invalid" (`Driftwood::TwirpUtil::InvalidArgumentError`,
/// `app/api/audit_log/organization.rb:30-31`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PhraseError {
    /// A `created:` value the range filter rejects; the legacy message.
    InvalidCreated(String),
    /// A bound `parse_date` cannot read (`Time.zone.parse` raises).
    InvalidDate(String),
}

impl std::fmt::Display for PhraseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PhraseError::InvalidCreated(m) => f.write_str(m),
            PhraseError::InvalidDate(v) => write!(f, "invalid date {v:?}"),
        }
    }
}

/// Positive and negated values of one qualifier.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Terms {
    pub any_of: Vec<String>,
    pub none_of: Vec<String>,
}

impl Terms {
    fn from_vals(must: &[Val], must_not: &[Val]) -> Self {
        let s = |v: &[Val]| v.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect();
        Terms { any_of: s(must), none_of: s(must_not) }
    }

    pub fn is_empty(&self) -> bool {
        self.any_of.is_empty() && self.none_of.is_empty()
    }

    /// `term_filter(execution: :or)` with its negation: a missing field
    /// fails any positive value and passes the negated ones.
    pub fn matches(&self, value: Option<&str>) -> bool {
        if !self.any_of.is_empty() && !value.is_some_and(|v| self.any_of.iter().any(|a| a == v)) {
            return false;
        }
        !value.is_some_and(|v| self.none_of.iter().any(|a| a == v))
    }
}

/// What the query runs with.
#[derive(Clone, Debug)]
pub struct QueryOptions<'a> {
    pub now: Millis,
    /// The actions the log shows ([`crate::catalog::allowlist`]).
    pub allowlist: &'a [&'a str],
    /// Actions always excluded (`denylist`).
    pub denylist: &'a [&'a str],
    /// `can_query_by_ip?`: the reader's own log, or an enterprise with IP
    /// disclosure.
    pub can_query_by_ip: bool,
}

/// A compiled phrase.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditQuery {
    /// The final action allowlist. Empty means nothing matches (legacy
    /// `ActionFilter` is invalid without `must`, action_filter.rb).
    pub actions: Vec<String>,
    pub actor: Terms,
    pub user: Terms,
    pub repo: Terms,
    pub org: Terms,
    pub staff_actor: Terms,
    pub operation: Terms,
    pub country_code: Terms,
    pub country_name: Terms,
    /// Present only when the reader may query by IP.
    pub actor_ip: Option<Terms>,
    pub hashed_token: Vec<String>,
    pub token_id: Vec<String>,
    /// Inclusive `@timestamp` bounds.
    pub from: Millis,
    pub to: Millis,
    /// Free text, kept for logging; it does not filter.
    pub text: String,
}

/// Parses and resolves a phrase (`nil` or blank means no qualifiers).
pub fn compile(phrase: Option<&str>, opts: &QueryOptions<'_>) -> Result<AuditQuery, PhraseError> {
    let parsed = ParsedQuery::new(phrase.unwrap_or(""), &ParseOptions::new(&FIELD_LIST));
    let q = &parsed.qualifiers;
    let terms = |k: &str| q.get(k).map_or_else(Terms::default, |b| Terms::from_vals(&b.must, &b.must_not));
    let (country_code, country_name) = countries(&terms("country"));
    let actor_ip = opts.can_query_by_ip.then(|| {
        let mut t = terms("actor_ip");
        let ip = terms("ip");
        t.any_of.extend(ip.any_of);
        t.none_of.extend(ip.none_of);
        t
    });
    let (from, to) = created_range(&q.must("created"), opts.now)?;
    Ok(AuditQuery {
        actions: action_filter(&terms("action"), opts.allowlist, opts.denylist),
        actor: terms("actor"),
        user: terms("user"),
        repo: terms("repo"),
        org: terms("org"),
        staff_actor: terms("staff_actor"),
        operation: terms("operation"),
        country_code,
        country_name,
        actor_ip,
        hashed_token: terms("hashed_token").any_of,
        token_id: terms("token_id").any_of,
        from,
        to,
        text: parsed.query,
    })
}

/// `reshape_country_qualifiers`: two-letter values are country codes.
fn countries(t: &Terms) -> (Terms, Terms) {
    let split = |v: &[String]| -> (Vec<String>, Vec<String>) {
        let (codes, names): (Vec<String>, Vec<String>) = v.iter().cloned().partition(|c| c.chars().count() == 2);
        (codes.into_iter().map(|c| c.to_uppercase()).collect(), names)
    };
    let (mc, mn) = split(&t.any_of);
    let (nc, nn) = split(&t.none_of);
    (Terms { any_of: mc, none_of: nc }, Terms { any_of: mn, none_of: nn })
}

/// `build_action_filter` (audit_log_query.rb:396-437). Prefixes are the
/// first segments of the allowlist; matching is `start_with?` on the bare
/// prefix, so `action:repo` also selects `repository_ruleset.*` as it does
/// in legacy.
pub fn action_filter(t: &Terms, allowlist: &[&str], denylist: &[&str]) -> Vec<String> {
    let mut prefixes: Vec<&str> = Vec::new();
    for a in allowlist {
        let p = a.split('.').next().unwrap_or(a);
        if !prefixes.contains(&p) {
            prefixes.push(p);
        }
    }
    let is_prefix = |v: &String| prefixes.contains(&v.as_str());
    let (must_not_prefixes, must_not_actions): (Vec<&String>, Vec<&String>) = t.none_of.iter().partition(|v| is_prefix(v));
    let mut excluded: Vec<String> = denylist.iter().map(|s| s.to_string()).collect();
    excluded.extend(must_not_actions.into_iter().cloned());
    for p in &must_not_prefixes {
        excluded.extend(allowlist.iter().filter(|a| a.starts_with(p.as_str())).map(|a| a.to_string()));
    }
    let (must_prefixes, must_actions): (Vec<&String>, Vec<&String>) = t.any_of.iter().partition(|v| is_prefix(v));
    let mut wanted: Vec<String> = must_actions.into_iter().cloned().collect();
    for p in &must_prefixes {
        wanted.extend(allowlist.iter().filter(|a| a.starts_with(p.as_str())).map(|a| a.to_string()));
    }
    allowlist
        .iter()
        .filter(|a| wanted.is_empty() || wanted.iter().any(|w| w == *a))
        .filter(|a| !excluded.iter().any(|x| x == *a))
        .map(|a| a.to_string())
        .collect()
}

#[derive(Default)]
struct Bounds {
    gt: Option<String>,
    gte: Option<String>,
    lt: Option<String>,
    lte: Option<String>,
}

fn date_value(v: &Option<RangeValue>) -> Option<String> {
    match v {
        Some(RangeValue::Date { value, .. }) => Some(value.clone()),
        Some(RangeValue::Number(n)) => Some(n.to_string()),
        None => None,
    }
}

/// `build_created_filter` + `parse_ranges`, or the default window.
fn created_range(values: &[Val], now: Millis) -> Result<(Millis, Millis), PhraseError> {
    let values: Vec<&str> = values.iter().filter_map(Val::as_str).collect();
    if values.is_empty() {
        // build_default_created_filter (audit_log_query.rb:573-578).
        let to = time::end_of_day(now);
        return Ok((time::beginning_of_day(time::add_months(to, -DEFAULT_QUERY_MONTHS)), to));
    }
    // Later ranges override earlier keys (`range.merge!(els)`, :549-553).
    let mut b = Bounds::default();
    for v in values {
        match range_filter_for("@timestamp", v, RangeKind::Date).map_err(PhraseError::InvalidCreated)? {
            Some(Filter::Range { bounds, .. }) => {
                if let Some(x) = date_value(&bounds.gt) {
                    b.gt = Some(x);
                }
                if let Some(x) = date_value(&bounds.gte) {
                    b.gte = Some(x);
                }
                if let Some(x) = date_value(&bounds.lt) {
                    b.lt = Some(x);
                }
                if let Some(x) = date_value(&bounds.lte) {
                    b.lte = Some(x);
                }
            }
            Some(Filter::Term { value, .. }) => {
                let s = value.as_str().unwrap_or_default().to_owned();
                b.gte = Some(s.clone());
                b.lte = Some(s);
            }
            _ => {}
        }
    }
    let (from, to) = parse_ranges(&b, now)?;
    // A single day spans the whole day (:559-561).
    let to = if from == to { time::end_of_day(to) } else { to };
    Ok((from, to))
}

/// `cleanup_date_time`: drops Elasticsearch rounding (`||/d`).
fn cleanup(s: &str) -> &str {
    match s.find("||/") {
        Some(i) if s.len() == i + 4 && matches!(&s[i + 3..], "y" | "M" | "d" | "h") => &s[..i],
        _ => s,
    }
}

fn parse_ranges(b: &Bounds, now: Millis) -> Result<(Millis, Millis), PhraseError> {
    let to = if let Some(v) = &b.lte {
        let v = cleanup(v);
        end_of_date(v, parse_date(v)?)
    } else if let Some(v) = &b.lt {
        let v = cleanup(v);
        end_of_date(v, step(v, parse_date(v)?, -1))
    } else {
        time::end_of_day(now)
    };
    let from = if let Some(v) = &b.gte {
        let v = cleanup(v);
        beginning_of_date(v, parse_date(v)?)
    } else if let Some(v) = &b.gt {
        let v = cleanup(v);
        beginning_of_date(v, step(v, parse_date(v)?, 1))
    } else {
        time::beginning_of_day(time::add_months(to, -DEFAULT_QUERY_MONTHS))
    };
    Ok((from, to))
}

/// `end_of_date` (:691-700), by input length.
fn end_of_date(input: &str, t: Millis) -> Millis {
    match input.len() {
        4 => time::end_of_year(t),
        7 => time::end_of_month(t),
        10 => time::end_of_day(t),
        13 => time::end_of_hour(t),
        16 => t + time::minutes(1) - time::seconds(1),
        _ => t,
    }
}

/// `beginning_of_date` (:702-711).
fn beginning_of_date(input: &str, t: Millis) -> Millis {
    match input.len() {
        4 => time::beginning_of_year(t),
        7 => time::beginning_of_month(t),
        10 => time::beginning_of_day(t),
        13 => time::beginning_of_hour(t),
        16 => time::beginning_of_minute(t),
        _ => t,
    }
}

/// `add_time` / `subtract_time` by precision
/// (`calc_date_math_based_on_precision`, :725-751). Below a second legacy
/// adds 1ms and subtracts 1/1001 s, which is one millisecond at this
/// resolution.
fn step(input: &str, t: Millis, sign: i64) -> Millis {
    match input.len() {
        4 => time::add_years(t, sign),
        7 => time::add_months(t, sign),
        10 => t + sign * time::days(1),
        13 => t + sign * time::hours(1),
        16 | 17 => t + sign * time::minutes(1),
        19 | 20 => t + sign * time::seconds(1),
        _ => t + sign,
    }
}

fn num(s: &str) -> Option<u32> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok()).flatten()
}

/// `parse_date` (:713-723): `strptime` for the short forms, otherwise
/// `Time.zone.parse(value).utc` (ISO 8601 with optional seconds, fraction
/// and zone).
pub fn parse_date(v: &str) -> Result<Millis, PhraseError> {
    let bad = || PhraseError::InvalidDate(v.to_owned());
    let civil = |y: &str, mo: &str, d: &str, h: &str, mi: &str, s: &str| -> Option<Millis> {
        let y = num(y)? as i64;
        Civil::new(y, num(mo)?, num(d)?, num(h)?, num(mi)?, num(s)?, 0).map(Civil::to_millis)
    };
    let short = match v.len() {
        4 => civil(v, "1", "1", "0", "0", "0"),
        7 if &v[4..5] == "-" => civil(&v[..4], &v[5..7], "1", "0", "0", "0"),
        10 if &v[4..5] == "-" && &v[7..8] == "-" => civil(&v[..4], &v[5..7], &v[8..10], "0", "0", "0"),
        13 if v.is_char_boundary(13) && &v[10..11] == "T" => civil(&v[..4], &v[5..7], &v[8..10], &v[11..13], "0", "0"),
        16 if v.is_char_boundary(16) && &v[10..11] == "T" && &v[13..14] == ":" => {
            civil(&v[..4], &v[5..7], &v[8..10], &v[11..13], &v[14..16], "0")
        }
        19 if v.is_char_boundary(19) && &v[10..11] == "T" && &v[16..17] == ":" => {
            civil(&v[..4], &v[5..7], &v[8..10], &v[11..13], &v[14..16], &v[17..19])
        }
        7 | 10 | 13 | 16 | 19 => None,
        _ => return iso8601(v).ok_or_else(bad),
    };
    short.ok_or_else(bad)
}

/// `YYYY-MM-DD[T| ]HH:MM[:SS[.fff]][Z|±HH[:]MM]`, or a bare date.
fn iso8601(v: &str) -> Option<Millis> {
    if !v.is_ascii() || v.len() < 10 {
        return None;
    }
    let (date, rest) = v.split_at(10);
    let (y, mo, d) = (num(&date[..4])? as i64, num(&date[5..7])?, num(&date[8..10])?);
    if &date[4..5] != "-" || &date[7..8] != "-" {
        return None;
    }
    if rest.is_empty() {
        return Civil::new(y, mo, d, 0, 0, 0, 0).map(Civil::to_millis);
    }
    let rest = rest.strip_prefix('T').or_else(|| rest.strip_prefix(' '))?;
    let zone_at = rest.find(['Z', '+', '-']).unwrap_or(rest.len());
    let (clock, zone) = rest.split_at(zone_at);
    let mut parts = clock.split(':');
    let h = num(parts.next()?)?;
    let mi = num(parts.next()?)?;
    let (s, ms) = match parts.next() {
        None => (0, 0),
        Some(sec) => {
            let (whole, frac) = sec.split_once('.').unwrap_or((sec, ""));
            let ms = if frac.is_empty() {
                0
            } else {
                let f: String = frac.chars().chain("000".chars()).take(3).collect();
                if !frac.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                num(&f)?
            };
            (num(whole)?, ms)
        }
    };
    if parts.next().is_some() {
        return None;
    }
    let local = Civil::new(y, mo, d, h, mi, s, ms)?.to_millis();
    let offset = match zone {
        "" | "Z" => 0,
        z => {
            let sign = if z.starts_with('-') { -1 } else { 1 };
            let digits: String = z[1..].chars().filter(|c| *c != ':').collect();
            if digits.len() != 4 {
                return None;
            }
            sign * (time::hours(num(&digits[..2])? as i64) + time::minutes(num(&digits[2..])? as i64))
        }
    };
    Some(local - offset)
}

impl AuditQuery {
    /// Whether an entry matches every filter. The time window is checked by
    /// the caller together with retention ([`crate::retention::slice_window`]).
    pub fn matches(&self, e: &AuditEntry) -> bool {
        if e.hidden() || !self.actions.contains(&e.action) {
            return false;
        }
        if e.timestamp < self.from || e.timestamp > self.to {
            return false;
        }
        let login = |n: &Option<crate::entry::Named>| n.as_ref().map(|n| n.login.clone());
        let loc = e.actor_location.as_ref();
        let token = e.token.as_ref();
        self.actor.matches(login(&e.actor).as_deref())
            && self.user.matches(login(&e.user).as_deref())
            && self.org.matches(login(&e.org).as_deref())
            && self.repo.matches(e.repo.as_ref().map(|r| r.nwo.as_str()))
            && self.staff_actor.matches(e.data.get("staff_actor").and_then(|v| v.as_str()))
            && self.operation.matches(e.operation_type.map(|o| o.as_str()))
            && self.country_code.matches(loc.and_then(|l| l.country_code.as_deref()))
            && self.country_name.matches(loc.and_then(|l| l.country_name.as_deref()))
            && self.actor_ip.as_ref().is_none_or(|t| t.matches(e.actor_ip.as_deref()))
            && (self.hashed_token.is_empty()
                || token.and_then(|t| t.hashed_token.as_ref()).is_some_and(|h| self.hashed_token.contains(h)))
            && (self.token_id.is_empty()
                || token.and_then(|t| t.token_id).is_some_and(|id| self.token_id.contains(&id.to_string())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALLOW: &[&str] = &["repo.create", "repo.destroy", "repository_ruleset.create", "team.create", "git.push"];

    fn at(y: i64, m: u32, d: u32, h: u32, mi: u32, s: u32) -> Millis {
        Civil::new(y, m, d, h, mi, s, 0).unwrap().to_millis()
    }

    fn opts(now: Millis) -> QueryOptions<'static> {
        QueryOptions { now, allowlist: ALLOW, denylist: &[], can_query_by_ip: false }
    }

    fn q(phrase: &str) -> AuditQuery {
        compile(Some(phrase), &opts(at(2024, 5, 20, 10, 0, 0))).unwrap()
    }

    #[test]
    fn qualifiers_and_negation() {
        let x = q("actor:octocat -user:monalisa repo:o/r org:octo -operation:remove free text");
        assert_eq!(x.actor.any_of, ["octocat"]);
        assert_eq!(x.user.none_of, ["monalisa"]);
        assert_eq!(x.repo.any_of, ["o/r"]);
        assert_eq!(x.org.any_of, ["octo"]);
        assert_eq!(x.operation.none_of, ["remove"]);
        assert_eq!(x.text, "free text");
        assert!(x.actor_ip.is_none());
    }

    #[test]
    fn actions_expand_prefixes_like_legacy() {
        assert_eq!(q("action:repo.create").actions, ["repo.create"]);
        // `repo` is a bare prefix: it also selects repository_ruleset.*.
        assert_eq!(q("action:repo").actions, ["repo.create", "repo.destroy", "repository_ruleset.create"]);
        assert_eq!(q("-action:repo").actions, ["team.create", "git.push"]);
        assert_eq!(q("action:repo -action:repo.destroy").actions, ["repo.create", "repository_ruleset.create"]);
        // An action outside the allowlist selects nothing.
        assert!(q("action:user.login").actions.is_empty());
        assert_eq!(q("").actions.len(), ALLOW.len());
        let deny = action_filter(&Terms::default(), ALLOW, &["git.push"]);
        assert!(!deny.contains(&"git.push".to_string()));
    }

    #[test]
    fn countries_and_ips() {
        let x = q("country:gb -country:France");
        assert_eq!(x.country_code.any_of, ["GB"]);
        assert_eq!(x.country_name.none_of, ["France"]);
        let o = QueryOptions { can_query_by_ip: true, ..opts(0) };
        let x = compile(Some("ip:1.2.3.4 -actor_ip:5.6.7.8"), &o).unwrap();
        let t = x.actor_ip.unwrap();
        assert_eq!(t.any_of, ["1.2.3.4"]);
        assert_eq!(t.none_of, ["5.6.7.8"]);
    }

    #[test]
    fn default_window_is_three_months() {
        let x = q("");
        assert_eq!(x.to, at(2024, 5, 20, 23, 59, 59) + 999);
        assert_eq!(x.from, at(2024, 2, 20, 0, 0, 0));
    }

    #[test]
    fn created_ranges() {
        let x = q("created:2024-01-15");
        assert_eq!((x.from, x.to), (at(2024, 1, 15, 0, 0, 0), at(2024, 1, 15, 23, 59, 59) + 999));
        let x = q("created:2023-01..2023-03");
        assert_eq!((x.from, x.to), (at(2023, 1, 1, 0, 0, 0), at(2023, 3, 31, 23, 59, 59) + 999));
        let x = q("created:>2023-01-01");
        assert_eq!(x.from, at(2023, 1, 2, 0, 0, 0));
        assert_eq!(x.to, at(2024, 5, 20, 23, 59, 59) + 999);
        let x = q("created:<2024");
        assert_eq!(x.to, at(2023, 12, 31, 23, 59, 59) + 999);
        assert_eq!(x.from, at(2023, 9, 30, 0, 0, 0));
        let x = q("created:>=2024-03-01T10:15");
        assert_eq!(x.from, at(2024, 3, 1, 10, 15, 0));
        let x = q("created:2024-03-01T10:15:00Z..2024-03-01T11:00:00+01:00");
        assert_eq!((x.from, x.to), (at(2024, 3, 1, 10, 15, 0), at(2024, 3, 1, 10, 0, 0)));
    }

    #[test]
    fn created_errors() {
        let e = compile(Some("created:>=2024-13-45"), &opts(0)).unwrap_err();
        assert!(matches!(e, PhraseError::InvalidCreated(_)), "{e:?}");
        assert!(parse_date("2024-02-30").is_err());
        assert!(parse_date("tomorrow").is_err());
    }

    #[test]
    fn terms_semantics() {
        let t = Terms { any_of: vec!["a".into()], none_of: vec![] };
        assert!(t.matches(Some("a")));
        assert!(!t.matches(None));
        let n = Terms { any_of: vec![], none_of: vec!["a".into()] };
        assert!(n.matches(None));
        assert!(!n.matches(Some("a")));
    }
}
