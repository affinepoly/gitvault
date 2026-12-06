//! Response bodies.

use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use serde_json::Value;

use gitvault_api::encode::legacy_encode;
use gitvault_api::releases::Release;
use gitvault_api::response::json_response;
use gitvault_api::shared::node_id::repo_scoped_node_id;
use gitvault_api::shared::time::{civil_from_days, xmlschema};
use gitvault_api::shared::web_base_from_api;
use gitvault_api::ApiConfig;
use gitvault_core::ports::RepoInfo;
use gitvault_release_assets::{rules, ModelError, ReleaseAsset};

pub const RESOURCE: &str = "ReleaseAsset";

/// `release_asset_hash` (`repositories_dependency.rb:1188-1214`), in the
/// legacy field order.
#[derive(Serialize)]
pub struct AssetBody {
    pub url: String,
    pub id: u64,
    pub node_id: String,
    pub name: String,
    pub label: Option<String>,
    pub uploader: Value,
    pub content_type: String,
    pub state: &'static str,
    pub size: u64,
    pub digest: Option<String>,
    pub download_count: u64,
    pub created_at: String,
    pub updated_at: String,
    pub browser_download_url: String,
}

/// Node id template `[0, repo_id, release_asset_id]`, prefix `RA`
/// (`app/platform/objects/release_asset.rb:10`).
pub fn asset_node_id(a: &ReleaseAsset) -> String {
    repo_scoped_node_id("RA", a.repo, a.id)
}

pub fn asset_body(cfg: &ApiConfig, repo: &RepoInfo, release: &Release, a: &ReleaseAsset, uploader: Value) -> AssetBody {
    let nwo = format!("{}/{}", repo.owner_login, repo.name);
    let repo_permalink = format!("{}/{}", web_base_from_api(&cfg.api_base), nwo);
    AssetBody {
        url: format!("{}/repos/{}/releases/assets/{}", cfg.api_base, legacy_encode(&nwo), a.id),
        id: a.id,
        node_id: asset_node_id(a),
        name: a.name.clone(),
        label: a.label.clone(),
        uploader,
        content_type: rules::downloadable_content_type(a),
        state: a.state.as_str(),
        size: a.size,
        digest: a.digest.clone(),
        download_count: a.downloads,
        created_at: xmlschema(a.created_at.max(0)),
        updated_at: xmlschema(a.updated_at.max(0)),
        // `delegate :tag_name, to: :release`: the stored tag, so a draft's
        // `untagged-` name.
        browser_download_url: rules::permalink(&repo_permalink, &release.tag_name, &a.name),
    }
}

/// One entry of `Api::Serializer.validation_errors` (`app/api/serializer.rb:250`):
/// `ERROR_MAP` messages become codes, `base` errors keep their message,
/// other fields get `"<field> <message>"`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FieldError {
    pub resource: &'static str,
    pub code: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl FieldError {
    pub fn from_model(e: &ModelError) -> Self {
        let code = match e.message.as_str() {
            "has already been taken" => Some("already_exists"),
            "is invalid" => Some("invalid"),
            "can't be blank" => Some("missing_field"),
            _ => None,
        };
        match code {
            Some(code) => Self { resource: RESOURCE, code, field: Some(e.field), message: None },
            None if e.field == "base" => {
                Self { resource: RESOURCE, code: "custom", field: None, message: Some(e.message.clone()) }
            }
            None => Self {
                resource: RESOURCE,
                code: "custom",
                field: Some(e.field),
                message: Some(format!("{} {}", e.field, e.message)),
            },
        }
    }
}

#[derive(Serialize)]
struct ErrorsBody<'a> {
    message: &'a str,
    errors: &'a [FieldError],
    documentation_url: String,
    status: &'a str,
}

/// `deliver_error 422, errors: asset.errors` (`app/api/app/error_dependency.rb:62`):
/// message, errors, documentation_url, status.
pub fn validation_failed(cfg: &ApiConfig, errors: &[ModelError], doc: &str) -> Response {
    let errors: Vec<FieldError> = errors.iter().map(FieldError::from_model).collect();
    json_response(
        StatusCode::UNPROCESSABLE_ENTITY,
        &ErrorsBody {
            message: "Validation Failed",
            errors: &errors,
            documentation_url: format!("{}{}", cfg.docs_base, doc),
            status: "422",
        },
    )
}

/// RFC 7231 date for `Last-Modified` (`calc_last_modified_for_object`).
pub fn http_date(secs: i64) -> String {
    let secs = secs.max(0);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    const WD: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MON: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!(
        "{}, {:02} {} {} {:02}:{:02}:{:02} GMT",
        WD[days.rem_euclid(7) as usize],
        d,
        MON[(m - 1) as usize],
        y,
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(http_date(0), "Thu, 01 Jan 1970 00:00:00 GMT");
        assert_eq!(http_date(784_887_151), "Tue, 15 Nov 1994 08:12:31 GMT");
    }

    #[test]
    fn field_errors() {
        let e = FieldError::from_model(&ModelError::new("name", "has already been taken"));
        assert_eq!((e.code, e.field, e.message), ("already_exists", Some("name"), None));
        let e = FieldError::from_model(&ModelError::new("size", "must be greater than or equal to 1"));
        assert_eq!(e.message.as_deref(), Some("size must be greater than or equal to 1"));
        let e = FieldError::from_model(&ModelError::new("base", "Cannot delete asset from an immutable release"));
        assert_eq!((e.field, e.message.as_deref()), (None, Some("Cannot delete asset from an immutable release")));
    }
}
