//! Repository and organization webhook endpoints.
//!
//! Ported from `app/api/repository_hooks.rb` and `app/api/organization_hooks.rb`;
//! JSON from `app/api/serializer/hooks_dependency.rb` and
//! `Hook#masked_config` (`packages/webhooks/app/models/hook.rb:292`). The
//! model and its validation are `gitvault_webhooks::hook`.
//!
//! Legacy keeps hooks in MySQL and asks Hookshot for last statuses and
//! deliveries. Here those are the [`HookStore`], [`DeliveryStore`] and
//! [`HookDispatcher`] ports; [`memory`] has in-memory adapters and
//! [`memory::MemWebhooks`], a backend for tests.
//!
//! Paths are the legacy internal ones (`/repositories/{id}/hooks...`,
//! `/organizations/{organization_id}/hooks...`, the parameter named as
//! the accounts crate names it so the routers merge). Mount with
//! `.merge(gitvault_api_webhooks::routes::<B>().with_state(backend))`.

mod body;
mod handlers;
pub mod memory;
pub mod queued;
mod serial;

use std::future::Future;
use std::sync::Arc;

use axum::routing::{get, post};
use axum::Router;

use gitvault_core::error::StorageError;
use gitvault_orgs::OrgStore;
use gitvault_webhooks::hook::{Hook, HookTarget};
use gitvault_webhooks::url_rules::UrlPolicy;

/// A saved hook with the columns the API shows but the domain model does not
/// carry. `hook.id` is always `Some`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredHook {
    pub hook: Hook,
    /// Unix seconds.
    pub created_at: i64,
    pub updated_at: i64,
    /// Last delivery status from the delivery log (`Hook::StatusLoader`,
    /// `hook/status_loader.rb:33`). `None` when there is none.
    pub last_status: Option<u16>,
    pub last_status_message: Option<String>,
}

impl StoredHook {
    pub fn id(&self) -> u64 {
        self.hook.id.unwrap_or(0)
    }
}

/// Hook persistence (legacy `hooks` and `hook_config_attributes`).
pub trait HookStore: Send + Sync {
    /// Every hook on the target, ordered by id.
    fn list(&self, target: HookTarget) -> impl Future<Output = Result<Vec<StoredHook>, StorageError>> + Send + '_;
    fn get(&self, target: HookTarget, id: u64) -> impl Future<Output = Result<Option<StoredHook>, StorageError>> + Send + '_;
    /// Assigns the id and returns the stored hook.
    fn insert(&self, hook: StoredHook) -> impl Future<Output = Result<StoredHook, StorageError>> + Send + '_;
    fn update(&self, hook: StoredHook) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
    /// `true` when a row was removed.
    fn delete(&self, target: HookTarget, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;
}

/// Query for one page of deliveries (`HookDeliveriesClient#deliveries_for_hook`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeliveryQuery {
    pub cursor: Option<String>,
    pub limit: u64,
    /// `success` or `failure`.
    pub status: Option<String>,
    /// The filters behind `hook_deliveries_api_filtering`, as given.
    pub filters: Vec<(String, String)>,
}

/// A recorded delivery, the Hookshot delivery body.
#[derive(Clone, Debug, PartialEq)]
pub struct Delivery {
    pub id: u64,
    pub guid: String,
    pub delivered_at: i64,
    pub redelivery: bool,
    /// Seconds.
    pub duration: f64,
    pub status: String,
    pub status_code: u16,
    pub event: String,
    pub action: Option<String>,
    pub installation_id: Option<u64>,
    pub repository_id: Option<u64>,
    pub throttled_at: Option<i64>,
    /// Redacted URL (`safe_hook_url`).
    pub url: String,
    pub request_headers: Vec<(String, String)>,
    pub request_payload: serde_json::Value,
    pub response_headers: Vec<(String, String)>,
    pub response_payload: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeliveryPage {
    pub deliveries: Vec<Delivery>,
    pub next_cursor: Option<String>,
    pub prev_cursor: Option<String>,
}

/// Errors from the delivery log, mapped as legacy maps Hookshot answers
/// (`repository_hooks.rb:301-308`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeliveryError {
    /// Hookshot's 400 or 422, with its message.
    Rejected { status: u16, message: String },
    /// Anything else: 500 "Something went wrong.".
    Unavailable,
}

pub trait DeliveryStore: Send + Sync {
    fn list<'a>(&'a self, hook_id: u64, q: &'a DeliveryQuery) -> impl Future<Output = Result<DeliveryPage, DeliveryError>> + Send + 'a;
    fn get(&self, hook_id: u64, delivery_id: u64) -> impl Future<Output = Result<Option<Delivery>, DeliveryError>> + Send + '_;
}

/// Sends hook events. Legacy enqueues these and answers before they are
/// sent, so the API ignores the outcome.
pub trait HookDispatcher: Send + Sync {
    /// `Hook#ping` (`hook.rb:409`), also sent when a hook is created
    /// (`Hook#instrument_create`, `hook/instrumented.rb:41`).
    ///
    /// # Parameters:
    /// - `hook`: the hook; the ping goes to it only.
    /// - `payload`: the `ping` payload (`Hook::Payload::PingPayload`).
    fn ping<'a>(&'a self, hook: &'a StoredHook, payload: serde_json::Value) -> impl Future<Output = ()> + Send + 'a;
    /// `Webhooks.domain.send_test_webhook`: the latest push, to this hook only.
    fn test_push<'a>(&'a self, hook: &'a StoredHook) -> impl Future<Output = ()> + Send + 'a;
    /// `HookDeliveriesClient#redeliver`. `delivery` was loaded by `(hook
    /// id, delivery id)`, so it belongs to `hook`; its guid, event and
    /// payload are reused, the hook's current URL and secret apply.
    fn redeliver<'a>(&'a self, hook: &'a StoredHook, delivery: &'a Delivery) -> impl Future<Output = ()> + Send + 'a;
}

/// Deployment settings.
#[derive(Clone, Debug)]
pub struct WebhookSettings {
    pub url_policy: UrlPolicy,
    /// `Hook#hook_limit` (see `gitvault_webhooks::hook::hook_limit`).
    pub hook_limit: usize,
    /// `GitVault.webhook_forwarder_url`, for `cli` hooks.
    pub webhook_forwarder_url: String,
    /// The `hook_deliveries_api_filtering` feature flag.
    pub deliveries_filtering: bool,
}

impl Default for WebhookSettings {
    fn default() -> Self {
        Self {
            url_policy: UrlPolicy::default(),
            hook_limit: gitvault_webhooks::hook::DEFAULT_HOOK_LIMIT,
            webhook_forwarder_url: "wss://webhook-forwarder.gitvault.com".into(),
            deliveries_filtering: false,
        }
    }
}

/// What the webhook handlers need: the API backend (repositories, authz,
/// authentication, config), organizations, and the webhook ports.
pub trait WebhooksBackend: Send + Sync + 'static {
    type Api: gitvault_api::Backend;
    type Orgs: OrgStore + Send + Sync;
    type Hooks: HookStore;
    type Deliveries: DeliveryStore;
    type Dispatcher: HookDispatcher;

    fn api(&self) -> &Self::Api;
    fn orgs(&self) -> &Self::Orgs;
    fn hooks(&self) -> &Self::Hooks;
    fn deliveries(&self) -> &Self::Deliveries;
    fn dispatcher(&self) -> &Self::Dispatcher;
    fn settings(&self) -> &WebhookSettings;
    /// Unix seconds.
    fn now(&self) -> i64;
}

/// The routes. Legacy operation ids in comments.
pub fn routes<B: WebhooksBackend>() -> Router<Arc<B>> {
    use handlers::*;
    Router::new()
        // repos/list-webhooks, repos/create-webhook
        .route("/repositories/{id}/hooks", get(repo_list::<B>).post(repo_create::<B>))
        // repos/get-webhook, repos/update-webhook (POST, PATCH), repos/delete-webhook
        .route(
            "/repositories/{id}/hooks/{hook_id}",
            get(repo_get::<B>).post(repo_update::<B>).patch(repo_update::<B>).delete(repo_delete::<B>),
        )
        // repos/get-webhook-config-for-repo, deprecated PUT,
        // repos/update-webhook-config-for-repo (PATCH, POST)
        .route(
            "/repositories/{id}/hooks/{hook_id}/config",
            get(repo_config_get::<B>)
                .put(repo_config_replace::<B>)
                .patch(repo_config_update::<B>)
                .post(repo_config_update::<B>),
        )
        // deprecated singular test
        .route("/repositories/{id}/hooks/{hook_id}/test", post(repo_test_deprecated::<B>))
        // repos/test-push-webhook
        .route("/repositories/{id}/hooks/{hook_id}/tests", post(repo_test::<B>))
        // repos/ping-webhook
        .route("/repositories/{id}/hooks/{hook_id}/pings", post(repo_ping::<B>))
        // repos/list-webhook-deliveries
        .route("/repositories/{id}/hooks/{hook_id}/deliveries", get(repo_deliveries::<B>))
        // repos/get-webhook-delivery
        .route("/repositories/{id}/hooks/{hook_id}/deliveries/{delivery_id}", get(repo_delivery::<B>))
        // repos/redeliver-webhook-delivery
        .route(
            "/repositories/{id}/hooks/{hook_id}/deliveries/{delivery_id}/attempts",
            post(repo_redeliver::<B>),
        )
        // orgs/list-webhooks, orgs/create-webhook
        .route("/organizations/{organization_id}/hooks", get(org_list::<B>).post(org_create::<B>))
        // orgs/get-webhook, orgs/update-webhook, orgs/delete-webhook
        .route(
            "/organizations/{organization_id}/hooks/{hook_id}",
            get(org_get::<B>).patch(org_update::<B>).delete(org_delete::<B>),
        )
        // orgs/get-webhook-config-for-org, orgs/update-webhook-config-for-org (PATCH, POST)
        .route(
            "/organizations/{organization_id}/hooks/{hook_id}/config",
            get(org_config_get::<B>).patch(org_config_update::<B>).post(org_config_update::<B>),
        )
        // orgs/ping-webhook
        .route("/organizations/{organization_id}/hooks/{hook_id}/pings", post(org_ping::<B>))
        // orgs/list-webhook-deliveries
        .route("/organizations/{organization_id}/hooks/{hook_id}/deliveries", get(org_deliveries::<B>))
        // orgs/get-webhook-delivery
        .route("/organizations/{organization_id}/hooks/{hook_id}/deliveries/{delivery_id}", get(org_delivery::<B>))
        // orgs/redeliver-webhook-delivery
        .route(
            "/organizations/{organization_id}/hooks/{hook_id}/deliveries/{delivery_id}/attempts",
            post(org_redeliver::<B>),
        )
}
