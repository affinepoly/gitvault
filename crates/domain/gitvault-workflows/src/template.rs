//! Template tokens: values the runner evaluates itself, in its JSON
//! format, and the step descriptions built from them.

use serde_json::{json, Value as Json};

use crate::error::WorkflowError;
use crate::expr::{Expression, ExpressionString, Segment};
use crate::limits::Limits;
use crate::workflow::{JobDef, StepDef};
use crate::yaml::{Node, NodeKind};

/// A value whose expressions the runner evaluates.
#[derive(Clone, Debug, PartialEq)]
pub enum TemplateToken {
    /// Literal text.
    String(String),
    /// An expression (text without `${{ }}`).
    Expression(String),
    /// A boolean.
    Bool(bool),
    /// A number.
    Number(f64),
    /// Null.
    Null,
    /// A sequence.
    Sequence(Vec<TemplateToken>),
    /// A mapping, in order.
    Mapping(Vec<(TemplateToken, TemplateToken)>),
}

impl TemplateToken {
    /// Builds a token from a string: literal text, one expression, or a
    /// `format(...)` expression for text with embedded expressions.
    ///
    /// # Parameters:
    /// - `s`: the string.
    /// - `limits`: the expression limits.
    ///
    /// # Returns
    /// The token.
    ///
    /// # Errors
    /// An invalid expression.
    pub fn from_string(s: &str, limits: &Limits) -> Result<TemplateToken, WorkflowError> {
        if !ExpressionString::has_expression(s) {
            return Ok(TemplateToken::String(s.to_string()));
        }
        let segs = ExpressionString::segments(s)?;
        for seg in &segs {
            if let Segment::Expr(e) = seg {
                Expression::parse_runner(e, limits)?;
            }
        }
        Ok(TemplateToken::Expression(
            ExpressionString::format_expression(&segs),
        ))
    }

    /// Builds a token from a YAML node, validating its expressions.
    ///
    /// # Parameters:
    /// - `node`: the node.
    /// - `limits`: the expression limits.
    ///
    /// # Returns
    /// The token.
    ///
    /// # Errors
    /// An invalid expression, positioned at its node.
    pub fn from_node(node: &Node, limits: &Limits) -> Result<TemplateToken, WorkflowError> {
        Ok(match &node.kind {
            NodeKind::Null => TemplateToken::Null,
            NodeKind::Bool(b) => TemplateToken::Bool(*b),
            NodeKind::Number(n) => TemplateToken::Number(*n),
            NodeKind::String(s) => {
                Self::from_string(s, limits).map_err(|e| node.error(e.message()))?
            }
            NodeKind::Sequence(items) => TemplateToken::Sequence(
                items
                    .iter()
                    .map(|i| Self::from_node(i, limits))
                    .collect::<Result<_, _>>()?,
            ),
            NodeKind::Mapping(m) => TemplateToken::Mapping(
                m.iter()
                    .map(|(k, v)| {
                        Ok((
                            Self::from_string(k, limits).map_err(|e| v.error(e.message()))?,
                            Self::from_node(v, limits)?,
                        ))
                    })
                    .collect::<Result<_, WorkflowError>>()?,
            ),
        })
    }

    /// The runner's JSON form: `{"type":0,"lit":..}` for text,
    /// `{"type":3,"expr":..}` for expressions, `{"type":5,"bool":..}`,
    /// `{"type":6,"num":..}`, `{"type":7}` for null, `{"type":1,"seq":[..]}`
    /// and `{"type":2,"map":[{"Key":..,"Value":..}]}`.
    ///
    /// # Returns
    /// The JSON value.
    pub fn to_runner_json(&self) -> Json {
        match self {
            TemplateToken::String(s) => json!({"type": 0, "lit": s}),
            TemplateToken::Expression(e) => json!({"type": 3, "expr": e}),
            TemplateToken::Bool(b) => json!({"type": 5, "bool": b}),
            TemplateToken::Number(n) => {
                let num = if n.is_finite() && n.fract() == 0.0 && n.abs() < 9.0e15 {
                    json!(*n as i64)
                } else {
                    serde_json::Number::from_f64(*n)
                        .map(Json::Number)
                        .unwrap_or(Json::Null)
                };
                json!({"type": 6, "num": num})
            }
            TemplateToken::Null => json!({"type": 7}),
            TemplateToken::Sequence(items) => {
                json!({"type": 1, "seq": items.iter().map(Self::to_runner_json).collect::<Vec<_>>()})
            }
            TemplateToken::Mapping(m) => json!({
                "type": 2,
                "map": m.iter().map(|(k, v)| json!({"Key": k.to_runner_json(), "Value": v.to_runner_json()})).collect::<Vec<_>>()
            }),
        }
    }
}

impl StepDef {
    /// The context name of an anonymous step: `__run`, `__run_2`, ...
    ///
    /// # Parameters:
    /// - `ordinal`: 0 for the first step without an `id` in the job.
    ///
    /// # Returns
    /// The name.
    pub fn anonymous_name(ordinal: usize) -> String {
        if ordinal == 0 {
            "__run".into()
        } else {
            format!("__run_{}", ordinal + 1)
        }
    }

    /// The runner's description of a `run:` step.
    ///
    /// # Parameters:
    /// - `index`: the ordinal of this step among the job's steps without an
    ///   `id` (used for the `__run` context name when it has none).
    /// - `step_id`: the step's unique id (a UUID) for the runner.
    ///
    /// # Note
    /// `name`, `run`, `env`, `shell`, `working-directory`,
    /// `continue-on-error` and `timeout-minutes` stay template tokens for
    /// the runner to evaluate. The condition defaults to `success()` and is
    /// wrapped in `success() && (...)` without a status function.
    ///
    /// # Returns
    /// The step JSON.
    ///
    /// # Errors
    /// A `uses:` step (actions are not supported yet), or an invalid
    /// expression.
    pub fn to_runner_step(&self, index: usize, step_id: &str) -> Result<Json, WorkflowError> {
        let limits = Limits::default();
        if let Some(uses) = &self.uses {
            return Err(WorkflowError::at(
                self.line,
                self.column,
                format!("Step uses '{uses}': actions are not supported by this server yet"),
            ));
        }
        let at = |e: WorkflowError| WorkflowError::at(self.line, self.column, e.message());
        let context_name = self
            .id
            .clone()
            .unwrap_or_else(|| Self::anonymous_name(index));
        let lit = |s: &str| TemplateToken::String(s.into());
        let mut inputs = vec![(
            lit("script"),
            TemplateToken::from_string(self.run.as_deref().unwrap_or(""), &limits).map_err(at)?,
        )];
        if let Some(shell) = &self.shell {
            inputs.push((
                lit("shell"),
                TemplateToken::from_string(shell, &limits).map_err(at)?,
            ));
        }
        if let Some(wd) = &self.working_directory {
            inputs.push((
                lit("workingDirectory"),
                TemplateToken::from_string(wd, &limits).map_err(at)?,
            ));
        }
        let condition = Expression::condition_text(self.if_cond.as_deref(), &limits).map_err(at)?;
        let mut step = json!({
            "type": "action",
            "reference": {"type": "script"},
            "id": step_id,
            "name": context_name,
            "contextName": context_name,
            "condition": condition,
            "inputs": TemplateToken::Mapping(inputs).to_runner_json(),
        });
        let obj = step.as_object_mut().expect("object literal");
        if let Some(name) = &self.name {
            obj.insert(
                "displayNameToken".into(),
                TemplateToken::from_string(name, &limits)
                    .map_err(at)?
                    .to_runner_json(),
            );
        }
        if let Some(env) = &self.env {
            obj.insert(
                "environment".into(),
                TemplateToken::from_node(env, &limits)?.to_runner_json(),
            );
        }
        if let Some(c) = &self.continue_on_error {
            obj.insert(
                "continueOnError".into(),
                TemplateToken::from_node(c, &limits)?.to_runner_json(),
            );
        }
        if let Some(t) = &self.timeout_minutes {
            obj.insert(
                "timeoutInMinutes".into(),
                TemplateToken::from_node(t, &limits)?.to_runner_json(),
            );
        }
        Ok(step)
    }
}

impl JobDef {
    /// The runner descriptions of all steps, numbering anonymous steps.
    ///
    /// # Parameters:
    /// - `step_ids`: one unique id per step, in order.
    ///
    /// # Returns
    /// The step JSON values.
    ///
    /// # Errors
    /// A count mismatch, or a step [`StepDef::to_runner_step`] refuses.
    pub fn runner_steps(&self, step_ids: &[String]) -> Result<Vec<Json>, WorkflowError> {
        if step_ids.len() != self.steps.len() {
            return Err(WorkflowError::new("One step id is needed per step"));
        }
        let mut anonymous = 0;
        self.steps
            .iter()
            .zip(step_ids)
            .map(|(s, id)| {
                let ordinal = anonymous;
                if s.id.is_none() {
                    anonymous += 1;
                }
                s.to_runner_step(ordinal, id)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::Workflow;

    fn tok(yaml: &str) -> Json {
        let n = Node::parse(yaml, &Limits::default()).unwrap();
        TemplateToken::from_node(&n, &Limits::default())
            .unwrap()
            .to_runner_json()
    }

    #[test]
    fn token_json() {
        assert_eq!(tok("'hi'"), json!({"type": 0, "lit": "hi"}));
        assert_eq!(
            tok("'${{ github.ref }}'"),
            json!({"type": 3, "expr": "github.ref"})
        );
        assert_eq!(
            tok("\"it's {x} ${{ matrix.os }}\""),
            json!({"type": 3, "expr": "format('it''s {{x}} {0}', matrix.os)"})
        );
        assert_eq!(tok("true"), json!({"type": 5, "bool": true}));
        assert_eq!(tok("3"), json!({"type": 6, "num": 3}));
        assert_eq!(tok("1.5"), json!({"type": 6, "num": 1.5}));
        assert_eq!(tok("~"), json!({"type": 7}));
        assert_eq!(
            tok("{A: [1, x]}"),
            json!({"type": 2, "map": [{"Key": {"type": 0, "lit": "A"}, "Value": {"type": 1, "seq": [{"type": 6, "num": 1}, {"type": 0, "lit": "x"}]}}]})
        );
        assert_eq!(
            tok("'${{ hashFiles(''**/x'') }}'"),
            json!({"type": 3, "expr": "hashFiles('**/x')"})
        );
        let n = Node::parse("'${{ ( }}'", &Limits::default()).unwrap();
        assert!(TemplateToken::from_node(&n, &Limits::default()).is_err());
    }

    #[test]
    fn run_steps() {
        let wf = Workflow::parse(
            r#"
on: push
jobs:
  a:
    runs-on: x
    steps:
      - run: echo one
      - id: build
        name: Build ${{ matrix.os }}
        if: github.ref == 'x'
        run: make
        shell: bash
        working-directory: src
        env: {A: '${{ secrets.T }}'}
        continue-on-error: true
        timeout-minutes: 5
      - run: echo three
        if: ${{ always() }}
"#,
            &Limits::default(),
        )
        .unwrap();
        let ids: Vec<String> = (0..3).map(|i| format!("id-{i}")).collect();
        let steps = wf.jobs[0].runner_steps(&ids).unwrap();
        assert_eq!(
            steps[0],
            json!({
                "type": "action", "reference": {"type": "script"}, "id": "id-0",
                "name": "__run", "contextName": "__run", "condition": "success()",
                "inputs": {"type": 2, "map": [{"Key": {"type": 0, "lit": "script"}, "Value": {"type": 0, "lit": "echo one"}}]}
            })
        );
        let s = &steps[1];
        assert_eq!(s["contextName"], "build");
        assert_eq!(s["condition"], "success() && (github.ref == 'x')");
        assert_eq!(
            s["displayNameToken"],
            json!({"type": 3, "expr": "format('Build {0}', matrix.os)"})
        );
        assert_eq!(s["inputs"]["map"][1]["Key"]["lit"], "shell");
        assert_eq!(s["inputs"]["map"][2]["Key"]["lit"], "workingDirectory");
        assert_eq!(
            s["environment"]["map"][0]["Value"],
            json!({"type": 3, "expr": "secrets.T"})
        );
        assert_eq!(s["continueOnError"], json!({"type": 5, "bool": true}));
        assert_eq!(s["timeoutInMinutes"], json!({"type": 6, "num": 5}));
        assert_eq!(steps[2]["contextName"], "__run_2");
        assert_eq!(steps[2]["condition"], "always()");
        assert!(wf.jobs[0].runner_steps(&ids[..1]).is_err());
    }

    #[test]
    fn action_steps_are_refused() {
        let wf = Workflow::parse(
            "on: push\njobs: {a: {runs-on: x, steps: [{uses: actions/checkout@v4}]}}",
            &Limits::default(),
        )
        .unwrap();
        let e = wf.jobs[0].runner_steps(&["x".into()]).unwrap_err();
        assert!(e.message().contains("not supported by this server yet"));
    }
}
