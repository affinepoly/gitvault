//! The workflow model: parsing and validation of a whole file.

use std::collections::{BTreeMap, BTreeSet};

use crate::error::WorkflowError;
use crate::expr::{ExprContext, Expression, ExpressionString};
use crate::limits::Limits;
use crate::matrix::{MatrixCombo, Strategy};
use crate::permissions::Permissions;
use crate::triggers::Triggers;
use crate::value::Value;
use crate::yaml::{Node, NodeKind};

/// Default job timeout, in minutes.
const DEFAULT_TIMEOUT_MINUTES: f64 = 360.0;

/// A `concurrency:` value.
#[derive(Clone, Debug, PartialEq)]
pub struct Concurrency {
    /// The group, possibly with expressions.
    pub group: String,
    /// `cancel-in-progress`, unevaluated (absent means false).
    pub cancel_in_progress: Option<Node>,
}

impl Concurrency {
    /// Reads `concurrency:`: a group string, or `{group, cancel-in-progress}`.
    ///
    /// # Parameters:
    /// - `node`: the value.
    ///
    /// # Returns
    /// The concurrency settings.
    ///
    /// # Errors
    /// A malformed value or an unknown key.
    pub fn from_node(node: &Node) -> Result<Self, WorkflowError> {
        if let Some(m) = node.as_mapping() {
            let mut group = None;
            let mut cancel = None;
            for (k, v) in m {
                match k.as_str() {
                    "group" => group = Some(v.expect_string("group")?),
                    "cancel-in-progress" => cancel = Some(v.clone()),
                    _ => return Err(v.error(format!("Unexpected value '{k}'"))),
                }
            }
            let group = group.ok_or_else(|| node.error("'concurrency' needs a 'group'"))?;
            return Ok(Self {
                group,
                cancel_in_progress: cancel,
            });
        }
        Ok(Self {
            group: node.expect_string("concurrency")?,
            cancel_in_progress: None,
        })
    }

    /// Evaluates the group and `cancel-in-progress`.
    ///
    /// # Parameters:
    /// - `ctx`: the contexts.
    /// - `limits`: the expression limits.
    ///
    /// # Returns
    /// The group name and whether to cancel runs in progress.
    ///
    /// # Errors
    /// A failing expression, or an empty group.
    pub fn resolve(
        &self,
        ctx: &ExprContext,
        limits: &Limits,
    ) -> Result<(String, bool), WorkflowError> {
        let group = ExpressionString::evaluate_template(&self.group, ctx, limits)?;
        if group.trim().is_empty() {
            return Err(WorkflowError::new(
                "The concurrency group evaluated to an empty string",
            ));
        }
        let cancel = match &self.cancel_in_progress {
            None => false,
            Some(n) => Strategy::evaluate_node(n, ctx, limits)?.truthy(),
        };
        Ok((group, cancel))
    }
}

/// The runners a job asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunsOn {
    /// A runner group, if named.
    pub group: Option<String>,
    /// The labels a runner must have, all of them.
    pub labels: Vec<String>,
}

/// One step.
#[derive(Clone, Debug, PartialEq)]
pub struct StepDef {
    /// `id`.
    pub id: Option<String>,
    /// `name`, unevaluated.
    pub name: Option<String>,
    /// `if`, unevaluated.
    pub if_cond: Option<String>,
    /// `run`, unevaluated.
    pub run: Option<String>,
    /// `uses`.
    pub uses: Option<String>,
    /// `shell`.
    pub shell: Option<String>,
    /// `working-directory`.
    pub working_directory: Option<String>,
    /// `with`.
    pub with: Option<Node>,
    /// `env`.
    pub env: Option<Node>,
    /// `continue-on-error`.
    pub continue_on_error: Option<Node>,
    /// `timeout-minutes`.
    pub timeout_minutes: Option<Node>,
    /// Line of the step in the file.
    pub line: usize,
    /// Column of the step in the file.
    pub column: usize,
}

/// One job.
#[derive(Clone, Debug, PartialEq)]
pub struct JobDef {
    /// The job id (its key under `jobs`).
    pub id: String,
    /// `name`, unevaluated.
    pub name: Option<String>,
    /// `needs`, in order.
    pub needs: Vec<String>,
    /// `runs-on`, unevaluated.
    pub runs_on: Option<Node>,
    /// `uses` (a reusable workflow).
    pub uses: Option<String>,
    /// `with` of a reusable workflow call.
    pub with: Option<Node>,
    /// `secrets` of a reusable workflow call.
    pub secrets: Option<Node>,
    /// `if`, unevaluated.
    pub if_cond: Option<String>,
    /// `permissions`.
    pub permissions: Option<Permissions>,
    /// `environment`, unevaluated.
    pub environment: Option<Node>,
    /// `concurrency`.
    pub concurrency: Option<Concurrency>,
    /// `outputs`, in order, unevaluated.
    pub outputs: Vec<(String, String)>,
    /// `env`.
    pub env: Option<Node>,
    /// `defaults`.
    pub defaults: Option<Node>,
    /// `timeout-minutes`.
    pub timeout_minutes: Option<Node>,
    /// `continue-on-error`.
    pub continue_on_error: Option<Node>,
    /// `strategy`.
    pub strategy: Option<Strategy>,
    /// `container`.
    pub container: Option<Node>,
    /// `services`.
    pub services: Option<Node>,
    /// `steps`.
    pub steps: Vec<StepDef>,
    /// Line of the job in the file.
    pub line: usize,
    /// Column of the job in the file.
    pub column: usize,
}

/// A parsed and validated workflow file.
#[derive(Clone, Debug, PartialEq)]
pub struct Workflow {
    /// `name`.
    pub name: Option<String>,
    /// `run-name`, unevaluated.
    pub run_name: Option<String>,
    /// `on`.
    pub on: Triggers,
    /// `env`.
    pub env: Option<Node>,
    /// `permissions`.
    pub permissions: Option<Permissions>,
    /// `concurrency`.
    pub concurrency: Option<Concurrency>,
    /// `defaults`.
    pub defaults: Option<Node>,
    /// The jobs, in file order.
    pub jobs: Vec<JobDef>,
}

/// Small readers shared by the parsers below.
struct Fields;

impl Fields {
    fn map<'a>(node: &'a Node, what: &str) -> Result<&'a [(String, Node)], WorkflowError> {
        node.as_mapping()
            .ok_or_else(|| node.error(format!("Unexpected value for '{what}'")))
    }

    fn opt_string(v: &Node, what: &str) -> Result<Option<String>, WorkflowError> {
        if matches!(v.kind, NodeKind::Null) {
            return Ok(None);
        }
        v.expect_string(what).map(Some)
    }

    fn opt_map(v: &Node, what: &str) -> Result<Option<Node>, WorkflowError> {
        match v.kind {
            NodeKind::Null => Ok(None),
            NodeKind::Mapping(_) => Ok(Some(v.clone())),
            NodeKind::String(ref s) if ExpressionString::has_expression(s) => Ok(Some(v.clone())),
            _ => Err(v.error(format!("Unexpected value for '{what}'"))),
        }
    }

    fn valid_id(id: &str) -> bool {
        let mut chars = id.chars();
        matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    }

    fn check_expressions(s: &str, at: &Node, limits: &Limits) -> Result<(), WorkflowError> {
        for seg in ExpressionString::segments(s).map_err(|e| at.error(e.message()))? {
            if let crate::expr::Segment::Expr(e) = seg {
                Expression::parse_runner(&e, limits).map_err(|e| at.error(e.message()))?;
            }
        }
        Ok(())
    }
}

impl Workflow {
    /// Parses and validates a workflow file.
    ///
    /// # Parameters:
    /// - `source`: the YAML text.
    /// - `limits`: the limits.
    ///
    /// # Returns
    /// The workflow.
    ///
    /// # Errors
    /// Invalid YAML, an unknown key (`Unexpected value 'x'`), no jobs, too
    /// many jobs or steps, an invalid job or step id, a missing or cyclic
    /// `needs`, a job without `runs-on` or `uses`, a step without exactly
    /// one of `run` and `uses`, duplicate step ids, or an invalid
    /// expression, filter or permission.
    pub fn parse(source: &str, limits: &Limits) -> Result<Workflow, WorkflowError> {
        let root = Node::parse(source, limits)?;
        let m = match &root.kind {
            NodeKind::Mapping(m) => m,
            _ => return Err(root.error("A workflow file must be a mapping")),
        };
        let mut wf = Workflow {
            name: None,
            run_name: None,
            on: Triggers { events: Vec::new() },
            env: None,
            permissions: None,
            concurrency: None,
            defaults: None,
            jobs: Vec::new(),
        };
        let mut on = None;
        let mut jobs = None;
        for (k, v) in m {
            match k.as_str() {
                "name" => wf.name = Fields::opt_string(v, "name")?,
                "run-name" => {
                    wf.run_name = Fields::opt_string(v, "run-name")?;
                    if let Some(r) = &wf.run_name {
                        Fields::check_expressions(r, v, limits)?;
                    }
                }
                "on" => on = Some(v),
                "env" => wf.env = Fields::opt_map(v, "env")?,
                "permissions" => wf.permissions = Some(Permissions::from_node(v)?),
                "concurrency" => wf.concurrency = Some(Concurrency::from_node(v)?),
                "defaults" => wf.defaults = Fields::opt_map(v, "defaults")?,
                "jobs" => jobs = Some(v),
                _ => return Err(v.error(format!("Unexpected value '{k}'"))),
            }
        }
        let on = on.ok_or_else(|| root.error("Required property is missing: on"))?;
        wf.on = Triggers::from_node(on)?;
        let jobs = jobs.ok_or_else(|| root.error("Required property is missing: jobs"))?;
        let jm = Fields::map(jobs, "jobs")?;
        if jm.is_empty() {
            return Err(jobs.error("The workflow must contain at least one job"));
        }
        if jm.len() > limits.max_jobs {
            return Err(jobs.error(format!(
                "The workflow has more than {} jobs",
                limits.max_jobs
            )));
        }
        let mut total_steps = 0;
        for (id, node) in jm {
            let job = JobDef::from_node(id, node, limits)?;
            total_steps += job.steps.len();
            if total_steps > limits.max_steps {
                return Err(node.error(format!(
                    "The workflow has more than {} steps",
                    limits.max_steps
                )));
            }
            wf.jobs.push(job);
        }
        wf.check_needs()?;
        Ok(wf)
    }

    fn check_needs(&self) -> Result<(), WorkflowError> {
        let ids: BTreeSet<&str> = self.jobs.iter().map(|j| j.id.as_str()).collect();
        for j in &self.jobs {
            for n in &j.needs {
                if !ids.contains(n.as_str()) {
                    return Err(WorkflowError::at(
                        j.line,
                        j.column,
                        format!("Job '{}' depends on unknown job '{n}'", j.id),
                    ));
                }
            }
        }
        // Kahn's algorithm; what remains is on or behind a cycle.
        let mut remaining: BTreeMap<&str, usize> = self
            .jobs
            .iter()
            .map(|j| (j.id.as_str(), j.needs.iter().collect::<BTreeSet<_>>().len()))
            .collect();
        let mut ready: Vec<&str> = remaining
            .iter()
            .filter(|(_, d)| **d == 0)
            .map(|(k, _)| *k)
            .collect();
        while let Some(done) = ready.pop() {
            remaining.remove(done);
            for j in &self.jobs {
                if j.needs.iter().any(|n| n == done) {
                    if let Some(d) = remaining.get_mut(j.id.as_str()) {
                        *d -= 1;
                        if *d == 0 {
                            ready.push(j.id.as_str());
                        }
                    }
                }
            }
        }
        let Some(start) = remaining.keys().next().copied() else {
            return Ok(());
        };
        // Every remaining job needs another remaining job: walk until a repeat.
        let mut path = vec![start];
        loop {
            let cur = self.job(path[path.len() - 1]).expect("job exists");
            let next = cur
                .needs
                .iter()
                .find(|n| remaining.contains_key(n.as_str()))
                .expect("remaining job has a remaining need");
            if let Some(pos) = path.iter().position(|p| p == next) {
                let mut cycle: Vec<&str> = path[pos..].to_vec();
                cycle.push(next);
                let j = self.job(next).expect("job exists");
                return Err(WorkflowError::at(
                    j.line,
                    j.column,
                    format!(
                        "The workflow must not contain cyclic dependencies: {}",
                        cycle.join(" -> ")
                    ),
                ));
            }
            path.push(next);
        }
    }

    /// A job by id.
    ///
    /// # Parameters:
    /// - `id`: the job id.
    ///
    /// # Returns
    /// The job, or `None`.
    pub fn job(&self, id: &str) -> Option<&JobDef> {
        self.jobs.iter().find(|j| j.id == id)
    }

    /// Evaluates `run-name` (falls back to `name`, then nothing).
    ///
    /// # Parameters:
    /// - `ctx`: the `github`, `inputs` and `vars` contexts.
    /// - `limits`: the expression limits.
    ///
    /// # Returns
    /// The display title, or `None` when neither is set.
    ///
    /// # Errors
    /// A failing expression.
    pub fn display_title(
        &self,
        ctx: &ExprContext,
        limits: &Limits,
    ) -> Result<Option<String>, WorkflowError> {
        match &self.run_name {
            Some(r) => Ok(Some(ExpressionString::evaluate_template(r, ctx, limits)?)),
            None => Ok(self.name.clone()),
        }
    }
}

impl JobDef {
    const KEYS: [&'static str; 19] = [
        "name",
        "needs",
        "runs-on",
        "uses",
        "with",
        "secrets",
        "if",
        "permissions",
        "environment",
        "concurrency",
        "outputs",
        "env",
        "defaults",
        "timeout-minutes",
        "continue-on-error",
        "strategy",
        "container",
        "services",
        "steps",
    ];

    /// Reads and validates one job.
    ///
    /// # Parameters:
    /// - `id`: the job id.
    /// - `node`: the job mapping.
    /// - `limits`: the limits.
    ///
    /// # Returns
    /// The job.
    ///
    /// # Errors
    /// See [`Workflow::parse`].
    pub fn from_node(id: &str, node: &Node, limits: &Limits) -> Result<JobDef, WorkflowError> {
        if !Fields::valid_id(id) {
            return Err(node.error(format!(
                "The identifier '{id}' is invalid. IDs may only contain alphanumeric characters, '_', and '-'. IDs must start with a letter or '_'"
            )));
        }
        let m = Fields::map(node, id)?;
        let mut job = JobDef {
            id: id.to_string(),
            name: None,
            needs: Vec::new(),
            runs_on: None,
            uses: None,
            with: None,
            secrets: None,
            if_cond: None,
            permissions: None,
            environment: None,
            concurrency: None,
            outputs: Vec::new(),
            env: None,
            defaults: None,
            timeout_minutes: None,
            continue_on_error: None,
            strategy: None,
            container: None,
            services: None,
            steps: Vec::new(),
            line: node.line,
            column: node.column,
        };
        let mut steps = None;
        for (k, v) in m {
            if !Self::KEYS.contains(&k.as_str()) {
                return Err(v.error(format!("Unexpected value '{k}'")));
            }
            match k.as_str() {
                "name" => {
                    job.name = Fields::opt_string(v, "name")?;
                    if let Some(n) = &job.name {
                        Fields::check_expressions(n, v, limits)?;
                    }
                }
                "needs" => {
                    job.needs = match &v.kind {
                        NodeKind::Sequence(items) => items
                            .iter()
                            .map(|i| i.expect_string("needs"))
                            .collect::<Result<_, _>>()?,
                        _ => vec![v.expect_string("needs")?],
                    }
                }
                "runs-on" => job.runs_on = Some(v.clone()),
                "uses" => job.uses = Some(v.expect_string("uses")?),
                "with" => job.with = Fields::opt_map(v, "with")?,
                "secrets" => job.secrets = Some(v.clone()),
                "if" => {
                    job.if_cond = Fields::opt_string(v, "if")?;
                    Expression::condition(job.if_cond.as_deref(), limits)
                        .map_err(|e| v.error(e.message()))?;
                }
                "permissions" => job.permissions = Some(Permissions::from_node(v)?),
                "environment" => job.environment = Some(v.clone()),
                "concurrency" => job.concurrency = Some(Concurrency::from_node(v)?),
                "outputs" => {
                    for (ok, ov) in Fields::map(v, "outputs")? {
                        let text = ov.expect_string(ok)?;
                        Fields::check_expressions(&text, ov, limits)?;
                        job.outputs.push((ok.clone(), text));
                    }
                }
                "env" => job.env = Fields::opt_map(v, "env")?,
                "defaults" => job.defaults = Fields::opt_map(v, "defaults")?,
                "timeout-minutes" => job.timeout_minutes = Some(v.clone()),
                "continue-on-error" => job.continue_on_error = Some(v.clone()),
                "strategy" => job.strategy = Some(Strategy::from_node(v)?),
                "container" => job.container = Some(v.clone()),
                "services" => job.services = Some(v.clone()),
                "steps" => steps = Some(v),
                _ => unreachable!("checked against KEYS"),
            }
        }
        match (&job.runs_on, &job.uses) {
            (None, None) => {
                return Err(node.error(format!("Job '{id}' must define 'runs-on' or 'uses'")))
            }
            (Some(r), Some(_)) => {
                return Err(r.error(format!(
                    "Job '{id}' cannot define both 'runs-on' and 'uses'"
                )))
            }
            _ => {}
        }
        if let Some(s) = steps {
            if job.uses.is_some() {
                return Err(s.error(format!(
                    "Job '{id}' calls a reusable workflow and cannot define 'steps'"
                )));
            }
            let items = s
                .as_sequence()
                .ok_or_else(|| s.error("'steps' must be a list"))?;
            if items.len() > limits.max_steps {
                return Err(s.error(format!(
                    "Job '{id}' has more than {} steps",
                    limits.max_steps
                )));
            }
            let mut seen = BTreeSet::new();
            for item in items {
                let step = StepDef::from_node(item, limits)?;
                if let Some(sid) = &step.id {
                    if !seen.insert(sid.clone()) {
                        return Err(item.error(format!("The identifier '{sid}' may not be used more than once within the same scope")));
                    }
                }
                job.steps.push(step);
            }
        }
        if job.uses.is_none() && job.steps.is_empty() {
            return Err(node.error(format!("Job '{id}' must define at least one step")));
        }
        Ok(job)
    }

    /// Evaluates `runs-on`: a label, a list of labels, or
    /// `{group, labels}`; any of them through expressions.
    ///
    /// # Parameters:
    /// - `ctx`: the contexts.
    /// - `limits`: the expression limits.
    ///
    /// # Returns
    /// The runner requirements (empty for a reusable workflow call).
    ///
    /// # Errors
    /// A failing expression, a malformed value, or no labels and no group.
    pub fn runs_on_labels(
        &self,
        ctx: &ExprContext,
        limits: &Limits,
    ) -> Result<RunsOn, WorkflowError> {
        let Some(node) = &self.runs_on else {
            return Ok(RunsOn::default());
        };
        let bad = || node.error("Unexpected value for 'runs-on'");
        let labels_of = |v: Value| -> Result<Vec<String>, WorkflowError> {
            match v {
                Value::Array(a) => a
                    .into_iter()
                    .map(|x| match x {
                        Value::Array(_) | Value::Object(_) | Value::Null => Err(bad()),
                        other => Ok(other.to_expr_string()),
                    })
                    .collect(),
                Value::Null => Ok(Vec::new()),
                Value::Object(_) => Err(bad()),
                other => Ok(vec![other.to_expr_string()]),
            }
        };
        let out = match Strategy::evaluate_node(node, ctx, limits)? {
            Value::Object(o) => {
                if let Some(k) = o.keys().find(|k| *k != "group" && *k != "labels") {
                    return Err(node.error(format!("Unexpected value '{k}'")));
                }
                let group = match o.get("group") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(s)) => Some(s.clone()),
                    Some(_) => return Err(bad()),
                };
                RunsOn {
                    group,
                    labels: labels_of(o.get("labels").cloned().unwrap_or(Value::Null))?,
                }
            }
            v => RunsOn {
                group: None,
                labels: labels_of(v)?,
            },
        };
        let labels: Vec<String> = out
            .labels
            .into_iter()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect();
        if labels.is_empty() && out.group.is_none() {
            return Err(node.error(format!("Job '{}' has no runner labels", self.id)));
        }
        Ok(RunsOn {
            group: out.group,
            labels,
        })
    }

    /// Evaluates `environment`: a name, or `{name, url}`.
    ///
    /// # Parameters:
    /// - `ctx`: the contexts.
    /// - `limits`: the expression limits.
    ///
    /// # Note
    /// The `url` is returned unevaluated: it may use the `steps` context,
    /// which only exists once the job ran.
    ///
    /// # Returns
    /// The environment name and URL, or `None`.
    ///
    /// # Errors
    /// A failing expression or a malformed value.
    pub fn environment_ref(
        &self,
        ctx: &ExprContext,
        limits: &Limits,
    ) -> Result<Option<(String, Option<String>)>, WorkflowError> {
        let Some(node) = &self.environment else {
            return Ok(None);
        };
        let (name, url) = match &node.kind {
            NodeKind::Mapping(m) => {
                let mut name = None;
                let mut url = None;
                for (k, v) in m {
                    match k.as_str() {
                        "name" => name = Some(v.expect_string("name")?),
                        "url" => url = Some(v.expect_string("url")?),
                        _ => return Err(v.error(format!("Unexpected value '{k}'"))),
                    }
                }
                (
                    name.ok_or_else(|| node.error("'environment' needs a 'name'"))?,
                    url,
                )
            }
            _ => (node.expect_string("environment")?, None),
        };
        let name = ExpressionString::evaluate_template(&name, ctx, limits)
            .map_err(|e| node.error(e.message()))?;
        if name.trim().is_empty() {
            return Ok(None);
        }
        Ok(Some((name, url)))
    }

    /// The job's display name for one matrix combination: `name` evaluated
    /// when it holds expressions; otherwise the name (or id) followed by
    /// the combination suffix.
    ///
    /// # Parameters:
    /// - `ctx`: the contexts, `matrix` included.
    /// - `limits`: the expression limits.
    /// - `combo`: the matrix combination.
    ///
    /// # Returns
    /// The display name.
    ///
    /// # Errors
    /// A failing expression.
    pub fn display_name(
        &self,
        ctx: &ExprContext,
        limits: &Limits,
        combo: &MatrixCombo,
    ) -> Result<String, WorkflowError> {
        if let Some(n) = &self.name {
            if ExpressionString::has_expression(n) {
                return ExpressionString::evaluate_template(n, ctx, limits);
            }
        }
        let base = self.name.clone().unwrap_or_else(|| self.id.clone());
        let suffix = combo.display_suffix();
        Ok(if suffix.is_empty() {
            base
        } else {
            format!("{base} {suffix}")
        })
    }

    /// Evaluates the job-level `timeout-minutes`.
    ///
    /// # Parameters:
    /// - `ctx`: the contexts.
    /// - `limits`: the expression limits.
    ///
    /// # Returns
    /// The timeout in minutes; 360 when absent.
    ///
    /// # Errors
    /// A failing expression or a value that is not a positive number.
    pub fn timeout_minutes(
        &self,
        ctx: &ExprContext,
        limits: &Limits,
    ) -> Result<f64, WorkflowError> {
        let Some(n) = &self.timeout_minutes else {
            return Ok(DEFAULT_TIMEOUT_MINUTES);
        };
        let v = Strategy::evaluate_node(n, ctx, limits)?.to_number();
        if !(v.is_finite() && v > 0.0) {
            return Err(n.error("'timeout-minutes' must be a positive number"));
        }
        Ok(v)
    }

    /// Evaluates the job-level `continue-on-error`.
    ///
    /// # Parameters:
    /// - `ctx`: the contexts.
    /// - `limits`: the expression limits.
    ///
    /// # Returns
    /// The value; false when absent.
    ///
    /// # Errors
    /// A failing expression.
    pub fn continue_on_error(
        &self,
        ctx: &ExprContext,
        limits: &Limits,
    ) -> Result<bool, WorkflowError> {
        match &self.continue_on_error {
            None => Ok(false),
            Some(n) => Ok(Strategy::evaluate_node(n, ctx, limits)?.truthy()),
        }
    }

    /// The job's `if:` as the server evaluates it.
    ///
    /// # Parameters:
    /// - `limits`: the expression limits.
    ///
    /// # Returns
    /// The condition (`success()` when absent; wrapped in
    /// `success() && (...)` without a status function).
    ///
    /// # Errors
    /// An invalid expression.
    pub fn condition(&self, limits: &Limits) -> Result<Expression, WorkflowError> {
        Expression::condition(self.if_cond.as_deref(), limits)
    }
}

impl StepDef {
    const KEYS: [&'static str; 11] = [
        "id",
        "name",
        "if",
        "run",
        "uses",
        "shell",
        "working-directory",
        "with",
        "env",
        "continue-on-error",
        "timeout-minutes",
    ];

    /// Reads and validates one step.
    ///
    /// # Parameters:
    /// - `node`: the step mapping.
    /// - `limits`: the expression limits.
    ///
    /// # Returns
    /// The step.
    ///
    /// # Errors
    /// An unknown key, not exactly one of `run` and `uses`, an invalid id,
    /// or an invalid expression.
    pub fn from_node(node: &Node, limits: &Limits) -> Result<StepDef, WorkflowError> {
        let m = Fields::map(node, "steps")?;
        let mut s = StepDef {
            id: None,
            name: None,
            if_cond: None,
            run: None,
            uses: None,
            shell: None,
            working_directory: None,
            with: None,
            env: None,
            continue_on_error: None,
            timeout_minutes: None,
            line: node.line,
            column: node.column,
        };
        for (k, v) in m {
            if !Self::KEYS.contains(&k.as_str()) {
                return Err(v.error(format!("Unexpected value '{k}'")));
            }
            let text = |what: &str| -> Result<Option<String>, WorkflowError> {
                let t = Fields::opt_string(v, what)?;
                if let Some(t) = &t {
                    Fields::check_expressions(t, v, limits)?;
                }
                Ok(t)
            };
            match k.as_str() {
                "id" => {
                    let id = v.expect_string("id")?;
                    if !Fields::valid_id(&id) || id.starts_with("__") {
                        return Err(v.error(format!(
                            "The identifier '{id}' is invalid. IDs may only contain alphanumeric characters, '_', and '-'. IDs must start with a letter or '_'"
                        )));
                    }
                    s.id = Some(id);
                }
                "name" => s.name = text("name")?,
                "if" => {
                    s.if_cond = Fields::opt_string(v, "if")?;
                    Expression::condition_text(s.if_cond.as_deref(), limits)
                        .map_err(|e| v.error(e.message()))?;
                }
                "run" => s.run = Some(text("run")?.unwrap_or_default()),
                "uses" => s.uses = Some(v.expect_string("uses")?),
                "shell" => s.shell = text("shell")?,
                "working-directory" => s.working_directory = text("working-directory")?,
                "with" => s.with = Fields::opt_map(v, "with")?,
                "env" => s.env = Fields::opt_map(v, "env")?,
                "continue-on-error" => s.continue_on_error = Some(v.clone()),
                "timeout-minutes" => s.timeout_minutes = Some(v.clone()),
                _ => unreachable!("checked against KEYS"),
            }
        }
        match (&s.run, &s.uses) {
            (Some(_), Some(_)) => Err(node.error("A step may define only one of 'run' and 'uses'")),
            (None, None) => Err(node.error("A step must define 'run' or 'uses'")),
            _ => Ok(s),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> Result<Workflow, WorkflowError> {
        Workflow::parse(s, &Limits::default())
    }

    const BASIC: &str = r#"
name: CI
on: [push]
permissions: {contents: read}
concurrency: {group: "ci-${{ github.ref }}", cancel-in-progress: true}
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: echo hi
      - id: second
        name: Second ${{ github.sha }}
        run: echo ${{ github.ref }}
  test:
    needs: build
    if: github.ref == 'refs/heads/main'
    runs-on: [self-hosted, linux]
    steps:
      - run: true
"#;

    #[test]
    fn parses_a_workflow() {
        let wf = parse(BASIC).unwrap();
        assert_eq!(wf.name.as_deref(), Some("CI"));
        assert_eq!(
            wf.jobs.iter().map(|j| j.id.as_str()).collect::<Vec<_>>(),
            ["build", "test"]
        );
        assert_eq!(wf.jobs[1].needs, ["build"]);
        assert_eq!(wf.jobs[0].steps.len(), 2);
        let ctx = ExprContext::new().with(
            "github",
            Value::object().with("ref", Value::String("refs/heads/x".into())),
        );
        let l = Limits::default();
        assert_eq!(
            wf.concurrency.as_ref().unwrap().resolve(&ctx, &l).unwrap(),
            ("ci-refs/heads/x".into(), true)
        );
        assert_eq!(
            wf.jobs[1].runs_on_labels(&ctx, &l).unwrap().labels,
            ["self-hosted", "linux"]
        );
        assert_eq!(
            wf.jobs[1].condition(&l).unwrap().evaluate(&ctx).unwrap(),
            Value::Bool(false)
        );
        assert_eq!(wf.jobs[0].timeout_minutes(&ctx, &l).unwrap(), 360.0);
    }

    #[test]
    fn unknown_keys_are_reported() {
        let e =
            parse("on: push\njobs: {a: {runs-on: x, step: [], steps: [{run: a}]}}").unwrap_err();
        assert_eq!(e.message(), "Unexpected value 'step'");
        assert!(e.line().is_some());
        assert!(parse("on: push\nfoo: 1\njobs: {a: {runs-on: x, steps: [{run: a}]}}").is_err());
        assert!(parse("on: push\njobs: {a: {runs-on: x, steps: [{run: a, bogus: 1}]}}").is_err());
    }

    #[test]
    fn job_validation() {
        assert!(parse("on: push\njobs: {}")
            .unwrap_err()
            .message()
            .contains("at least one job"));
        assert!(
            parse("on: push\njobs: {1a: {runs-on: x, steps: [{run: a}]}}")
                .unwrap_err()
                .message()
                .contains("invalid")
        );
        assert!(parse("on: push\njobs: {a: {steps: [{run: a}]}}")
            .unwrap_err()
            .message()
            .contains("'runs-on' or 'uses'"));
        assert!(
            parse("on: push\njobs: {a: {runs-on: x, needs: b, steps: [{run: a}]}}")
                .unwrap_err()
                .message()
                .contains("unknown job 'b'")
        );
        assert!(parse("on: push\njobs: {a: {runs-on: x, steps: [{run: a, uses: b}]}}").is_err());
        assert!(parse("on: push\njobs: {a: {runs-on: x, steps: [{name: a}]}}").is_err());
        assert!(parse(
            "on: push\njobs: {a: {runs-on: x, steps: [{id: s, run: a}, {id: s, run: b}]}}"
        )
        .unwrap_err()
        .message()
        .contains("more than once"));
        assert!(parse("on: push\njobs: {a: {uses: ./x.yml}}").is_ok());
        assert!(parse("jobs: {a: {runs-on: x, steps: [{run: a}]}}")
            .unwrap_err()
            .message()
            .contains("on"));
        assert!(parse(
            "on: push\njobs: {a: {runs-on: x, if: '${{ hashFiles(''x'') }}', steps: [{run: a}]}}"
        )
        .is_err());
        assert!(parse(
            "on: push\njobs: {a: {runs-on: x, steps: [{if: '${{ hashFiles(''x'') }}', run: a}]}}"
        )
        .is_ok());
    }

    #[test]
    fn cycles_are_reported() {
        let e = parse(
            "on: push\njobs:\n  a: {runs-on: x, needs: c, steps: [{run: a}]}\n  b: {runs-on: x, needs: a, steps: [{run: a}]}\n  c: {runs-on: x, needs: b, steps: [{run: a}]}\n  d: {runs-on: x, needs: a, steps: [{run: a}]}\n",
        )
        .unwrap_err();
        assert!(e.message().contains("cyclic"), "{e}");
        assert!(
            e.message().contains("a -> c -> b -> a") || e.message().contains("->"),
            "{e}"
        );
        assert!(parse("on: push\njobs: {a: {runs-on: x, needs: a, steps: [{run: a}]}}").is_err());
    }

    #[test]
    fn limits_apply() {
        let small = Limits {
            max_jobs: 1,
            ..Limits::default()
        };
        assert!(Workflow::parse(BASIC, &small)
            .unwrap_err()
            .message()
            .contains("more than 1 jobs"));
        let small = Limits {
            max_steps: 2,
            ..Limits::default()
        };
        assert!(Workflow::parse(BASIC, &small)
            .unwrap_err()
            .message()
            .contains("steps"));
    }

    #[test]
    fn runner_helpers() {
        let wf = parse(
            "on: push\njobs:\n  a:\n    runs-on: {group: big, labels: linux}\n    environment: {name: 'prod-${{ inputs.x }}', url: '${{ steps.d.outputs.url }}'}\n    strategy: {matrix: {os: [u, w]}}\n    steps: [{run: a}]\n",
        )
        .unwrap();
        let ctx = ExprContext::new().with(
            "inputs",
            Value::object().with("x", Value::String("1".into())),
        );
        let l = Limits::default();
        let j = &wf.jobs[0];
        assert_eq!(
            j.runs_on_labels(&ctx, &l).unwrap(),
            RunsOn {
                group: Some("big".into()),
                labels: vec!["linux".into()]
            }
        );
        assert_eq!(
            j.environment_ref(&ctx, &l).unwrap(),
            Some(("prod-1".into(), Some("${{ steps.d.outputs.url }}".into())))
        );
        let combos = j.strategy.as_ref().unwrap().expand(&ctx, &l).unwrap();
        assert_eq!(j.display_name(&ctx, &l, &combos[1]).unwrap(), "a (w)");
    }
}
