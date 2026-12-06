//! Event payloads and the delivery envelope.
//!
//! Legacy: `hook/payload/push_payload.rb`, `create_payload.rb`,
//! `delete_payload.rb`, `hook/payload.rb:30-50` (default `repository` and
//! `sender` keys), `hook/delivery_system.rb:1206-1311` (the Hookshot envelope)
//! and `hook/event.rb:336` (the delivery GUID). Header names follow the public
//! contract in `app/api/description/webhooks/push.yaml`.

use gitvault_core::refs::Oid;
use serde_json::{json, Map, Value};

use crate::hook::{ContentType, Hook};
use crate::signature;

/// `GitVault::NULL_OID`.
pub const NULL_OID: &str = "0000000000000000000000000000000000000000";

/// Hookshot payload size cap (`lib/github/config.rb:8083`,
/// `HOOKSHOT_PAYLOAD_SIZE_LIMIT`, default 25 MiB). Larger payloads are not
/// delivered (`delivery_system.rb:1251`).
pub const PAYLOAD_SIZE_LIMIT: usize = 26_214_400;

/// The repository fields the payloads need. Legacy serializes the full REST
/// repository; only the identifying fields are available to this crate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoInfo {
    pub id: u64,
    pub name: String,
    pub owner_login: String,
    pub private: bool,
    pub default_branch: String,
    pub description: Option<String>,
    /// `GitVault.url`, e.g. `https://gitvault.example`.
    pub base_url: String,
}

impl RepoInfo {
    /// `PushPayload#repo_url` (`push_payload.rb:214`).
    pub fn html_url(&self) -> String {
        format!("{}/{}/{}", self.base_url, self.owner_login, self.name)
    }

    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "full_name": format!("{}/{}", self.owner_login, self.name),
            "private": self.private,
            "owner": { "name": self.owner_login, "login": self.owner_login },
            "html_url": self.html_url(),
            "description": self.description,
            "default_branch": self.default_branch,
            "master_branch": self.default_branch,
        })
    }
}

/// Who pushed. `None` is a deploy key or an unknown actor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pusher {
    pub login: String,
    pub email: Option<String>,
}

/// A ref update, the input of the push, create and delete events. Built from
/// an `OutboxEvent` plus the `before` value, which the outbox row does not carry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefUpdate {
    pub ref_name: String,
    pub before: Oid,
    pub after: Oid,
    pub pusher: Option<Pusher>,
    /// `true` if `before` is an ancestor of `after`; `None` if unknown.
    pub fast_forward: Option<bool>,
}

impl RefUpdate {
    /// `Pushes::CommitsHelper#created?` (`commits_helper.rb:145`).
    pub fn created(&self) -> bool {
        self.before.is_zero()
    }
    /// `deleted?` (`commits_helper.rb:151`).
    pub fn deleted(&self) -> bool {
        self.after.is_zero()
    }
    /// `branch_name` (`commits_helper.rb:128`): strips `refs/heads/` or `refs/tags/`.
    pub fn branch_name(&self) -> &str {
        self.ref_name
            .strip_prefix("refs/heads/")
            .or_else(|| self.ref_name.strip_prefix("refs/tags/"))
            .unwrap_or(&self.ref_name)
    }
    /// `ref_type` (`create_event.rb:18`).
    pub fn ref_type(&self) -> &'static str {
        if self.ref_name.starts_with("refs/tags") {
            "tag"
        } else {
            "branch"
        }
    }
    /// `branch_or_tag_name` (`create_event.rb:22`): `ref.split("/", 3).last`.
    pub fn branch_or_tag_name(&self) -> &str {
        self.ref_name.splitn(3, '/').last().unwrap_or("")
    }
    fn pusher_type(&self) -> &'static str {
        if self.pusher.is_some() {
            "user"
        } else {
            "deploy_key"
        }
    }
}

fn sender(pusher: &Option<Pusher>) -> Option<Value> {
    pusher.as_ref().map(|p| json!({ "login": p.login }))
}

/// The `push` payload (`push_payload.rb:18-58`).
///
/// Commits, `head_commit` and `base_ref` need git object access that this
/// crate does not have, so `commits` is `[]`, `head_commit` and `base_ref` are
/// `null`. When `fast_forward` is unknown the payload takes legacy's own
/// fallback for an unreachable git backend (`push_payload.rb:50-58`): `forced:
/// true`, `compare: null`.
pub fn push_payload(repo: &RepoInfo, update: &RefUpdate) -> Value {
    let pusher = match &update.pusher {
        Some(p) => {
            let mut m = Map::new();
            m.insert("name".into(), json!(p.login));
            if let Some(e) = &p.email {
                m.insert("email".into(), json!(e));
            }
            Value::Object(m)
        }
        None => json!({ "name": "none" }),
    };
    let created = update.created();
    let deleted = update.deleted();
    let (forced, compare) = match (created || deleted, update.fast_forward) {
        (true, _) => (false, Some(compare_url(repo, update))),
        (false, Some(ff)) => (!ff, Some(compare_url(repo, update))),
        (false, None) => (true, None),
    };
    let mut payload = json!({
        "ref": update.ref_name,
        "before": update.before.as_str(),
        "after": update.after.as_str(),
        "repository": repo.to_json(),
        "pusher": pusher,
        "created": created,
        "deleted": deleted,
        "forced": forced,
        "base_ref": null,
        "compare": compare,
        "commits": [],
        "head_commit": null,
    });
    if let Some(s) = sender(&update.pusher) {
        payload["sender"] = s;
    }
    payload
}

/// `PushPayload#compare_url` (`push_payload.rb:353`), without the commit list:
/// a creation links to `compare/<branch>` (legacy's zero-commit branch).
fn compare_url(repo: &RepoInfo, update: &RefUpdate) -> String {
    let base = repo.html_url();
    if update.created() {
        format!("{base}/compare/{}", update.branch_name())
    } else {
        let b = &update.before.as_str()[..12.min(update.before.as_str().len())];
        let a = &update.after.as_str()[..12.min(update.after.as_str().len())];
        format!("{base}/compare/{b}...{a}")
    }
}

/// The `create` payload (`create_payload.rb:5`), plus default keys.
pub fn create_payload(repo: &RepoInfo, update: &RefUpdate) -> Value {
    let mut p = json!({
        "ref": update.branch_or_tag_name(),
        "ref_type": update.ref_type(),
        "master_branch": repo.default_branch,
        "description": repo.description,
        "pusher_type": update.pusher_type(),
        "repository": repo.to_json(),
    });
    if let Some(s) = sender(&update.pusher) {
        p["sender"] = s;
    }
    p
}

/// The `delete` payload (`delete_payload.rb:5`), plus default keys.
pub fn delete_payload(repo: &RepoInfo, update: &RefUpdate) -> Value {
    let mut p = json!({
        "ref": update.branch_or_tag_name(),
        "ref_type": update.ref_type(),
        "pusher_type": update.pusher_type(),
        "repository": repo.to_json(),
    });
    if let Some(s) = sender(&update.pusher) {
        p["sender"] = s;
    }
    p
}

/// One event ready to fan out to hooks.
#[derive(Clone, Debug, PartialEq)]
pub struct Envelope {
    pub event: String,
    pub action: Option<String>,
    /// `Hook::Event#guid` (`event.rb:336`). Shared by every hook of one event.
    pub guid: String,
    pub payload: Value,
}

/// `User-Agent` sent with deliveries (`push.yaml`: `GitVault-Hookshot/123abc`).
pub const USER_AGENT_PREFIX: &str = "GitVault-Hookshot/";

/// A serialized, signed request body and headers for one hook.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// `application/x-www-form-urlencoded` byte encoding.
fn form_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3 / 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Builds the body and headers for one hook. Form hooks get
/// `payload=<url-encoded JSON>`; JSON hooks get the JSON. The signature covers
/// the exact body bytes.
pub fn build_request(hook: &Hook, envelope: &Envelope, agent_version: &str) -> SignedRequest {
    let json = serde_json::to_string(&envelope.payload).unwrap_or_else(|_| "{}".into());
    let (content_type, body) = match hook.content_type() {
        ContentType::Json => ("application/json", json.into_bytes()),
        ContentType::Form => ("application/x-www-form-urlencoded", format!("payload={}", form_encode(&json)).into_bytes()),
    };
    let mut headers: Vec<(String, String)> = vec![
        ("Accept".into(), "*/*".into()),
        ("User-Agent".into(), format!("{USER_AGENT_PREFIX}{agent_version}")),
        ("X-GitVault-Event".into(), envelope.event.clone()),
        ("X-GitVault-Delivery".into(), envelope.guid.clone()),
        ("X-GitVault-Hook-ID".into(), hook.id.map(|i| i.to_string()).unwrap_or_default()),
        ("X-GitVault-Hook-Installation-Target-ID".into(), hook.target.id.to_string()),
        ("X-GitVault-Hook-Installation-Target-Type".into(), hook.target.kind.parent_prefix().into()),
        ("Content-Type".into(), content_type.into()),
    ];
    headers.extend(signature::signature_headers(hook.secret(), &body));
    SignedRequest { url: hook.url().unwrap_or_default().trim().to_string(), headers, body }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::TargetKind;
    use crate::hook::HookTarget;

    fn repo() -> RepoInfo {
        RepoInfo {
            id: 42,
            name: "app".into(),
            owner_login: "acme".into(),
            private: true,
            default_branch: "main".into(),
            description: None,
            base_url: "https://gv.test".into(),
        }
    }
    fn oid(c: char) -> Oid {
        Oid::new(&c.to_string().repeat(40)).unwrap()
    }
    fn update(before: Oid, after: Oid, ff: Option<bool>) -> RefUpdate {
        RefUpdate {
            ref_name: "refs/heads/feature/x".into(),
            before,
            after,
            pusher: Some(Pusher { login: "octo".into(), email: Some("o@e.com".into()) }),
            fast_forward: ff,
        }
    }

    #[test]
    fn push_fast_forward() {
        let p = push_payload(&repo(), &update(oid('a'), oid('b'), Some(true)));
        assert_eq!(p["ref"], "refs/heads/feature/x");
        assert_eq!(p["created"], false);
        assert_eq!(p["deleted"], false);
        assert_eq!(p["forced"], false);
        assert_eq!(p["compare"], "https://gv.test/acme/app/compare/aaaaaaaaaaaa...bbbbbbbbbbbb");
        assert_eq!(p["pusher"], json!({"name": "octo", "email": "o@e.com"}));
        assert_eq!(p["sender"]["login"], "octo");
        assert_eq!(p["commits"], json!([]));
        assert_eq!(p["repository"]["full_name"], "acme/app");
    }

    #[test]
    fn push_created_deleted_forced_unknown() {
        let zero = Oid::new(NULL_OID).unwrap();
        let c = push_payload(&repo(), &update(zero.clone(), oid('b'), None));
        assert_eq!((c["created"].as_bool(), c["forced"].as_bool()), (Some(true), Some(false)));
        assert_eq!(c["compare"], "https://gv.test/acme/app/compare/feature/x");
        let d = push_payload(&repo(), &update(oid('a'), zero, None));
        assert_eq!(d["deleted"], true);
        let f = push_payload(&repo(), &update(oid('a'), oid('b'), Some(false)));
        assert_eq!(f["forced"], true);
        let u = push_payload(&repo(), &update(oid('a'), oid('b'), None));
        assert_eq!((u["forced"].as_bool(), u["compare"].is_null()), (Some(true), true));
        let mut anon = update(oid('a'), oid('b'), Some(true));
        anon.pusher = None;
        let a = push_payload(&repo(), &anon);
        assert_eq!(a["pusher"], json!({"name": "none"}));
        assert!(a.get("sender").is_none());
    }

    #[test]
    fn create_and_delete() {
        let u = update(oid('a'), oid('b'), None);
        let c = create_payload(&repo(), &u);
        assert_eq!(c["ref"], "feature/x");
        assert_eq!(c["ref_type"], "branch");
        assert_eq!(c["master_branch"], "main");
        assert_eq!(c["pusher_type"], "user");
        let mut t = u.clone();
        t.ref_name = "refs/tags/v1".into();
        t.pusher = None;
        let d = delete_payload(&repo(), &t);
        assert_eq!((d["ref"].as_str(), d["ref_type"].as_str(), d["pusher_type"].as_str()), (Some("v1"), Some("tag"), Some("deploy_key")));
    }

    #[test]
    fn request_headers_and_signatures() {
        let mut hook = Hook::new_web(HookTarget { kind: TargetKind::Repository, id: 42 }, "https://e.com/h", &["push"]);
        hook.id = Some(9);
        hook.set_config("content_type", "json");
        hook.set_config("secret", "s3cret");
        let env = Envelope { event: "push".into(), action: None, guid: "g-1".into(), payload: json!({"a": 1}) };
        let r = build_request(&hook, &env, "abc");
        let h = |n: &str| r.headers.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
        assert_eq!(r.body, br#"{"a":1}"#);
        assert_eq!(h("X-GitVault-Event"), Some("push"));
        assert_eq!(h("X-GitVault-Delivery"), Some("g-1"));
        assert_eq!(h("X-GitVault-Hook-ID"), Some("9"));
        assert_eq!(h("X-GitVault-Hook-Installation-Target-Type"), Some("repository"));
        assert_eq!(h("User-Agent"), Some("GitVault-Hookshot/abc"));
        assert_eq!(h("X-Hub-Signature-256").map(String::from), Some(signature::sha256_signature(b"s3cret", &r.body)));
        assert_eq!(h("X-Hub-Signature").map(String::from), Some(signature::sha1_signature(b"s3cret", &r.body)));

        hook.set_config("content_type", "form");
        let r = build_request(&hook, &env, "abc");
        assert_eq!(r.body, b"payload=%7B%22a%22%3A1%7D");
        hook.set_config("secret", "");
        let r = build_request(&hook, &env, "abc");
        assert!(!r.headers.iter().any(|(k, _)| k.starts_with("X-Hub-Signature")));
    }
}
