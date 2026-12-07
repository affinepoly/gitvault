//! `strategy:` of a job: matrix expansion, `fail-fast` and `max-parallel`.

use crate::error::WorkflowError;
use crate::expr::{ExprContext, ExpressionString};
use crate::limits::Limits;
use crate::value::Value;
use crate::yaml::{Node, NodeKind};

/// A job's `strategy`, unevaluated (any value may be an expression).
#[derive(Clone, Debug, PartialEq)]
pub struct Strategy {
    /// `matrix`: a mapping, or one expression such as `${{ fromJSON(...) }}`.
    pub matrix: Option<Node>,
    /// `fail-fast` (default true).
    pub fail_fast: Option<Node>,
    /// `max-parallel` (default unlimited).
    pub max_parallel: Option<Node>,
}

/// One matrix combination: keys and values in matrix order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MatrixCombo {
    /// The key/value pairs.
    pub values: Vec<(String, Value)>,
}

impl MatrixCombo {
    /// The `matrix` context for this combination.
    ///
    /// # Returns
    /// An object of the pairs.
    pub fn as_value(&self) -> Value {
        Value::Object(self.values.iter().cloned().collect())
    }

    /// The suffix of the job's display name, like `(ubuntu, 18)`.
    ///
    /// # Note
    /// Arrays and objects appear as compact JSON.
    ///
    /// # Returns
    /// The suffix, or an empty string for no combination.
    pub fn display_suffix(&self) -> String {
        if self.values.is_empty() {
            return String::new();
        }
        let parts: Vec<String> = self
            .values
            .iter()
            .map(|(_, v)| match v {
                Value::Array(_) | Value::Object(_) => v.to_compact_json(),
                other => other.to_expr_string(),
            })
            .collect();
        format!("({})", parts.join(", "))
    }

    fn get(&self, key: &str) -> Option<&Value> {
        self.values.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    fn set(&mut self, key: &str, value: Value) {
        match self.values.iter_mut().find(|(k, _)| k == key) {
            Some((_, v)) => *v = value,
            None => self.values.push((key.to_string(), value)),
        }
    }
}

impl Strategy {
    /// Reads a `strategy:` node.
    ///
    /// # Parameters:
    /// - `node`: the value.
    ///
    /// # Returns
    /// The strategy.
    ///
    /// # Errors
    /// Not a mapping, or an unknown key.
    pub fn from_node(node: &Node) -> Result<Self, WorkflowError> {
        let m = node
            .as_mapping()
            .ok_or_else(|| node.error("Unexpected value for 'strategy'"))?;
        let mut s = Strategy {
            matrix: None,
            fail_fast: None,
            max_parallel: None,
        };
        for (k, v) in m {
            match k.as_str() {
                "matrix" => s.matrix = Some(v.clone()),
                "fail-fast" => s.fail_fast = Some(v.clone()),
                "max-parallel" => s.max_parallel = Some(v.clone()),
                _ => return Err(v.error(format!("Unexpected value '{k}'"))),
            }
        }
        Ok(s)
    }

    /// Evaluates a node: strings holding `${{ }}` are evaluated, the rest
    /// converted as is.
    ///
    /// # Parameters:
    /// - `node`: the node.
    /// - `ctx`: the contexts.
    /// - `limits`: the expression limits.
    ///
    /// # Returns
    /// The value.
    ///
    /// # Errors
    /// A failing expression.
    pub fn evaluate_node(
        node: &Node,
        ctx: &ExprContext,
        limits: &Limits,
    ) -> Result<Value, WorkflowError> {
        Ok(match &node.kind {
            NodeKind::String(s) if ExpressionString::has_expression(s) => {
                ExpressionString::evaluate_value(s, ctx, limits)
                    .map_err(|e| node.error(e.message()))?
            }
            NodeKind::Sequence(items) => Value::Array(
                items
                    .iter()
                    .map(|i| Self::evaluate_node(i, ctx, limits))
                    .collect::<Result<_, _>>()?,
            ),
            NodeKind::Mapping(m) => Value::Object(
                m.iter()
                    .map(|(k, v)| Ok((k.clone(), Self::evaluate_node(v, ctx, limits)?)))
                    .collect::<Result<_, WorkflowError>>()?,
            ),
            _ => node.to_value(),
        })
    }

    /// `fail-fast`.
    ///
    /// # Parameters:
    /// - `ctx`: the contexts.
    /// - `limits`: the expression limits.
    ///
    /// # Returns
    /// The value; true when absent.
    ///
    /// # Errors
    /// A failing expression or a non-boolean value.
    pub fn fail_fast(&self, ctx: &ExprContext, limits: &Limits) -> Result<bool, WorkflowError> {
        let Some(n) = &self.fail_fast else {
            return Ok(true);
        };
        match Self::evaluate_node(n, ctx, limits)? {
            Value::Bool(b) => Ok(b),
            Value::String(s) if s == "true" || s == "false" => Ok(s == "true"),
            _ => Err(n.error("'fail-fast' must be a boolean")),
        }
    }

    /// `max-parallel`.
    ///
    /// # Parameters:
    /// - `ctx`: the contexts.
    /// - `limits`: the expression limits.
    ///
    /// # Returns
    /// The limit, or `None` for unlimited.
    ///
    /// # Errors
    /// A failing expression, or not a positive integer.
    pub fn max_parallel(
        &self,
        ctx: &ExprContext,
        limits: &Limits,
    ) -> Result<Option<usize>, WorkflowError> {
        let Some(n) = &self.max_parallel else {
            return Ok(None);
        };
        let v = Self::evaluate_node(n, ctx, limits)?.to_number();
        if !(v.is_finite() && v >= 1.0 && v.fract() == 0.0) {
            return Err(n.error("'max-parallel' must be a positive integer"));
        }
        Ok(Some(v as usize))
    }

    /// Expands the matrix into its combinations: the product of the
    /// vectors, minus `exclude` entries (a combination is excluded when it
    /// has every key/value of the entry), plus `include` entries (added to
    /// each combination whose original values they do not change, or as a
    /// new combination when they fit none).
    ///
    /// # Parameters:
    /// - `ctx`: the contexts (`github`, `inputs`, `vars`, `needs`).
    /// - `limits`: `max_matrix_jobs` and the expression limits.
    ///
    /// # Returns
    /// The combinations; one empty combination when there is no matrix.
    ///
    /// # Errors
    /// A failing expression, a malformed matrix, an empty vector, an
    /// `exclude` key that is not a matrix key, no combinations left, or
    /// more than `max_matrix_jobs` combinations.
    pub fn expand(
        &self,
        ctx: &ExprContext,
        limits: &Limits,
    ) -> Result<Vec<MatrixCombo>, WorkflowError> {
        let Some(node) = &self.matrix else {
            return Ok(vec![MatrixCombo::default()]);
        };
        let err = |m: String| node.error(m);
        // Ordered (key, value) pairs of the matrix.
        let entries: Vec<(String, Value, Option<&Node>)> = match &node.kind {
            NodeKind::Mapping(m) => m
                .iter()
                .map(|(k, v)| Ok((k.clone(), Self::evaluate_node(v, ctx, limits)?, Some(v))))
                .collect::<Result<_, WorkflowError>>()?,
            NodeKind::String(_) => match Self::evaluate_node(node, ctx, limits)? {
                Value::Object(o) => o.into_iter().map(|(k, v)| (k, v, None)).collect(),
                _ => return Err(err("The matrix expression must produce an object".into())),
            },
            _ => return Err(err("Unexpected value for 'matrix'".into())),
        };
        let mut dims: Vec<(String, Vec<Value>)> = Vec::new();
        let mut include = Vec::new();
        let mut exclude = Vec::new();
        for (k, v, source) in entries {
            // Objects keep the key order of the file when written literally.
            let as_objects =
                |v: Value, what: &str| -> Result<Vec<Vec<(String, Value)>>, WorkflowError> {
                    let items = match v {
                        Value::Array(a) => a,
                        Value::Null => Vec::new(),
                        _ => return Err(err(format!("'{what}' must be a list of mappings"))),
                    };
                    let written = source.and_then(Node::as_sequence);
                    items
                        .into_iter()
                        .enumerate()
                        .map(|(i, item)| match item {
                            Value::Object(o) => {
                                let mut pairs: Vec<(String, Value)> = o.into_iter().collect();
                                if let Some(keys) =
                                    written.and_then(|w| w.get(i)).and_then(Node::as_mapping)
                                {
                                    pairs.sort_by_key(|(pk, _)| {
                                        keys.iter()
                                            .position(|(nk, _)| nk == pk)
                                            .unwrap_or(usize::MAX)
                                    });
                                }
                                Ok(pairs)
                            }
                            _ => Err(err(format!("'{what}' must be a list of mappings"))),
                        })
                        .collect()
                };
            match k.as_str() {
                "include" => include = as_objects(v, "include")?,
                "exclude" => exclude = as_objects(v, "exclude")?,
                _ => match v {
                    Value::Array(a) if a.is_empty() => {
                        return Err(err(format!(
                            "Matrix vector '{k}' does not contain any values"
                        )));
                    }
                    Value::Array(a) => dims.push((k, a)),
                    _ => return Err(err(format!("Matrix vector '{k}' must be a list"))),
                },
            }
        }
        let too_many = || {
            err(format!(
                "The matrix has more than {} combinations",
                limits.max_matrix_jobs
            ))
        };
        let mut combos: Vec<MatrixCombo> = Vec::new();
        if !dims.is_empty() {
            combos.push(MatrixCombo::default());
            for (k, values) in &dims {
                if combos.len().saturating_mul(values.len()) > limits.max_matrix_jobs {
                    return Err(too_many());
                }
                combos = combos
                    .iter()
                    .flat_map(|c| {
                        values.iter().map(move |v| {
                            let mut c = c.clone();
                            c.values.push((k.clone(), v.clone()));
                            c
                        })
                    })
                    .collect();
            }
        }
        for ex in &exclude {
            if let Some((k, _)) = ex.iter().find(|(k, _)| !dims.iter().any(|(d, _)| d == k)) {
                return Err(err(format!(
                    "Matrix exclude key '{k}' does not match any key within the matrix"
                )));
            }
            combos.retain(|c| {
                !ex.iter()
                    .all(|(k, v)| c.get(k).is_some_and(|cv| cv.deep_eq(v)))
            });
        }
        let originals = combos.len();
        for inc in include {
            let mut added = false;
            for c in combos.iter_mut().take(originals) {
                let fits = inc
                    .iter()
                    .filter(|(k, _)| dims.iter().any(|(d, _)| d == k))
                    .all(|(k, v)| c.get(k).is_some_and(|cv| cv.deep_eq(v)));
                if fits {
                    for (k, v) in &inc {
                        if !dims.iter().any(|(d, _)| d == k) {
                            c.set(k, v.clone());
                        }
                    }
                    added = true;
                }
            }
            if !added {
                combos.push(MatrixCombo { values: inc });
                if combos.len() > limits.max_matrix_jobs {
                    return Err(too_many());
                }
            }
        }
        if combos.is_empty() {
            return Err(err("The matrix produced no combinations".into()));
        }
        Ok(combos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strategy(yaml: &str) -> Strategy {
        let n = Node::parse(yaml, &Limits::default()).unwrap();
        Strategy::from_node(&n).unwrap()
    }

    fn expand(yaml: &str) -> Result<Vec<MatrixCombo>, WorkflowError> {
        strategy(yaml).expand(&ExprContext::new(), &Limits::default())
    }

    fn suffixes(c: &[MatrixCombo]) -> Vec<String> {
        c.iter().map(MatrixCombo::display_suffix).collect()
    }

    #[test]
    fn product_in_order() {
        let c = expand("matrix: {os: [ubuntu, windows], node: [14, 16]}").unwrap();
        assert_eq!(
            suffixes(&c),
            [
                "(ubuntu, 14)",
                "(ubuntu, 16)",
                "(windows, 14)",
                "(windows, 16)"
            ]
        );
        assert_eq!(c[0].as_value().get("node"), Some(&Value::Number(14.0)));
    }

    #[test]
    fn include_follows_github_rules() {
        let c = expand(
            "matrix:\n  fruit: [apple, pear]\n  animal: [cat, dog]\n  include:\n    - color: green\n    - color: pink\n      animal: cat\n    - fruit: apple\n      shape: circle\n    - fruit: banana\n    - fruit: banana\n      animal: cat\n",
        )
        .unwrap();
        assert_eq!(c.len(), 6);
        assert_eq!(
            c[0].as_value().get("color"),
            Some(&Value::String("pink".into()))
        );
        assert_eq!(
            c[0].as_value().get("shape"),
            Some(&Value::String("circle".into()))
        );
        assert_eq!(
            c[1].as_value().get("color"),
            Some(&Value::String("green".into()))
        );
        assert_eq!(
            c[2].as_value().get("color"),
            Some(&Value::String("pink".into()))
        );
        assert_eq!(c[2].as_value().get("shape"), None);
        assert_eq!(suffixes(&c[4..]), ["(banana)", "(banana, cat)"]);
    }

    #[test]
    fn exclude_matches_partially() {
        let c = expand("matrix: {os: [a, b], v: [1, 2], exclude: [{os: a}]}").unwrap();
        assert_eq!(suffixes(&c), ["(b, 1)", "(b, 2)"]);
        assert!(expand("matrix: {os: [a], exclude: [{nope: a}]}").is_err());
        assert!(expand("matrix: {os: [a], exclude: [{os: a}]}")
            .unwrap_err()
            .message()
            .contains("no combinations"));
    }

    #[test]
    fn errors_and_defaults() {
        assert!(expand("matrix: {os: []}")
            .unwrap_err()
            .message()
            .contains("does not contain any values"));
        assert!(expand("matrix: {}").is_err());
        let s = Strategy {
            matrix: None,
            fail_fast: None,
            max_parallel: None,
        };
        let c = s.expand(&ExprContext::new(), &Limits::default()).unwrap();
        assert_eq!(c, vec![MatrixCombo::default()]);
        assert_eq!(c[0].display_suffix(), "");
        assert!(s
            .fail_fast(&ExprContext::new(), &Limits::default())
            .unwrap());
        let s = strategy("fail-fast: false\nmax-parallel: 2\n");
        assert!(!s
            .fail_fast(&ExprContext::new(), &Limits::default())
            .unwrap());
        assert_eq!(
            s.max_parallel(&ExprContext::new(), &Limits::default())
                .unwrap(),
            Some(2)
        );
        let s = strategy("max-parallel: 0\n");
        assert!(s
            .max_parallel(&ExprContext::new(), &Limits::default())
            .is_err());
    }

    #[test]
    fn limit_and_from_json() {
        let big: Vec<String> = (0..20).map(|i| i.to_string()).collect();
        let y = format!("matrix: {{a: [{0}], b: [{0}]}}", big.join(","));
        assert!(expand(&y).unwrap_err().message().contains("more than 256"));
        let ctx = ExprContext::new().with(
            "inputs",
            Value::object().with(
                "m",
                Value::String("{\"os\":[\"x\",\"y\"],\"cfg\":[{\"a\":1}]}".into()),
            ),
        );
        let c = strategy("matrix: ${{ fromJSON(inputs.m) }}")
            .expand(&ctx, &Limits::default())
            .unwrap();
        assert_eq!(suffixes(&c), ["({\"a\":1}, x)", "({\"a\":1}, y)"]);
        let c = strategy("matrix: {os: '${{ fromJSON(''[\"p\",\"q\"]'') }}'}")
            .expand(&ctx, &Limits::default())
            .unwrap();
        assert_eq!(c.len(), 2);
    }
}
