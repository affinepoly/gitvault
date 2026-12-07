//! `on:`: which events start a workflow, with their filters.

use std::collections::BTreeMap;

use crate::error::WorkflowError;
use crate::glob::PatternList;
use crate::value::Value;
use crate::yaml::{Node, NodeKind};

/// Most `workflow_dispatch` inputs a workflow may declare.
pub const MAX_DISPATCH_INPUTS: usize = 25;

/// An event that may start a workflow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TriggerEvent {
    /// A push of a branch or tag.
    Push {
        /// The full ref name (`refs/heads/x` or `refs/tags/x`).
        ref_name: String,
        /// Paths changed by the push; `None` when unknown (path filters then
        /// do not exclude the run).
        changed_paths: Option<Vec<String>>,
    },
    /// Pull request activity.
    PullRequest {
        /// `pull_request_target` rather than `pull_request`.
        target: bool,
        /// The activity type (`opened`, `synchronize`, ...).
        action: String,
        /// The base branch name (without `refs/heads/`).
        base_ref: String,
        /// Paths changed by the pull request, when known.
        changed_paths: Option<Vec<String>>,
    },
    /// A manual `workflow_dispatch`.
    WorkflowDispatch,
    /// A schedule tick for one cron expression.
    Schedule {
        /// The cron expression that fired.
        cron: String,
    },
}

/// Branch, tag and path filters of a `push` trigger.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PushFilter {
    /// `branches` (`ignore` false) or `branches-ignore` (`ignore` true).
    pub branches: Option<(PatternList, bool)>,
    /// `tags` or `tags-ignore`.
    pub tags: Option<(PatternList, bool)>,
    /// `paths` or `paths-ignore`.
    pub paths: Option<(PatternList, bool)>,
}

/// Types, base branch and path filters of a pull request trigger.
#[derive(Clone, Debug, PartialEq)]
pub struct PullRequestFilter {
    /// Activity types that start the workflow.
    pub types: Vec<String>,
    /// `branches` or `branches-ignore`, on the base branch.
    pub branches: Option<(PatternList, bool)>,
    /// `paths` or `paths-ignore`.
    pub paths: Option<(PatternList, bool)>,
}

/// The type of a `workflow_dispatch` input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputType {
    /// Free text.
    String,
    /// `true` or `false`.
    Boolean,
    /// One of `options`.
    Choice,
    /// A number.
    Number,
    /// An environment name.
    Environment,
}

/// One `workflow_dispatch` input.
#[derive(Clone, Debug, PartialEq)]
pub struct DispatchInput {
    /// The input name.
    pub name: String,
    /// The description.
    pub description: Option<String>,
    /// Whether a value must be given (or defaulted).
    pub required: bool,
    /// The default value, if any.
    pub default: Option<Value>,
    /// The type.
    pub input_type: InputType,
    /// The allowed values of a choice.
    pub options: Vec<String>,
}

/// One `on:` entry.
#[derive(Clone, Debug, PartialEq)]
pub enum TriggerDef {
    /// `push`.
    Push(PushFilter),
    /// `pull_request` (`target` false) or `pull_request_target` (true).
    PullRequest {
        /// `pull_request_target`.
        target: bool,
        /// Its filters.
        filter: PullRequestFilter,
    },
    /// `workflow_dispatch` with its inputs.
    WorkflowDispatch(Vec<DispatchInput>),
    /// `schedule` with its cron expressions.
    Schedule(Vec<String>),
    /// `workflow_call` (reusable workflows; parsed, not run).
    WorkflowCall,
    /// Any other event name.
    Other(String),
}

/// A workflow's `on:` value.
#[derive(Clone, Debug, PartialEq)]
pub struct Triggers {
    /// The events, in file order.
    pub events: Vec<TriggerDef>,
}

impl Triggers {
    /// Reads `on:` in any of its forms: one event name, a list, or a
    /// mapping of event names to their configuration.
    ///
    /// # Parameters:
    /// - `node`: the `on:` value.
    ///
    /// # Returns
    /// The triggers.
    ///
    /// # Errors
    /// Malformed filters (including both `branches` and `branches-ignore`),
    /// invalid patterns, cron expressions or dispatch inputs.
    pub fn from_node(node: &Node) -> Result<Self, WorkflowError> {
        let mut events = Vec::new();
        match &node.kind {
            NodeKind::String(name) => events.push(Self::event(name, None, node)?),
            NodeKind::Sequence(items) => {
                for item in items {
                    let name = item.expect_string("on")?;
                    events.push(Self::event(&name, None, item)?);
                }
            }
            NodeKind::Mapping(m) => {
                for (name, cfg) in m {
                    events.push(Self::event(name, Some(cfg), cfg)?);
                }
            }
            _ => return Err(node.error("Unexpected value for 'on'")),
        }
        if events.is_empty() {
            return Err(node.error("No event triggers defined in 'on'"));
        }
        Ok(Self { events })
    }

    fn event(name: &str, cfg: Option<&Node>, at: &Node) -> Result<TriggerDef, WorkflowError> {
        let cfg = cfg.filter(|c| !matches!(c.kind, NodeKind::Null));
        let map = match cfg {
            None => None,
            Some(c) if name == "schedule" || c.as_mapping().is_some() => c.as_mapping(),
            Some(c) => return Err(c.error(format!("Unexpected value for '{name}'"))),
        };
        Ok(match name {
            "push" => {
                let m = map.unwrap_or(&[]);
                Self::only_keys(
                    m,
                    &[
                        "branches",
                        "branches-ignore",
                        "tags",
                        "tags-ignore",
                        "paths",
                        "paths-ignore",
                    ],
                )?;
                TriggerDef::Push(PushFilter {
                    branches: Self::filter(m, "branches", at)?,
                    tags: Self::filter(m, "tags", at)?,
                    paths: Self::filter(m, "paths", at)?,
                })
            }
            "pull_request" | "pull_request_target" => {
                let m = map.unwrap_or(&[]);
                Self::only_keys(
                    m,
                    &[
                        "types",
                        "branches",
                        "branches-ignore",
                        "paths",
                        "paths-ignore",
                    ],
                )?;
                let types = match m.iter().find(|(k, _)| k == "types") {
                    Some((_, v)) => Self::strings(v, "types")?,
                    None => vec!["opened".into(), "synchronize".into(), "reopened".into()],
                };
                TriggerDef::PullRequest {
                    target: name == "pull_request_target",
                    filter: PullRequestFilter {
                        types,
                        branches: Self::filter(m, "branches", at)?,
                        paths: Self::filter(m, "paths", at)?,
                    },
                }
            }
            "workflow_dispatch" => {
                let m = map.unwrap_or(&[]);
                Self::only_keys(m, &["inputs"])?;
                let inputs = match m.iter().find(|(k, _)| k == "inputs") {
                    Some((_, v)) => DispatchInput::parse_all(v)?,
                    None => Vec::new(),
                };
                TriggerDef::WorkflowDispatch(inputs)
            }
            "schedule" => {
                let items = cfg
                    .and_then(Node::as_sequence)
                    .ok_or_else(|| at.error("'schedule' must be a list of cron entries"))?;
                let mut crons = Vec::new();
                for item in items {
                    let cron = item
                        .get("cron")
                        .ok_or_else(|| item.error("A schedule entry needs 'cron'"))?
                        .expect_string("cron")?;
                    Self::validate_cron(&cron).map_err(|m| item.error(m))?;
                    crons.push(cron);
                }
                TriggerDef::Schedule(crons)
            }
            "workflow_call" => TriggerDef::WorkflowCall,
            other => TriggerDef::Other(other.to_string()),
        })
    }

    fn only_keys(m: &[(String, Node)], allowed: &[&str]) -> Result<(), WorkflowError> {
        match m.iter().find(|(k, _)| !allowed.contains(&k.as_str())) {
            Some((k, v)) => Err(v.error(format!("Unexpected value '{k}'"))),
            None => Ok(()),
        }
    }

    fn strings(node: &Node, what: &str) -> Result<Vec<String>, WorkflowError> {
        match &node.kind {
            NodeKind::Sequence(items) => items.iter().map(|i| i.expect_string(what)).collect(),
            _ => Ok(vec![node.expect_string(what)?]),
        }
    }

    fn filter(
        m: &[(String, Node)],
        key: &str,
        at: &Node,
    ) -> Result<Option<(PatternList, bool)>, WorkflowError> {
        let ignore_key = format!("{key}-ignore");
        let plain = m.iter().find(|(k, _)| k == key);
        let ignore = m.iter().find(|(k, _)| *k == ignore_key);
        match (plain, ignore) {
            (Some(_), Some((_, v))) => Err(v.error(format!(
                "'{key}' and '{ignore_key}' cannot both be used for the same event"
            ))),
            (Some((_, v)), None) => Ok(Some((
                PatternList::new(&Self::strings(v, key)?).map_err(|e| v.error(e.message()))?,
                false,
            ))),
            (None, Some((_, v))) => Ok(Some((
                PatternList::new(&Self::strings(v, &ignore_key)?)
                    .map_err(|e| v.error(e.message()))?,
                true,
            ))),
            (None, None) => {
                let _ = at;
                Ok(None)
            }
        }
    }

    /// Checks a 5-field cron expression (minute, hour, day of month,
    /// month, day of week) with `*`, lists, ranges, steps and names.
    fn validate_cron(cron: &str) -> Result<(), String> {
        let fields: Vec<&str> = cron.split_whitespace().collect();
        let bad = || format!("Invalid cron expression '{cron}'");
        if fields.len() != 5 {
            return Err(bad());
        }
        const BOUNDS: [(u32, u32); 5] = [(0, 59), (0, 23), (1, 31), (1, 12), (0, 7)];
        const MONTHS: [&str; 12] = [
            "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
        ];
        const DAYS: [&str; 7] = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];
        for (i, field) in fields.iter().enumerate() {
            let (lo, hi) = BOUNDS[i];
            let num = |s: &str| -> Option<u32> {
                if let Ok(n) = s.parse::<u32>() {
                    return (lo..=hi).contains(&n).then_some(n);
                }
                let up = s.to_ascii_uppercase();
                match i {
                    3 => MONTHS.iter().position(|m| *m == up).map(|p| p as u32 + 1),
                    4 => DAYS.iter().position(|d| *d == up).map(|p| p as u32),
                    _ => None,
                }
            };
            for part in field.split(',') {
                let (range, step) = match part.split_once('/') {
                    Some((r, s)) => (r, Some(s)),
                    None => (part, None),
                };
                if let Some(s) = step {
                    if s.parse::<u32>()
                        .ok()
                        .filter(|n| *n > 0 && *n <= hi.max(1))
                        .is_none()
                    {
                        return Err(bad());
                    }
                }
                if range == "*" {
                    continue;
                }
                match range.split_once('-') {
                    Some((a, b)) => {
                        let (a, b) = (num(a).ok_or_else(bad)?, num(b).ok_or_else(bad)?);
                        if a > b {
                            return Err(bad());
                        }
                    }
                    None => {
                        num(range).ok_or_else(bad)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Whether an event starts this workflow.
    ///
    /// # Parameters:
    /// - `event`: the event.
    ///
    /// # Returns
    /// Whether one of the triggers matches it, filters included.
    pub fn matches(&self, event: &TriggerEvent) -> bool {
        self.events.iter().any(|t| Self::matches_one(t, event))
    }

    fn matches_one(t: &TriggerDef, event: &TriggerEvent) -> bool {
        match (t, event) {
            (
                TriggerDef::Push(f),
                TriggerEvent::Push {
                    ref_name,
                    changed_paths,
                },
            ) => {
                if let Some(branch) = ref_name.strip_prefix("refs/heads/") {
                    // Only a tags filter: branch pushes do not run.
                    if f.branches.is_none() && f.tags.is_some() {
                        return false;
                    }
                    if !Self::name_passes(&f.branches, branch) {
                        return false;
                    }
                    Self::paths_pass(&f.paths, changed_paths.as_deref())
                } else if let Some(tag) = ref_name.strip_prefix("refs/tags/") {
                    // Only a branches (or paths) filter: tag pushes do not run.
                    if f.tags.is_none() && (f.branches.is_some() || f.paths.is_some()) {
                        return false;
                    }
                    Self::name_passes(&f.tags, tag)
                } else {
                    false
                }
            }
            (
                TriggerDef::PullRequest { target, filter },
                TriggerEvent::PullRequest {
                    target: et,
                    action,
                    base_ref,
                    changed_paths,
                },
            ) => {
                target == et
                    && filter.types.iter().any(|t| t == action)
                    && Self::name_passes(&filter.branches, base_ref)
                    && Self::paths_pass(&filter.paths, changed_paths.as_deref())
            }
            (TriggerDef::WorkflowDispatch(_), TriggerEvent::WorkflowDispatch) => true,
            (TriggerDef::Schedule(crons), TriggerEvent::Schedule { cron }) => {
                crons.iter().any(|c| c == cron)
            }
            _ => false,
        }
    }

    fn name_passes(filter: &Option<(PatternList, bool)>, name: &str) -> bool {
        match filter {
            None => true,
            Some((list, false)) => list.selects(name),
            Some((list, true)) => !list.selects(name),
        }
    }

    fn paths_pass(filter: &Option<(PatternList, bool)>, paths: Option<&[String]>) -> bool {
        let (Some((list, ignore)), Some(paths)) = (filter, paths) else {
            return true;
        };
        if *ignore {
            // Runs unless every changed path is ignored.
            !paths.iter().all(|p| list.selects(p))
        } else {
            paths.iter().any(|p| list.selects(p))
        }
    }

    /// The `workflow_dispatch` inputs, when the workflow can be dispatched.
    ///
    /// # Returns
    /// The declared inputs (possibly none), or `None` without a
    /// `workflow_dispatch` trigger.
    pub fn dispatch_inputs(&self) -> Option<&[DispatchInput]> {
        self.events.iter().find_map(|t| match t {
            TriggerDef::WorkflowDispatch(i) => Some(i.as_slice()),
            _ => None,
        })
    }

    /// Resolves the inputs of a dispatch request against the declaration.
    ///
    /// # Parameters:
    /// - `provided`: the request's `inputs` object.
    ///
    /// # Returns
    /// The `inputs` context.
    ///
    /// # Errors
    /// No `workflow_dispatch` trigger, or the inputs fail
    /// [`DispatchInput::resolve_all`].
    pub fn resolve_dispatch_inputs(
        &self,
        provided: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<Value, WorkflowError> {
        let inputs = self.dispatch_inputs().ok_or_else(|| {
            WorkflowError::new("Workflow does not have 'workflow_dispatch' trigger")
        })?;
        DispatchInput::resolve_all(inputs, provided)
    }
}

impl DispatchInput {
    fn parse_all(node: &Node) -> Result<Vec<DispatchInput>, WorkflowError> {
        let Some(m) = node.as_mapping() else {
            return if matches!(node.kind, NodeKind::Null) {
                Ok(Vec::new())
            } else {
                Err(node.error("Unexpected value for 'inputs'"))
            };
        };
        if m.len() > MAX_DISPATCH_INPUTS {
            return Err(node.error(format!(
                "A workflow may declare at most {MAX_DISPATCH_INPUTS} inputs"
            )));
        }
        m.iter()
            .map(|(name, cfg)| Self::parse_one(name, cfg))
            .collect()
    }

    fn parse_one(name: &str, cfg: &Node) -> Result<DispatchInput, WorkflowError> {
        let empty: &[(String, Node)] = &[];
        let m = match &cfg.kind {
            NodeKind::Null => empty,
            NodeKind::Mapping(m) => m.as_slice(),
            _ => return Err(cfg.error(format!("Unexpected value for input '{name}'"))),
        };
        Triggers::only_keys(
            m,
            &[
                "description",
                "required",
                "default",
                "type",
                "options",
                "deprecationMessage",
            ],
        )?;
        let get = |k: &str| m.iter().find(|(key, _)| key == k).map(|(_, v)| v);
        let input_type = match get("type")
            .map(|t| t.expect_string("type"))
            .transpose()?
            .as_deref()
        {
            None | Some("string") => InputType::String,
            Some("boolean") => InputType::Boolean,
            Some("choice") => InputType::Choice,
            Some("number") => InputType::Number,
            Some("environment") => InputType::Environment,
            Some(other) => return Err(cfg.error(format!("Unexpected input type '{other}'"))),
        };
        let required = match get("required").map(|n| &n.kind) {
            None | Some(NodeKind::Null) => false,
            Some(NodeKind::Bool(b)) => *b,
            Some(_) => return Err(cfg.error("'required' must be a boolean")),
        };
        let options = match get("options") {
            Some(o) => Triggers::strings(o, "options")?,
            None => Vec::new(),
        };
        if input_type == InputType::Choice && options.is_empty() {
            return Err(cfg.error(format!("Input '{name}' of type choice needs 'options'")));
        }
        let input = DispatchInput {
            name: name.to_string(),
            description: get("description").and_then(Node::scalar_string),
            required,
            default: None,
            input_type,
            options,
        };
        let default = match get("default") {
            Some(d) if !matches!(d.kind, NodeKind::Null) => Some(
                input
                    .coerce(&d.to_value().to_json())
                    .map_err(|m| d.error(m))?,
            ),
            _ => None,
        };
        Ok(DispatchInput { default, ..input })
    }

    fn coerce(&self, v: &serde_json::Value) -> Result<Value, String> {
        let text = match v {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Bool(b) => b.to_string(),
            serde_json::Value::Number(n) => n.to_string(),
            _ => {
                return Err(format!(
                    "Input '{}' must be a string, number or boolean",
                    self.name
                ))
            }
        };
        match self.input_type {
            InputType::String | InputType::Environment => Ok(Value::String(text)),
            InputType::Boolean => match text.as_str() {
                "true" => Ok(Value::Bool(true)),
                "false" => Ok(Value::Bool(false)),
                _ => Err(format!(
                    "Provided value for input '{}' is not a boolean",
                    self.name
                )),
            },
            InputType::Number => match Value::parse_number(text.trim()) {
                Some(n) if !text.trim().is_empty() && n.is_finite() => Ok(Value::Number(n)),
                _ => Err(format!(
                    "Provided value for input '{}' is not a number",
                    self.name
                )),
            },
            InputType::Choice => {
                if self.options.contains(&text) {
                    Ok(Value::String(text))
                } else {
                    Err(format!(
                        "Provided value '{text}' for input '{}' not in the list of allowed values",
                        self.name
                    ))
                }
            }
        }
    }

    /// Builds the `inputs` context of a dispatch: given values are checked
    /// against their type, missing ones take the default (`""`, `false`
    /// or nothing when none is declared), required ones must be present.
    ///
    /// # Parameters:
    /// - `inputs`: the declared inputs.
    /// - `provided`: the request's `inputs` object.
    ///
    /// # Returns
    /// The `inputs` context object.
    ///
    /// # Errors
    /// Undeclared inputs, a missing required input, or a value of the wrong
    /// type or outside a choice's options.
    pub fn resolve_all(
        inputs: &[DispatchInput],
        provided: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<Value, WorkflowError> {
        let unexpected: Vec<&String> = provided
            .keys()
            .filter(|k| !inputs.iter().any(|i| i.name == **k))
            .collect();
        if !unexpected.is_empty() {
            let list = unexpected
                .iter()
                .map(|k| format!("\"{k}\""))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(WorkflowError::new(format!(
                "Unexpected inputs provided: [{list}]"
            )));
        }
        let mut out = BTreeMap::new();
        for input in inputs {
            let value = match provided.get(&input.name) {
                Some(v) => input.coerce(v).map_err(WorkflowError::new)?,
                None => match &input.default {
                    Some(d) => d.clone(),
                    None if input.required => {
                        return Err(WorkflowError::new(format!(
                            "Required input '{}' not provided",
                            input.name
                        )))
                    }
                    None => match input.input_type {
                        InputType::Boolean => Value::Bool(false),
                        InputType::Number => Value::Null,
                        _ => Value::String(String::new()),
                    },
                },
            };
            out.insert(input.name.clone(), value);
        }
        Ok(Value::Object(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::Limits;

    fn on(s: &str) -> Result<Triggers, WorkflowError> {
        let n = Node::parse(s, &Limits::default()).unwrap();
        Triggers::from_node(n.get("on").unwrap())
    }

    fn push(r: &str, paths: Option<&[&str]>) -> TriggerEvent {
        TriggerEvent::Push {
            ref_name: r.into(),
            changed_paths: paths.map(|p| p.iter().map(|s| s.to_string()).collect()),
        }
    }

    fn pr(action: &str, base: &str) -> TriggerEvent {
        TriggerEvent::PullRequest {
            target: false,
            action: action.into(),
            base_ref: base.into(),
            changed_paths: None,
        }
    }

    #[test]
    fn forms() {
        assert!(on("on: push").unwrap().matches(&push("refs/heads/x", None)));
        let t = on("on: [push, pull_request]").unwrap();
        assert!(t.matches(&pr("opened", "main")));
        assert!(!t.matches(&pr("closed", "main")));
        assert!(!t.matches(&TriggerEvent::WorkflowDispatch));
        let t = on("on:\n  workflow_dispatch:\n  push:\n    branches: [main]\n").unwrap();
        assert!(t.matches(&TriggerEvent::WorkflowDispatch));
        assert!(t.matches(&push("refs/heads/main", None)));
        assert!(!t.matches(&push("refs/heads/dev", None)));
        assert!(!t.matches(&push("refs/tags/v1", None)));
        assert!(matches!(
            on("on: issues").unwrap().events[0],
            TriggerDef::Other(_)
        ));
        assert!(on("on: {push: {branch: [main]}}")
            .unwrap_err()
            .message()
            .contains("Unexpected value 'branch'"));
        assert!(on("on: {push: {branches: [a], branches-ignore: [b]}}").is_err());
    }

    #[test]
    fn push_filters() {
        let t = on("on: {push: {tags: ['v*']}}").unwrap();
        assert!(t.matches(&push("refs/tags/v1.0", None)));
        assert!(!t.matches(&push("refs/heads/main", None)));
        let t = on("on: {push: {branches-ignore: ['dependabot/**']}}").unwrap();
        assert!(t.matches(&push("refs/heads/main", None)));
        assert!(!t.matches(&push("refs/heads/dependabot/npm/x", None)));
        assert!(!t.matches(&push("refs/tags/v1", None)));
        let t = on("on: {push: {branches: ['releases/**', '!releases/**-alpha']}}").unwrap();
        assert!(t.matches(&push("refs/heads/releases/1", None)));
        assert!(!t.matches(&push("refs/heads/releases/1-alpha", None)));
        let t = on("on: {push: {paths: ['src/**']}}").unwrap();
        assert!(t.matches(&push("refs/heads/a", Some(&["src/x.rs", "README"]))));
        assert!(!t.matches(&push("refs/heads/a", Some(&["README"]))));
        assert!(t.matches(&push("refs/heads/a", None)));
        let t = on("on: {push: {paths-ignore: ['docs/**']}}").unwrap();
        assert!(!t.matches(&push("refs/heads/a", Some(&["docs/a.md"]))));
        assert!(t.matches(&push("refs/heads/a", Some(&["docs/a.md", "src/a"]))));
    }

    #[test]
    fn pull_request_filters() {
        let t = on("on: {pull_request: {types: [labeled], branches: [main]}}").unwrap();
        assert!(t.matches(&pr("labeled", "main")));
        assert!(!t.matches(&pr("opened", "main")));
        assert!(!t.matches(&pr("labeled", "dev")));
        let t = on("on: pull_request_target").unwrap();
        assert!(!t.matches(&pr("opened", "main")));
        assert!(t.matches(&TriggerEvent::PullRequest {
            target: true,
            action: "opened".into(),
            base_ref: "main".into(),
            changed_paths: None
        }));
    }

    #[test]
    fn schedule() {
        let t = on("on: {schedule: [{cron: '30 5 * * 1,3'}, {cron: '*/15 0-6 1 JAN-MAR MON'}]}")
            .unwrap();
        assert!(t.matches(&TriggerEvent::Schedule {
            cron: "30 5 * * 1,3".into()
        }));
        assert!(on("on: {schedule: [{cron: '61 * * * *'}]}").is_err());
        assert!(on("on: {schedule: [{cron: '* * *'}]}").is_err());
    }

    #[test]
    fn dispatch_inputs() {
        let t = on(r#"
on:
  workflow_dispatch:
    inputs:
      level: {type: choice, options: [info, debug], default: info}
      dry: {type: boolean, default: true}
      count: {type: number}
      name: {required: true}
"#)
        .unwrap();
        let mut p = serde_json::Map::new();
        p.insert("name".into(), "x".into());
        let v = t.resolve_dispatch_inputs(&p).unwrap();
        assert_eq!(v.get("level"), Some(&Value::String("info".into())));
        assert_eq!(v.get("dry"), Some(&Value::Bool(true)));
        assert_eq!(v.get("name"), Some(&Value::String("x".into())));
        p.insert("dry".into(), "false".into());
        p.insert("count".into(), "3".into());
        let v = t.resolve_dispatch_inputs(&p).unwrap();
        assert_eq!(v.get("dry"), Some(&Value::Bool(false)));
        assert_eq!(v.get("count"), Some(&Value::Number(3.0)));
        p.insert("level".into(), "trace".into());
        assert!(t
            .resolve_dispatch_inputs(&p)
            .unwrap_err()
            .message()
            .contains("not in the list"));
        p.remove("level");
        p.insert("bogus".into(), "1".into());
        assert_eq!(
            t.resolve_dispatch_inputs(&p).unwrap_err().message(),
            "Unexpected inputs provided: [\"bogus\"]"
        );
        let empty = serde_json::Map::new();
        assert!(t
            .resolve_dispatch_inputs(&empty)
            .unwrap_err()
            .message()
            .contains("Required input 'name'"));
        assert!(on("on: push")
            .unwrap()
            .resolve_dispatch_inputs(&empty)
            .is_err());
    }
}
