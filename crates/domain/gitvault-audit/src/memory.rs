//! In-memory audit log: a recorder and a searcher over one list.
//!
//! Cursors are opaque (URL-safe base64 of `<@timestamp>:<_document_id>`),
//! like Driftwood's. `after` reads the entries that follow the cursor in
//! the requested order, `before` the ones that precede it; ties on
//! `@timestamp` are broken by `_document_id`.

use std::future::Future;
use std::sync::Mutex;

use base64::Engine;

use crate::entry::AuditEntry;
use crate::recorder::{AuditRecorder, RecordError};
use crate::retention::{slice_window, RetentionPolicy};
use crate::search::{AuditSearch, Order, SearchError, SearchPage, SearchRequest, Target};
use crate::time::Millis;

pub struct MemAuditLog {
    entries: Mutex<Vec<AuditEntry>>,
    /// Applied on read, as if the curator had run.
    pub retention: Mutex<RetentionPolicy>,
    /// Makes every search fail with this error.
    pub fail: Mutex<Option<SearchError>>,
    /// Reported as the query cost.
    pub cost: Mutex<Option<u64>>,
}

impl Default for MemAuditLog {
    fn default() -> Self {
        Self {
            entries: Mutex::default(),
            retention: Mutex::new(RetentionPolicy::Infinite),
            fail: Mutex::default(),
            cost: Mutex::default(),
        }
    }
}

impl MemAuditLog {
    pub fn all(&self) -> Vec<AuditEntry> {
        self.entries.lock().unwrap().clone()
    }

    pub fn insert(&self, entry: AuditEntry) {
        let mut rows = self.entries.lock().unwrap();
        match rows.iter_mut().find(|e| e.document_id == entry.document_id) {
            Some(row) => *row = entry,
            None => rows.push(entry),
        }
    }

    fn page(&self, req: &SearchRequest) -> Result<SearchPage, SearchError> {
        if let Some(e) = self.fail.lock().unwrap().clone() {
            return Err(e);
        }
        let retention = *self.retention.lock().unwrap();
        let (lo, hi) = slice_window(req.query.from, req.query.to, req.now, req.limit_history);
        let mut rows: Vec<AuditEntry> = self
            .entries
            .lock()
            .unwrap()
            .iter()
            .filter(|e| match req.target {
                Target::Organization(id) => e.org.as_ref().is_some_and(|o| o.id == id),
                Target::Business(id) => e.business.as_ref().is_some_and(|b| b.id == id),
            })
            .filter(|e| req.include.admits(&e.action))
            .filter(|e| e.timestamp >= lo && e.timestamp <= hi && retention.retains(e.timestamp, req.now))
            .filter(|e| req.query.matches(e))
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            let k = (a.timestamp, &a.document_id).cmp(&(b.timestamp, &b.document_id));
            if req.order == Order::Desc {
                k.reverse()
            } else {
                k
            }
        });
        let pos = |c: &(Millis, String), e: &AuditEntry| {
            let k = (e.timestamp, &e.document_id).cmp(&(c.0, &c.1));
            if req.order == Order::Desc {
                k.reverse()
            } else {
                k
            }
        };
        let per = req.per_page.max(1);
        let (start, end) = match (non_empty(&req.after), non_empty(&req.before)) {
            (Some(a), _) => {
                let c = decode_cursor(a)?;
                let s = rows.iter().position(|e| pos(&c, e).is_gt()).unwrap_or(rows.len());
                (s, (s + per).min(rows.len()))
            }
            (None, Some(b)) => {
                let c = decode_cursor(b)?;
                let e = rows.iter().position(|e| !pos(&c, e).is_lt()).unwrap_or(rows.len());
                (e.saturating_sub(per), e)
            }
            (None, None) => (0, per.min(rows.len())),
        };
        let entries: Vec<AuditEntry> = rows[start..end].to_vec();
        Ok(SearchPage {
            after_cursor: (end < rows.len()).then(|| entries.last().map(encode_cursor)).flatten(),
            before_cursor: (start > 0).then(|| entries.first().map(encode_cursor)).flatten(),
            entries,
            cost: *self.cost.lock().unwrap(),
        })
    }
}

fn non_empty(s: &Option<String>) -> Option<&str> {
    s.as_deref().filter(|s| !s.is_empty())
}

pub fn encode_cursor(e: &AuditEntry) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(format!("{}:{}", e.timestamp, e.document_id))
}

fn decode_cursor(s: &str) -> Result<(Millis, String), SearchError> {
    let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(s).map_err(|_| SearchError::InvalidQuery)?;
    let raw = String::from_utf8(raw).map_err(|_| SearchError::InvalidQuery)?;
    let (ts, id) = raw.split_once(':').ok_or(SearchError::InvalidQuery)?;
    Ok((ts.parse().map_err(|_| SearchError::InvalidQuery)?, id.to_owned()))
}

impl AuditRecorder for MemAuditLog {
    fn record(&self, entry: AuditEntry) -> impl Future<Output = Result<(), RecordError>> + Send + '_ {
        self.insert(entry);
        std::future::ready(Ok(()))
    }
}

impl AuditSearch for MemAuditLog {
    fn search<'a>(&'a self, req: &'a SearchRequest) -> impl Future<Output = Result<SearchPage, SearchError>> + Send + 'a {
        std::future::ready(self.page(req))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{allowlist, LogKind};
    use crate::entry::{prepare, AuditEvent, Named, NoGeo, RequestContext};
    use crate::phrase::{compile, QueryOptions};
    use crate::search::Include;

    const NOW: Millis = 1_716_200_000_000; // 2024-05-20

    fn log_with(n: usize) -> MemAuditLog {
        let log = MemAuditLog::default();
        let ctx = RequestContext { actor: Some(Named::new("octocat", 7)), ..Default::default() };
        for i in 0..n {
            let action = if i % 2 == 0 { "repo.create" } else { "git.push" };
            let mut ev = AuditEvent::new(action).org(Some(Named::new("octo", 8)));
            ev.document_id = Some(format!("d{i:02}"));
            log.insert(prepare(ev, &ctx, NOW - (n - i) as i64 * 1000, &NoGeo));
        }
        log
    }

    fn req(phrase: &str, include: Include, order: Order) -> SearchRequest {
        let allow = allowlist(LogKind::Organization);
        let query =
            compile(Some(phrase), &QueryOptions { now: NOW, allowlist: &allow, denylist: &[], can_query_by_ip: false })
                .unwrap();
        SearchRequest {
            target: Target::Organization(8),
            log: LogKind::Organization,
            include,
            query,
            after: None,
            before: None,
            order,
            per_page: 2,
            limit_history: true,
            now: NOW,
        }
    }

    fn ids(p: &SearchPage) -> Vec<&str> {
        p.entries.iter().map(|e| e.document_id.as_str()).collect()
    }

    #[test]
    fn pages_forward_and_back() {
        let log = log_with(10);
        let mut r = req("", Include::Web, Order::Desc);
        let p1 = log.page(&r).unwrap();
        assert_eq!(ids(&p1), ["d08", "d06"]);
        assert!(p1.before_cursor.is_none());
        r.after = p1.after_cursor.clone();
        let p2 = log.page(&r).unwrap();
        assert_eq!(ids(&p2), ["d04", "d02"]);
        r.after = None;
        r.before = p2.before_cursor.clone();
        assert_eq!(ids(&log.page(&r).unwrap()), ["d08", "d06"]);
        let asc = log.page(&req("", Include::All, Order::Asc)).unwrap();
        assert_eq!(ids(&asc), ["d00", "d01"]);
        let git = log.page(&req("", Include::Git, Order::Desc)).unwrap();
        assert_eq!(ids(&git), ["d09", "d07"]);
    }

    #[test]
    fn bad_cursor_and_failures() {
        let log = log_with(2);
        let mut r = req("", Include::Web, Order::Desc);
        r.after = Some("!!".into());
        assert_eq!(log.page(&r), Err(SearchError::InvalidQuery));
        *log.fail.lock().unwrap() = Some(SearchError::RateLimited);
        assert_eq!(log.page(&req("", Include::Web, Order::Desc)), Err(SearchError::RateLimited));
    }

    #[test]
    fn retention_hides_old_entries() {
        let log = log_with(2);
        *log.retention.lock().unwrap() = RetentionPolicy::Months(3);
        let mut old = log.all()[0].clone();
        old.document_id = "old".into();
        old.timestamp = NOW - crate::time::days(400);
        log.insert(old);
        let mut r = req("created:2023-01-01..2024-12-31", Include::All, Order::Desc);
        r.limit_history = false;
        assert_eq!(ids(&log.page(&r).unwrap()), ["d01", "d00"]);
    }
}
