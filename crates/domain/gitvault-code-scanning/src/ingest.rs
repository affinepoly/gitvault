//! Processing an upload: the worker's job.
//!
//! The stored gzip is read back and parsed again with the same bounds as at
//! upload. Each tool and category becomes an [`Analysis`]; each result is
//! matched to its alert by tool, rule and fingerprint (a new alert is
//! numbered), and the instances of the analysis's configuration are
//! recomputed from all of that configuration's analyses ([`InstanceSync`]):
//!
//! - reported by the latest analysis: open (a fixed alert reopens);
//! - reported earlier, not by the latest: fixed, or closed when the latest
//!   analysis no longer declares the rule;
//! - configurations never touch each other's instances, so categories and
//!   tools stay apart; dismissals are kept.
//!
//! Then the upload is marked complete (or failed with legacy-style errors)
//! and the pull request check runs it started are completed with the new
//! alerts as annotations ([`PullReview`]).

use std::collections::HashSet;

use gitvault_core::{RepoId, StorageError};
use gitvault_security::severity::{RuleSeverity, SecuritySeverity};

use crate::archive::SarifArchive;
use crate::extract::{RuleCount, RunReader};
use crate::model::{
    Alert, AlertState, Analysis, AnalysisResult, Instance, InstanceSet, InstanceState, PullContext, Upload, UploadStatus,
};
use crate::payload::SarifPayload;
use crate::ports::{
    AnnotationLevel, CheckAnnotation, CheckConclusion, CheckOutcome, CheckRunPublisher, CodeScanningEnv, CodeScanningStore,
};
use crate::sarif::SarifLog;
use crate::upload::ToolName;

/// What processing a job did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IngestOutcome {
    /// The upload's analyses were created.
    Complete(Vec<u64>),
    /// The upload could not be processed; its status is failed.
    Failed(Vec<String>),
    /// The upload is gone or was already processed.
    Skipped,
}

/// Processes uploads.
pub struct SarifIngest<'a, E> {
    /// The engine's environment.
    pub env: &'a E,
}

impl<E: CodeScanningEnv> SarifIngest<'_, E> {
    /// Legacy's prefix for processing errors.
    pub const ERROR_PREFIX: &'static str = "Code Scanning could not process the submitted SARIF file";

    /// Processes one upload.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `sarif_id`: the upload.
    /// - `now`: the current time (Unix seconds).
    ///
    /// # Returns
    /// What happened. A document that cannot be read marks the upload
    /// failed (that is not an error: retrying would not help).
    ///
    /// # Errors
    /// On storage failure; the job should be retried, and analyses already
    /// created for the upload are reused.
    pub async fn process(&self, repo: RepoId, sarif_id: &str, now: u64) -> Result<IngestOutcome, StorageError> {
        let store = self.env.store();
        let Some(mut upload) = store.upload(repo, sarif_id).await? else { return Ok(IngestOutcome::Skipped) };
        if upload.status != UploadStatus::Pending {
            return Ok(IngestOutcome::Skipped);
        }
        let log = match self.read(&upload).await? {
            Ok(log) => log,
            Err(message) => return self.fail(&mut upload, vec![message]).await,
        };
        let limits = self.env.limits();
        let groups = RunReader { limits, checkout_uri: upload.checkout_uri.as_deref() }.groups(&log);
        drop(log);
        if groups.is_empty() {
            return self.fail(&mut upload, vec![format!("{}: no runs name a tool.", Self::ERROR_PREFIX)]).await;
        }
        let existing: Vec<Analysis> =
            store.analyses(repo).await?.into_iter().filter(|a| a.sarif_id == upload.sarif_id).collect();
        let mut ids = Vec::new();
        for group in groups {
            let set = InstanceSet {
                ref_name: upload.ref_name.clone(),
                tool: group.tool.name.clone(),
                category: group.category.clone(),
                analysis_key: upload.analysis_key.clone(),
                environment: upload.environment.clone(),
            };
            if let Some(done) = existing.iter().find(|a| a.set == set) {
                ids.push(done.id);
                continue;
            }
            let mut results = Vec::with_capacity(group.results.len());
            let mut seen = HashSet::new();
            for r in &group.results {
                let alert = match store.alert_by_key(repo, &r.key).await? {
                    Some(mut a) => {
                        if a.rule != r.rule || a.tool != group.tool {
                            a.rule = r.rule.clone();
                            a.tool = group.tool.clone();
                            store.save_alert(&a).await?;
                        }
                        a
                    }
                    None => {
                        store
                            .create_alert(Alert {
                                repo,
                                number: 0,
                                key: r.key.clone(),
                                tool: group.tool.clone(),
                                rule: r.rule.clone(),
                                created_at: now,
                                updated_at: now,
                                dismissal: None,
                                instances: Vec::new(),
                                assignees: Vec::new(),
                            })
                            .await?
                    }
                };
                // One instance per alert and configuration: a duplicate
                // result in the same analysis keeps the first location.
                if seen.insert(alert.number) {
                    results.push(AnalysisResult { alert: alert.number, message: r.message.clone(), location: r.location.clone() });
                }
            }
            let warning = if group.dropped > 0 { format!("{} results were ignored", group.dropped) } else { String::new() };
            let analysis = Analysis {
                id: 0,
                repo: Some(repo),
                sarif_id: upload.sarif_id.clone(),
                set: set.clone(),
                commit_sha: upload.commit_sha.clone(),
                tool: group.tool.clone(),
                created_at: now,
                results_count: results.len() as u64,
                rules_count: RuleCount::of(&group),
                error: group.tool_errors.iter().filter(|e| !e.is_empty()).cloned().collect::<Vec<_>>().join("\n"),
                warning,
                rule_ids: group.rule_ids.clone(),
                results,
                run_indices: group.run_indices.clone(),
            };
            let analysis = store.insert_analysis(analysis).await?;
            InstanceSync { store }.apply(repo, &set, now).await?;
            ids.push(analysis.id);
        }
        upload.status = UploadStatus::Complete;
        upload.analysis_ids = ids.clone();
        store.update_upload(&upload).await?;
        self.complete_checks(&upload).await?;
        Ok(IngestOutcome::Complete(ids))
    }

    /// Marks an upload failed after its retries ran out.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `sarif_id`: the upload.
    ///
    /// # Errors
    /// On storage failure.
    pub async fn give_up(&self, repo: RepoId, sarif_id: &str) -> Result<(), StorageError> {
        if let Some(mut upload) = self.env.store().upload(repo, sarif_id).await? {
            if upload.status == UploadStatus::Pending {
                self.fail(&mut upload, vec![format!("{}: internal error, please upload it again.", Self::ERROR_PREFIX)]).await?;
            }
        }
        Ok(())
    }

    async fn read(&self, upload: &Upload) -> Result<Result<SarifLog, String>, StorageError> {
        let limits = self.env.limits();
        let archive = SarifArchive { blobs: self.env.blobs(), max_bytes: limits.max_gzip_bytes };
        let Some(gzip) = archive.get(&upload.blob_oid).await? else {
            return Ok(Err(format!("{}: the uploaded file is no longer stored.", Self::ERROR_PREFIX)));
        };
        let parsed = SarifPayload::gunzip(&gzip, limits)
            .and_then(|doc| SarifLog::parse(&doc, upload.validate))
            .map_err(|r| format!("{}: {}", Self::ERROR_PREFIX, r.message));
        Ok(parsed)
    }

    async fn fail(&self, upload: &mut Upload, errors: Vec<String>) -> Result<IngestOutcome, StorageError> {
        upload.status = UploadStatus::Failed;
        upload.errors = errors.clone();
        self.env.store().update_upload(upload).await?;
        let outcome = CheckOutcome {
            conclusion: CheckConclusion::Failure,
            title: "Analysis could not be processed".into(),
            summary: "Code scanning could not process the uploaded SARIF file.".into(),
            text: String::new(),
            annotations: Vec::new(),
        };
        for run in &upload.check_runs {
            self.env.checks().complete(upload.repo, run.id, &outcome).await?;
        }
        Ok(IngestOutcome::Failed(errors))
    }

    async fn complete_checks(&self, upload: &Upload) -> Result<(), StorageError> {
        let Some(pull) = &upload.pull else { return Ok(()) };
        if upload.check_runs.is_empty() {
            return Ok(());
        }
        let store = self.env.store();
        let analyses: Vec<Analysis> =
            store.analyses(upload.repo).await?.into_iter().filter(|a| upload.analysis_ids.contains(&a.id)).collect();
        let alerts = store.alerts(upload.repo).await?;
        for run in &upload.check_runs {
            let mine: Vec<&Analysis> = analyses.iter().filter(|a| ToolName::canonical(&a.tool.name) == run.name).collect();
            let outcome = PullReview { pull, ref_name: &upload.ref_name }.outcome(&alerts, &mine);
            self.env.checks().complete(upload.repo, run.id, &outcome).await?;
        }
        Ok(())
    }
}

/// Recomputes one configuration's instances from its analyses.
pub struct InstanceSync<'a, S> {
    /// The store.
    pub store: &'a S,
}

impl<S: CodeScanningStore> InstanceSync<'_, S> {
    /// Applies the configuration's analyses to its instances.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `set`: the configuration.
    /// - `now`: the current time, for `updated_at` of changed alerts.
    ///
    /// # Note
    /// Alerts left without instances and without any analysis reporting
    /// them (their analyses were deleted) are deleted.
    ///
    /// # Errors
    /// On storage failure.
    pub async fn apply(&self, repo: RepoId, set: &InstanceSet, now: u64) -> Result<(), StorageError> {
        let all = self.store.analyses(repo).await?;
        let mut analyses: Vec<&Analysis> = all.iter().filter(|a| a.set == *set).collect();
        analyses.sort_by_key(|a| a.order_key());
        for mut alert in self.store.alerts(repo).await? {
            if alert.key.tool != set.tool {
                continue;
            }
            let before = alert.instances.iter().position(|i| i.set == *set);
            let computed = Self::instance(&alert, set, &analyses);
            let old_state = before.map(|i| alert.instances[i].state);
            let changed = match (before, computed) {
                (None, None) => false,
                (Some(i), None) => {
                    alert.instances.remove(i);
                    true
                }
                (None, Some(new)) => {
                    alert.instances.push(new);
                    true
                }
                (Some(i), Some(new)) => {
                    if alert.instances[i] == new {
                        false
                    } else {
                        alert.instances[i] = new;
                        true
                    }
                }
            };
            if !changed {
                continue;
            }
            let new_state = alert.instances.iter().find(|i| i.set == *set).map(|i| i.state);
            if old_state != new_state {
                alert.updated_at = now;
            }
            let reported = all.iter().any(|a| a.results.iter().any(|r| r.alert == alert.number));
            if alert.instances.is_empty() && !reported {
                self.store.delete_alert(repo, alert.number).await?;
            } else {
                self.store.save_alert(&alert).await?;
            }
        }
        Ok(())
    }

    fn instance(alert: &Alert, set: &InstanceSet, analyses: &[&Analysis]) -> Option<Instance> {
        let latest = analyses.last()?;
        let (idx, result) = analyses
            .iter()
            .enumerate()
            .rev()
            .find_map(|(i, a)| a.results.iter().find(|r| r.alert == alert.number).map(|r| (i, r)))?;
        let seen = analyses[idx];
        if idx == analyses.len() - 1 {
            return Some(Instance {
                set: set.clone(),
                state: InstanceState::Open,
                commit_sha: seen.commit_sha.clone(),
                message: result.message.clone(),
                location: result.location.clone(),
                classifications: Vec::new(),
                fixed_at: None,
                analysis_id: seen.id,
                seen_at: seen.created_at,
            });
        }
        let fixed_by = analyses[idx + 1];
        let rule_gone = !latest.rule_ids.is_empty() && !latest.rule_ids.contains(&alert.key.rule_id);
        Some(Instance {
            set: set.clone(),
            state: if rule_gone { InstanceState::Closed } else { InstanceState::Fixed },
            commit_sha: latest.commit_sha.clone(),
            message: result.message.clone(),
            location: result.location.clone(),
            classifications: Vec::new(),
            fixed_at: Some(fixed_by.created_at),
            analysis_id: latest.id,
            seen_at: latest.created_at,
        })
    }
}

/// The check run of a pull request upload.
pub struct PullReview<'a> {
    /// The pull request.
    pub pull: &'a PullContext,
    /// The uploaded ref.
    pub ref_name: &'a str,
}

impl PullReview<'_> {
    /// Annotations per check run, as the checks API accepts in one call.
    pub const MAX_ANNOTATIONS: usize = 50;

    /// The outcome for the analyses of one tool.
    ///
    /// # Parameters:
    /// - `alerts`: the repository's alerts after processing.
    /// - `analyses`: the upload's analyses for the check run's tool.
    ///
    /// # Returns
    /// Failure when a new alert (open on the pull request ref, not open on
    /// the base branch, not dismissed) has error severity or high or
    /// critical security severity; success otherwise. The new alerts are
    /// listed and annotated (untrusted text escaped for markdown).
    pub fn outcome(&self, alerts: &[Alert], analyses: &[&Analysis]) -> CheckOutcome {
        let mut new: Vec<(&Alert, &AnalysisResult)> = Vec::new();
        for a in analyses {
            for r in &a.results {
                let Some(alert) = alerts.iter().find(|x| x.number == r.alert) else { continue };
                let open_here = alert.state_on(self.ref_name) == Some(AlertState::Open);
                let open_on_base = alert.instances_on(&self.pull.base_ref).any(|i| i.state == InstanceState::Open);
                if open_here && !open_on_base && !new.iter().any(|(x, _)| x.number == alert.number) {
                    new.push((alert, r));
                }
            }
        }
        let failing = new
            .iter()
            .filter(|(a, _)| {
                a.rule.severity == Some(RuleSeverity::Error)
                    || a.rule.security_severity.is_some_and(|s| s >= SecuritySeverity::High)
            })
            .count();
        let conclusion = if failing > 0 { CheckConclusion::Failure } else { CheckConclusion::Success };
        let title = match new.len() {
            0 => "No new alerts in code changed by this pull request".to_owned(),
            1 => "1 new alert".to_owned(),
            n => format!("{n} new alerts"),
        };
        let summary = if new.is_empty() {
            "Code scanning found no new alerts.".to_owned()
        } else {
            format!("Code scanning found {} new alert(s), {failing} of them failing the check.", new.len())
        };
        let text = new
            .iter()
            .map(|(a, r)| {
                format!(
                    "- {} at {}:{}",
                    MarkdownText::escape(&a.key.rule_id),
                    MarkdownText::escape(&r.location.path),
                    r.location.start_line
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let annotations = new
            .iter()
            .take(Self::MAX_ANNOTATIONS)
            .map(|(a, r)| CheckAnnotation {
                path: r.location.path.clone(),
                start_line: r.location.start_line,
                end_line: r.location.end_line,
                level: match a.rule.severity {
                    Some(RuleSeverity::Error) => AnnotationLevel::Failure,
                    Some(RuleSeverity::Warning) => AnnotationLevel::Warning,
                    _ => AnnotationLevel::Notice,
                },
                message: r.message.clone(),
                title: if a.rule.name.is_empty() { a.key.rule_id.clone() } else { a.rule.name.clone() },
            })
            .collect();
        CheckOutcome { conclusion, title, summary, text, annotations }
    }
}

/// Escapes untrusted text placed in markdown.
pub struct MarkdownText;

impl MarkdownText {
    /// Backslash-escapes markdown and HTML punctuation.
    ///
    /// # Parameters:
    /// - `s`: the text.
    ///
    /// # Returns
    /// The escaped text, on one line.
    pub fn escape(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        for c in s.chars() {
            match c {
                '\\' | '`' | '*' | '_' | '{' | '}' | '[' | ']' | '(' | ')' | '#' | '+' | '!' | '|' | '<' | '>' | '&' => {
                    out.push('\\');
                    out.push(c);
                }
                '\n' | '\r' => out.push(' '),
                c => out.push(c),
            }
        }
        out
    }
}
