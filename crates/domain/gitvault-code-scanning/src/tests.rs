//! Engine tests over the in-memory environment: upload, process, match.

use std::sync::Arc;

use gitvault_core::outbox::UnixMillis;
use gitvault_core::RepoId;
use gitvault_jobs::{ManualClock, Shutdown};
use gitvault_security::code_scanning::DismissedReason;
use serde_json::{json, Value};

use crate::deletion::{AnalysisDeletion, DeleteError};
use crate::memory::MemEnv;
use crate::model::{AlertState, Dismissal, InstanceState, UploadStatus};
use crate::payload::SarifPayload;
use crate::ports::{CheckConclusion, CodeScanningStore, PullFacts};
use crate::upload::{SarifUploads, UploadError, UploadRequest};
use crate::worker::{SarifJobOutcome, SarifWorker, SarifWorkerConfig};

const MAIN: &str = "refs/heads/main";
const C1: &str = "1111111111111111111111111111111111111111";
const C2: &str = "2222222222222222222222222222222222222222";
const C3: &str = "3333333333333333333333333333333333333333";
const MERGE: &str = "4444444444444444444444444444444444444444";
const HEAD: &str = "5555555555555555555555555555555555555555";

fn repo() -> RepoId {
    RepoId::new(7).unwrap()
}

/// A result: rule, line hash, path, line.
fn res(rule: &str, hash: &str, path: &str, line: u64) -> Value {
    json!({
        "ruleId": rule,
        "message": {"text": format!("{rule} at {path}")},
        "locations": [{"physicalLocation": {"artifactLocation": {"uri": path}, "region": {"startLine": line}}}],
        "partialFingerprints": {"primaryLocationLineHash": hash}
    })
}

fn run(tool: &str, category: Option<&str>, rules: &[&str], results: Vec<Value>) -> Value {
    let rules: Vec<Value> = rules
        .iter()
        .map(|r| json!({"id": r, "name": r, "defaultConfiguration": {"level": "error"}, "properties": {"security-severity": "8.0"}}))
        .collect();
    let mut run = json!({"tool": {"driver": {"name": tool, "version": "1.0", "rules": rules}}, "results": results});
    if let Some(c) = category {
        run["automationDetails"] = json!({"id": format!("{c}/run-1")});
    }
    run
}

fn sarif(runs: Vec<Value>) -> String {
    let doc = json!({"version": "2.1.0", "runs": runs});
    SarifPayload::encode(doc.to_string().as_bytes())
}

struct World {
    env: Arc<MemEnv>,
    worker: SarifWorker<MemEnv, ManualClock>,
    clock_ms: std::sync::atomic::AtomicU64,
}

impl World {
    fn new() -> Self {
        let env = MemEnv::default();
        for (c, parents) in [(C1, vec![]), (C2, vec![C1]), (C3, vec![C2]), (HEAD, vec![C1]), (MERGE, vec![C1, HEAD])] {
            env.git.add_commit(repo(), c, &parents);
        }
        env.git.add_ref(repo(), MAIN);
        env.git.add_ref(repo(), "refs/heads/feature");
        env.git.default_branches.lock().unwrap().insert(repo(), "main".into());
        env.git.pulls.lock().unwrap().insert(
            (repo(), 9),
            PullFacts {
                number: 9,
                head_repo: Some(repo()),
                head_ref: "feature".into(),
                head_sha: HEAD.into(),
                base_ref: "main".into(),
                base_sha: C1.into(),
                open: true,
            },
        );
        let env = Arc::new(env);
        let worker = SarifWorker::new(env.clone(), ManualClock::at(1_000_000), SarifWorkerConfig::new("test"));
        World { env, worker, clock_ms: std::sync::atomic::AtomicU64::new(1_000_000) }
    }

    fn now(&self) -> UnixMillis {
        UnixMillis(self.clock_ms.load(std::sync::atomic::Ordering::Relaxed))
    }

    fn advance(&self) {
        self.clock_ms.fetch_add(10_000, std::sync::atomic::Ordering::Relaxed);
        self.worker.clock.advance(std::time::Duration::from_secs(10));
    }

    async fn upload(&self, commit: &str, ref_name: &str, field: String) -> Result<String, UploadError> {
        let id = format!("sarif-{}", self.clock_ms.load(std::sync::atomic::Ordering::Relaxed));
        let req = UploadRequest { commit_sha: commit.into(), ref_name: ref_name.into(), sarif: field, ..UploadRequest::default() };
        let u = SarifUploads { env: &*self.env }.accept(repo(), 1, id, req, self.now()).await?;
        Ok(u.sarif_id)
    }

    async fn process(&self, commit: &str, ref_name: &str, field: String) -> String {
        self.advance();
        let id = self.upload(commit, ref_name, field).await.unwrap();
        let tick = self.worker.drain(&Shutdown::new()).await.unwrap();
        assert_eq!(tick.count(SarifJobOutcome::Processed), 1, "{tick:?}");
        id
    }

    async fn states(&self, ref_name: &str) -> Vec<(u64, String, Option<AlertState>)> {
        let alerts = self.env.store.alerts(repo()).await.unwrap();
        alerts.iter().map(|a| (a.number, a.key.rule_id.clone(), a.state_on(ref_name))).collect()
    }
}

#[tokio::test]
async fn upload_is_processed_into_an_analysis_and_alerts() {
    let w = World::new();
    let id = w.process(C1, "main", sarif(vec![run("Scanner", None, &["r1", "r2"], vec![res("r1", "h1", "a.js", 3), res("r2", "h2", "b.js", 4)])])).await;
    let upload = w.env.store.upload(repo(), &id).await.unwrap().unwrap();
    assert_eq!(upload.status, UploadStatus::Complete);
    assert_eq!(upload.ref_name, MAIN, "short refs are qualified");
    let analyses = w.env.store.analyses(repo()).await.unwrap();
    assert_eq!(analyses.len(), 1);
    let a = &analyses[0];
    assert_eq!((a.results_count, a.rules_count, a.tool.name.as_str(), a.set.analysis_key.as_str()), (2, 2, "Scanner", "(default)"));
    assert_eq!(w.states(MAIN).await, vec![(1, "r1".into(), Some(AlertState::Open)), (2, "r2".into(), Some(AlertState::Open))]);
    let alert = w.env.store.alert(repo(), 1).await.unwrap().unwrap();
    assert_eq!(alert.instances[0].location.path, "a.js");
    assert_eq!(alert.instances[0].commit_sha, C1);
}

#[tokio::test]
async fn second_upload_fixes_and_reopens() {
    let w = World::new();
    w.process(C1, MAIN, sarif(vec![run("S", None, &["r1", "r2"], vec![res("r1", "h1", "a.js", 3), res("r2", "h2", "b.js", 4)])])).await;
    // r1 moved lines (same hash): still alert 1. r2 is gone: fixed.
    w.process(C2, MAIN, sarif(vec![run("S", None, &["r1", "r2"], vec![res("r1", "h1", "a.js", 30)])])).await;
    assert_eq!(w.states(MAIN).await, vec![(1, "r1".into(), Some(AlertState::Open)), (2, "r2".into(), Some(AlertState::Fixed))]);
    let fixed = w.env.store.alert(repo(), 2).await.unwrap().unwrap();
    assert!(fixed.fixed_at_on(MAIN).is_some());
    assert_eq!(fixed.instances[0].commit_sha, C2);
    // r2 comes back: reopened, same number.
    w.process(C3, MAIN, sarif(vec![run("S", None, &["r1", "r2"], vec![res("r1", "h1", "a.js", 30), res("r2", "h2", "b.js", 4)])])).await;
    assert_eq!(w.states(MAIN).await, vec![(1, "r1".into(), Some(AlertState::Open)), (2, "r2".into(), Some(AlertState::Open))]);
    // A rule that leaves the tool's rule list closes its alert.
    w.process(C3, MAIN, sarif(vec![run("S", None, &["r1"], vec![res("r1", "h1", "a.js", 30)])])).await;
    let closed = w.env.store.alert(repo(), 2).await.unwrap().unwrap();
    assert_eq!(closed.instances[0].state, InstanceState::Closed);
    assert_eq!(closed.state_on(MAIN), Some(AlertState::Fixed));
}

#[tokio::test]
async fn dismissal_survives_re_analysis() {
    let w = World::new();
    let doc = || sarif(vec![run("S", None, &["r1"], vec![res("r1", "h1", "a.js", 3)])]);
    w.process(C1, MAIN, doc()).await;
    let mut a = w.env.store.alert(repo(), 1).await.unwrap().unwrap();
    a.dismissal = Some(Dismissal { reason: DismissedReason::FalsePositive, comment: None, by: 1, at: 5, approved_by: None });
    w.env.store.save_alert(&a).await.unwrap();
    w.process(C2, MAIN, doc()).await;
    assert_eq!(w.states(MAIN).await, vec![(1, "r1".into(), Some(AlertState::Dismissed))]);
    w.process(C3, MAIN, sarif(vec![run("S", None, &["r1"], vec![])])).await;
    let a = w.env.store.alert(repo(), 1).await.unwrap().unwrap();
    assert_eq!(a.state_on(MAIN), Some(AlertState::Dismissed));
    assert_eq!(a.instances[0].state, InstanceState::Fixed);
}

#[tokio::test]
async fn categories_and_tools_are_kept_apart() {
    let w = World::new();
    let same = || res("r1", "h1", "a.js", 3);
    w.process(
        C1,
        MAIN,
        sarif(vec![run("S", Some("js"), &["r1"], vec![same()]), run("S", Some("ts"), &["r1"], vec![same()]), run("T", None, &["r1"], vec![same()])]),
    )
    .await;
    let alerts = w.env.store.alerts(repo()).await.unwrap();
    // One alert for tool S with two configurations, one for tool T.
    assert_eq!(alerts.len(), 2);
    assert_eq!(alerts[0].instances.len(), 2);
    assert_eq!(w.env.store.analyses(repo()).await.unwrap().len(), 3);
    // A new "js" analysis without the result fixes only the "js" instance.
    w.process(C2, MAIN, sarif(vec![run("S", Some("js"), &["r1"], vec![])])).await;
    let a = w.env.store.alert(repo(), 1).await.unwrap().unwrap();
    let by_cat: Vec<(&str, InstanceState)> = a.instances.iter().map(|i| (i.set.category.as_str(), i.state)).collect();
    assert!(by_cat.contains(&("js/", InstanceState::Fixed)) && by_cat.contains(&("ts/", InstanceState::Open)), "{by_cat:?}");
    assert_eq!(a.state_on(MAIN), Some(AlertState::Open));
    let t = w.env.store.alert(repo(), 2).await.unwrap().unwrap();
    assert_eq!(t.state_on(MAIN), Some(AlertState::Open));
}

#[tokio::test]
async fn branch_refs_do_not_fix_the_default_branch() {
    let w = World::new();
    w.process(C1, MAIN, sarif(vec![run("S", None, &["r1"], vec![res("r1", "h1", "a.js", 3)])])).await;
    w.process(C2, "refs/heads/feature", sarif(vec![run("S", None, &["r1"], vec![])])).await;
    assert_eq!(w.states(MAIN).await, vec![(1, "r1".into(), Some(AlertState::Open))]);
    assert_eq!(w.states("refs/heads/feature").await, vec![(1, "r1".into(), None)]);
}

#[tokio::test]
async fn pull_request_uploads_complete_check_runs_with_annotations() {
    let w = World::new();
    w.process(C1, MAIN, sarif(vec![run("S", None, &["r1", "r2"], vec![res("r1", "h1", "a.js", 3)])])).await;
    let id = w
        .process(MERGE, "refs/pull/9/merge", sarif(vec![run("S", None, &["r1", "r2"], vec![res("r1", "h1", "a.js", 3), res("r2", "h2", "b.js", 7)])]))
        .await;
    let upload = w.env.store.upload(repo(), &id).await.unwrap().unwrap();
    let pull = upload.pull.clone().unwrap();
    assert_eq!((pull.annotated_sha.as_str(), pull.base_sha.as_str(), pull.base_ref.as_str()), (HEAD, C1, MAIN));
    let runs = w.env.checks.runs.lock().unwrap().clone();
    assert_eq!(runs.len(), 1);
    assert_eq!((runs[0].name.as_str(), runs[0].head_sha.as_str()), ("S", HEAD));
    let outcome = runs[0].outcome.clone().unwrap();
    assert_eq!(outcome.conclusion, CheckConclusion::Failure);
    assert_eq!(outcome.title, "1 new alert");
    assert_eq!(outcome.annotations.len(), 1, "r1 is already open on main");
    assert_eq!((outcome.annotations[0].path.as_str(), outcome.annotations[0].start_line), ("b.js", 7));

    // A merge ref whose commit is not a merge is refused.
    let e = w.upload(C2, "refs/pull/9/merge", sarif(vec![run("S", None, &[], vec![])])).await.unwrap_err();
    assert_eq!(e, UploadError::Api { status: 400, message: "ref is a pull request merge but commit_oid is not a merge commit".into() });
    let e = w.upload(C2, "refs/pull/8/head", sarif(vec![run("S", None, &[], vec![])])).await.unwrap_err();
    assert_eq!(e, UploadError::Api { status: 404, message: "ref is a pull request that could not be found".into() });
}

#[tokio::test]
async fn uploads_need_an_existing_commit_and_ref() {
    let w = World::new();
    let doc = || sarif(vec![run("S", None, &[], vec![])]);
    let e = w.upload(&"9".repeat(40), MAIN, doc()).await.unwrap_err();
    assert_eq!(e, UploadError::Api { status: 404, message: "commit not found".into() });
    let e = w.upload(C1, "refs/heads/nope", doc()).await.unwrap_err();
    assert_eq!(e, UploadError::Api { status: 404, message: "ref 'refs/heads/nope' not found in this repository".into() });
    assert!(w.env.store.pending_jobs().is_empty());
}

#[tokio::test]
async fn bombs_and_oversized_documents_are_refused_at_upload() {
    let w = World::new();
    let bomb = SarifPayload::encode(&vec![b' '; 2 * 1024 * 1024]);
    let mut env = MemEnv::default();
    env.limits.max_sarif_bytes = 1024 * 1024;
    env.git.add_commit(repo(), C1, &[]);
    env.git.add_ref(repo(), MAIN);
    let req = UploadRequest { commit_sha: C1.into(), ref_name: MAIN.into(), sarif: bomb, ..UploadRequest::default() };
    let e = SarifUploads { env: &env }.accept(repo(), 1, "x".into(), req, w.now()).await.unwrap_err();
    let UploadError::Sarif(r) = e else { panic!("{e:?}") };
    assert_eq!((r.status, r.message.as_str()), (413, "Invalid SARIF document: Decompressed document exceeds 1 MB."));
    let e = w.upload(C1, MAIN, "bm90IGd6aXA=".into()).await.unwrap_err();
    assert!(matches!(e, UploadError::Sarif(ref r) if r.status == 400), "{e:?}");
    let e = w.upload(C1, MAIN, SarifPayload::encode(br#"{"version":"2.1.0","runs":[]}"#)).await.unwrap_err();
    assert!(matches!(e, UploadError::Sarif(ref r) if r.message == "Invalid SARIF document: No valid runs found."), "{e:?}");
    assert!(w.env.store.pending_jobs().is_empty());
}

#[tokio::test]
async fn deleting_analyses_follows_the_confirm_delete_chain() {
    let w = World::new();
    w.process(C1, MAIN, sarif(vec![run("S", None, &["r1", "r2"], vec![res("r1", "h1", "a.js", 3), res("r2", "h2", "b.js", 4)])])).await;
    w.process(C2, MAIN, sarif(vec![run("S", None, &["r1", "r2"], vec![res("r1", "h1", "a.js", 3)])])).await;
    let del = AnalysisDeletion { store: &w.env.store };
    assert_eq!(del.delete(repo(), 1, false, 0).await.unwrap_err(), DeleteError::Refused(AnalysisDeletion::<crate::memory::MemCodeScanning>::NOT_DELETABLE));
    assert_eq!(del.delete(repo(), 99, false, 0).await.unwrap_err(), DeleteError::NotFound(99));
    // Undo the second analysis: r2 is open again.
    assert_eq!(del.delete(repo(), 2, false, 0).await.unwrap(), Some(1));
    assert_eq!(w.states(MAIN).await, vec![(1, "r1".into(), Some(AlertState::Open)), (2, "r2".into(), Some(AlertState::Open))]);
    assert_eq!(del.delete(repo(), 1, false, 0).await.unwrap_err(), DeleteError::Refused(AnalysisDeletion::<crate::memory::MemCodeScanning>::LAST_OF_TYPE));
    assert_eq!(del.delete(repo(), 1, true, 0).await.unwrap(), None);
    assert!(w.env.store.alerts(repo()).await.unwrap().is_empty(), "alerts of deleted analyses go");
}

#[tokio::test]
async fn unreadable_stored_documents_fail_the_upload() {
    let w = World::new();
    w.advance();
    let id = w.upload(C1, MAIN, sarif(vec![run("S", None, &[], vec![])])).await.unwrap();
    // Processing reads the blob again; tighten the limit so it now fails.
    let upload = w.env.store.upload(repo(), &id).await.unwrap().unwrap();
    let env2 = MemEnv { limits: crate::limits::SarifLimits { max_sarif_bytes: 4, ..Default::default() }, ..MemEnv::default() };
    {
        use gitvault_blobs::{BlobStore, Namespace, OneChunk, PutOptions};
        let gz = crate::archive::SarifArchive { blobs: &w.env.blobs, max_bytes: 1 << 20 }.get(&upload.blob_oid).await.unwrap().unwrap();
        env2.blobs.put(Namespace::CodeScanning, OneChunk::new(gz), PutOptions { max_size: 1 << 20, ..Default::default() }).await.unwrap();
    }
    env2.store.insert_upload(&upload).await.unwrap();
    let out = crate::ingest::SarifIngest { env: &env2 }.process(repo(), &id, 5).await.unwrap();
    let crate::ingest::IngestOutcome::Failed(errors) = out else { panic!("{out:?}") };
    assert_eq!(errors, vec!["Code Scanning could not process the submitted SARIF file: Invalid SARIF document: Decompressed document exceeds 4 Bytes.".to_owned()]);
    assert_eq!(env2.store.upload(repo(), &id).await.unwrap().unwrap().status, UploadStatus::Failed);
}
