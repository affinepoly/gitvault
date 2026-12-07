//! Writes run to completion even when the client goes away.
//!
//! Hyper drops a request's future when its connection closes, so a handler
//! cancelled between two statements leaves its transaction rolled back
//! (or, across stores, half applied). A browser closes the connection
//! whenever the page navigates, which often happens right after a write.
//! Legacy finishes the request regardless (the worker runs the action to
//! the end), so mutating requests run in their own task here.

use axum::extract::Request;
use axum::http::{Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

/// The middleware. See the module docs.
pub struct RunToCompletion;

impl RunToCompletion {
    /// Runs a mutating request in a spawned task; reads stay inline.
    ///
    /// # Parameters:
    /// - `req`: the request.
    /// - `next`: the rest of the stack.
    ///
    /// # Returns
    /// The handler's response, or 500 when the spawned task panicked.
    pub async fn layer(req: Request, next: Next) -> Response {
        if Self::is_read(req.method()) {
            return next.run(req).await;
        }
        match tokio::spawn(next.run(req)).await {
            Ok(res) => res,
            Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    }

    fn is_read(m: &Method) -> bool {
        matches!(*m, Method::GET | Method::HEAD | Method::OPTIONS)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use axum::body::Body;
    use axum::routing::post;
    use axum::Router;
    use tower::ServiceExt;

    use super::RunToCompletion;

    #[tokio::test]
    async fn a_dropped_write_still_finishes() {
        let done = Arc::new(AtomicBool::new(false));
        let flag = done.clone();
        let app = Router::new()
            .route(
                "/w",
                post(move || {
                    let flag = flag.clone();
                    async move {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        flag.store(true, Ordering::SeqCst);
                    }
                }),
            )
            .layer(axum::middleware::from_fn(RunToCompletion::layer));
        let req = axum::http::Request::post("/w").body(Body::empty()).unwrap();
        // The client gives up after 5 ms: the request future is dropped.
        let _ = tokio::time::timeout(Duration::from_millis(5), app.oneshot(req)).await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert!(done.load(Ordering::SeqCst));
    }
}
