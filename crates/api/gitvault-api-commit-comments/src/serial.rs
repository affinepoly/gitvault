//! Response bodies: `commit_comment_hash`
//! (`app/api/serializer/repositories_dependency.rb:748-773`), `reaction_hash`
//! (`app/api/serializer/reactions_dependency.rb:47-58`), node ids and errors.

use axum::http::StatusCode;
use axum::response::Response;
use serde_json::value::RawValue;

use gitvault_api::encode::legacy_encode;
use gitvault_api::response::{default_message, ApiError};
use gitvault_api::shared::node_id::{msgpack_uint, repo_scoped_node_id};
use gitvault_api::shared::time::{civil_from_days, xmlschema};
use gitvault_api::ApiConfig;
use gitvault_commit_comments::model::CommitComment;
use gitvault_commit_comments::reaction::{CommitCommentReaction, ReactionCounts};
use gitvault_commit_comments::FieldError;
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RepoInfo;

use crate::json::{json, raw, Obj};

// ------------------------------------------------------------------ errors

/// `deliver_error_data` (`app/api/app/error_dependency.rb:62-112`): message,
/// errors (when given), documentation_url, status.
#[derive(Debug)]
pub struct Fail {
    pub status: u16,
    pub message: String,
    pub errors: Option<Vec<Box<RawValue>>>,
    /// A full documentation URL replacing the default `<docs>/rest`.
    pub documentation_url: Option<String>,
}

impl Fail {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Self { status, message: message.into(), errors: None, documentation_url: None }
    }
    pub fn status(status: u16) -> Self {
        Self::new(status, default_message(status))
    }
    pub fn not_found() -> Self {
        Self::status(404)
    }
    pub fn server() -> Self {
        Self::status(500)
    }
    /// `deliver_schema_validation_error!` (`error_dependency.rb:176-182`).
    pub fn invalid(detail: impl AsRef<str>) -> Self {
        Self::new(422, format!("Invalid request.\n\n{}", detail.as_ref()))
    }
    /// `deliver_error 422, errors: comment.errors` (C:91,118,159).
    pub fn validation(errors: &[FieldError]) -> Self {
        Self { errors: Some(validation_errors(errors)), ..Self::status(422) }
    }

    pub fn render(&self, cfg: &ApiConfig) -> Response {
        let doc = self.documentation_url.clone().unwrap_or_else(|| format!("{}/rest", cfg.docs_base));
        let mut body = Obj::new().set("message", &self.message);
        if let Some(e) = &self.errors {
            body = body.set("errors", e);
        }
        body = body.set("documentation_url", &doc).set("status", &self.status.to_string());
        json(StatusCode::from_u16(self.status).expect("valid status"), &body)
    }
}

impl From<ApiError> for Fail {
    fn from(e: ApiError) -> Self {
        Self::new(e.status.as_u16(), e.message)
    }
}

/// `Api::Serializer#validation_errors` (`app/api/serializer.rb:250-286`)
/// with `ERROR_MAP` (`error_dependency.rb:11-16`), resource `CommitComment`.
pub fn validation_errors(errs: &[FieldError]) -> Vec<Box<RawValue>> {
    errs.iter()
        .map(|e| {
            let o = Obj::new().set("resource", "CommitComment");
            let code = match e.message.as_str() {
                "has already been taken" => Some("already_exists"),
                "is invalid" => Some("invalid"),
                "can't be blank" => Some("missing_field"),
                _ => None,
            };
            let o = match code {
                Some(c) => o.set("code", c).set("field", e.attribute),
                None if e.attribute == "base" => o.set("code", "custom").set("message", &e.message),
                None => o
                    .set("code", "custom")
                    .set("field", e.attribute)
                    .set("message", &format!("{} {}", e.attribute, e.message)),
            };
            raw(&o)
        })
        .collect()
}

// ---------------------------------------------------------------- node ids

/// `CC`, template `[:rcc, :repo_id, :commit_comment_id]`
/// (`config/global_id_metadata.yaml:156-159`).
pub fn comment_node_id(repo: RepoId, id: u64) -> String {
    repo_scoped_node_id("CC", repo, id)
}

/// `REA`, template 0 `[:rccr, :repo_id, :commit_comment_id, :reaction_id]`
/// (`config/global_id_metadata.yaml:1391-1395`).
pub fn reaction_node_id(repo: RepoId, comment: u64, reaction: u64) -> String {
    use base64::Engine as _;
    let mut buf = vec![0x94, 0x00];
    msgpack_uint(&mut buf, repo.get());
    msgpack_uint(&mut buf, comment);
    msgpack_uint(&mut buf, reaction);
    format!("REA_{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(buf))
}

// ------------------------------------------------------------------ hashes

/// `<api>/repos/<owner>/<name>`.
pub fn api_repo(cfg: &ApiConfig, repo: &RepoInfo) -> String {
    format!("{}/repos/{}", cfg.api_base, legacy_encode(&format!("{}/{}", repo.owner_login, repo.name)))
}

/// What `commit_comment_hash` needs besides the comment.
pub struct CommentParts {
    pub user: Box<RawValue>,
    pub author_association: &'static str,
    pub counts: ReactionCounts,
}

/// `commit_comment_hash` (`repositories_dependency.rb:748-773`), with the
/// default media type's `body` (`mime_body_hash`, `app/api/serializer.rb:439-465`).
pub fn commit_comment_hash(cfg: &ApiConfig, web: &str, repo: &RepoInfo, c: &CommitComment, p: CommentParts) -> Obj {
    let url = format!("{}/comments/{}", api_repo(cfg, repo), c.id.0);
    // `full_permalink` (cc.rb:254-256): `<repo permalink>/commit/<oid>#<fragment>`.
    let html_url = format!("{web}/{}/{}/commit/{}#{}", repo.owner_login, repo.name, c.commit_id, c.url_fragment());
    let reactions = p.counts.rollup(format!("{url}/reactions")).to_json();
    Obj::new()
        .set("url", &url)
        .set("html_url", &html_url)
        .set("id", &c.id.0)
        .set("node_id", &comment_node_id(repo.id, c.id.0))
        .set_raw("user", p.user)
        .set("position", &c.position)
        .set("line", &c.line)
        .set("path", &c.path)
        .set("commit_id", &c.commit_id)
        .set("created_at", &xmlschema(c.created_at))
        .set("updated_at", &xmlschema(c.updated_at))
        .set("body", &c.body)
        .set("author_association", p.author_association)
        .set_raw("reactions", RawValue::from_string(reactions).expect("rollup is JSON"))
}

/// `reaction_hash` (`reactions_dependency.rb:47-58`).
pub fn reaction_hash(repo: RepoId, r: &CommitCommentReaction, user: Box<RawValue>) -> Obj {
    Obj::new()
        .set("id", &r.id.0)
        .set("node_id", &reaction_node_id(repo, r.comment.0, r.id.0))
        .set_raw("user", user)
        .set("content", r.emotion.label())
        .set("created_at", &xmlschema(r.created_at))
}

/// `Time#httpdate`, for `Last-Modified`.
pub fn httpdate(secs: i64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{}, {d:02} {} {y:04} {:02}:{:02}:{:02} GMT",
        DAYS[days.rem_euclid(7) as usize],
        MONTHS[(m - 1) as usize],
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_ids() {
        assert_eq!(httpdate(1_700_000_000), "Tue, 14 Nov 2023 22:13:20 GMT");
        assert_eq!(httpdate(0), "Thu, 01 Jan 1970 00:00:00 GMT");
        let r = RepoId::new(1).unwrap();
        assert_eq!(comment_node_id(r, 2), "CC_kwABAg");
        assert_eq!(reaction_node_id(r, 2, 3), "REA_lAABAgM");
    }

    #[test]
    fn error_entries() {
        let errs = [
            FieldError::new("body", "can't be blank"),
            FieldError::new("position", "is not a number"),
            FieldError::new("base", "Repository was archived so is read-only"),
        ];
        let all = validation_errors(&errs);
        let v: Vec<&str> = all.iter().map(|r| r.get()).collect();
        assert_eq!(
            v,
            vec![
                r#"{"resource":"CommitComment","code":"missing_field","field":"body"}"#,
                r#"{"resource":"CommitComment","code":"custom","field":"position","message":"position is not a number"}"#,
                r#"{"resource":"CommitComment","code":"custom","message":"Repository was archived so is read-only"}"#,
            ]
        );
    }
}
