//! Turns parsed SARIF runs into analysis inputs: one group per tool and
//! category, each result resolved to its rule, severity, normalized
//! location and fingerprint.

use std::collections::BTreeMap;

use gitvault_security::severity::{RuleSeverity, SecuritySeverity};

use crate::fingerprint::Fingerprint;
use crate::limits::SarifLimits;
use crate::model::{AlertKey, ResultLocation, RuleInfo, ToolInfo};
use crate::sarif::{Message, Rule, Run, SarifLog, SarifResult};

/// One result ready to be matched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractedResult {
    /// The alert identity.
    pub key: AlertKey,
    /// The rule metadata.
    pub rule: RuleInfo,
    /// The message (untrusted).
    pub message: String,
    /// The primary location.
    pub location: ResultLocation,
}

/// The results of one tool and category in one upload.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunGroup {
    /// The tool.
    pub tool: ToolInfo,
    /// The category.
    pub category: String,
    /// The runs of the upload in this group.
    pub run_indices: Vec<usize>,
    /// Rule ids the tool declared.
    pub rule_ids: Vec<String>,
    /// The kept results.
    pub results: Vec<ExtractedResult>,
    /// Results dropped past the kept count.
    pub dropped: usize,
    /// Errors the tool reported about its own run.
    pub tool_errors: Vec<String>,
}

/// Reads runs.
pub struct RunReader<'a> {
    /// The limits in force.
    pub limits: &'a SarifLimits,
    /// The upload's `checkout_uri`.
    pub checkout_uri: Option<&'a str>,
}

impl RunReader<'_> {
    /// Groups the runs of a document by tool and category.
    ///
    /// # Parameters:
    /// - `log`: the parsed document.
    ///
    /// # Returns
    /// The groups, in order of first appearance. Runs without a tool name
    /// are skipped.
    pub fn groups(&self, log: &SarifLog) -> Vec<RunGroup> {
        let mut groups: Vec<RunGroup> = Vec::new();
        for (index, run) in log.runs.items().iter().enumerate() {
            let name = run.tool.driver.name.trim();
            if name.is_empty() {
                continue;
            }
            let category = Self::category(run);
            let pos = match groups.iter().position(|g| g.tool.name == name && g.category == category) {
                Some(p) => p,
                None => {
                    groups.push(RunGroup { tool: Self::tool(run), category, ..RunGroup::default() });
                    groups.len() - 1
                }
            };
            self.read_run(index, run, &mut groups[pos]);
        }
        groups
    }

    /// `runAutomationDetails.id` up to and including its last `/`; an id
    /// without `/` is the category as a whole; none is the empty category.
    ///
    /// # Parameters:
    /// - `run`: the run.
    ///
    /// # Returns
    /// The category.
    pub fn category(run: &Run) -> String {
        let id = run.automation_details.as_ref().and_then(|d| d.id.as_deref()).unwrap_or("").trim();
        match id.rfind('/') {
            Some(i) => id[..=i].to_owned(),
            None => id.to_owned(),
        }
    }

    fn tool(run: &Run) -> ToolInfo {
        let d = &run.tool.driver;
        ToolInfo {
            name: d.name.trim().to_owned(),
            guid: d.guid.clone().filter(|g| !g.is_empty()),
            version: d.semantic_version.clone().or_else(|| d.version.clone()).filter(|v| !v.is_empty()),
        }
    }

    fn read_run(&self, index: usize, run: &Run, group: &mut RunGroup) {
        group.run_indices.push(index);
        let components = std::iter::once(&run.tool.driver).chain(run.tool.extensions.items());
        for c in components {
            for r in c.rules.items() {
                if !group.rule_ids.contains(&r.id) {
                    group.rule_ids.push(r.id.clone());
                }
            }
        }
        for inv in run.invocations.items() {
            for n in inv.tool_execution_notifications.items() {
                if n.level.as_deref() == Some("error") {
                    let text = n.message.as_ref().and_then(|m| m.text.clone()).unwrap_or_default();
                    group.tool_errors.push(text);
                }
            }
        }
        let mut results: Vec<(u8, ExtractedResult)> = Vec::new();
        for result in run.results.items() {
            if !matches!(result.kind.as_deref(), None | Some("fail")) {
                continue;
            }
            if let Some(r) = self.read_result(run, result, &group.tool.name) {
                results.push(r);
            }
        }
        // The most severe first; the rest past the kept count are dropped.
        results.sort_by_key(|(rank, _)| std::cmp::Reverse(*rank));
        let kept = self.limits.kept_results_per_run;
        if results.len() > kept {
            group.dropped += results.len() - kept;
            results.truncate(kept);
        }
        group.results.extend(results.into_iter().map(|(_, r)| r));
    }

    fn find_rule<'r>(run: &'r Run, result: &SarifResult) -> (Option<String>, Option<&'r Rule>) {
        let reference = result.rule.as_ref();
        let component = match reference.and_then(|r| r.tool_component.as_ref()).and_then(|c| c.index) {
            Some(i) => usize::try_from(i).ok().and_then(|i| run.tool.extensions.items().get(i)),
            None => Some(&run.tool.driver),
        };
        let mut id = result.rule_id.clone().or_else(|| reference.and_then(|r| r.id.clone()));
        let index = reference.and_then(|r| r.index).or(result.rule_index);
        let mut rule = None;
        if let (Some(c), Some(i)) = (component, index.and_then(|i| usize::try_from(i).ok())) {
            rule = c.rules.items().get(i).filter(|r| id.as_ref().is_none_or(|id| *id == r.id));
        }
        if rule.is_none() {
            if let Some(id) = &id {
                rule = std::iter::once(&run.tool.driver)
                    .chain(run.tool.extensions.items())
                    .flat_map(|c| c.rules.items())
                    .find(|r| &r.id == id);
            }
        }
        if id.is_none() {
            id = rule.map(|r| r.id.clone());
        }
        (id.filter(|s| !s.trim().is_empty()), rule)
    }

    fn read_result(&self, run: &Run, result: &SarifResult, tool: &str) -> Option<(u8, ExtractedResult)> {
        let (rule_id, rule) = Self::find_rule(run, result);
        let rule_id = rule_id?;
        let severity = Self::severity(result, rule);
        let security_severity = Self::security_severity(rule);
        let location = self.location(run, result);
        let fingerprint = Fingerprint::of(result, &location);
        let message = Self::message_text(&result.message, rule);
        let info = RuleInfo {
            id: rule_id.clone(),
            name: rule.and_then(|r| r.name.clone()).unwrap_or_default(),
            description: rule.and_then(|r| r.short_description.as_ref()).and_then(|m| m.text.clone()).unwrap_or_default(),
            full_description: rule.and_then(|r| r.full_description.as_ref()).and_then(|m| m.text.clone()).unwrap_or_default(),
            help: rule
                .and_then(|r| r.help.as_ref())
                .and_then(|m| m.markdown.clone().or_else(|| m.text.clone()))
                .unwrap_or_default(),
            help_uri: rule.and_then(|r| r.help_uri.clone()).filter(|u| !u.is_empty()),
            tags: rule
                .and_then(|r| r.properties.as_ref())
                .map(|p| p.tags.items().iter().take(self.limits.kept_tags_per_rule).map(|t| t.0.clone()).collect())
                .unwrap_or_default(),
            severity,
            security_severity,
        };
        let rank = Self::rank(severity, security_severity);
        let key = AlertKey { tool: tool.to_owned(), rule_id, fingerprint };
        Some((rank, ExtractedResult { key, rule: info, message, location }))
    }

    fn rank(severity: Option<RuleSeverity>, security: Option<SecuritySeverity>) -> u8 {
        let s = match severity {
            Some(RuleSeverity::Error) => 3,
            Some(RuleSeverity::Warning) => 2,
            Some(RuleSeverity::Note) => 1,
            None => 0,
        };
        let sec = match security {
            Some(SecuritySeverity::Critical) => 4,
            Some(SecuritySeverity::High) => 3,
            Some(SecuritySeverity::Medium) => 2,
            Some(SecuritySeverity::Low) => 1,
            None => 0,
        };
        sec * 4 + s
    }

    /// The result's level, else the rule's default level, else CodeQL's
    /// `problem.severity`, else `warning`. `none` is no severity.
    fn severity(result: &SarifResult, rule: Option<&Rule>) -> Option<RuleSeverity> {
        let level = result
            .level
            .clone()
            .or_else(|| rule.and_then(|r| r.default_configuration.as_ref()).and_then(|c| c.level.clone()))
            .or_else(|| {
                rule.and_then(|r| r.properties.as_ref()).and_then(|p| p.problem_severity.as_deref()).map(|s| match s {
                    "recommendation" => "note".to_owned(),
                    other => other.to_owned(),
                })
            });
        match level.as_deref() {
            Some("none") => None,
            Some(l) => RuleSeverity::parse(l).or(Some(RuleSeverity::Warning)),
            None => Some(RuleSeverity::Warning),
        }
    }

    /// `security-severity`: 9.0 and up critical, 7.0 high, 4.0 medium,
    /// above 0 low.
    fn security_severity(rule: Option<&Rule>) -> Option<SecuritySeverity> {
        let score = rule.and_then(|r| r.properties.as_ref()).and_then(|p| p.security_severity.as_ref())?.value()?;
        if !score.is_finite() || score <= 0.0 {
            return None;
        }
        Some(if score >= 9.0 {
            SecuritySeverity::Critical
        } else if score >= 7.0 {
            SecuritySeverity::High
        } else if score >= 4.0 {
            SecuritySeverity::Medium
        } else {
            SecuritySeverity::Low
        })
    }

    /// The message text, or the rule's message string for its id with
    /// `{n}` replaced by the arguments.
    fn message_text(message: &Message, rule: Option<&Rule>) -> String {
        if let Some(t) = &message.text {
            return t.clone();
        }
        let template = message
            .id
            .as_ref()
            .and_then(|id| rule.and_then(|r| r.message_strings.as_ref()).and_then(|m| m.get(id)))
            .and_then(|m| m.text.clone())
            .unwrap_or_default();
        let mut out = template;
        for (i, arg) in message.arguments.items().iter().enumerate() {
            out = out.replace(&format!("{{{i}}}"), &arg.0);
        }
        out
    }

    fn location(&self, run: &Run, result: &SarifResult) -> ResultLocation {
        let Some(physical) = result.locations.items().first().and_then(|l| l.physical_location.as_ref()) else {
            return ResultLocation::default();
        };
        let artifact = physical.artifact_location.as_ref();
        let by_index = artifact
            .and_then(|a| a.index)
            .and_then(|i| usize::try_from(i).ok())
            .and_then(|i| run.artifacts.items().get(i))
            .and_then(|a| a.location.as_ref());
        let uri = artifact.and_then(|a| a.uri.as_deref()).or_else(|| by_index.and_then(|a| a.uri.as_deref())).unwrap_or("");
        let path = ArtifactPath::normalize(uri, self.checkout_uri);
        let region = physical.region.as_ref();
        let num = |v: Option<i64>| v.and_then(|n| u64::try_from(n).ok()).unwrap_or(0);
        let start_line = num(region.and_then(|r| r.start_line)).max(1);
        let start_column = num(region.and_then(|r| r.start_column)).max(1);
        let end_line = num(region.and_then(|r| r.end_line)).max(start_line);
        let end_column = region.and_then(|r| r.end_column).and_then(|n| u64::try_from(n).ok()).unwrap_or(start_column);
        ResultLocation { path, start_line, end_line, start_column, end_column }
    }
}

/// Artifact URIs as repository-relative paths. Text only: the result is
/// never used to open, stat or fetch anything.
pub struct ArtifactPath;

impl ArtifactPath {
    /// Normalizes an artifact URI.
    ///
    /// # Parameters:
    /// - `uri`: the SARIF `artifactLocation.uri`.
    /// - `checkout_uri`: the upload's `checkout_uri`, stripped from absolute
    ///   paths under it.
    ///
    /// # Returns
    /// The path: percent-decoded, `file://` and the checkout prefix removed,
    /// leading `./` removed. Other URIs are kept as given.
    pub fn normalize(uri: &str, checkout_uri: Option<&str>) -> String {
        let decoded = Self::percent_decode(uri.trim());
        let mut path = decoded.strip_prefix("file://").map(str::to_owned).unwrap_or(decoded);
        if let Some(base) = checkout_uri.map(|b| Self::percent_decode(b.trim())) {
            let base = base.strip_prefix("file://").unwrap_or(&base);
            let base = if base.ends_with('/') { base.to_owned() } else { format!("{base}/") };
            if base.len() > 1 {
                if let Some(rest) = path.strip_prefix(base.as_str()) {
                    path = rest.to_owned();
                }
            }
        }
        while let Some(rest) = path.strip_prefix("./") {
            path = rest.to_owned();
        }
        path
    }

    fn percent_decode(s: &str) -> String {
        let b = s.as_bytes();
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' && i + 2 < b.len() {
                let hex = |c: u8| (c as char).to_digit(16);
                if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                    out.push((h * 16 + l) as u8);
                    i += 3;
                    continue;
                }
            }
            out.push(b[i]);
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }
}

/// Distinct rule ids, for counting.
pub struct RuleCount;

impl RuleCount {
    /// The number of distinct rules a group declared or reported.
    ///
    /// # Parameters:
    /// - `group`: the group.
    ///
    /// # Returns
    /// The count.
    pub fn of(group: &RunGroup) -> u64 {
        let mut seen: BTreeMap<&str, ()> = BTreeMap::new();
        for id in &group.rule_ids {
            seen.insert(id, ());
        }
        for r in &group.results {
            seen.insert(&r.key.rule_id, ());
        }
        seen.len() as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn groups(doc: &str, checkout: Option<&str>) -> Vec<RunGroup> {
        let log = SarifLog::parse(doc.as_bytes(), false).unwrap();
        RunReader { limits: &SarifLimits::default(), checkout_uri: checkout }.groups(&log)
    }

    #[test]
    fn categories_come_from_automation_details() {
        let doc = r#"{"version":"2.1.0","runs":[
            {"tool":{"driver":{"name":"T"}},"automationDetails":{"id":"lang:js/2024-01-01"}},
            {"tool":{"driver":{"name":"T"}},"automationDetails":{"id":"nightly"}},
            {"tool":{"driver":{"name":"T"}}},
            {"tool":{"driver":{"name":"U"}}},
            {"tool":{"driver":{"name":"T"}},"automationDetails":{"id":"lang:js/2024-01-02"}}
        ]}"#;
        let g = groups(doc, None);
        let keys: Vec<(&str, &str, Vec<usize>)> =
            g.iter().map(|g| (g.tool.name.as_str(), g.category.as_str(), g.run_indices.clone())).collect();
        assert_eq!(
            keys,
            vec![("T", "lang:js/", vec![0, 4]), ("T", "nightly", vec![1]), ("T", "", vec![2]), ("U", "", vec![3])]
        );
    }

    #[test]
    fn results_resolve_rules_severity_and_paths() {
        let doc = r#"{"version":"2.1.0","runs":[{"tool":{"driver":{"name":"T","semanticVersion":"1.2.3","rules":[
              {"id":"js/xss","name":"Xss","shortDescription":{"text":"XSS"},"help":{"text":"t","markdown":"<b>m</b>"},
               "defaultConfiguration":{"level":"error"},"properties":{"tags":["security"],"security-severity":"7.8"},
               "messageStrings":{"m1":{"text":"Value {0} flows to {1}"}}}]}},
            "results":[
              {"ruleIndex":0,"message":{"id":"m1","arguments":["a","b"]},
               "locations":[{"physicalLocation":{"artifactLocation":{"uri":"file:///work/src/a%20b.js"},"region":{"startLine":3,"startColumn":2,"endColumn":9}}}]},
              {"ruleId":"other","level":"note","kind":"pass","message":{"text":"ignored"}},
              {"message":{"text":"no rule"}}
            ]}]}"#;
        let g = groups(doc, Some("file:///work"));
        assert_eq!(g[0].tool.version.as_deref(), Some("1.2.3"));
        assert_eq!(g[0].results.len(), 1);
        let r = &g[0].results[0];
        assert_eq!(r.key.rule_id, "js/xss");
        assert_eq!(r.message, "Value a flows to b");
        assert_eq!(r.rule.severity, Some(RuleSeverity::Error));
        assert_eq!(r.rule.security_severity, Some(SecuritySeverity::High));
        assert_eq!(r.rule.help, "<b>m</b>");
        assert_eq!(r.location, ResultLocation { path: "src/a b.js".into(), start_line: 3, end_line: 3, start_column: 2, end_column: 9 });
        assert_eq!(RuleCount::of(&g[0]), 1);
    }

    #[test]
    fn the_most_severe_results_are_kept() {
        let mut results = Vec::new();
        for i in 0..6 {
            let level = if i % 3 == 0 { "error" } else { "note" };
            results.push(format!(r#"{{"ruleId":"r{i}","level":"{level}","message":{{"text":"m"}}}}"#));
        }
        let doc = format!(r#"{{"version":"2.1.0","runs":[{{"tool":{{"driver":{{"name":"T"}}}},"results":[{}]}}]}}"#, results.join(","));
        let log = SarifLog::parse(doc.as_bytes(), false).unwrap();
        let limits = SarifLimits { kept_results_per_run: 2, ..SarifLimits::default() };
        let g = RunReader { limits: &limits, checkout_uri: None }.groups(&log);
        let ids: Vec<&str> = g[0].results.iter().map(|r| r.key.rule_id.as_str()).collect();
        assert_eq!(ids, vec!["r0", "r3"]);
        assert_eq!(g[0].dropped, 4);
    }

    #[test]
    fn paths_are_text_only() {
        assert_eq!(ArtifactPath::normalize("./src/../../etc/passwd", None), "src/../../etc/passwd");
        assert_eq!(ArtifactPath::normalize("https://example.invalid/x", None), "https://example.invalid/x");
        assert_eq!(ArtifactPath::normalize("file:///other/a.js", Some("file:///work/")), "/other/a.js");
        assert_eq!(ArtifactPath::normalize("bad%zzescape%", None), "bad%zzescape%");
    }
}
