//! A strict, bounded reader for the parts of SARIF 2.1.0 code scanning uses.
//!
//! - Only the fields below are read; anything else is skipped. serde_json's
//!   recursion limit (128 levels) bounds nesting, also inside skipped values,
//!   and none of these types is recursive.
//! - Every array is a [`Capped`] list: the parser fails as soon as an array
//!   grows past its maximum ([`SarifLimits`]), before reading the rest.
//! - Text (messages, rule help in markdown or HTML, URIs) is kept as given:
//!   it is untrusted, never rendered or fetched here, and URIs are never used
//!   to open files.

use std::collections::BTreeMap;
use std::fmt;
use std::marker::PhantomData;

use serde::de::{self, Deserializer, SeqAccess, Visitor};
use serde::Deserialize;

use crate::limits::SarifLimits;
use crate::payload::Rejection;

/// What a [`Capped`] list holds, for its error message.
pub trait CappedItem {
    /// The plural noun, for example `"results"`.
    const WHAT: &'static str;
}

/// A list that refuses more than `N` items while it is parsed.
#[derive(Clone, Debug, PartialEq)]
pub struct Capped<T, const N: usize>(pub Vec<T>);

impl<T, const N: usize> Default for Capped<T, N> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T, const N: usize> Capped<T, N> {
    /// The items.
    ///
    /// # Returns
    /// A slice over the items.
    pub fn items(&self) -> &[T] {
        &self.0
    }
}

struct CappedVisitor<T, const N: usize>(PhantomData<T>);

impl<'de, T: Deserialize<'de> + CappedItem, const N: usize> Visitor<'de> for CappedVisitor<T, N> {
    type Value = Capped<T, N>;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "an array of at most {N} {}", T::WHAT)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0).min(N).min(1024));
        while let Some(item) = seq.next_element::<T>()? {
            if out.len() == N {
                return Err(de::Error::custom(format!("too many {} (the limit is {N})", T::WHAT)));
            }
            out.push(item);
        }
        Ok(Capped(out))
    }
}

impl<'de, T: Deserialize<'de> + CappedItem, const N: usize> Deserialize<'de> for Capped<T, N> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_seq(CappedVisitor::<T, N>(PhantomData))
    }
}

impl<T, const N: usize> Capped<T, N> {
    /// Reads a capped list that may be `null` (read as empty), for
    /// `#[serde(deserialize_with = "Capped::nullable")]`.
    ///
    /// # Parameters:
    /// - `d`: the deserializer.
    ///
    /// # Returns
    /// The list.
    ///
    /// # Errors
    /// When the value is neither `null` nor an array of at most `N` items.
    pub fn nullable<'de, D: Deserializer<'de>>(d: D) -> Result<Self, D::Error>
    where
        T: Deserialize<'de> + CappedItem,
    {
        Ok(Option::<Self>::deserialize(d)?.unwrap_or_default())
    }
}

const OTHER: usize = SarifLimits::MAX_OTHER_ITEMS;

/// `sarifLog`.
#[derive(Clone, Debug, Deserialize)]
pub struct SarifLog {
    /// Must be `"2.1.0"`.
    pub version: Option<String>,
    /// The runs.
    #[serde(deserialize_with = "Capped::nullable", default)]
    pub runs: Capped<Run, { SarifLimits::MAX_RUNS }>,
}

/// `run`.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    /// The tool.
    pub tool: Tool,
    /// The results (`null` and absent are no results).
    #[serde(deserialize_with = "Capped::nullable", default)]
    pub results: Capped<SarifResult, { SarifLimits::MAX_RESULTS_PER_RUN }>,
    /// `runAutomationDetails`: its `id` gives the category.
    pub automation_details: Option<AutomationDetails>,
    /// Artifacts, for locations that refer to one by index.
    #[serde(deserialize_with = "Capped::nullable", default)]
    pub artifacts: Capped<Artifact, OTHER>,
    /// Invocations, for execution failures.
    #[serde(deserialize_with = "Capped::nullable", default)]
    pub invocations: Capped<Invocation, OTHER>,
}

impl CappedItem for Run {
    const WHAT: &'static str = "runs";
}

/// `tool`.
#[derive(Clone, Debug, Deserialize)]
pub struct Tool {
    /// The driver.
    pub driver: ToolComponent,
    /// Extensions (query packs), which may carry rules too.
    #[serde(deserialize_with = "Capped::nullable", default)]
    pub extensions: Capped<ToolComponent, { SarifLimits::MAX_EXTENSIONS_PER_RUN }>,
}

/// `toolComponent`.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolComponent {
    /// The tool's name.
    pub name: String,
    /// A stable GUID for the tool.
    pub guid: Option<String>,
    /// Its version.
    pub version: Option<String>,
    /// Its semantic version.
    pub semantic_version: Option<String>,
    /// The rules (`reportingDescriptor`s).
    #[serde(deserialize_with = "Capped::nullable", default)]
    pub rules: Capped<Rule, { SarifLimits::MAX_RULES_PER_RUN }>,
}

impl CappedItem for ToolComponent {
    const WHAT: &'static str = "tool extensions";
}

/// `reportingDescriptor`, as a rule.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    /// The rule id.
    pub id: String,
    /// A readable name.
    pub name: Option<String>,
    /// One line.
    pub short_description: Option<Message>,
    /// The full description.
    pub full_description: Option<Message>,
    /// Help text and markdown (untrusted).
    pub help: Option<Message>,
    /// A help URI (stored, never fetched).
    pub help_uri: Option<String>,
    /// The default severity.
    pub default_configuration: Option<Configuration>,
    /// Message templates by id.
    pub message_strings: Option<BTreeMap<String, Message>>,
    /// Tags, precision, security severity.
    pub properties: Option<RuleProperties>,
}

impl CappedItem for Rule {
    const WHAT: &'static str = "rules";
}

/// `reportingConfiguration`.
#[derive(Clone, Debug, Deserialize)]
pub struct Configuration {
    /// `none`, `note`, `warning` or `error`.
    pub level: Option<String>,
}

/// A rule's property bag (the keys code scanning reads).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct RuleProperties {
    /// Tags.
    #[serde(deserialize_with = "Capped::nullable", default)]
    pub tags: Capped<Tag, { SarifLimits::MAX_TAGS_PER_RULE }>,
    /// Precision.
    pub precision: Option<String>,
    /// A CVSS-like score, as a string or a number.
    #[serde(rename = "security-severity")]
    pub security_severity: Option<ScoreValue>,
    /// CodeQL's problem severity (`error`, `warning`, `recommendation`).
    #[serde(rename = "problem.severity")]
    pub problem_severity: Option<String>,
}

/// One tag.
#[derive(Clone, Debug, Deserialize)]
#[serde(transparent)]
pub struct Tag(pub String);

impl CappedItem for Tag {
    const WHAT: &'static str = "tags";
}

/// A score written as a string (`"7.5"`) or a number.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum ScoreValue {
    /// A number.
    Number(f64),
    /// A string.
    Text(String),
}

impl ScoreValue {
    /// The score.
    ///
    /// # Returns
    /// The number, or `None` when the string is not a number.
    pub fn value(&self) -> Option<f64> {
        match self {
            ScoreValue::Number(n) => Some(*n),
            ScoreValue::Text(s) => s.trim().parse().ok(),
        }
    }
}

/// `message` / `multiformatMessageString`.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Message {
    /// Plain text.
    pub text: Option<String>,
    /// Markdown (untrusted, stored as is).
    pub markdown: Option<String>,
    /// A message template id in the rule's `messageStrings`.
    pub id: Option<String>,
    /// Template arguments.
    #[serde(deserialize_with = "Capped::nullable", default)]
    pub arguments: Capped<Argument, OTHER>,
}

/// One template argument.
#[derive(Clone, Debug, Deserialize)]
#[serde(transparent)]
pub struct Argument(pub String);

impl CappedItem for Argument {
    const WHAT: &'static str = "message arguments";
}

/// `runAutomationDetails`.
#[derive(Clone, Debug, Deserialize)]
pub struct AutomationDetails {
    /// `category/run-id`.
    pub id: Option<String>,
}

/// `artifact`.
#[derive(Clone, Debug, Deserialize)]
pub struct Artifact {
    /// Where it is.
    pub location: Option<ArtifactLocation>,
}

impl CappedItem for Artifact {
    const WHAT: &'static str = "artifacts";
}

/// `invocation`.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Invocation {
    /// Whether the tool finished.
    pub execution_successful: Option<bool>,
    /// Errors and warnings the tool reported about its own run.
    #[serde(deserialize_with = "Capped::nullable", default)]
    pub tool_execution_notifications: Capped<Notification, OTHER>,
}

impl CappedItem for Invocation {
    const WHAT: &'static str = "invocations";
}

/// `notification`.
#[derive(Clone, Debug, Deserialize)]
pub struct Notification {
    /// `none`, `note`, `warning` or `error`.
    pub level: Option<String>,
    /// What happened.
    pub message: Option<Message>,
}

impl CappedItem for Notification {
    const WHAT: &'static str = "notifications";
}

/// `result`.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SarifResult {
    /// The rule id.
    pub rule_id: Option<String>,
    /// The rule's index in the driver's rules.
    pub rule_index: Option<i64>,
    /// A rule reference.
    pub rule: Option<RuleReference>,
    /// `none`, `note`, `warning` or `error`.
    pub level: Option<String>,
    /// `fail`, `pass`, ... (only failures are alerts).
    pub kind: Option<String>,
    /// The message.
    #[serde(default)]
    pub message: Message,
    /// Where.
    #[serde(deserialize_with = "Capped::nullable", default)]
    pub locations: Capped<Location, { SarifLimits::MAX_LOCATIONS_PER_RESULT }>,
    /// Stable partial fingerprints (`primaryLocationLineHash`, ...).
    pub partial_fingerprints: Option<BTreeMap<String, String>>,
    /// Full fingerprints.
    pub fingerprints: Option<BTreeMap<String, String>>,
    /// Data flow paths.
    #[serde(deserialize_with = "Capped::nullable", default)]
    pub code_flows: Capped<CodeFlow, OTHER>,
}

impl CappedItem for SarifResult {
    const WHAT: &'static str = "results";
}

/// `reportingDescriptorReference`.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleReference {
    /// The rule id.
    pub id: Option<String>,
    /// The rule's index in its component.
    pub index: Option<i64>,
    /// The component (an extension) holding the rule.
    pub tool_component: Option<ToolComponentReference>,
}

/// `toolComponentReference`.
#[derive(Clone, Debug, Deserialize)]
pub struct ToolComponentReference {
    /// The extension's index.
    pub index: Option<i64>,
    /// Its name.
    pub name: Option<String>,
}

/// `location`.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Location {
    /// The file and region.
    pub physical_location: Option<PhysicalLocation>,
}

impl CappedItem for Location {
    const WHAT: &'static str = "locations";
}

/// `physicalLocation`.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicalLocation {
    /// The file.
    pub artifact_location: Option<ArtifactLocation>,
    /// The lines and columns.
    pub region: Option<Region>,
}

/// `artifactLocation`.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactLocation {
    /// The URI (a path; never opened or fetched).
    pub uri: Option<String>,
    /// A base id such as `%SRCROOT%`.
    pub uri_base_id: Option<String>,
    /// An index into the run's artifacts.
    pub index: Option<i64>,
}

/// `region`.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Region {
    /// First line (1-based).
    pub start_line: Option<i64>,
    /// First column (1-based).
    pub start_column: Option<i64>,
    /// Last line.
    pub end_line: Option<i64>,
    /// Column after the last character.
    pub end_column: Option<i64>,
}

/// `codeFlow`.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeFlow {
    /// Its thread flows.
    #[serde(deserialize_with = "Capped::nullable", default)]
    pub thread_flows: Capped<ThreadFlow, OTHER>,
}

impl CappedItem for CodeFlow {
    const WHAT: &'static str = "code flows";
}

/// `threadFlow`.
#[derive(Clone, Debug, Deserialize)]
pub struct ThreadFlow {
    /// Its steps.
    #[serde(deserialize_with = "Capped::nullable", default)]
    pub locations: Capped<ThreadFlowLocation, { SarifLimits::MAX_THREAD_FLOW_LOCATIONS }>,
}

impl CappedItem for ThreadFlow {
    const WHAT: &'static str = "thread flows";
}

/// `threadFlowLocation`.
#[derive(Clone, Debug, Deserialize)]
pub struct ThreadFlowLocation {
    /// The step's location.
    pub location: Option<Location>,
}

impl CappedItem for ThreadFlowLocation {
    const WHAT: &'static str = "thread flow locations";
}

impl SarifLog {
    /// Parses and validates a document.
    ///
    /// # Parameters:
    /// - `document`: the decompressed bytes.
    /// - `strict`: the upload's `validate` flag: also require every result
    ///   to name a rule and carry a message, and every level to be a SARIF
    ///   level.
    ///
    /// # Returns
    /// The document.
    ///
    /// # Errors
    /// 400 `Invalid SARIF document: ...` when the JSON does not parse into
    /// SARIF, an array exceeds its maximum, the version is not 2.1.0 or a
    /// result has more thread flow locations than allowed; 400 `No valid
    /// runs found.` when no run names a tool.
    pub fn parse(document: &[u8], strict: bool) -> Result<SarifLog, Rejection> {
        let log: SarifLog = serde_json::from_slice(document).map_err(Rejection::invalid)?;
        match log.version.as_deref() {
            Some("2.1.0") => {}
            Some(v) => return Err(Rejection::invalid(format!("SARIF version {v:?} is not supported, expected \"2.1.0\""))),
            None => return Err(Rejection::invalid("missing field `version`")),
        }
        for (r, run) in log.runs.items().iter().enumerate() {
            for (i, result) in run.results.items().iter().enumerate() {
                let steps: usize =
                    result.code_flows.items().iter().flat_map(|c| c.thread_flows.items()).map(|t| t.locations.items().len()).sum();
                if steps > SarifLimits::MAX_THREAD_FLOW_LOCATIONS {
                    return Err(Rejection::invalid(format!(
                        "/runs/{r}/results/{i}: too many thread flow locations (the limit is {})",
                        SarifLimits::MAX_THREAD_FLOW_LOCATIONS
                    )));
                }
                if strict {
                    Self::strict_result(r, i, result)?;
                }
            }
        }
        if log.tool_names().is_empty() {
            return Err(Rejection::no_runs());
        }
        Ok(log)
    }

    fn strict_result(r: usize, i: usize, result: &SarifResult) -> Result<(), Rejection> {
        let at = |what: &str| Rejection::invalid(format!("/runs/{r}/results/{i}: {what}"));
        let named = result.rule_id.is_some() || result.rule.as_ref().is_some_and(|x| x.id.is_some() || x.index.is_some()) || result.rule_index.is_some();
        if !named {
            return Err(at("a result must identify its rule"));
        }
        if result.message.text.is_none() && result.message.id.is_none() {
            return Err(at("a result message needs text or an id"));
        }
        if let Some(level) = &result.level {
            if !["none", "note", "warning", "error"].contains(&level.as_str()) {
                return Err(at(&format!("{level:?} is not a valid level")));
            }
        }
        Ok(())
    }

    /// The distinct tool names of the runs, in order (`run[:name]`).
    ///
    /// # Returns
    /// The non-empty driver names.
    pub fn tool_names(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for run in self.runs.items() {
            let name = run.tool.driver.name.trim();
            if !name.is_empty() && !out.iter().any(|n| n == name) {
                out.push(name.to_owned());
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimal_document() {
        let doc = br#"{"version":"2.1.0","runs":[{"tool":{"driver":{"name":"Scanner"}},"results":[]}]}"#;
        let log = SarifLog::parse(doc, false).unwrap();
        assert_eq!(log.tool_names(), vec!["Scanner".to_owned()]);
    }

    #[test]
    fn wrong_version_and_missing_runs_are_invalid() {
        let e = SarifLog::parse(br#"{"version":"2.0.0","runs":[]}"#, false).unwrap_err();
        assert!(e.message.starts_with("Invalid SARIF document: SARIF version"), "{e:?}");
        let e = SarifLog::parse(br#"{"version":"2.1.0","runs":[]}"#, false).unwrap_err();
        assert_eq!(e, Rejection::no_runs());
        let e = SarifLog::parse(br#"[1,2]"#, false).unwrap_err();
        assert_eq!(e.status, 400);
    }

    #[test]
    fn arrays_past_their_maximum_are_refused() {
        let run = r#"{"tool":{"driver":{"name":"S"}}}"#;
        let runs = vec![run; SarifLimits::MAX_RUNS + 1].join(",");
        let doc = format!(r#"{{"version":"2.1.0","runs":[{runs}]}}"#);
        let e = SarifLog::parse(doc.as_bytes(), false).unwrap_err();
        assert!(e.message.contains("too many runs (the limit is 20)"), "{e:?}");

        let tags = vec!["\"t\""; SarifLimits::MAX_TAGS_PER_RULE + 1].join(",");
        let doc = format!(
            r#"{{"version":"2.1.0","runs":[{{"tool":{{"driver":{{"name":"S","rules":[{{"id":"r","properties":{{"tags":[{tags}]}}}}]}}}}}}]}}"#
        );
        let e = SarifLog::parse(doc.as_bytes(), false).unwrap_err();
        assert!(e.message.contains("too many tags"), "{e:?}");
    }

    #[test]
    fn too_many_results_in_a_run_are_refused() {
        let result = r#"{"ruleId":"r","message":{"text":"m"}}"#;
        let results = vec![result; SarifLimits::MAX_RESULTS_PER_RUN + 1].join(",");
        let doc = format!(r#"{{"version":"2.1.0","runs":[{{"tool":{{"driver":{{"name":"S"}}}},"results":[{results}]}}]}}"#);
        let e = SarifLog::parse(doc.as_bytes(), false).unwrap_err();
        assert!(e.message.contains("too many results (the limit is 25000)"), "{e:?}");
    }

    #[test]
    fn deep_nesting_does_not_overflow_the_stack() {
        // Unknown members are skipped without recursion; nesting inside a
        // known member hits the parser's depth limit.
        let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
        let doc = format!(r#"{{"version":"2.1.0","runs":[{{"tool":{{"driver":{{"name":"S"}}}},"properties":{deep}}}]}}"#);
        assert!(SarifLog::parse(doc.as_bytes(), false).is_ok());
        let deep = format!("{}{}", "{\"a\":".repeat(100_000), "}".repeat(100_000));
        let doc = format!(r#"{{"version":"2.1.0","runs":[{{"tool":{{"driver":{{"name":"S","rules":[{deep}]}}}}}}]}}"#);
        assert!(SarifLog::parse(doc.as_bytes(), false).is_err());
    }

    #[test]
    fn strict_mode_needs_rules_and_messages() {
        let doc = br#"{"version":"2.1.0","runs":[{"tool":{"driver":{"name":"S"}},"results":[{"message":{"text":"m"}}]}]}"#;
        assert!(SarifLog::parse(doc, false).is_ok());
        let e = SarifLog::parse(doc, true).unwrap_err();
        assert_eq!(e.message, "Invalid SARIF document: /runs/0/results/0: a result must identify its rule");
    }

    #[test]
    fn scores_parse_from_strings_and_numbers() {
        assert_eq!(ScoreValue::Text(" 7.5 ".into()).value(), Some(7.5));
        assert_eq!(ScoreValue::Number(9.1).value(), Some(9.1));
        assert_eq!(ScoreValue::Text("high".into()).value(), None);
    }
}
