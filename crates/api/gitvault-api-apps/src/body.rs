//! Response bodies, in legacy key order
//! (app/api/serializer/integrations_dependency.rb,
//! integration_installations_dependency.rb).

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde_json::Value;

use gitvault_api::response::ApiError;
use gitvault_api::shared::node_id::msgpack_uint;
use gitvault_api::shared::time::xmlschema;
use gitvault_apps::installation::Suspender;
use gitvault_apps::ports::AppStore;
use gitvault_apps::{AccountKind, Installation, Integration, Permissions};
use gitvault_core::StorageError;

use crate::json::{raw, Obj, J};
use crate::{AppsBackend, AppsDirectory};

pub fn store_err(e: StorageError) -> ApiError {
    ApiError::from_service(&gitvault_core::ServiceError::from(e))
}

/// App node id, `as: "A"` with templates `[:ua, user_id, app_id]` (0),
/// `[:oa, org_id, app_id]` (1), `[:ea, enterprise_id, app_id]` (3)
/// (app/platform/objects/app.rb:11-50). The `[template, owner, app]`
/// msgpack array, as in `gitvault_api::shared::node_id`.
pub fn app_node_id(app: &Integration) -> String {
    let template = match app.owner.kind {
        AccountKind::User => 0,
        AccountKind::Organization => 1,
        AccountKind::Business => 3,
    };
    let mut buf = vec![0x93];
    msgpack_uint(&mut buf, template);
    msgpack_uint(&mut buf, app.owner.id);
    msgpack_uint(&mut buf, app.id.0);
    format!("A_{}", URL_SAFE_NO_PAD.encode(buf))
}

/// Resource to level, sorted by resource (the `Permissions` map order;
/// `serde_json::Map` sorts the same way).
pub fn permissions_json(p: &Permissions) -> J {
    J::V(Value::Object(p.iter().map(|(k, v)| (k.clone(), Value::from(v.as_str()))).collect()))
}

/// `integration_hash` (integrations_dependency.rb:143-180). With
/// `installations_count` only when authenticated as the app itself.
pub async fn integration_hash<B: AppsBackend>(
    b: &B,
    app: &Integration,
    installations_count: bool,
) -> Result<J, ApiError> {
    let dir = b.directory();
    let details = dir.app_details(app.id).map_err(store_err)?.unwrap_or_default();
    let version = b
        .service()
        .apps
        .get_version(app.id, app.latest_version)
        .await
        .map_err(store_err)?;
    let mut h = Obj::new();
    h.set("id", app.id.0)
        .set("client_id", app.client_id.as_str())
        .set("slug", app.slug.as_str())
        .set("node_id", app_node_id(app))
        .set("owner", raw(dir.owner_json(app.owner).map_err(store_err)?))
        .set("name", app.name.as_str())
        .set("description", details.description)
        .set("external_url", details.external_url)
        .set("html_url", format!("{}/apps/{}", b.config().web_base, app.slug))
        .set("created_at", xmlschema(details.created_at))
        .set("updated_at", xmlschema(details.updated_at));
    match &version {
        Some(v) => {
            h.set("permissions", permissions_json(&v.permissions));
            h.set("events", v.events.clone());
        }
        None => {
            h.set("permissions", Obj::new());
            h.set("events", Vec::<String>::new());
        }
    }
    if installations_count {
        let n = dir.installations_of(app.id).map_err(store_err)?.len();
        h.set("installations_count", n);
    }
    Ok(J::O(h))
}

/// `installation_hash` (integrations_dependency.rb:204-235). `app` is the
/// installation's integration.
pub fn installation_hash<B: AppsBackend>(b: &B, app: &Integration, i: &Installation) -> Result<J, ApiError> {
    let dir = b.directory();
    let cfg = b.config();
    let (created, updated) = dir.installation_times(i.id).map_err(store_err)?;
    let login = dir.account_login(i.target).map_err(store_err)?.unwrap_or_default();
    let html_url = match i.target.kind {
        AccountKind::Business => format!("{}/enterprises/{login}/settings/installations/{}", cfg.web_base, i.id.0),
        AccountKind::Organization => {
            format!("{}/organizations/{login}/settings/installations/{}", cfg.web_base, i.id.0)
        }
        AccountKind::User => format!("{}/settings/installations/{}", cfg.web_base, i.id.0),
    };
    let target_type = match i.target.kind {
        AccountKind::Business => "Enterprise",
        AccountKind::Organization => "Organization",
        AccountKind::User => "User",
    };
    let suspended_by = match i.suspended_by() {
        None => None,
        Some(Suspender::Integrator) => dir.bot_json(app.id).map_err(store_err)?,
        Some(Suspender::User(u)) => dir.account_json(gitvault_apps::Account::user(u)).map_err(store_err)?,
    };
    let mut h = Obj::new();
    h.set("id", i.id.0)
        .set("client_id", app.client_id.as_str())
        .set("account", raw(dir.account_json(i.target).map_err(store_err)?))
        .set("repository_selection", i.repository_selection.as_str())
        .set("access_tokens_url", format!("{}/app/installations/{}/access_tokens", cfg.api.api_base, i.id.0))
        .set("repositories_url", format!("{}/installation/repositories", cfg.api.api_base))
        .set("html_url", html_url)
        .set("app_id", app.id.0)
        .set("app_slug", app.slug.as_str())
        .set("target_id", i.target.id)
        .set("target_type", target_type)
        .set("permissions", permissions_json(&i.permissions))
        .set("events", i.events.clone())
        .set("created_at", xmlschema(created))
        .set("updated_at", xmlschema(updated))
        // Single files are not modelled (gitvault-apps lib.rs "Not ported").
        .set("single_file_name", Value::Null)
        .set("has_multiple_single_files", false)
        .set("single_file_paths", Vec::<String>::new())
        .set("suspended_by", raw(suspended_by))
        .set("suspended_at", i.suspended_at().map(xmlschema));
    Ok(J::O(h))
}
