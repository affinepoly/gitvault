//! The HTTP endpoints the official self-hosted runner calls, over
//! [`gitvault_actions_engine::Engine`]:
//!
//! - registration (`config.sh`), authenticated with a registration or
//!   removal token in `Authorization: RemoteAuth <token>`:
//!   `POST /api/v3/actions/runner-registration`,
//!   `GET /api/v3/{repos/<o>/<r>|orgs/<org>}/actions/runner-groups`,
//!   `GET .../actions/runners?name=`, `POST /api/v3/actions/runners/register`,
//!   `DELETE .../actions/runners/<id>`;
//! - OAuth: `POST /_services/actions/oauth2/token` (a client assertion
//!   signed with the runner's key);
//! - broker (runner access token): `POST|DELETE /_services/actions/broker/session`,
//!   `GET /_services/actions/broker/message` (long poll),
//!   `POST /_services/actions/broker/acknowledge`;
//! - run service (runner access token): `POST /_services/actions/run/{acquirejob,renewjob,completejob}`;
//! - results service (job runtime token):
//!   `POST /_services/actions/results/twirp/<service>/<method>`;
//! - log blobs (signed URLs): `PUT /_services/actions/blobs/<path>`;
//! - OIDC: `GET /_services/actions/oidc/token` (job runtime token),
//!   `GET /_services/token/.well-known/{openid-configuration,jwks}`.
//!
//! Every answer is built from the engine's configuration; the server never
//! fetches a URL a request or workflow names.

mod dispatch;
mod form;
mod handlers;

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use gitvault_actions::runners::RunnerOwner;
use gitvault_actions_engine::ports::{EngineHost, LogStore};
use gitvault_actions_engine::store::EngineStore;
use gitvault_actions_engine::Engine;

pub use dispatch::ServicePath;
pub use handlers::Service;

/// What the endpoints need from the application.
pub trait ActionsService: Send + Sync + 'static {
    /// The engine's store.
    type Store: EngineStore + 'static;
    /// The engine's log store.
    type Logs: LogStore + 'static;
    /// The application side of the engine.
    type Host: EngineHost + 'static;

    /// The engine.
    ///
    /// # Returns
    /// The engine.
    fn engine(&self) -> &Engine<Self::Store, Self::Logs>;

    /// The application side of the engine.
    ///
    /// # Returns
    /// The host.
    fn host(&self) -> &Self::Host;

    /// The runner owner a registration URL path names.
    ///
    /// # Parameters:
    /// - `owner`: the owner login.
    /// - `repo`: the repository name, or `None` for an organization.
    ///
    /// # Returns
    /// The owner, or `None` when it does not exist.
    fn resolve_owner(&self, owner: String, repo: Option<String>) -> impl Future<Output = Option<RunnerOwner>> + Send + '_;
}

/// The engine's periodic sweep, as a background task.
pub struct Sweeper;

impl Sweeper {
    /// Spawns the sweep loop on the current runtime.
    ///
    /// # Parameters:
    /// - `state`: the application.
    /// - `every`: the interval.
    ///
    /// # Returns
    /// The task handle.
    pub fn spawn<T: ActionsService>(state: Arc<T>, every: Duration) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(every);
            loop {
                tick.tick().await;
                let _ = state.engine().sweep(state.host()).await;
            }
        })
    }
}
