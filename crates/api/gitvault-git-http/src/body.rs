//! Streaming between HTTP bodies and git processes.
//!
//! - [`BodyReader`]: a request body as an `AsyncRead`, so a push's packfile
//!   goes from the socket into `index-pack` one chunk at a time.
//! - [`GitOutput`]: a git process's stdout as a response body stream that
//!   owns the process and the concurrency slot, and ends at a deadline.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use axum::body::{Body, Bytes};
use futures_util::Stream;
use http_body::Body as _;
use tokio::io::{AsyncRead, AsyncReadExt, ReadBuf};
use tokio::sync::OwnedSemaphorePermit;
use tokio::time::Instant;

use gitvault_git::runner::GitChild;

/// A request body read as a byte stream.
pub struct BodyReader {
    body: Body,
    chunk: Bytes,
    done: bool,
}

impl BodyReader {
    /// Reads `body` from the start.
    ///
    /// # Parameters:
    /// - `body`: the request body.
    pub fn new(body: Body) -> Self {
        Self { body, chunk: Bytes::new(), done: false }
    }
}

impl AsyncRead for BodyReader {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        loop {
            if !self.chunk.is_empty() {
                let n = self.chunk.len().min(buf.remaining());
                let part = self.chunk.split_to(n);
                buf.put_slice(&part);
                return Poll::Ready(Ok(()));
            }
            if self.done {
                return Poll::Ready(Ok(()));
            }
            match Pin::new(&mut self.body).poll_frame(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(None) => self.done = true,
                Poll::Ready(Some(Err(e))) => return Poll::Ready(Err(io::Error::other(e))),
                Poll::Ready(Some(Ok(frame))) => {
                    if let Ok(data) = frame.into_data() {
                        self.chunk = data;
                    }
                }
            }
        }
    }
}

/// A git process's stdout as a response body.
///
/// # Note
/// The stream owns the process (dropping the response, for example when
/// the client disconnects, kills git) and the concurrency slot (released
/// when the response ends). Past the deadline the stream fails, which
/// aborts the response instead of sending a truncated pack as complete.
pub struct GitOutput {
    child: GitChild,
    deadline: Instant,
    _slot: Option<OwnedSemaphorePermit>,
}

/// One chunk read from git's stdout.
const CHUNK: usize = 64 * 1024;

impl GitOutput {
    /// Wraps a running git process.
    ///
    /// # Parameters:
    /// - `child`: git, with stdout still attached.
    /// - `deadline`: when the response must be complete.
    /// - `slot`: the concurrency slot this operation holds.
    pub fn new(child: GitChild, deadline: Instant, slot: Option<OwnedSemaphorePermit>) -> Self {
        Self { child, deadline, _slot: slot }
    }

    /// The response body.
    pub fn into_body(self) -> Body {
        Body::from_stream(self.into_stream())
    }

    fn into_stream(self) -> impl Stream<Item = io::Result<Bytes>> + Send {
        futures_util::stream::unfold(Some(self), |state| async move {
            let mut out = state?;
            let deadline = out.deadline;
            let stdout = out.child.stdout.as_mut()?;
            let mut buf = vec![0u8; CHUNK];
            match tokio::time::timeout_at(deadline, stdout.read(&mut buf)).await {
                Err(_) => Some((Err(io::Error::new(io::ErrorKind::TimedOut, "git operation timed out")), None)),
                Ok(Err(e)) => Some((Err(e), None)),
                Ok(Ok(0)) => {
                    // Output complete: a failed git means a broken response.
                    match tokio::time::timeout_at(deadline, out.child.wait()).await {
                        Ok(Ok(exit)) if exit.success() => None,
                        _ => Some((Err(io::Error::other("git upload-pack failed")), None)),
                    }
                }
                Ok(Ok(n)) => {
                    buf.truncate(n);
                    Some((Ok(Bytes::from(buf)), Some(out)))
                }
            }
        })
    }
}
