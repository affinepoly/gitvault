//! Applying a push (legacy `GitAuth::CommitRefs#process_for_real`).
//!
//! 1. Refuse shallow updates; unpack the pack into a quarantine
//!    (`unpack <reason>` and `unpacker error` per ref on failure); check
//!    that every new tip is connected (`missing necessary objects`).
//! 2. Name policies ([`policy::precheck`]).
//! 3. Dry run: every remaining update goes through `UpdateRefService` with
//!    the quarantine as ref reader, a compare-and-swap that writes nothing,
//!    no database writes and no hooks. This evaluates authorization, the
//!    workflow-file check, classic protections and rulesets against the
//!    pushed objects before they are visible.
//! 4. Atomic push and a refusal: every other ref fails with "atomic
//!    transaction failed" and nothing is migrated. No update left: nothing
//!    is migrated.
//! 5. Migrate the quarantined objects. For an atomic push, run the
//!    pre-receive hooks of every update now, so a hook refusal still leaves
//!    every ref untouched.
//! 6. Apply each update through the real `UpdateRefService`, which checks
//!    everything again (authorize, rules, workflow files, hooks), moves the
//!    ref under compare-and-swap and writes history and outbox in one
//!    transaction.
//!
//! The caller runs this in a spawned task holding the repository's push
//! lock, so a client that disconnects cannot interrupt step 5 or 6
//! (fundamental 05).

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};

use gitvault_core::auth::Principal;
use gitvault_core::error::{GitError, ServiceError, StorageError};
use gitvault_core::ids::RepoId;
use gitvault_core::ports::{
    HookOutcome, OutboxEnvelope, PreReceiveHooks, PushRecord, ReconcileQueue, RefStore, Transactional,
};
use gitvault_core::refs::UpdateRef;
use gitvault_core::UpdateRefService;
use gitvault_git_transport::quarantine::UNPACK_FAILED;
use gitvault_git_transport::{ReceiveRequest, RefStatus, Report};

use crate::policy::{self, Denied};
use crate::{GitHttpBackend, GitRepo};

/// One push at a time per repository (fundamental 05, decision 5).
#[derive(Default)]
pub(crate) struct RepoLocks(Mutex<HashMap<RepoId, Arc<tokio::sync::Mutex<()>>>>);

impl RepoLocks {
    pub(crate) fn get(&self, repo: RepoId) -> Arc<tokio::sync::Mutex<()>> {
        let mut map = self.0.lock().unwrap_or_else(|e| e.into_inner());
        // Forget locks nobody holds or waits for.
        map.retain(|_, l| Arc::strong_count(l) > 1);
        map.entry(repo).or_default().clone()
    }
}

/// The dry run writes no history.
struct NoTx;

impl Transactional for NoTx {
    fn commit_ref_update<'a>(
        &'a self,
        _: &'a PushRecord,
        _: &'a [OutboxEnvelope],
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        std::future::ready(Ok(()))
    }
}

struct NoReconcile;

impl ReconcileQueue for NoReconcile {
    fn enqueue<'a>(&'a self, _: &'a UpdateRef) -> impl Future<Output = ()> + Send + 'a {
        std::future::ready(())
    }
}

/// Hooks run only once the objects are visible (step 5 or 6): hook scripts
/// read the repository without the quarantine environment.
struct NoHooks;

impl PreReceiveHooks for NoHooks {
    fn run<'a>(
        &'a self,
        _: &'a UpdateRef,
        _: &'a Principal,
    ) -> impl Future<Output = Result<HookOutcome, GitError>> + Send + 'a {
        std::future::ready(Ok(HookOutcome::Accepted))
    }
}

/// Per-command state.
#[derive(Clone)]
enum State {
    /// Still going; `None` for a no-op command (nothing to write).
    Pending(Option<UpdateRef>),
    Done(Result<(), Denied>),
}

struct Push {
    names: Vec<String>,
    states: Vec<State>,
}

impl Push {
    fn deny(&mut self, i: usize, d: Denied) {
        self.states[i] = State::Done(Err(d));
    }

    fn pending(&self) -> Vec<usize> {
        (0..self.states.len()).filter(|&i| matches!(self.states[i], State::Pending(_))).collect()
    }

    fn cmd(&self, i: usize) -> Option<&UpdateRef> {
        match &self.states[i] {
            State::Pending(c) => c.as_ref(),
            State::Done(_) => None,
        }
    }

    fn any_denied(&self) -> bool {
        self.states.iter().any(|s| matches!(s, State::Done(Err(_))))
    }

    /// `RefUpdatesPolicy#final_decisions` for an atomic push.
    fn fail_pending_atomically(&mut self) {
        for i in self.pending() {
            self.deny(i, Denied::short(policy::ATOMIC_FAILURE_REASON));
        }
    }

    fn deny_all(&mut self, reason: &str) {
        for i in 0..self.states.len() {
            self.deny(i, Denied::short(reason));
        }
    }

    fn report(self, unpack: Result<(), String>) -> Report {
        let mut messages = String::new();
        let mut refs = Vec::with_capacity(self.names.len());
        for (name, state) in self.names.into_iter().zip(self.states) {
            let status = match state {
                // Every pending update has been applied by now.
                State::Pending(_) | State::Done(Ok(())) => RefStatus::Ok,
                State::Done(Err(d)) => {
                    if let Some(m) = d.message {
                        messages.push_str(&m);
                        if !m.ends_with('\n') {
                            messages.push('\n');
                        }
                    }
                    RefStatus::Rejected(d.reason)
                }
            };
            refs.push((name, status));
        }
        Report { unpack, refs, messages }
    }
}

pub(crate) async fn receive<B: GitHttpBackend>(b: &B, repo: &GitRepo, principal: &Principal, req: ReceiveRequest) -> Report {
    let info = &repo.info;
    let settings = b.settings();
    let atomic = req.atomic();
    let mut push = Push {
        names: req.commands.iter().map(|c| c.name.clone()).collect(),
        states: vec![State::Pending(None); req.commands.len()],
    };
    if !req.shallow.is_empty() {
        push.deny_all(policy::SHALLOW_UPDATE);
        return push.report(Ok(()));
    }

    // 1. Quarantine, unpack, connectivity.
    let quarantine = match b.transport().quarantine(info.id).await {
        Ok(q) => q,
        Err(_) => {
            push.deny_all(policy::UNPACKER_ERROR);
            return push.report(Err(UNPACK_FAILED.into()));
        }
    };
    if let Err(e) = quarantine.unpack(req.pack).await {
        push.deny_all(policy::UNPACKER_ERROR);
        return push.report(Err(e));
    }
    for (i, c) in req.commands.iter().enumerate() {
        if c.is_delete() {
            continue;
        }
        match quarantine.missing(std::slice::from_ref(&c.new)).await {
            Ok(m) if m.is_empty() => {}
            Ok(_) => push.deny(i, Denied::short(policy::MISSING_OBJECTS)),
            Err(_) => push.deny(i, Denied::short(policy::FAILED)),
        }
    }

    // 2. Name policies.
    for (i, c) in req.commands.iter().enumerate() {
        if !matches!(push.states[i], State::Pending(_)) {
            continue;
        }
        push.states[i] = match policy::precheck(info, &c.name, &c.old, &c.new) {
            Ok(cmd) => State::Pending(cmd),
            Err(d) => State::Done(Err(d)),
        };
    }

    // 3. Dry run against the quarantine.
    {
        let refs = quarantine.dry_run();
        let dry = UpdateRefService {
            refs: &refs,
            tx: &NoTx,
            reconcile: &NoReconcile,
            authz: b.authz(),
            protections: b.protections(),
            hooks: &NoHooks,
            rulesets: b.rulesets(),
            status_checks: b.status_checks(),
        };
        for i in push.pending() {
            let Some(cmd) = push.cmd(i).cloned() else { continue };
            if let Err(e) = dry.update_ref(principal, cmd).await {
                push.deny(i, policy::rejection(&e, &push.names[i], info, settings));
            }
        }
    }

    // 4. Atomic refusal, or nothing to write: drop the quarantine.
    if atomic && push.any_denied() {
        push.fail_pending_atomically();
        return push.report(Ok(()));
    }
    if push.pending().iter().all(|&i| push.cmd(i).is_none()) {
        return push.report(Ok(()));
    }

    // 5. Migrate; atomic pushes run every hook before the first write.
    if quarantine.migrate().await.is_err() {
        for i in push.pending() {
            push.deny(i, Denied::short(policy::FAILED));
        }
        return push.report(Ok(()));
    }
    if atomic {
        for i in push.pending() {
            let Some(cmd) = push.cmd(i).cloned() else { continue };
            match b.hooks().run(&cmd, principal).await {
                Ok(HookOutcome::Accepted) => {}
                Ok(HookOutcome::Rejected { output }) => {
                    let e = ServiceError::Rejected(gitvault_core::error::Rejection::HookFailed { output });
                    push.deny(i, policy::rejection(&e, &push.names[i], info, settings));
                }
                Err(_) => push.deny(i, Denied::short(policy::FAILED)),
            }
        }
        if push.any_denied() {
            push.fail_pending_atomically();
            return push.report(Ok(()));
        }
    }

    // 6. The real write path.
    let service = UpdateRefService {
        refs: b.refs(),
        tx: b.tx(),
        reconcile: b.reconcile(),
        authz: b.authz(),
        protections: b.protections(),
        hooks: b.hooks(),
        rulesets: b.rulesets(),
        status_checks: b.status_checks(),
    };
    for i in push.pending() {
        let Some(cmd) = push.cmd(i).cloned() else {
            push.states[i] = State::Done(Ok(()));
            continue;
        };
        let result = match service.update_ref(principal, cmd.clone()).await {
            Ok(_) => Ok(()),
            // The ref may have moved before the history commit failed; the
            // service queued it for reconciliation. Report what git did.
            Err(e @ ServiceError::Storage(_)) => {
                let want = (!cmd.is_delete()).then(|| cmd.new.clone());
                match b.refs().current(cmd.repo, &cmd.name).await {
                    Ok(now) if now == want => Ok(()),
                    _ => Err(policy::rejection(&e, &push.names[i], info, settings)),
                }
            }
            Err(e) => Err(policy::rejection(&e, &push.names[i], info, settings)),
        };
        push.states[i] = State::Done(result);
    }
    push.report(Ok(()))
}
