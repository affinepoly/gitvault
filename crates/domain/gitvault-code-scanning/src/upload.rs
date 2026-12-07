//! Accepting a SARIF upload (`POST /repositories/{id}/code-scanning/sarifs`,
//! `Api::RepositoryCodeScanningUpload#upload_analysis`,
//! app/api/repository_code_scanning_upload.rb:84-246).
//!
//! In legacy order: the commit must exist; a branch or tag ref must exist
//! (pull request refs are checked after the SARIF); the SARIF is decoded
//! and validated (bounded); a pull request ref must name a pull request
//! (and a merge ref a merge commit); check runs are started for pull
//! requests; the gzip is stored, the upload recorded as pending and a
//! processing job queued. Processing happens in [`crate::worker`].

use gitvault_core::outbox::UnixMillis;
use gitvault_core::{RepoId, StorageError};

use crate::archive::SarifArchive;
use crate::model::{PullContext, Upload, UploadCheckRun, UploadStatus};
use crate::payload::{Rejection, SarifPayload};
use crate::ports::{CheckRunPublisher, CodeScanningEnv, CodeScanningStore, RepoGit, SarifJobQueue};
use crate::sarif::SarifLog;

/// The request body, already type-checked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UploadRequest {
    /// `commit_sha`.
    pub commit_sha: String,
    /// `ref`.
    pub ref_name: String,
    /// `sarif`: base64 of the gzip.
    pub sarif: String,
    /// `checkout_uri`.
    pub checkout_uri: Option<String>,
    /// `started_at`.
    pub started_at: Option<String>,
    /// `tool_name`.
    pub tool_name: Option<String>,
    /// `validate`.
    pub validate: bool,
}

/// Why an upload was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UploadError {
    /// `deliver_error!` with this status and message (the standard error
    /// body).
    Api {
        /// The status.
        status: u16,
        /// The message.
        message: String,
    },
    /// The SARIF was refused: rendered as legacy's `{"msg": ...}` body
    /// (`deliver_error_from_response!`), 400 or 413.
    Sarif(Rejection),
    /// A store failed.
    Storage(StorageError),
}

impl From<StorageError> for UploadError {
    fn from(e: StorageError) -> Self {
        UploadError::Storage(e)
    }
}

impl UploadError {
    fn api(status: u16, message: impl Into<String>) -> Self {
        UploadError::Api { status, message: message.into() }
    }
}

/// `CodeScanning::Tool.canonical_name` (packages/security_products/app/models/code_scanning/tool.rb).
pub struct ToolName;

impl ToolName {
    /// The check run name for a tool.
    ///
    /// # Parameters:
    /// - `name`: the driver name.
    ///
    /// # Returns
    /// The canonical name.
    pub fn canonical(name: &str) -> String {
        match name.to_lowercase().as_str() {
            "codeql command-line toolchain" => "CodeQL".into(),
            "golang security checks by gosec" => "gosec".into(),
            "security audit for python by bandit" => "bandit".into(),
            _ => name.to_owned(),
        }
    }
}

/// Accepts uploads.
pub struct SarifUploads<'a, E> {
    /// The engine's environment.
    pub env: &'a E,
}

impl<E: CodeScanningEnv> SarifUploads<'_, E> {
    /// The `analysis_key` of API uploads.
    pub const DEFAULT_ANALYSIS_KEY: &'static str = "(default)";

    /// Accepts an upload.
    ///
    /// # Parameters:
    /// - `repo`: the repository (the caller has checked access).
    /// - `uploader`: the uploading user or bot.
    /// - `sarif_id`: a fresh UUID for the upload.
    /// - `request`: the body.
    /// - `now`: the current time.
    ///
    /// # Returns
    /// The pending upload; its job is queued.
    ///
    /// # Errors
    /// 404 when the commit, ref or pull request does not exist, 400 for a
    /// merge ref whose commit is not a merge, [`UploadError::Sarif`] for a
    /// refused document, storage errors otherwise.
    pub async fn accept(
        &self,
        repo: RepoId,
        uploader: u64,
        sarif_id: String,
        request: UploadRequest,
        now: UnixMillis,
    ) -> Result<Upload, UploadError> {
        let env = self.env;
        let commit = env
            .git()
            .commit(repo, &request.commit_sha)
            .await?
            .ok_or_else(|| UploadError::api(404, "commit not found"))?;
        let pull_ref = PullRef::parse(&request.ref_name);
        let ref_name = match pull_ref {
            Some(_) => request.ref_name.clone(),
            None => env.git().qualify_ref(repo, &request.ref_name).await?.ok_or_else(|| {
                UploadError::api(404, format!("ref '{}' not found in this repository", request.ref_name))
            })?,
        };

        // Validate the SARIF (bounded decode, strict parse).
        let limits = env.limits();
        let gzip = SarifPayload::decode_base64(&request.sarif, limits).map_err(UploadError::Sarif)?;
        let document = SarifPayload::gunzip(&gzip, limits).map_err(UploadError::Sarif)?;
        let log = SarifLog::parse(&document, request.validate).map_err(UploadError::Sarif)?;
        drop(document);
        let tool_names: Vec<String> = {
            let mut v: Vec<String> = Vec::new();
            for n in log.tool_names() {
                let c = ToolName::canonical(&n);
                if !v.contains(&c) {
                    v.push(c);
                }
            }
            v
        };
        drop(log);

        let mut pull = None;
        let mut annotated = None;
        if let Some(PullRef { number, merge }) = pull_ref {
            let pr = env
                .git()
                .pull_request(repo, number)
                .await?
                .ok_or_else(|| UploadError::api(404, "ref is a pull request that could not be found"))?;
            if pr.head_repo.is_none() {
                return Err(UploadError::api(422, "source repository for pull request could not be determined"));
            }
            let (annotated_sha, base_sha) = if merge {
                if commit.parents.len() != 2 {
                    return Err(UploadError::api(400, "ref is a pull request merge but commit_oid is not a merge commit"));
                }
                (commit.parents[1].clone(), commit.parents[0].clone())
            } else {
                (commit.oid.clone(), pr.base_sha.clone())
            };
            annotated = Some(annotated_sha.clone());
            pull = Some(PullContext { number, base_ref: format!("refs/heads/{}", pr.base_ref), base_sha, annotated_sha });
        } else if let Some(pr) = env.git().open_pull_for_head(repo, &ref_name).await? {
            // A branch with an open pull request of this repository: annotate
            // it when the upload is for the pull request's head commit.
            let branch = ref_name.strip_prefix("refs/heads/").unwrap_or(&ref_name);
            if pr.head_repo == Some(repo) && pr.base_ref != branch && pr.head_sha == commit.oid {
                annotated = Some(commit.oid.clone());
                pull = Some(PullContext {
                    number: pr.number,
                    base_ref: format!("refs/heads/{}", pr.base_ref),
                    base_sha: pr.base_sha.clone(),
                    annotated_sha: commit.oid.clone(),
                });
            }
        }

        let mut check_runs = Vec::new();
        if let Some(sha) = annotated {
            let ids = env.checks().start(repo, &sha, &tool_names).await?;
            check_runs = ids.into_iter().zip(tool_names.iter().cloned()).map(|(id, name)| UploadCheckRun { id, name }).collect();
        }

        let archive = SarifArchive { blobs: env.blobs(), max_bytes: limits.max_gzip_bytes };
        let blob_oid = archive.put(gzip).await?;
        let upload = Upload {
            repo,
            sarif_id,
            blob_oid,
            uploader,
            commit_sha: commit.oid.clone(),
            ref_name,
            analysis_key: Self::DEFAULT_ANALYSIS_KEY.to_owned(),
            environment: String::new(),
            checkout_uri: request.checkout_uri.filter(|c| !c.is_empty()),
            started_at: request.started_at,
            tool_name: request.tool_name,
            validate: request.validate,
            created_at: now.0 / 1000,
            status: UploadStatus::Pending,
            errors: Vec::new(),
            analysis_ids: Vec::new(),
            pull,
            check_runs,
        };
        env.store().insert_upload(&upload).await?;
        env.queue().enqueue(repo, &upload.sarif_id, now).await?;
        Ok(upload)
    }
}

/// Upload ids.
pub struct SarifId;

impl SarifId {
    /// A random version 4 UUID (legacy `SecureRandom.uuid`).
    ///
    /// # Returns
    /// The id, lowercase and hyphenated.
    ///
    /// # Note
    /// Panics only when the operating system has no random source.
    pub fn generate() -> String {
        let mut b = [0u8; 16];
        getrandom::fill(&mut b).expect("OS random source");
        b[6] = (b[6] & 0x0f) | 0x40;
        b[8] = (b[8] & 0x3f) | 0x80;
        let h = hex::encode(b);
        format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
    }
}

/// `refs/pull/<n>/head` or `refs/pull/<n>/merge`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PullRef {
    /// The pull request number.
    pub number: u64,
    /// The merge ref (not the head ref).
    pub merge: bool,
}

impl PullRef {
    /// Parses a pull request ref.
    ///
    /// # Parameters:
    /// - `ref_name`: the ref.
    ///
    /// # Returns
    /// The pull request ref, or `None` for any other ref.
    pub fn parse(ref_name: &str) -> Option<PullRef> {
        let rest = ref_name.strip_prefix("refs/pull/")?;
        let (number, kind) = rest.split_once('/')?;
        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let merge = match kind {
            "merge" => true,
            "head" => false,
            _ => return None,
        };
        Some(PullRef { number: number.parse().ok()?, merge })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pull_refs() {
        assert_eq!(PullRef::parse("refs/pull/12/merge"), Some(PullRef { number: 12, merge: true }));
        assert_eq!(PullRef::parse("refs/pull/3/head"), Some(PullRef { number: 3, merge: false }));
        for r in ["refs/pull/x/head", "refs/pull//head", "refs/pull/1/other", "refs/heads/main", "refs/pull/1/head/x"] {
            assert_eq!(PullRef::parse(r), None, "{r}");
        }
    }

    #[test]
    fn sarif_ids_are_v4_uuids() {
        let id = SarifId::generate();
        assert_eq!(id.len(), 36);
        assert_eq!(&id[14..15], "4");
        assert_ne!(id, SarifId::generate());
    }

    #[test]
    fn canonical_tool_names() {
        assert_eq!(ToolName::canonical("CodeQL command-line toolchain"), "CodeQL");
        assert_eq!(ToolName::canonical("Semgrep"), "Semgrep");
    }
}
