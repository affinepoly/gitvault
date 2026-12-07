//! Upload and SARIF limits.
//!
//! The sizes are legacy's (`GitVault::Turboscan::UPLOAD_MAX_SIZE` and
//! `SARIF_MAX_SIZE`, lib/github/turboscan.rb:24-25); the per-object maxima
//! are the published upload limits
//! (app/api/description/operations/code-scanning/upload-sarif.yaml:19-28).
//! Array maxima are enforced while parsing (see [`crate::sarif::Capped`]), so
//! an oversized array is refused before the rest of the document is read;
//! the "kept" values trim what an accepted analysis stores.

/// Size limits and the per-object trimming of an accepted analysis.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SarifLimits {
    /// The largest base64-decoded gzip upload (`UPLOAD_MAX_SIZE`, 10 MB).
    pub max_gzip_bytes: u64,
    /// The largest decompressed SARIF document (`SARIF_MAX_SIZE`, 400 MB).
    /// Decompression stops as soon as this is exceeded.
    pub max_sarif_bytes: u64,
    /// Results kept per run, the most severe first.
    pub kept_results_per_run: usize,
    /// Locations kept per result.
    pub kept_locations_per_result: usize,
    /// Thread flow locations kept per result.
    pub kept_thread_flow_locations: usize,
    /// Tags kept per rule.
    pub kept_tags_per_rule: usize,
}

impl SarifLimits {
    /// Runs per file.
    pub const MAX_RUNS: usize = 20;
    /// Results per run.
    pub const MAX_RESULTS_PER_RUN: usize = 25_000;
    /// Rules per tool component.
    pub const MAX_RULES_PER_RUN: usize = 25_000;
    /// Tool extensions per run.
    pub const MAX_EXTENSIONS_PER_RUN: usize = 100;
    /// Thread flow locations per result.
    pub const MAX_THREAD_FLOW_LOCATIONS: usize = 10_000;
    /// Locations per result.
    pub const MAX_LOCATIONS_PER_RESULT: usize = 1_000;
    /// Tags per rule.
    pub const MAX_TAGS_PER_RULE: usize = 20;
    /// Code flows, thread flows, artifacts, invocations, notifications and
    /// message arguments: not limited by legacy, capped here so no array is
    /// unbounded.
    pub const MAX_OTHER_ITEMS: usize = 100_000;
}

impl Default for SarifLimits {
    /// The legacy limits.
    fn default() -> Self {
        Self {
            max_gzip_bytes: 10 * 1024 * 1024,
            max_sarif_bytes: 400 * 1024 * 1024,
            kept_results_per_run: 5_000,
            kept_locations_per_result: 100,
            kept_thread_flow_locations: 1_000,
            kept_tags_per_rule: 10,
        }
    }
}

/// `ActiveSupport::NumberHelper.number_to_human_size` for the limit
/// messages: binary units, three significant digits, no trailing zeros.
pub struct HumanSize;

impl HumanSize {
    /// Formats a byte count.
    ///
    /// # Parameters:
    /// - `bytes`: the size.
    ///
    /// # Returns
    /// For example `"400 MB"`, `"10 MB"`, `"1.5 KB"` or `"12 Bytes"`.
    pub fn format(bytes: u64) -> String {
        const UNITS: [&str; 5] = ["Bytes", "KB", "MB", "GB", "TB"];
        if bytes < 1024 {
            return format!("{bytes} {}", if bytes == 1 { "Byte" } else { "Bytes" });
        }
        let mut value = bytes as f64;
        let mut unit = 0;
        while value >= 1024.0 && unit < UNITS.len() - 1 {
            value /= 1024.0;
            unit += 1;
        }
        let digits = if value >= 100.0 {
            0
        } else if value >= 10.0 {
            1
        } else {
            2
        };
        let mut s = format!("{value:.digits$}");
        if s.contains('.') {
            s = s.trim_end_matches('0').trim_end_matches('.').to_owned();
        }
        format!("{s} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_sizes_match_the_legacy_messages() {
        assert_eq!(HumanSize::format(400 * 1024 * 1024), "400 MB");
        assert_eq!(HumanSize::format(10 * 1024 * 1024), "10 MB");
        assert_eq!(HumanSize::format(1536), "1.5 KB");
        assert_eq!(HumanSize::format(12), "12 Bytes");
    }
}
