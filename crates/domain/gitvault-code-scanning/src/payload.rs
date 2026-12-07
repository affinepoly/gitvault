//! The `sarif` request field: base64 of a gzip stream of a SARIF document.
//!
//! Decoding is bounded at every step: the base64 text is measured before it
//! is decoded, the decoded gzip is measured against the upload limit, and
//! decompression stops one byte past the document limit, so a small
//! compressed upload cannot expand without bound in memory.

use std::io::Read;

use base64::Engine as _;
use flate2::read::MultiGzDecoder;

use crate::limits::{HumanSize, SarifLimits};

/// Why an upload was refused before it was stored, with legacy's status and
/// message (`Api::RepositoryCodeScanningUpload#upload_analysis` and
/// `deliver_error_from_response!`, app/api/repository_code_scanning_upload.rb).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rejection {
    /// 400 or 413.
    pub status: u16,
    /// The legacy message.
    pub message: String,
}

impl Rejection {
    /// A refused upload.
    ///
    /// # Parameters:
    /// - `status`: 400 or 413.
    /// - `message`: the legacy message.
    ///
    /// # Returns
    /// The rejection.
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Self { status, message: message.into() }
    }

    /// `GzipTooLargeError` (413).
    ///
    /// # Returns
    /// The rejection.
    pub fn gzip_too_large() -> Self {
        Self::new(413, "Gzipped SARIF file is too large")
    }

    /// `Sarif::LimitError` (413).
    ///
    /// # Parameters:
    /// - `limits`: the limits in force.
    ///
    /// # Returns
    /// The rejection.
    pub fn sarif_too_large(limits: &SarifLimits) -> Self {
        Self::new(
            413,
            format!(
                "Invalid SARIF document: Decompressed document exceeds {}.",
                HumanSize::format(limits.max_sarif_bytes)
            ),
        )
    }

    /// `Sarif::EmptyError` (400).
    ///
    /// # Returns
    /// The rejection.
    pub fn empty() -> Self {
        Self::new(400, "Empty gzip provided. Expected Base64 encoded gzip'd SARIF file.")
    }

    /// `Sarif::ReadError` (400): not base64, or not gzip.
    ///
    /// # Returns
    /// The rejection.
    pub fn unreadable() -> Self {
        Self::new(400, "Could not decode SARIF content. Expected Base64 encoded gzip'd file.")
    }

    /// `Sarif::Error` with a message (400).
    ///
    /// # Parameters:
    /// - `detail`: what is wrong with the document.
    ///
    /// # Returns
    /// The rejection.
    pub fn invalid(detail: impl std::fmt::Display) -> Self {
        Self::new(400, format!("Invalid SARIF document: {detail}"))
    }

    /// `NoSarifToolsError` (400).
    ///
    /// # Returns
    /// The rejection.
    pub fn no_runs() -> Self {
        Self::new(400, "Invalid SARIF document: No valid runs found.")
    }
}

/// The decoding steps of an upload's `sarif` field.
pub struct SarifPayload;

impl SarifPayload {
    /// Base64-decodes the field into gzip bytes.
    ///
    /// # Parameters:
    /// - `field`: the request's `sarif` string.
    /// - `limits`: the limits in force.
    ///
    /// # Note
    /// Whitespace (line-wrapped base64) is ignored, as Ruby's lenient
    /// `Base64.decode64` does; missing padding is accepted.
    ///
    /// # Returns
    /// The gzip bytes.
    ///
    /// # Errors
    /// 413 when the decoded size exceeds the upload limit (measured from the
    /// text length before decoding, then exactly); 400 when the text is not
    /// base64 or decodes to nothing.
    pub fn decode_base64(field: &str, limits: &SarifLimits) -> Result<Vec<u8>, Rejection> {
        let significant = field.bytes().filter(|b| !b.is_ascii_whitespace()).count() as u64;
        // Four base64 characters carry three bytes; padding only shortens it.
        if significant.saturating_mul(3) / 4 > limits.max_gzip_bytes.saturating_add(2) {
            return Err(Rejection::gzip_too_large());
        }
        let compact: Vec<u8> = field.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
        if compact.is_empty() {
            return Err(Rejection::empty());
        }
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(&compact)
            .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(&compact))
            .map_err(|_| Rejection::unreadable())?;
        if decoded.len() as u64 > limits.max_gzip_bytes {
            return Err(Rejection::gzip_too_large());
        }
        Ok(decoded)
    }

    /// Decompresses gzip bytes, stopping past the document limit.
    ///
    /// # Parameters:
    /// - `gzip`: the compressed document (concatenated gzip members are read
    ///   in turn).
    /// - `limits`: the limits in force.
    ///
    /// # Returns
    /// The SARIF document's bytes.
    ///
    /// # Errors
    /// 400 when the gzip is empty or corrupt; 413 when the document is
    /// larger than the limit (decompression stops one byte past it).
    pub fn gunzip(gzip: &[u8], limits: &SarifLimits) -> Result<Vec<u8>, Rejection> {
        if gzip.is_empty() {
            return Err(Rejection::empty());
        }
        let cap = limits.max_sarif_bytes.saturating_add(1);
        let mut reader = MultiGzDecoder::new(gzip).take(cap);
        let mut out = Vec::with_capacity(gzip.len().saturating_mul(4).min(64 * 1024 * 1024));
        reader.read_to_end(&mut out).map_err(|_| Rejection::unreadable())?;
        if out.len() as u64 > limits.max_sarif_bytes {
            return Err(Rejection::sarif_too_large(limits));
        }
        if out.is_empty() {
            return Err(Rejection::empty());
        }
        Ok(out)
    }

    /// Compresses a document (for tests and tools that build uploads).
    ///
    /// # Parameters:
    /// - `document`: the bytes to compress.
    ///
    /// # Returns
    /// The base64 text of the gzip stream, as the `sarif` field expects.
    pub fn encode(document: &[u8]) -> String {
        use std::io::Write;
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        // Writing to a Vec cannot fail.
        let _ = enc.write_all(document);
        let gz = enc.finish().unwrap_or_default();
        base64::engine::general_purpose::STANDARD.encode(gz)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small() -> SarifLimits {
        SarifLimits { max_gzip_bytes: 1024, max_sarif_bytes: 4096, ..SarifLimits::default() }
    }

    #[test]
    fn round_trip() {
        let field = SarifPayload::encode(b"{\"version\":\"2.1.0\"}");
        let gz = SarifPayload::decode_base64(&field, &small()).unwrap();
        assert_eq!(SarifPayload::gunzip(&gz, &small()).unwrap(), b"{\"version\":\"2.1.0\"}");
    }

    #[test]
    fn wrapped_base64_is_accepted() {
        let field = SarifPayload::encode(b"{}");
        let wrapped: String = field.chars().enumerate().flat_map(|(i, c)| if i % 4 == 3 { vec![c, '\n'] } else { vec![c] }).collect();
        assert!(SarifPayload::decode_base64(&wrapped, &small()).is_ok());
    }

    #[test]
    fn oversized_base64_is_refused_before_decoding() {
        let field = "A".repeat(4096);
        assert_eq!(SarifPayload::decode_base64(&field, &small()).unwrap_err(), Rejection::gzip_too_large());
    }

    #[test]
    fn not_base64_or_not_gzip_is_unreadable() {
        assert_eq!(SarifPayload::decode_base64("***", &small()).unwrap_err(), Rejection::unreadable());
        assert_eq!(SarifPayload::gunzip(b"plain text", &small()).unwrap_err(), Rejection::unreadable());
    }

    #[test]
    fn empty_inputs_are_empty() {
        assert_eq!(SarifPayload::decode_base64("", &small()).unwrap_err(), Rejection::empty());
        let empty_doc = SarifPayload::decode_base64(&SarifPayload::encode(b""), &small()).unwrap();
        assert_eq!(SarifPayload::gunzip(&empty_doc, &small()).unwrap_err(), Rejection::empty());
    }

    #[test]
    fn decompression_bombs_stop_at_the_limit() {
        // 64 MiB of zeros compress to about 64 KiB; the limit is 4 KiB.
        let zeros = vec![0u8; 64 * 1024 * 1024];
        let field = SarifPayload::encode(&zeros);
        let limits = SarifLimits { max_gzip_bytes: 1024 * 1024, max_sarif_bytes: 4096, ..SarifLimits::default() };
        let gz = SarifPayload::decode_base64(&field, &limits).unwrap();
        let err = SarifPayload::gunzip(&gz, &limits).unwrap_err();
        assert_eq!(err.status, 413);
        assert_eq!(err.message, "Invalid SARIF document: Decompressed document exceeds 4 KB.");
    }
}
