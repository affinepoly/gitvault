//! The SARIF processing worker as `gitvault-worker` runs it: `--once`
//! through the `Service` runner leases the queued upload, processes it into
//! an analysis and alerts, and marks the upload complete. In-memory stores:
//! the MySQL adapters are not built yet.

use std::sync::Arc;

use gitvault_code_scanning::memory::MemEnv;
use gitvault_code_scanning::model::UploadStatus;
use gitvault_code_scanning::payload::SarifPayload;
use gitvault_code_scanning::ports::CodeScanningStore;
use gitvault_code_scanning::upload::{SarifUploads, UploadRequest};
use gitvault_code_scanning::worker::{SarifJobOutcome, SarifWorker, SarifWorkerConfig};
use gitvault_core::outbox::UnixMillis;
use gitvault_core::RepoId;
use gitvault_jobs::{Shutdown, SystemClock};
use gitvault_worker::app::Service;

const COMMIT: &str = "1111111111111111111111111111111111111111";

#[tokio::test]
async fn once_processes_a_queued_upload() {
    let repo = RepoId::new(7).unwrap();
    let env = MemEnv::default();
    env.git.add_commit(repo, COMMIT, &[]);
    env.git.add_ref(repo, "refs/heads/main");
    let env = Arc::new(env);
    let doc = serde_json::json!({"version": "2.1.0", "runs": [{
        "tool": {"driver": {"name": "Scanner", "rules": [{"id": "r1"}]}},
        "results": [{"ruleId": "r1", "message": {"text": "m"},
            "locations": [{"physicalLocation": {"artifactLocation": {"uri": "a.js"}, "region": {"startLine": 1}}}],
            "partialFingerprints": {"primaryLocationLineHash": "h1"}}]
    }]});
    let req = UploadRequest {
        commit_sha: COMMIT.into(),
        ref_name: "refs/heads/main".into(),
        sarif: SarifPayload::encode(doc.to_string().as_bytes()),
        ..UploadRequest::default()
    };
    SarifUploads { env: &*env }.accept(repo, 1, "u1".into(), req, UnixMillis(1_000)).await.unwrap();

    let worker = Arc::new(SarifWorker::new(env.clone(), SystemClock, SarifWorkerConfig::new("worker:1")));
    let tick = Service::once(&worker, &Shutdown::new()).await.unwrap();
    assert_eq!(tick.count(SarifJobOutcome::Processed), 1, "{tick:?}");
    assert_eq!(env.store.upload(repo, "u1").await.unwrap().unwrap().status, UploadStatus::Complete);
    assert_eq!(env.store.alerts(repo).await.unwrap().len(), 1);
    assert!(env.store.pending_jobs().is_empty());
    // Nothing left: a second pass is idle.
    assert!(Service::once(&worker, &Shutdown::new()).await.unwrap().jobs.is_empty());
}
