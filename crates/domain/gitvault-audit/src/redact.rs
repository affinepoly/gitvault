//! Redaction: what is dropped when an entry is written, and what an API
//! reader may see.
//!
//! - On write: `Elastomer::Adapters::AuditEntry::EXCLUDED_DATA_KEYS`
//!   (`lib/elastomer/adapters/audit_entry.rb:8-15`) are dropped, and the
//!   request query string is filtered like every logged parameter
//!   (`Api::App#query_string_for_logging`, `app/api/app.rb:1014-1027`).
//! - On read: hidden (invalidated) entries are never shown; on cloud only
//!   the action's field allowlist is returned ([`crate::catalog::FieldList`]);
//!   `actor_ip` follows the disclosure rules of
//!   `AuditLog::AuditLogEntryView#actor_ip_disclosable?`
//!   (`app/view_models/audit_log/audit_log_entry_view.rb:100-130`).

use std::collections::BTreeMap;
use std::net::IpAddr;

use serde_json::Value;

use crate::catalog;
use crate::entry::AuditEntry;
use crate::time::Millis;

/// `EXCLUDED_DATA_KEYS` (audit_entry.rb:8-15).
pub const EXCLUDED_DATA_KEYS: [&str; 6] =
    ["request_body", "spamurai_form_signals", "funcaptcha_session_id", "funcaptcha_solved", "funcaptcha_response", "hydro"];

pub fn strip_excluded_keys(data: &mut BTreeMap<String, Value>) {
    for k in EXCLUDED_DATA_KEYS {
        data.remove(k);
    }
}

/// `GitVault::Config::SANITIZED_VALUE` (lib/github/config.rb:108).
pub const SANITIZED_VALUE: &str = "[FILTERED]";

/// `GitVault.filtered_params` substrings (config.rb:7555-7566), matched
/// case-insensitively anywhere in the key, as `ActiveSupport::ParameterFilter`
/// compiles strings and symbols.
const DENIED_SUBSTRINGS: [&str; 7] =
    ["password", "token", "credit_card", "value", "oauth_verifier", "bt_signature", "client_secret"];

/// `ALLOWED_PARAMETERS` (config.rb:109-122): every other key is replaced by
/// `filtered_params_proc` (config.rb:7570-7576).
const ALLOWED_PARAMETERS: &[&str] = &[
    "action", "category_slug", "controller", "direction", "dropdown_type", "feature", "gist_id", "id",
    "integration_id", "listing_slug", "login", "name", "number", "org", "organization_id", "owner", "page",
    "per_page", "person_login", "project_number", "repo", "repository", "repo_name", "sha", "since", "slug",
    "sort", "subject", "team_slug", "type", "user_id", "user_login", "utf8", "client_id", "tab",
    "isOpenSelected", "period", "impactAnalysisTab", "startDate", "endDate", "format", "location",
    "job_class", "job_id", "exception_class", "exception_message", "failed_enqueue_count", "adapter",
    "enqueued_at", "duration", "duration_ms", "wait_seconds", "executions", "description", "reason", "step",
    "cursor", "message_id", "perform_deliveries", "mail", "mailer", "gc_time_ms", "gc_ms", "path",
    "context", "unpermitted_keys", "key", "method", "status_name", "layout", "identifier", "is_layout",
    "cache_hits", "count", "cache_hit", "aborted", "enqueued_count", "job_count", "exception_backtrace",
    "scheduled_at", "resumed", "interrupted", "arguments", "enqueued_classes", "class", "binds", "checksum",
    "prefix", "exist", "url", "service", "queue", "sql",
];

/// Whether a parameter's value is logged as is.
pub fn parameter_allowed(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    if DENIED_SUBSTRINGS.iter().any(|d| lower.contains(d)) || key == "state" || key == "code" {
        return false;
    }
    ALLOWED_PARAMETERS.contains(&key)
}

fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let h = (bytes[i + 1] as char).to_digit(16);
                let l = (bytes[i + 2] as char).to_digit(16);
                match (h, l) {
                    (Some(h), Some(l)) => {
                        out.push((h * 16 + l) as u8);
                        i += 2;
                    }
                    _ => out.push(b'%'),
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Addressable `encode_component(s, UNRESERVED)`.
fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// `query_string_for_logging`: NULs become `-FILTERED-NUL-`, values of
/// keys that are denied or not allowlisted become `[FILTERED]`, and the
/// query is rebuilt by Addressable `query_values=` (pairs sorted by key,
/// unreserved characters kept, the rest percent-encoded). A repeated key
/// keeps its last value.
pub fn query_string_for_logging(raw: &str) -> String {
    let raw = raw.replace("%00", "-FILTERED-NUL-");
    let mut pairs: Vec<(String, Option<String>)> = Vec::new();
    for part in raw.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = match part.split_once('=') {
            Some((k, v)) => (decode(k), Some(decode(v))),
            None => (decode(part), None),
        };
        match pairs.iter_mut().find(|(ek, _)| *ek == k) {
            Some(e) => e.1 = v,
            None => pairs.push((k, v)),
        }
    }
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    pairs
        .into_iter()
        .map(|(k, v)| match v {
            None => encode(&k),
            Some(v) => {
                let v = if parameter_allowed(&k) { v } else { SANITIZED_VALUE.to_owned() };
                format!("{}={}", encode(&k), encode(&v))
            }
        })
        .collect::<Vec<_>>()
        .join("&")
}

/// `AuditLogEntry::PUBLIC_REPO_CUTOFF` (audit_log_entry.rb:43):
/// 2022-04-05T23:59:00Z, before which `public_repo` was not recorded.
pub const PUBLIC_REPO_CUTOFF: Millis = 1_649_203_140_000;

/// `actor_ip_disclosable?` (audit_log_entry_view.rb:124-130), order
/// specific: enterprise-managed (EMU) activity always discloses; entries
/// before the cutoff never do; a recorded `public_repo` decides (public
/// repositories hide the IP); otherwise the IP-safe action allowlist.
pub fn actor_ip_disclosable(entry: &AuditEntry, emu: bool) -> bool {
    if emu {
        return true;
    }
    if entry.timestamp < PUBLIC_REPO_CUTOFF {
        return false;
    }
    match public_repo(entry) {
        Some(public) => !public,
        None => catalog::ip_safe(&entry.action),
    }
}

/// `public_repo` as stored: the repository's, or an event field
/// (`public_repo == true || public_repo == "true"`, audit_log_entry.rb:492).
pub fn public_repo(entry: &AuditEntry) -> Option<bool> {
    if let Some(r) = &entry.repo {
        return Some(r.public);
    }
    match entry.data.get("public_repo") {
        Some(Value::Bool(b)) => Some(*b),
        Some(Value::String(s)) => Some(s == "true"),
        _ => None,
    }
}

/// `INTERNAL_IP_ADDRESSES` (audit_log_entry.rb:157-165).
const INTERNAL_RANGES: [(&str, u8); 7] = [
    ("10.0.0.0", 8),
    ("172.16.0.0", 12),
    ("192.168.0.0", 16),
    ("::1", 128),
    ("fe80::", 10),
    ("fc00::", 7),
    ("192.30.252.0", 22),
];

fn in_cidr(ip: IpAddr, net: IpAddr, bits: u8) -> bool {
    match (ip, net) {
        (IpAddr::V4(a), IpAddr::V4(n)) => {
            let mask = if bits == 0 { 0 } else { u32::MAX << (32 - bits) };
            u32::from(a) & mask == u32::from(n) & mask
        }
        (IpAddr::V6(a), IpAddr::V6(n)) => {
            let mask = if bits == 0 { 0 } else { u128::MAX << (128 - bits) };
            u128::from(a) & mask == u128::from(n) & mask
        }
        _ => false,
    }
}

/// `AuditLogEntry#internal_ip?` (audit_log_entry.rb:463-467): always false
/// on a server deployment.
pub fn internal_ip(ip: &str, server: bool) -> bool {
    if server {
        return false;
    }
    let Ok(ip) = ip.parse::<IpAddr>() else { return false };
    INTERNAL_RANGES.iter().any(|(net, bits)| in_cidr(ip, net.parse().expect("valid range"), *bits))
}

/// The deployment shape, which changes what the API shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deployment {
    /// Multi-tenant cloud: per-action field allowlists.
    Cloud,
    /// A server (single enterprise) install: every field
    /// (`entry_details`, audit_log_entry_view.rb:82-88).
    Server,
}

/// Who reads, and what the target allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewPolicy {
    pub deployment: Deployment,
    /// `can_show_ip?`: true on a server; otherwise the org or enterprise
    /// can enable and has enabled source IP disclosure
    /// (`orgs/audit_log/results_view.rb:120-124`,
    /// `businesses/audit_log/results_view.rb:31-35`).
    pub can_show_ip: bool,
    /// The entry's enterprise uses managed users (`is_emu?`).
    pub emu: bool,
}

/// `show_actor_ip_in_entry_details?` (audit_log_entry_view.rb:100-104).
pub fn show_actor_ip(entry: &AuditEntry, policy: &ViewPolicy) -> bool {
    policy.can_show_ip && actor_ip_disclosable(entry, policy.emu)
}

/// The entry as the API returns it, or `None` for hidden entries.
///
/// Field order follows the legacy REST examples
/// (`app/api/description/components/examples/audit-log.yaml`): `@timestamp`
/// first, then by name with a leading `_` ignored.
pub fn api_document(entry: &AuditEntry, policy: &ViewPolicy) -> Option<Vec<(String, Value)>> {
    if entry.hidden() {
        return None;
    }
    let show_ip = show_actor_ip(entry, policy);
    let list = catalog::field_list(&entry.action);
    let mut fields: Vec<(String, Value)> = entry
        .document()
        .into_iter()
        .filter(|(k, _)| match policy.deployment {
            Deployment::Server => k != "actor_ip" || show_ip,
            Deployment::Cloud => list.allows(k) || (k == "actor_ip" && show_ip),
        })
        .collect();
    fields.sort_by(|(a, _), (b, _)| sort_key(a).cmp(&sort_key(b)));
    Some(fields)
}

fn sort_key(k: &str) -> (u8, &str, &str) {
    if k == "@timestamp" {
        (0, "", k)
    } else {
        (1, k.trim_start_matches('_'), k)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entry::{prepare, AuditEvent, Named, NoGeo, RepoRef, RequestContext};
    use serde_json::json;

    const AFTER_CUTOFF: Millis = 1_700_000_000_000;

    fn entry(action: &str, repo: Option<RepoRef>, ts: Millis) -> AuditEntry {
        let ctx = RequestContext {
            actor: Some(Named::new("octocat", 7)),
            actor_ip: Some("88.1.2.3".into()),
            user_agent: Some("ua".into()),
            from: Some("Api::Repositories#POST".into()),
            ..Default::default()
        };
        let mut ev = AuditEvent::new(action).org(Some(Named::new("octo-org", 8))).with("visibility", "private");
        ev.repo = repo;
        prepare(ev, &ctx, ts, &NoGeo)
    }

    #[test]
    fn query_strings_are_filtered() {
        assert_eq!(query_string_for_logging("per_page=2&access_token=abc&page=1"), "access_token=%5BFILTERED%5D&page=1&per_page=2");
        assert_eq!(query_string_for_logging("phrase=action%3Arepo&state=x&code=y"), "code=%5BFILTERED%5D&phrase=%5BFILTERED%5D&state=%5BFILTERED%5D");
        assert_eq!(query_string_for_logging("name=a%20b&name=c+d&flag"), "flag&name=c%20d");
        assert_eq!(query_string_for_logging("sha=%00"), "sha=-FILTERED-NUL-");
        assert!(!parameter_allowed("ProjectValue"));
        assert!(parameter_allowed("per_page"));
    }

    #[test]
    fn disclosure_rules_in_order() {
        let private = Some(RepoRef::new("o/r", 1, false));
        let public = Some(RepoRef::new("o/r", 1, true));
        assert!(actor_ip_disclosable(&entry("repo.create", private.clone(), AFTER_CUTOFF), false));
        assert!(!actor_ip_disclosable(&entry("repo.create", public.clone(), AFTER_CUTOFF), false));
        assert!(actor_ip_disclosable(&entry("repo.create", public, AFTER_CUTOFF), true));
        assert!(!actor_ip_disclosable(&entry("repo.create", private, 1_600_000_000_000), false));
        // No public_repo: the IP-safe allowlist decides.
        assert!(actor_ip_disclosable(&entry("team.add_member", None, AFTER_CUTOFF), false));
        assert!(!actor_ip_disclosable(&entry("hook.create", None, AFTER_CUTOFF), false));
    }

    #[test]
    fn internal_ips() {
        assert!(internal_ip("10.1.2.3", false));
        assert!(internal_ip("192.30.253.1", false));
        assert!(internal_ip("fe80::1", false));
        assert!(!internal_ip("8.8.8.8", false));
        assert!(!internal_ip("10.1.2.3", true));
        assert!(!internal_ip("garbage", false));
    }

    #[test]
    fn api_document_filters_and_orders() {
        let e = entry("repo.create", Some(RepoRef::new("octo-org/r", 17, false)), AFTER_CUTOFF);
        let cloud = ViewPolicy { deployment: Deployment::Cloud, can_show_ip: false, emu: false };
        let doc = api_document(&e, &cloud).unwrap();
        let keys: Vec<&str> = doc.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            keys,
            [
                "@timestamp", "action", "actor", "actor_id", "actor_is_bot", "created_at", "_document_id", "operation_type", "org",
                "org_id", "public_repo", "repo", "repo_id", "user_agent", "visibility"
            ]
        );
        let shown = ViewPolicy { can_show_ip: true, ..cloud };
        let doc = api_document(&e, &shown).unwrap();
        assert!(doc.iter().any(|(k, v)| k == "actor_ip" && *v == json!("88.1.2.3")));
        let server = ViewPolicy { deployment: Deployment::Server, can_show_ip: false, emu: false };
        let doc = api_document(&e, &server).unwrap();
        assert!(doc.iter().any(|(k, _)| k == "from"));
        assert!(!doc.iter().any(|(k, _)| k == "actor_ip"));
        let mut hidden = e;
        hidden.invalid = Some(crate::entry::Invalidation { actor: "staff".into(), reason: "spam".into(), at: 1 });
        assert!(api_document(&hidden, &server).is_none());
    }
}
