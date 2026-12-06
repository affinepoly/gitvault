//! An axum request body as a [`ByteSource`].

use std::io;

use axum::body::Body;
use bytes::Bytes;
use http_body_util::BodyExt;

use gitvault_blobs::ByteSource;

/// Streams a request body chunk by chunk; trailers are ignored.
pub struct BodySource(pub Body);

impl ByteSource for BodySource {
    async fn next_chunk(&mut self) -> Result<Option<Bytes>, io::Error> {
        loop {
            match self.0.frame().await {
                None => return Ok(None),
                Some(Err(e)) => return Err(io::Error::other(e)),
                Some(Ok(frame)) => {
                    if let Ok(data) = frame.into_data() {
                        if !data.is_empty() {
                            return Ok(Some(data));
                        }
                    }
                }
            }
        }
    }
}
