//! The user a request acts as, for the store wrappers that record what a
//! write did (issue events, cross references: `mount::collab::recorder`).
//!
//! The domain stores receive rows, not callers; legacy reads the actor from
//! the request context (`GitVault.context[:actor_id]`, `User.current`) in
//! the model callbacks that write `issue_events`. [`RequestActor::scope`] is a middleware
//! that runs each request inside a task-local holding the authenticated
//! user, and [`RequestActor::current`] reads it. Outside a request (tests calling stores
//! directly, the development seed's direct store writes) there is no actor.

use axum::extract::Request;
use axum::middleware::Next;
use axum::response::Response;

use gitvault_api::auth::AuthOutcome;

tokio::task_local! {
    static ACTOR: Option<u64>;
}

/// The user the request being served acts as (see the module docs).
pub struct RequestActor;

impl RequestActor {
    /// The authenticated user of the request being served.
    ///
    /// # Returns
    /// The user id, or `None` outside a request or for an anonymous one.
    pub fn current() -> Option<u64> {
        ACTOR.try_with(|a| *a).ok().flatten()
    }

    /// Middleware: serves the request with [`RequestActor::current`] set to
    /// its user.
    ///
    /// # Parameters:
    /// - `req`: the request, after authentication.
    /// - `next`: the rest of the stack.
    ///
    /// # Returns
    /// The response of `next`.
    pub async fn scope(req: Request, next: Next) -> Response {
        let actor = req.extensions().get::<AuthOutcome>().and_then(|o| o.principal.actor_id());
        ACTOR.scope(actor, next.run(req)).await
    }
}
