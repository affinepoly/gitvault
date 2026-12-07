//! The code scanning engine: GitVault ingests analysis results that tools
//! produce elsewhere (an Actions job running a scanner, or any client) as
//! SARIF 2.1.0 uploads. It never runs an analysis tool, never fetches URIs
//! found in SARIF and never opens files named by artifact locations.
//!
//! Legacy validates uploads in the monolith (`GitVault::Turboscan.validate_sarif`
//! with the `sarif` gem) and hands them to an external engine (Turboscan)
//! that owns analyses and alerts. Here:
//!
//! - [`upload::SarifUploads`] checks an upload as legacy does (commit, ref,
//!   pull request; base64, gzip and document limits in [`limits`] and
//!   [`payload`]; the bounded parser in [`sarif`]), stores the gzip in the
//!   blob store ([`archive`]), records the upload and queues a job;
//! - [`worker::SarifWorker`] claims jobs under a lease and runs
//!   [`ingest::SarifIngest`]: one [`model::Analysis`] per tool and category,
//!   results matched to alerts by [`fingerprint::Fingerprint`], per-ref
//!   instances recomputed ([`ingest::InstanceSync`]), pull request check runs
//!   completed with annotations ([`ingest::PullReview`]);
//! - [`deletion::AnalysisDeletion`] deletes the latest analysis of a set
//!   (with legacy's `confirm_delete` rule) and undoes its effect.
//!
//! Persistence is behind [`ports::CodeScanningStore`] and
//! [`ports::SarifJobQueue`] (in-memory adapters in [`memory`]). A MySQL
//! adapter needs: `code_scanning_uploads` (repo, sarif_id unique, blob oid,
//! uploader, commit, ref, analysis key, environment, checkout URI, started
//! at, tool name, validate, status, errors, analysis ids, pull request
//! context, check run ids, created at), `code_scanning_analyses` (id, repo,
//! sarif id, ref, tool name/guid/version, category, analysis key,
//! environment, commit, counts, error, warning, created at, run indices)
//! with `code_scanning_analysis_rules` and `code_scanning_analysis_results`
//! (analysis, alert number, message, path, region), `code_scanning_alerts`
//! (repo, number unique, tool, rule id, fingerprint unique per repo, rule
//! metadata, created/updated at, dismissal columns, assignees),
//! `code_scanning_alert_instances` (alert, ref, tool, category, analysis
//! key, environment unique; state, commit, message, location, fixed at,
//! analysis id, seen at), `code_scanning_dismissal_requests`, and
//! `code_scanning_jobs` (leased queue: repo, sarif id, failures, due,
//! lease owner and expiry, finished).

pub mod archive;
pub mod deletion;
pub mod extract;
pub mod fingerprint;
pub mod ingest;
pub mod limits;
pub mod memory;
pub mod model;
pub mod payload;
pub mod ports;
pub mod sarif;
pub mod upload;
pub mod worker;

#[cfg(test)]
mod tests;
