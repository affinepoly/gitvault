//! The audit entry and the context it is built from.
//!
//! Legacy builds an entry in three layers (`Audit::Service#build_payload`,
//! `lib/audit/service.rb:200-208`):
//!
//! 1. `Audit.context`, pushed per request: `actor_ip`, `user_agent`,
//!    `request_id`, `from`, `query_string`, ... (`app/api/app/audit_dependency.rb:14-37`),
//!    the actor (`current_user.event_context(prefix: :actor)`,
//!    `user_login_dependency.rb:100-103`), the token (`token_id`,
//!    `token_scopes`, `app/api/app.rb:676-693`; `hashed_token`, `token_type`,
//!    `programmatic_access_type`, `lib/github/authentication/attempt.rb:822-830`);
//! 2. the event payload, which wins over the context (`payload.merge(data)`);
//! 3. `PreparedData#build!` (`lib/audit/service/prepared_data.rb:40-68`):
//!    `_document_id`, `@timestamp`/`created_at`, `operation_type`,
//!    `category_type`, business fields, `actor_location`, `actor_is_bot`,
//!    external identity cleanup and bool casting.
//!
//! [`RequestContext`] is layer 1, [`AuditEvent`] layer 2, and [`prepare`]
//! layer 3. The result, [`AuditEntry`], is stored flat, the way Driftwood
//! returns it to the API (`Audit::Elastic::Hit`, no `nest_payload!` for API
//! queries, `lib/audit/driftwood/query.rb:72-77`).

use std::collections::BTreeMap;

use base64::Engine;
use serde_json::{json, Map, Value};

use crate::catalog::{self, OperationType};
use crate::redact;
use crate::time::Millis;

/// A user, organization or enterprise as an entry names it: legacy
/// `event_context` gives `<prefix>` (the display login, or the enterprise
/// slug) and `<prefix>_id` (`organization.rb:3391-3396`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub login: String,
    pub id: u64,
}

impl Named {
    pub fn new(login: impl Into<String>, id: u64) -> Self {
        Self { login: login.into(), id }
    }
}

/// `Repository#event_context` (`repository/instrumentation_dependency.rb:39-45`):
/// `repo` (name with owner), `repo_id`, `public_repo`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoRef {
    pub nwo: String,
    pub id: u64,
    pub public: bool,
}

impl RepoRef {
    pub fn new(nwo: impl Into<String>, id: u64, public: bool) -> Self {
        Self { nwo: nwo.into(), id, public }
    }
}

/// `actor_location`, from `GitVault::Location.look_up(actor_ip)` normalized
/// by `Audit::Service#normalize_location` (service.rb:85-91).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Location {
    pub country_code: Option<String>,
    pub country_name: Option<String>,
    pub region: Option<String>,
    pub region_name: Option<String>,
    pub city: Option<String>,
    pub postal_code: Option<String>,
    pub lat: f64,
    pub lon: f64,
}

impl Location {
    fn to_json(&self) -> Value {
        let mut m = Map::new();
        let mut put = |k: &str, v: &Option<String>| {
            if let Some(v) = v {
                m.insert(k.to_owned(), Value::String(v.clone()));
            }
        };
        put("country_code", &self.country_code);
        put("country_name", &self.country_name);
        put("region", &self.region);
        put("region_name", &self.region_name);
        put("city", &self.city);
        put("postal_code", &self.postal_code);
        m.insert("location".into(), json!({ "lat": self.lat, "lon": self.lon }));
        Value::Object(m)
    }
}

/// IP geolocation (`GitVault::Location.look_up`).
pub trait GeoLookup: Send + Sync {
    fn look_up(&self, ip: &str) -> Option<Location>;
}

/// No geolocation database: entries get no `actor_location`.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoGeo;

impl GeoLookup for NoGeo {
    fn look_up(&self, _ip: &str) -> Option<Location> {
        None
    }
}

/// The credential of a programmatic request. Built from the raw token at
/// authentication time; the raw token itself is never kept.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TokenContext {
    /// `oauth_access.id` or `programmatic_access.id` (`app.rb:681-691`).
    pub token_id: Option<u64>,
    /// `AccessTokens.hash_token` (attempt.rb:720).
    pub hashed_token: Option<String>,
    /// `AccessTokens.get_token_type(token).to_s` (access_tokens.rb:59-77).
    pub token_type: Option<String>,
    /// `oauth_access.scopes_string`; absent for fine-grained tokens.
    pub token_scopes: Option<String>,
    /// `AccessTokens.token_description` (access_tokens.rb:80-101).
    pub programmatic_access_type: Option<String>,
    /// `user_programmatic_access_name` for fine-grained tokens (app.rb:689).
    pub user_programmatic_access_name: Option<String>,
}

impl TokenContext {
    /// The fields legacy derives from a token that authenticated.
    pub fn from_token(raw: &str, token_id: Option<u64>, scopes: Option<&str>) -> Self {
        TokenContext {
            token_id,
            hashed_token: Some(gitvault_auth::format::hash_token(raw)),
            token_type: Some(token_type(raw).to_owned()),
            token_scopes: scopes.map(str::to_owned),
            programmatic_access_type: Some(token_description(raw).to_owned()),
            user_programmatic_access_name: None,
        }
    }
}

/// `AccessTokens.get_token_type` (access_tokens.rb:59-77) for the formats
/// this rewrite knows; server-to-server and refresh tokens by prefix.
pub fn token_type(raw: &str) -> &'static str {
    use gitvault_auth::format::{classify, TokenKind};
    match classify(raw) {
        Some(TokenKind::FineGrained) => "user_programmatic_access",
        Some(_) => "oauth_access",
        None if raw.starts_with("ghs_") || raw.starts_with("v1.") => "authentication_token",
        None if raw.starts_with("ghr_") => "refresh_token",
        None => "unknown",
    }
}

/// `AccessTokens.token_description` (access_tokens.rb:80-101): by prefix.
pub fn token_description(raw: &str) -> &'static str {
    if raw.starts_with("gho_") {
        "OAuth access token"
    } else if raw.starts_with("ghp_") {
        "Personal access token (classic)"
    } else if raw.starts_with("ghu_") {
        "GitVault App user-to-server token"
    } else if raw.starts_with("ghs_") || raw.starts_with("v1") {
        "GitVault App server-to-server token"
    } else if raw.starts_with("ghr_") || raw.starts_with("r1_") {
        "GitVault App refresh token"
    } else if raw.starts_with("gitvault_pat_") || raw.starts_with("gh1_") {
        "Fine-grained personal access token"
    } else if raw.len() == 40 && raw.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        "OAuth access token created before 2021-04-05"
    } else {
        "Unknown"
    }
}

/// Layer 1: what the request (or job) knows about who acts and how.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RequestContext {
    pub actor: Option<Named>,
    /// The actor is a bot account (`actor_is_bot`, prepared_data.rb:194-205).
    pub actor_is_bot: bool,
    /// The bot is an AI agent (`actor_is_agent`, prepared_data.rb:209-219).
    pub actor_is_agent: bool,
    /// `remote_ip` (audit_dependency.rb:19).
    pub actor_ip: Option<String>,
    /// `request.user_agent.to_s`.
    pub user_agent: Option<String>,
    /// `X-GitVault-Request-Id`.
    pub request_id: Option<String>,
    /// `"%s#%s" % [controller, method]`.
    pub from: Option<String>,
    /// `request_method` (downcased).
    pub request_method: Option<String>,
    /// `request_category`.
    pub request_category: Option<String>,
    /// The raw query string; stored redacted ([`redact::query_string_for_logging`]).
    pub query_string: Option<String>,
    pub token: Option<TokenContext>,
    /// `request_access_security_header` (audit_dependency.rb:29).
    pub request_access_security_header: Option<String>,
    /// SSO identity fields the session carried (`external_identity_*`).
    pub external_identity_username: Option<String>,
    pub external_identity_nameid: Option<String>,
    pub external_id: Option<String>,
}

/// Layer 2: the event a domain emits (`instrument "repo.create", payload`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AuditEvent {
    pub action: String,
    /// Overrides the context actor (legacy payloads often pass `actor:`).
    pub actor: Option<Named>,
    /// The user the action affected (legacy `user`, `user_id`).
    pub user: Option<Named>,
    pub org: Option<Named>,
    pub business: Option<Named>,
    pub repo: Option<RepoRef>,
    /// Event-specific fields.
    pub data: BTreeMap<String, Value>,
    /// `timestamp_override` (prepared_data.rb:76-79).
    pub timestamp_override: Option<Millis>,
    /// A fixed `_document_id`, for idempotent producers.
    pub document_id: Option<String>,
}

impl AuditEvent {
    pub fn new(action: impl Into<String>) -> Self {
        Self { action: action.into(), ..Self::default() }
    }

    pub fn with(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.data.insert(key.to_owned(), value.into());
        self
    }

    /// Sets the field only when `value` is `Some`.
    pub fn with_opt<V: Into<Value>>(self, key: &str, value: Option<V>) -> Self {
        match value {
            Some(v) => self.with(key, v),
            None => self,
        }
    }

    pub fn actor(mut self, actor: Named) -> Self {
        self.actor = Some(actor);
        self
    }

    pub fn user(mut self, user: Named) -> Self {
        self.user = Some(user);
        self
    }

    pub fn org(mut self, org: Option<Named>) -> Self {
        self.org = org;
        self
    }

    pub fn business(mut self, business: Option<Named>) -> Self {
        self.business = business;
        self
    }

    pub fn repo(mut self, repo: RepoRef) -> Self {
        self.repo = Some(repo);
        self
    }
}

/// `Audit::Elastic::Hit#invalidate` (hit.rb:186-199): hidden from users,
/// still kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invalidation {
    pub actor: String,
    pub reason: String,
    pub at: Millis,
}

/// A stored audit entry.
#[derive(Clone, Debug, PartialEq)]
pub struct AuditEntry {
    pub document_id: String,
    /// `@timestamp`, milliseconds.
    pub timestamp: Millis,
    pub created_at: Millis,
    pub action: String,
    pub operation_type: Option<OperationType>,
    pub category_type: &'static str,
    pub actor: Option<Named>,
    pub actor_is_bot: Option<bool>,
    pub actor_is_agent: Option<bool>,
    pub actor_ip: Option<String>,
    pub actor_location: Option<Location>,
    pub user_agent: Option<String>,
    pub user: Option<Named>,
    pub org: Option<Named>,
    pub business: Option<Named>,
    pub repo: Option<RepoRef>,
    pub token: Option<TokenContext>,
    pub request_id: Option<String>,
    pub from: Option<String>,
    pub request_method: Option<String>,
    pub request_category: Option<String>,
    pub query_string: Option<String>,
    pub request_access_security_header: Option<String>,
    pub external_identity_username: Option<String>,
    pub external_identity_nameid: Option<String>,
    pub external_id: Option<String>,
    /// Event-specific fields (legacy `data`).
    pub data: BTreeMap<String, Value>,
    pub invalid: Option<Invalidation>,
}

impl AuditEntry {
    /// `AuditLogEntry#hidden?` (audit_log_entry.rb:706-718).
    pub fn hidden(&self) -> bool {
        self.invalid.is_some()
    }

    /// A field as stored (top level, then `data`), like `Hit#get`.
    pub fn get(&self, key: &str) -> Option<Value> {
        self.document().remove(key)
    }

    /// The flat document: every field the entry has, keyed as legacy keys
    /// them. `None` values are absent.
    pub fn document(&self) -> BTreeMap<String, Value> {
        let mut d: BTreeMap<String, Value> = self.data.clone();
        let mut put = |k: &str, v: Option<Value>| {
            if let Some(v) = v {
                d.insert(k.to_owned(), v);
            }
        };
        let s = |v: &Option<String>| v.clone().map(Value::String);
        put("@timestamp", Some(json!(self.timestamp)));
        put("_document_id", Some(json!(self.document_id)));
        put("action", Some(json!(self.action)));
        put("created_at", Some(json!(self.created_at)));
        put("operation_type", self.operation_type.map(|o| json!(o.as_str())));
        put("category_type", Some(json!(self.category_type)));
        if let Some(a) = &self.actor {
            put("actor", Some(json!(a.login)));
            put("actor_id", Some(json!(a.id)));
        }
        put("actor_is_bot", self.actor_is_bot.map(Value::Bool));
        put("actor_is_agent", self.actor_is_agent.map(Value::Bool));
        put("actor_ip", s(&self.actor_ip));
        put("actor_location", self.actor_location.as_ref().map(Location::to_json));
        put("user_agent", s(&self.user_agent));
        if let Some(u) = &self.user {
            put("user", Some(json!(u.login)));
            put("user_id", Some(json!(u.id)));
        }
        if let Some(o) = &self.org {
            put("org", Some(json!(o.login)));
            put("org_id", Some(json!(o.id)));
        }
        if let Some(b) = &self.business {
            put("business", Some(json!(b.login)));
            put("business_id", Some(json!(b.id)));
        }
        if let Some(r) = &self.repo {
            put("repo", Some(json!(r.nwo)));
            put("repo_id", Some(json!(r.id)));
            put("public_repo", Some(Value::Bool(r.public)));
        }
        if let Some(t) = &self.token {
            put("token_id", t.token_id.map(|i| json!(i)));
            put("hashed_token", s(&t.hashed_token));
            put("token_type", s(&t.token_type));
            put("token_scopes", s(&t.token_scopes));
            put("programmatic_access_type", s(&t.programmatic_access_type));
            put("user_programmatic_access_name", s(&t.user_programmatic_access_name));
        }
        put("request_id", s(&self.request_id));
        put("from", s(&self.from));
        put("request_method", s(&self.request_method));
        put("request_category", s(&self.request_category));
        put("query_string", s(&self.query_string));
        put("request_access_security_header", s(&self.request_access_security_header));
        put("external_identity_username", s(&self.external_identity_username));
        put("external_identity_nameid", s(&self.external_identity_nameid));
        put("external_id", s(&self.external_id));
        if let Some(i) = &self.invalid {
            put("_invalid", Some(Value::Bool(true)));
            put("_invalid_actor", Some(json!(i.actor)));
            put("_invalid_reason", Some(json!(i.reason)));
            put("_invalid_at", Some(json!(i.at)));
        }
        d
    }
}

/// `SecureRandom.urlsafe_base64(16)`: 22 characters, no padding
/// (`PreparedData#set_document_id!`, prepared_data.rb:71-73).
pub fn random_document_id() -> String {
    let mut buf = [0u8; 16];
    getrandom::fill(&mut buf).expect("OS random source");
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(buf)
}

/// `PreparedData::BOOL_FIELDS` (prepared_data.rb:8): cast to strings.
pub const BOOL_FIELDS: [&str; 2] = ["final", "result"];

/// Layer 3: merges the context and the event and applies `PreparedData`.
///
/// - `_document_id`: the event's, or random;
/// - `@timestamp`: `timestamp_override`, else `now` (`discard_timestamp:
///   true` from `Audit::Service#expand_payload`, service.rb:213); `created_at`
///   equals it;
/// - `operation_type` from the catalogue, `category_type` defaulting to "Other";
/// - `actor_location` from `actor_ip` (`set_actor_location!`, :112-120);
/// - `actor_is_bot` only when the entry has an org or business
///   (`set_actor_is_bot!`, :194-205);
/// - bot or agent actors lose the external identity fields, agents also the
///   user agent (`unset_external_identity_and_user_agent!`, :274-280);
/// - `final`/`result` booleans become strings (:223-227);
/// - the query string is redacted and excluded keys are dropped
///   ([`redact`]).
pub fn prepare(event: AuditEvent, ctx: &RequestContext, now: Millis, geo: &dyn GeoLookup) -> AuditEntry {
    let timestamp = event.timestamp_override.unwrap_or(now);
    let actor = event.actor.clone().or_else(|| ctx.actor.clone());
    let has_owner = event.org.is_some() || event.business.is_some();
    let actor_is_bot = (actor.is_some() && has_owner).then_some(ctx.actor_is_bot);
    let actor_is_agent = (actor_is_bot == Some(true)).then_some(ctx.actor_is_agent);
    let bot_or_agent = actor_is_bot == Some(true) || actor_is_agent == Some(true);
    let mut data = event.data;
    for f in BOOL_FIELDS {
        if let Some(Value::Bool(b)) = data.get(f) {
            let s = b.to_string();
            data.insert(f.to_owned(), Value::String(s));
        }
    }
    redact::strip_excluded_keys(&mut data);
    let identity = |v: &Option<String>| if bot_or_agent { None } else { v.clone() };
    AuditEntry {
        document_id: event.document_id.unwrap_or_else(random_document_id),
        timestamp,
        created_at: timestamp,
        operation_type: catalog::operation_type(&event.action),
        category_type: catalog::category_type(&event.action).as_str(),
        actor,
        actor_is_bot,
        actor_is_agent,
        actor_ip: ctx.actor_ip.clone(),
        actor_location: ctx.actor_ip.as_deref().and_then(|ip| geo.look_up(ip)),
        user_agent: if actor_is_agent == Some(true) { None } else { ctx.user_agent.clone() },
        user: event.user,
        org: event.org,
        business: event.business,
        repo: event.repo,
        token: ctx.token.clone(),
        request_id: ctx.request_id.clone(),
        from: ctx.from.clone(),
        request_method: ctx.request_method.clone(),
        request_category: ctx.request_category.clone(),
        query_string: ctx.query_string.as_deref().map(redact::query_string_for_logging),
        request_access_security_header: ctx.request_access_security_header.clone(),
        external_identity_username: identity(&ctx.external_identity_username),
        external_identity_nameid: identity(&ctx.external_identity_nameid),
        external_id: identity(&ctx.external_id),
        action: event.action,
        data,
        invalid: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FixedGeo;
    impl GeoLookup for FixedGeo {
        fn look_up(&self, _ip: &str) -> Option<Location> {
            Some(Location { country_code: Some("GB".into()), country_name: Some("United Kingdom".into()), ..Default::default() })
        }
    }

    fn ctx() -> RequestContext {
        RequestContext {
            actor: Some(Named::new("octocat", 7)),
            actor_ip: Some("88.123.45.123".into()),
            user_agent: Some("curl/8".into()),
            request_id: Some("req-1".into()),
            query_string: Some("per_page=2&access_token=secret".into()),
            token: Some(TokenContext::from_token(&format!("ghp_{}", "a".repeat(36)), Some(99), Some("repo, read:org"))),
            external_identity_username: Some("octo@corp".into()),
            ..Default::default()
        }
    }

    #[test]
    fn prepare_fills_the_legacy_fields() {
        let ev = AuditEvent::new("repo.create")
            .org(Some(Named::new("octo-org", 8)))
            .repo(RepoRef::new("octo-org/hello", 17, false))
            .with("visibility", "private")
            .with("final", true)
            .with("request_body", "{...}");
        let e = prepare(ev, &ctx(), 1_606_929_874_512, &FixedGeo);
        assert_eq!(e.document_id.len(), 22);
        assert_eq!(e.timestamp, 1_606_929_874_512);
        assert_eq!(e.created_at, e.timestamp);
        assert_eq!(e.operation_type, Some(OperationType::Create));
        assert_eq!(e.category_type, "Resource Management");
        assert_eq!(e.actor_is_bot, Some(false));
        assert_eq!(e.actor_location.as_ref().unwrap().country_code.as_deref(), Some("GB"));
        assert_eq!(e.data["final"], json!("true"));
        assert!(!e.data.contains_key("request_body"));
        assert_eq!(e.query_string.as_deref(), Some("access_token=%5BFILTERED%5D&per_page=2"));
        let t = e.token.as_ref().unwrap();
        assert_eq!(t.token_type.as_deref(), Some("oauth_access"));
        assert_eq!(t.programmatic_access_type.as_deref(), Some("Personal access token (classic)"));
        assert_eq!(t.token_scopes.as_deref(), Some("repo, read:org"));
        let d = e.document();
        assert_eq!(d["repo"], json!("octo-org/hello"));
        assert_eq!(d["public_repo"], json!(false));
        assert_eq!(d["token_id"], json!(99));
        assert_eq!(d["actor_location"]["location"], json!({"lat": 0.0, "lon": 0.0}));
    }

    #[test]
    fn bots_and_agents_lose_identity_fields() {
        let mut c = ctx();
        c.actor_is_bot = true;
        c.actor_is_agent = true;
        let ev = AuditEvent::new("hook.create").org(Some(Named::new("o", 1)));
        let e = prepare(ev, &c, 0, &NoGeo);
        assert_eq!(e.actor_is_agent, Some(true));
        assert_eq!(e.external_identity_username, None);
        assert_eq!(e.user_agent, None);
        // No org or business: actor_is_bot is not computed.
        let e = prepare(AuditEvent::new("oauth_access.create"), &c, 0, &NoGeo);
        assert_eq!(e.actor_is_bot, None);
        assert_eq!(e.user_agent.as_deref(), Some("curl/8"));
    }

    #[test]
    fn event_overrides_and_fixed_ids() {
        let mut ev = AuditEvent::new("git.push").actor(Named::new("hubot", 3));
        ev.document_id = Some("fixed".into());
        ev.timestamp_override = Some(5);
        let e = prepare(ev, &ctx(), 10, &NoGeo);
        assert_eq!(e.actor, Some(Named::new("hubot", 3)));
        assert_eq!(e.document_id, "fixed");
        assert_eq!(e.timestamp, 5);
        assert_eq!(e.operation_type, None);
    }

    #[test]
    fn token_descriptions() {
        assert_eq!(token_description("gho_x"), "OAuth access token");
        assert_eq!(token_description("ghs_x"), "GitVault App server-to-server token");
        assert_eq!(token_description("gitvault_pat_x"), "Fine-grained personal access token");
        assert_eq!(token_description(&"a".repeat(40)), "OAuth access token created before 2021-04-05");
        assert_eq!(token_description("nope"), "Unknown");
        assert_eq!(token_type("ghs_abc"), "authentication_token");
        assert_eq!(token_type("nope"), "unknown");
    }
}
