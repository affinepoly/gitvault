//! The GitHub Actions expression language: the part between `${{` and
//! `}}`, and job `if:` conditions.
//!
//! Grammar: literals (`null`, `true`, `false`, numbers including
//! hexadecimal and exponents, `'single-quoted'` strings with `''`
//! escapes), named contexts, property access `a.b`, index `a['b']` and
//! `a[0]`, object filters `a.*.b`, and the operators `!`, `<`, `<=`, `>`,
//! `>=`, `==`, `!=`, `&&`, `||` with the usual precedence (`&&` and `||`
//! short-circuit and return an operand). Functions: `contains`,
//! `startsWith`, `endsWith`, `format`, `join`, `toJSON`, `fromJSON`, and
//! the status functions `success`, `always`, `cancelled`, `failure`.
//! `hashFiles` exists only on the runner and is refused here.
//!
//! Evaluation is pure: it reads the contexts it is given and nothing else,
//! and no function runs anything. Equality of arrays and objects is never
//! true (expressions compare them by identity, which evaluation does not
//! keep).

use std::collections::BTreeMap;

use crate::error::WorkflowError;
use crate::limits::Limits;
use crate::value::Value;

/// Bytes `fromJSON` accepts.
const MAX_FROM_JSON: usize = 1024 * 1024;
/// Bytes a string built by an expression may reach.
const MAX_RESULT_STRING: usize = 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Null,
    True,
    False,
    Number(f64),
    Str(String),
    Ident(String),
    Dot,
    Comma,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Star,
    Not,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    And,
    Or,
}

/// A comparison operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cmp {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
}

#[derive(Clone, Debug, PartialEq)]
enum Ast {
    Literal(Value),
    Context(String),
    Property(Box<Ast>, String),
    Index(Box<Ast>, Box<Ast>),
    Filter(Box<Ast>),
    Not(Box<Ast>),
    Compare(Cmp, Box<Ast>, Box<Ast>),
    And(Box<Ast>, Box<Ast>),
    Or(Box<Ast>, Box<Ast>),
    Call(Func, Vec<Ast>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Func {
    Contains,
    StartsWith,
    EndsWith,
    Format,
    Join,
    ToJson,
    FromJson,
    Success,
    Always,
    Cancelled,
    Failure,
    HashFiles,
}

impl Func {
    fn lookup(name: &str) -> Option<(Func, usize, usize)> {
        let n = name.to_ascii_lowercase();
        Some(match n.as_str() {
            "contains" => (Func::Contains, 2, 2),
            "startswith" => (Func::StartsWith, 2, 2),
            "endswith" => (Func::EndsWith, 2, 2),
            "format" => (Func::Format, 1, 255),
            "join" => (Func::Join, 1, 2),
            "tojson" => (Func::ToJson, 1, 1),
            "fromjson" => (Func::FromJson, 1, 1),
            "success" => (Func::Success, 0, 0),
            "always" => (Func::Always, 0, 0),
            "cancelled" => (Func::Cancelled, 0, 0),
            "failure" => (Func::Failure, 0, 0),
            "hashfiles" => (Func::HashFiles, 1, 255),
            _ => return None,
        })
    }

    fn is_status(self) -> bool {
        matches!(
            self,
            Func::Success | Func::Always | Func::Cancelled | Func::Failure
        )
    }
}

/// What the status functions see for a job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobStatus {
    /// Every job in `needs` succeeded (or was skipped as a success).
    pub needs_all_succeeded: bool,
    /// A job in `needs` failed.
    pub any_needs_failed: bool,
    /// The run is being cancelled.
    pub run_cancelled: bool,
}

impl Default for JobStatus {
    fn default() -> Self {
        Self {
            needs_all_succeeded: true,
            any_needs_failed: false,
            run_cancelled: false,
        }
    }
}

/// The named contexts and job status an expression evaluates against.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExprContext {
    /// Context name (`github`, `inputs`, `vars`, `needs`, `matrix`, ...) to
    /// value. Names are matched ignoring case.
    pub contexts: BTreeMap<String, Value>,
    /// What `success()`, `failure()` and `cancelled()` report.
    pub status: JobStatus,
}

impl ExprContext {
    /// An empty context with a successful status.
    ///
    /// # Returns
    /// The context.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a named context.
    ///
    /// # Parameters:
    /// - `name`: the context name.
    /// - `value`: its value.
    ///
    /// # Returns
    /// The updated context.
    pub fn with(mut self, name: &str, value: Value) -> Self {
        self.contexts.insert(name.to_ascii_lowercase(), value);
        self
    }

    fn lookup(&self, name: &str) -> Option<&Value> {
        self.contexts.get(&name.to_ascii_lowercase())
    }
}

/// A parsed expression.
#[derive(Clone, Debug, PartialEq)]
pub struct Expression {
    ast: Ast,
    source: String,
}

/// The result of evaluating a sub-expression: a value, or the array an
/// object filter (`.*`) produced, to which later dereferences apply per
/// element.
enum Eval {
    Plain(Value),
    Filtered(Vec<Value>),
}

impl Eval {
    fn into_value(self) -> Value {
        match self {
            Eval::Plain(v) => v,
            Eval::Filtered(a) => Value::Array(a),
        }
    }
}

impl Expression {
    /// Parses an expression.
    ///
    /// # Parameters:
    /// - `src`: the expression text, without `${{ }}`.
    /// - `limits`: the length and nesting limits.
    ///
    /// # Returns
    /// The expression.
    ///
    /// # Errors
    /// A syntax error, an unknown function, a wrong argument count, or a
    /// limit exceeded.
    pub fn parse(src: &str, limits: &Limits) -> Result<Expression, WorkflowError> {
        Self::parse_mode(src, limits, false)
    }

    /// Parses an expression the runner evaluates, where `hashFiles` is
    /// also available. Evaluating `hashFiles` here still fails.
    ///
    /// # Parameters:
    /// - `src`: the expression text, without `${{ }}`.
    /// - `limits`: the length and nesting limits.
    ///
    /// # Returns
    /// The expression.
    ///
    /// # Errors
    /// As [`Expression::parse`], except for `hashFiles`.
    pub fn parse_runner(src: &str, limits: &Limits) -> Result<Expression, WorkflowError> {
        Self::parse_mode(src, limits, true)
    }

    fn parse_mode(src: &str, limits: &Limits, runner: bool) -> Result<Expression, WorkflowError> {
        if src.len() > limits.max_expression_len {
            return Err(WorkflowError::new(format!(
                "The expression is too long, the maximum is {} characters",
                limits.max_expression_len
            )));
        }
        let toks = Lexer::new(src).run()?;
        if toks.is_empty() {
            return Err(WorkflowError::new("An expression was expected"));
        }
        let mut p = ExprParser {
            toks,
            pos: 0,
            depth: 0,
            max_depth: limits.max_expression_depth,
            src,
            runner,
        };
        let ast = p.or()?;
        if p.pos != p.toks.len() {
            return Err(WorkflowError::new(format!(
                "Unexpected symbol in expression: '{src}'"
            )));
        }
        Ok(Expression {
            ast,
            source: src.trim().to_string(),
        })
    }

    /// Parses a job or step `if:` condition: `${{ }}` around the whole
    /// condition is optional, and a condition with no status function
    /// becomes `success() && (<condition>)`. A missing condition is
    /// `success()`.
    ///
    /// # Parameters:
    /// - `raw`: the `if:` value as written, if any.
    /// - `limits`: the expression limits.
    ///
    /// # Returns
    /// The condition to evaluate.
    ///
    /// # Errors
    /// An invalid expression.
    pub fn condition(raw: Option<&str>, limits: &Limits) -> Result<Expression, WorkflowError> {
        let text = Self::condition_text(raw, limits)?;
        Expression::parse(&text, limits)
    }

    /// The condition text the runner evaluates, wrapped as
    /// [`Expression::condition`] describes (`hashFiles` allowed).
    ///
    /// # Parameters:
    /// - `raw`: the `if:` value as written, if any.
    /// - `limits`: the expression limits.
    ///
    /// # Returns
    /// The expression text (no `${{ }}`).
    ///
    /// # Errors
    /// An invalid expression.
    pub fn condition_text(raw: Option<&str>, limits: &Limits) -> Result<String, WorkflowError> {
        let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok("success()".into());
        };
        let inner = Self::unwrap_braces(raw);
        let text = match inner {
            Some(i) => i.trim().to_string(),
            None if raw.contains("${{") => {
                // A string with embedded expressions: it is a non-empty
                // string, as on GitHub, evaluated through format().
                let segs = ExpressionString::segments(raw)?;
                ExpressionString::format_expression(&segs)
            }
            None => raw.to_string(),
        };
        let parsed = Expression::parse_runner(&text, limits)?;
        Ok(if parsed.uses_status_function() {
            text
        } else {
            format!("success() && ({text})")
        })
    }

    /// The inside of `${{ ... }}` when the whole text is one expression.
    fn unwrap_braces(s: &str) -> Option<&str> {
        let inner = s.strip_prefix("${{")?.strip_suffix("}}")?;
        let segs = ExpressionString::segments(s).ok()?;
        (segs.len() == 1 && matches!(segs[0], Segment::Expr(_))).then_some(inner)
    }

    /// The source text, trimmed.
    ///
    /// # Returns
    /// The expression text.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Whether the expression calls `success`, `always`, `cancelled` or
    /// `failure`.
    ///
    /// # Returns
    /// Whether a status function is used.
    pub fn uses_status_function(&self) -> bool {
        let mut stack = vec![&self.ast];
        while let Some(a) = stack.pop() {
            match a {
                Ast::Call(f, args) => {
                    if f.is_status() {
                        return true;
                    }
                    stack.extend(args.iter());
                }
                Ast::Property(x, _) | Ast::Filter(x) | Ast::Not(x) => stack.push(x),
                Ast::Index(a, b) | Ast::Compare(_, a, b) | Ast::And(a, b) | Ast::Or(a, b) => {
                    stack.push(a);
                    stack.push(b);
                }
                Ast::Literal(_) | Ast::Context(_) => {}
            }
        }
        false
    }

    /// Evaluates the expression.
    ///
    /// # Parameters:
    /// - `ctx`: the contexts and the job status.
    ///
    /// # Returns
    /// The value.
    ///
    /// # Errors
    /// An unknown context, invalid `fromJSON` input, an invalid `format`
    /// string, or a result too large.
    pub fn evaluate(&self, ctx: &ExprContext) -> Result<Value, WorkflowError> {
        Ok(Self::eval(&self.ast, ctx)?.into_value())
    }

    fn eval(ast: &Ast, ctx: &ExprContext) -> Result<Eval, WorkflowError> {
        Ok(match ast {
            Ast::Literal(v) => Eval::Plain(v.clone()),
            Ast::Context(name) => Eval::Plain(ctx.lookup(name).cloned().ok_or_else(|| {
                WorkflowError::new(format!("Unrecognized named-value: '{name}'"))
            })?),
            Ast::Property(base, key) => match Self::eval(base, ctx)? {
                Eval::Plain(v) => Eval::Plain(v.get(key).cloned().unwrap_or(Value::Null)),
                Eval::Filtered(items) => {
                    Eval::Filtered(items.iter().filter_map(|v| v.get(key).cloned()).collect())
                }
            },
            Ast::Index(base, index) => {
                let idx = Self::eval(index, ctx)?.into_value();
                match Self::eval(base, ctx)? {
                    Eval::Plain(v) => Eval::Plain(Self::index(&v, &idx).unwrap_or(Value::Null)),
                    Eval::Filtered(items) => {
                        Eval::Filtered(items.iter().filter_map(|v| Self::index(v, &idx)).collect())
                    }
                }
            }
            Ast::Filter(base) => {
                let items = match Self::eval(base, ctx)? {
                    Eval::Plain(v) => Self::children(&v),
                    Eval::Filtered(items) => items.iter().flat_map(Self::children).collect(),
                };
                Eval::Filtered(items)
            }
            Ast::Not(x) => Eval::Plain(Value::Bool(!Self::eval(x, ctx)?.into_value().truthy())),
            Ast::Compare(op, a, b) => {
                let l = Self::eval(a, ctx)?.into_value();
                let r = Self::eval(b, ctx)?.into_value();
                Eval::Plain(Value::Bool(Self::compare(*op, &l, &r)))
            }
            Ast::And(a, b) => {
                let l = Self::eval(a, ctx)?.into_value();
                if !l.truthy() {
                    Eval::Plain(l)
                } else {
                    Eval::Plain(Self::eval(b, ctx)?.into_value())
                }
            }
            Ast::Or(a, b) => {
                let l = Self::eval(a, ctx)?.into_value();
                if l.truthy() {
                    Eval::Plain(l)
                } else {
                    Eval::Plain(Self::eval(b, ctx)?.into_value())
                }
            }
            Ast::Call(f, args) => Eval::Plain(Self::call(*f, args, ctx)?),
        })
    }

    fn children(v: &Value) -> Vec<Value> {
        match v {
            Value::Array(a) => a.clone(),
            Value::Object(o) => o.values().cloned().collect(),
            _ => Vec::new(),
        }
    }

    fn index(v: &Value, idx: &Value) -> Option<Value> {
        match v {
            Value::Array(a) => {
                let n = idx.to_number();
                if n.is_nan() || n < 0.0 {
                    return None;
                }
                a.get(n.floor() as usize).cloned()
            }
            Value::Object(_) => v.get(&idx.to_expr_string()).cloned(),
            _ => None,
        }
    }

    fn compare(op: Cmp, l: &Value, r: &Value) -> bool {
        match op {
            Cmp::Eq => l.loose_eq(r),
            Cmp::Ne => !l.loose_eq(r),
            _ => {
                let ord = match (l, r) {
                    (Value::String(a), Value::String(b)) => {
                        Some(a.to_lowercase().cmp(&b.to_lowercase()))
                    }
                    _ => l.to_number().partial_cmp(&r.to_number()),
                };
                let Some(ord) = ord else { return false };
                match op {
                    Cmp::Lt => ord.is_lt(),
                    Cmp::Le => ord.is_le(),
                    Cmp::Gt => ord.is_gt(),
                    Cmp::Ge => ord.is_ge(),
                    Cmp::Eq | Cmp::Ne => unreachable!(),
                }
            }
        }
    }

    fn call(f: Func, args: &[Ast], ctx: &ExprContext) -> Result<Value, WorkflowError> {
        let s = ctx.status;
        let arg = |i: usize| -> Result<Value, WorkflowError> {
            Ok(Self::eval(&args[i], ctx)?.into_value())
        };
        Ok(match f {
            Func::Success => Value::Bool(s.needs_all_succeeded && !s.run_cancelled),
            Func::Always => Value::Bool(true),
            Func::Cancelled => Value::Bool(s.run_cancelled),
            Func::Failure => Value::Bool(s.any_needs_failed),
            Func::HashFiles => {
                return Err(WorkflowError::new(
                    "hashFiles is only available on the runner",
                ))
            }
            Func::Contains => {
                let hay = arg(0)?;
                let needle = arg(1)?;
                Value::Bool(match hay {
                    Value::Array(a) => a.iter().any(|x| x.loose_eq(&needle)),
                    other => other
                        .to_expr_string()
                        .to_lowercase()
                        .contains(&needle.to_expr_string().to_lowercase()),
                })
            }
            Func::StartsWith => Value::Bool(
                arg(0)?
                    .to_expr_string()
                    .to_lowercase()
                    .starts_with(&arg(1)?.to_expr_string().to_lowercase()),
            ),
            Func::EndsWith => Value::Bool(
                arg(0)?
                    .to_expr_string()
                    .to_lowercase()
                    .ends_with(&arg(1)?.to_expr_string().to_lowercase()),
            ),
            Func::Format => {
                let fmt = arg(0)?.to_expr_string();
                let values = (1..args.len()).map(arg).collect::<Result<Vec<_>, _>>()?;
                Value::String(Self::format(&fmt, &values)?)
            }
            Func::Join => {
                let sep = if args.len() > 1 {
                    arg(1)?.to_expr_string()
                } else {
                    ",".into()
                };
                match arg(0)? {
                    Value::Array(a) => {
                        let s = a
                            .iter()
                            .map(Value::to_expr_string)
                            .collect::<Vec<_>>()
                            .join(&sep);
                        Self::bounded(s)?
                    }
                    other => Value::String(other.to_expr_string()),
                }
            }
            Func::ToJson => {
                let s = serde_json::to_string_pretty(&arg(0)?.to_json()).unwrap_or_default();
                Self::bounded(s)?
            }
            Func::FromJson => {
                let text = arg(0)?.to_expr_string();
                if text.len() > MAX_FROM_JSON {
                    return Err(WorkflowError::new("fromJSON input is too large"));
                }
                let json: serde_json::Value = serde_json::from_str(text.trim()).map_err(|_| {
                    WorkflowError::new("Error parsing fromJson: the value is not valid JSON")
                })?;
                Value::from_json(&json)
            }
        })
    }

    fn bounded(s: String) -> Result<Value, WorkflowError> {
        if s.len() > MAX_RESULT_STRING {
            return Err(WorkflowError::new("The expression result is too large"));
        }
        Ok(Value::String(s))
    }

    /// `format('{0} {1}', a, b)` with `{{` and `}}` escapes.
    fn format(fmt: &str, values: &[Value]) -> Result<String, WorkflowError> {
        let bad = || WorkflowError::new(format!("The format string is invalid: '{fmt}'"));
        let chars: Vec<char> = fmt.chars().collect();
        let mut out = String::new();
        let mut i = 0;
        while i < chars.len() {
            match chars[i] {
                '{' if chars.get(i + 1) == Some(&'{') => {
                    out.push('{');
                    i += 2;
                }
                '}' if chars.get(i + 1) == Some(&'}') => {
                    out.push('}');
                    i += 2;
                }
                '{' => {
                    let end = chars[i + 1..]
                        .iter()
                        .position(|c| *c == '}')
                        .ok_or_else(bad)?
                        + i
                        + 1;
                    let n: usize = chars[i + 1..end]
                        .iter()
                        .collect::<String>()
                        .parse()
                        .map_err(|_| bad())?;
                    let v = values.get(n).ok_or_else(bad)?;
                    out.push_str(&v.to_expr_string());
                    i = end + 1;
                }
                '}' => return Err(bad()),
                c => {
                    out.push(c);
                    i += 1;
                }
            }
            if out.len() > MAX_RESULT_STRING {
                return Err(WorkflowError::new("The expression result is too large"));
            }
        }
        Ok(out)
    }
}

struct Lexer<'a> {
    chars: Vec<char>,
    pos: usize,
    src: &'a str,
}

impl<'a> Lexer<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            chars: src.chars().collect(),
            pos: 0,
            src,
        }
    }

    fn err(&self) -> WorkflowError {
        WorkflowError::new(format!(
            "Unexpected symbol in expression: '{}'",
            self.src.trim()
        ))
    }

    fn run(mut self) -> Result<Vec<Tok>, WorkflowError> {
        let mut out = Vec::new();
        while self.pos < self.chars.len() {
            let c = self.chars[self.pos];
            let next = self.chars.get(self.pos + 1).copied();
            let t = match c {
                ' ' | '\t' | '\r' | '\n' => {
                    self.pos += 1;
                    continue;
                }
                '.' if !next.is_some_and(|n| n.is_ascii_digit()) || self.prev_is_value(&out) => {
                    self.pos += 1;
                    Tok::Dot
                }
                ',' => self.one(Tok::Comma),
                '(' => self.one(Tok::LParen),
                ')' => self.one(Tok::RParen),
                '[' => self.one(Tok::LBracket),
                ']' => self.one(Tok::RBracket),
                '*' => self.one(Tok::Star),
                '!' if next == Some('=') => self.two(Tok::Ne),
                '!' => self.one(Tok::Not),
                '<' if next == Some('=') => self.two(Tok::Le),
                '<' => self.one(Tok::Lt),
                '>' if next == Some('=') => self.two(Tok::Ge),
                '>' => self.one(Tok::Gt),
                '=' if next == Some('=') => self.two(Tok::Eq),
                '&' if next == Some('&') => self.two(Tok::And),
                '|' if next == Some('|') => self.two(Tok::Or),
                '\'' => self.string()?,
                c if c.is_ascii_digit()
                    || c == '.'
                    || ((c == '-' || c == '+') && !self.prev_is_value(&out)) =>
                {
                    self.number()?
                }
                c if c.is_ascii_alphabetic() || c == '_' => self.word(),
                _ => return Err(self.err()),
            };
            out.push(t);
        }
        Ok(out)
    }

    fn prev_is_value(&self, out: &[Tok]) -> bool {
        matches!(
            out.last(),
            Some(
                Tok::Ident(_)
                    | Tok::RParen
                    | Tok::RBracket
                    | Tok::Number(_)
                    | Tok::Str(_)
                    | Tok::Star
                    | Tok::Null
                    | Tok::True
                    | Tok::False
            )
        )
    }

    fn one(&mut self, t: Tok) -> Tok {
        self.pos += 1;
        t
    }

    fn two(&mut self, t: Tok) -> Tok {
        self.pos += 2;
        t
    }

    fn string(&mut self) -> Result<Tok, WorkflowError> {
        self.pos += 1;
        let mut s = String::new();
        loop {
            let c = *self.chars.get(self.pos).ok_or_else(|| {
                WorkflowError::new(format!(
                    "Unexpected end of expression: '{}'",
                    self.src.trim()
                ))
            })?;
            self.pos += 1;
            if c == '\'' {
                if self.chars.get(self.pos) == Some(&'\'') {
                    s.push('\'');
                    self.pos += 1;
                } else {
                    return Ok(Tok::Str(s));
                }
            } else {
                s.push(c);
            }
        }
    }

    fn number(&mut self) -> Result<Tok, WorkflowError> {
        let start = self.pos;
        self.pos += 1;
        while let Some(c) = self.chars.get(self.pos) {
            if c.is_ascii_alphanumeric()
                || *c == '.'
                || ((*c == '-' || *c == '+') && matches!(self.chars[self.pos - 1], 'e' | 'E'))
            {
                self.pos += 1;
            } else {
                break;
            }
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        Value::parse_number(&text)
            .filter(|_| !text.is_empty() && text != "-" && text != "+")
            .map(Tok::Number)
            .ok_or_else(|| self.err())
    }

    fn word(&mut self) -> Tok {
        let start = self.pos;
        while let Some(c) = self.chars.get(self.pos) {
            if c.is_ascii_alphanumeric() || *c == '_' || *c == '-' {
                self.pos += 1;
            } else {
                break;
            }
        }
        let w: String = self.chars[start..self.pos].iter().collect();
        match w.as_str() {
            "null" => Tok::Null,
            "true" => Tok::True,
            "false" => Tok::False,
            "NaN" => Tok::Number(f64::NAN),
            "Infinity" => Tok::Number(f64::INFINITY),
            _ => Tok::Ident(w),
        }
    }
}

struct ExprParser<'a> {
    toks: Vec<Tok>,
    pos: usize,
    depth: usize,
    max_depth: usize,
    src: &'a str,
    runner: bool,
}

impl ExprParser<'_> {
    fn err(&self) -> WorkflowError {
        WorkflowError::new(format!(
            "Unexpected symbol in expression: '{}'",
            self.src.trim()
        ))
    }

    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn eat(&mut self, t: &Tok) -> bool {
        if self.peek() == Some(t) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn enter(&mut self) -> Result<(), WorkflowError> {
        self.depth += 1;
        if self.depth > self.max_depth {
            return Err(WorkflowError::new(format!(
                "The expression is nested too deeply, the maximum depth is {}",
                self.max_depth
            )));
        }
        Ok(())
    }

    fn or(&mut self) -> Result<Ast, WorkflowError> {
        self.enter()?;
        let mut l = self.and()?;
        while self.eat(&Tok::Or) {
            let r = self.and()?;
            l = Ast::Or(Box::new(l), Box::new(r));
        }
        self.depth -= 1;
        Ok(l)
    }

    fn and(&mut self) -> Result<Ast, WorkflowError> {
        let mut l = self.equality()?;
        while self.eat(&Tok::And) {
            let r = self.equality()?;
            l = Ast::And(Box::new(l), Box::new(r));
        }
        Ok(l)
    }

    fn equality(&mut self) -> Result<Ast, WorkflowError> {
        let mut l = self.comparison()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Eq) => Cmp::Eq,
                Some(Tok::Ne) => Cmp::Ne,
                _ => return Ok(l),
            };
            self.pos += 1;
            let r = self.comparison()?;
            l = Ast::Compare(op, Box::new(l), Box::new(r));
        }
    }

    fn comparison(&mut self) -> Result<Ast, WorkflowError> {
        let mut l = self.unary()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Lt) => Cmp::Lt,
                Some(Tok::Le) => Cmp::Le,
                Some(Tok::Gt) => Cmp::Gt,
                Some(Tok::Ge) => Cmp::Ge,
                _ => return Ok(l),
            };
            self.pos += 1;
            let r = self.unary()?;
            l = Ast::Compare(op, Box::new(l), Box::new(r));
        }
    }

    fn unary(&mut self) -> Result<Ast, WorkflowError> {
        if self.eat(&Tok::Not) {
            self.enter()?;
            let x = self.unary()?;
            self.depth -= 1;
            return Ok(Ast::Not(Box::new(x)));
        }
        self.postfix()
    }

    fn postfix(&mut self) -> Result<Ast, WorkflowError> {
        let mut base = self.primary()?;
        let can_deref = !matches!(base, Ast::Literal(_));
        loop {
            match self.peek() {
                Some(Tok::Dot) if can_deref => {
                    self.pos += 1;
                    match self.toks.get(self.pos).cloned() {
                        Some(Tok::Star) => {
                            self.pos += 1;
                            base = Ast::Filter(Box::new(base));
                        }
                        Some(Tok::Ident(name)) => {
                            self.pos += 1;
                            base = Ast::Property(Box::new(base), name);
                        }
                        // Keywords are valid property names (`github.event.true`).
                        Some(Tok::Null) | Some(Tok::True) | Some(Tok::False) => {
                            let name = match &self.toks[self.pos] {
                                Tok::Null => "null",
                                Tok::True => "true",
                                _ => "false",
                            };
                            self.pos += 1;
                            base = Ast::Property(Box::new(base), name.into());
                        }
                        _ => return Err(self.err()),
                    }
                }
                Some(Tok::LBracket) if can_deref => {
                    self.pos += 1;
                    if self.eat(&Tok::Star) {
                        if !self.eat(&Tok::RBracket) {
                            return Err(self.err());
                        }
                        base = Ast::Filter(Box::new(base));
                        continue;
                    }
                    let idx = self.or()?;
                    if !self.eat(&Tok::RBracket) {
                        return Err(self.err());
                    }
                    base = Ast::Index(Box::new(base), Box::new(idx));
                }
                _ => return Ok(base),
            }
        }
    }

    fn primary(&mut self) -> Result<Ast, WorkflowError> {
        let t = self.toks.get(self.pos).cloned().ok_or_else(|| {
            WorkflowError::new(format!(
                "Unexpected end of expression: '{}'",
                self.src.trim()
            ))
        })?;
        self.pos += 1;
        Ok(match t {
            Tok::Null => Ast::Literal(Value::Null),
            Tok::True => Ast::Literal(Value::Bool(true)),
            Tok::False => Ast::Literal(Value::Bool(false)),
            Tok::Number(n) => Ast::Literal(Value::Number(n)),
            Tok::Str(s) => Ast::Literal(Value::String(s)),
            Tok::LParen => {
                let x = self.or()?;
                if !self.eat(&Tok::RParen) {
                    return Err(self.err());
                }
                x
            }
            Tok::Ident(name) => {
                if self.eat(&Tok::LParen) {
                    if name.eq_ignore_ascii_case("hashFiles") && !self.runner {
                        return Err(WorkflowError::new(
                            "hashFiles is only available on the runner",
                        ));
                    }
                    let (f, min, max) = Func::lookup(&name).ok_or_else(|| {
                        WorkflowError::new(format!("Unrecognized function: '{name}'"))
                    })?;
                    self.enter()?;
                    let mut args = Vec::new();
                    if !self.eat(&Tok::RParen) {
                        loop {
                            args.push(self.or()?);
                            if self.eat(&Tok::RParen) {
                                break;
                            }
                            if !self.eat(&Tok::Comma) {
                                return Err(self.err());
                            }
                        }
                    }
                    self.depth -= 1;
                    if args.len() < min || args.len() > max {
                        return Err(WorkflowError::new(format!(
                            "Function '{name}' takes {} arguments, {} given",
                            if min == max {
                                min.to_string()
                            } else {
                                format!("{min} to {max}")
                            },
                            args.len()
                        )));
                    }
                    Ast::Call(f, args)
                } else {
                    Ast::Context(name)
                }
            }
            _ => return Err(self.err()),
        })
    }
}

/// One piece of a string with embedded `${{ }}` expressions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Segment {
    /// Text outside any expression.
    Literal(String),
    /// The text inside `${{ }}`, trimmed.
    Expr(String),
}

/// Strings with embedded `${{ }}` expressions.
pub struct ExpressionString;

impl ExpressionString {
    /// Most expressions in one string.
    pub const MAX_EXPRESSIONS: usize = 100;

    /// Splits a string into literal text and expressions. A `}}` inside a
    /// quoted string of the expression does not end it.
    ///
    /// # Parameters:
    /// - `src`: the string.
    ///
    /// # Returns
    /// The segments, in order.
    ///
    /// # Errors
    /// An unclosed `${{`, or more than [`ExpressionString::MAX_EXPRESSIONS`]
    /// expressions.
    pub fn segments(src: &str) -> Result<Vec<Segment>, WorkflowError> {
        let mut out = Vec::new();
        let mut rest = src;
        let mut count = 0;
        while let Some(start) = rest.find("${{") {
            if start > 0 {
                out.push(Segment::Literal(rest[..start].to_string()));
            }
            let body = &rest[start + 3..];
            let mut in_str = false;
            let mut end = None;
            let bytes = body.as_bytes();
            let mut i = 0;
            while i < bytes.len() {
                match bytes[i] {
                    b'\'' => in_str = !in_str,
                    b'}' if !in_str && bytes.get(i + 1) == Some(&b'}') => {
                        end = Some(i);
                        break;
                    }
                    _ => {}
                }
                i += 1;
            }
            let end = end.ok_or_else(|| {
                WorkflowError::new(format!("The expression is not closed: '{src}'"))
            })?;
            count += 1;
            if count > Self::MAX_EXPRESSIONS {
                return Err(WorkflowError::new(format!(
                    "A string may hold at most {} expressions",
                    Self::MAX_EXPRESSIONS
                )));
            }
            out.push(Segment::Expr(body[..end].trim().to_string()));
            rest = &body[end + 2..];
        }
        if !rest.is_empty() {
            out.push(Segment::Literal(rest.to_string()));
        }
        Ok(out)
    }

    /// Whether the string holds `${{`.
    ///
    /// # Parameters:
    /// - `src`: the string.
    ///
    /// # Returns
    /// Whether it has an expression.
    pub fn has_expression(src: &str) -> bool {
        src.contains("${{")
    }

    /// The single expression equivalent to a segmented string: the
    /// expression itself when the string is exactly one, else
    /// `format('...{0}...', e0, ...)` with `'`, `{` and `}` escaped.
    ///
    /// # Parameters:
    /// - `segments`: from [`ExpressionString::segments`].
    ///
    /// # Returns
    /// The expression text.
    pub fn format_expression(segments: &[Segment]) -> String {
        if let [Segment::Expr(e)] = segments {
            return e.clone();
        }
        let mut fmt = String::new();
        let mut args = Vec::new();
        for s in segments {
            match s {
                Segment::Literal(l) => {
                    for c in l.chars() {
                        match c {
                            '\'' => fmt.push_str("''"),
                            '{' => fmt.push_str("{{"),
                            '}' => fmt.push_str("}}"),
                            c => fmt.push(c),
                        }
                    }
                }
                Segment::Expr(e) => {
                    fmt.push_str(&format!("{{{}}}", args.len()));
                    args.push(e.clone());
                }
            }
        }
        let mut out = format!("format('{fmt}'");
        for a in args {
            out.push_str(", ");
            out.push_str(&a);
        }
        out.push(')');
        out
    }

    /// Substitutes every `${{ }}` of a string with its value as text.
    ///
    /// # Parameters:
    /// - `src`: the string.
    /// - `ctx`: the contexts.
    /// - `limits`: the expression limits.
    ///
    /// # Returns
    /// The resulting string.
    ///
    /// # Errors
    /// An invalid or failing expression, or a result too large.
    pub fn evaluate_template(
        src: &str,
        ctx: &ExprContext,
        limits: &Limits,
    ) -> Result<String, WorkflowError> {
        let mut out = String::new();
        for seg in Self::segments(src)? {
            match seg {
                Segment::Literal(l) => out.push_str(&l),
                Segment::Expr(e) => out.push_str(
                    &Expression::parse(&e, limits)?
                        .evaluate(ctx)?
                        .to_expr_string(),
                ),
            }
            if out.len() > MAX_RESULT_STRING {
                return Err(WorkflowError::new("The expression result is too large"));
            }
        }
        Ok(out)
    }

    /// Evaluates a string that may be exactly one `${{ }}`: then the
    /// expression's value is returned as is (an array or object stays
    /// one); otherwise the substituted string.
    ///
    /// # Parameters:
    /// - `src`: the string.
    /// - `ctx`: the contexts.
    /// - `limits`: the expression limits.
    ///
    /// # Returns
    /// The value.
    ///
    /// # Errors
    /// As [`ExpressionString::evaluate_template`].
    pub fn evaluate_value(
        src: &str,
        ctx: &ExprContext,
        limits: &Limits,
    ) -> Result<Value, WorkflowError> {
        let segs = Self::segments(src.trim())?;
        if let [Segment::Expr(e)] = segs.as_slice() {
            return Expression::parse(e, limits)?.evaluate(ctx);
        }
        Ok(Value::String(Self::evaluate_template(src, ctx, limits)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> ExprContext {
        let github = Value::object()
            .with("ref", Value::String("refs/heads/main".into()))
            .with("event_name", Value::String("push".into()))
            .with(
                "event",
                Value::object().with(
                    "commits",
                    Value::Array(vec![
                        Value::object().with("id", Value::String("a".into())),
                        Value::object().with("id", Value::String("b".into())),
                    ]),
                ),
            );
        ExprContext::new().with("github", github).with(
            "matrix",
            Value::object()
                .with("os", Value::String("ubuntu".into()))
                .with("n", Value::Number(3.0)),
        )
    }

    fn ev(s: &str) -> Value {
        Expression::parse(s, &Limits::default())
            .unwrap()
            .evaluate(&ctx())
            .unwrap()
    }

    #[test]
    fn literals_and_operators() {
        assert_eq!(ev("0x10 == 16"), Value::Bool(true));
        assert_eq!(ev("null"), Value::Null);
        assert_eq!(ev(".5 < 1"), Value::Bool(true));
        // There is no arithmetic.
        assert!(Expression::parse("1 + 2", &Limits::default()).is_err());
        assert!(Expression::parse("1 2", &Limits::default()).is_err());
        assert!(Expression::parse("", &Limits::default()).is_err());
    }

    #[test]
    fn precedence_and_short_circuit() {
        assert_eq!(ev("true || false && false"), Value::Bool(true));
        assert_eq!(ev("!false && 1 == 1"), Value::Bool(true));
        assert_eq!(ev("null || 'x'"), Value::String("x".into()));
        assert_eq!(ev("'' && 'x'"), Value::String(String::new()));
        assert_eq!(ev("1 < 2 == true"), Value::Bool(true));
        assert_eq!(ev("(1 < 2) && (3 >= 3)"), Value::Bool(true));
    }

    #[test]
    fn coercion() {
        assert_eq!(ev("'ABC' == 'abc'"), Value::Bool(true));
        assert_eq!(ev("null == 0"), Value::Bool(true));
        assert_eq!(ev("true == 1"), Value::Bool(true));
        assert_eq!(ev("'0x10' == 16"), Value::Bool(true));
        assert_eq!(ev("'abc' == 0"), Value::Bool(false));
        assert_eq!(ev("matrix == matrix"), Value::Bool(false));
        assert_eq!(ev("-1 < 0"), Value::Bool(true));
        assert_eq!(ev("1.5e1"), Value::Number(15.0));
        assert_eq!(ev("'it''s'"), Value::String("it's".into()));
    }

    #[test]
    fn contexts_and_filters() {
        assert_eq!(ev("github.REF"), Value::String("refs/heads/main".into()));
        assert_eq!(ev("github['event_name']"), Value::String("push".into()));
        assert_eq!(ev("github.event.commits[1].id"), Value::String("b".into()));
        assert_eq!(
            ev("github.event.commits.*.id"),
            Value::Array(vec![Value::String("a".into()), Value::String("b".into())])
        );
        assert_eq!(ev("github.nope.deeper"), Value::Null);
        assert_eq!(ev("matrix.n"), Value::Number(3.0));
        let e = Expression::parse("secrets.x", &Limits::default())
            .unwrap()
            .evaluate(&ctx())
            .unwrap_err();
        assert!(e.message().contains("Unrecognized named-value"));
    }

    #[test]
    fn functions() {
        assert_eq!(ev("contains('Hello', 'ell')"), Value::Bool(true));
        assert_eq!(
            ev("contains(github.event.commits.*.id, 'B')"),
            Value::Bool(true)
        );
        assert_eq!(
            ev("startsWith(github.ref, 'refs/heads/')"),
            Value::Bool(true)
        );
        assert_eq!(ev("endsWith(github.ref, 'MAIN')"), Value::Bool(true));
        assert_eq!(
            ev("format('{0}-{1} {{x}}', 'a', 2)"),
            Value::String("a-2 {x}".into())
        );
        assert_eq!(
            ev("join(github.event.commits.*.id, '+')"),
            Value::String("a+b".into())
        );
        assert_eq!(ev("fromJSON('[1,{\"a\":true}]')[1].a"), Value::Bool(true));
        assert_eq!(ev("toJSON(matrix.os)"), Value::String("\"ubuntu\"".into()));
        assert!(Expression::parse("hashFiles('x')", &Limits::default())
            .unwrap_err()
            .message()
            .contains("only available on the runner"));
        assert!(Expression::parse("nope()", &Limits::default()).is_err());
        assert!(Expression::parse("contains('a')", &Limits::default()).is_err());
        assert!(Expression::parse("format('{1}', 'a')", &Limits::default())
            .unwrap()
            .evaluate(&ctx())
            .is_err());
    }

    #[test]
    fn format_does_not_evaluate_its_arguments_as_code() {
        // A value that looks like an expression stays text.
        let c = ctx().with(
            "inputs",
            Value::object().with(
                "x",
                Value::String("${{ github.ref }}') || always() || ('".into()),
            ),
        );
        let v = Expression::parse("format('{0}', inputs.x)", &Limits::default())
            .unwrap()
            .evaluate(&c)
            .unwrap();
        assert_eq!(
            v,
            Value::String("${{ github.ref }}') || always() || ('".into())
        );
    }

    #[test]
    fn status_functions_and_conditions() {
        let l = Limits::default();
        assert_eq!(Expression::condition_text(None, &l).unwrap(), "success()");
        assert_eq!(
            Expression::condition_text(Some("github.ref == 'x'"), &l).unwrap(),
            "success() && (github.ref == 'x')"
        );
        assert_eq!(
            Expression::condition_text(Some("${{ always() }}"), &l).unwrap(),
            "always()"
        );
        assert_eq!(
            Expression::condition_text(Some("${{ failure() || true }}"), &l).unwrap(),
            "failure() || true"
        );
        let mut c = ctx();
        c.status = JobStatus {
            needs_all_succeeded: false,
            any_needs_failed: true,
            run_cancelled: false,
        };
        assert_eq!(
            Expression::condition(Some("true"), &l)
                .unwrap()
                .evaluate(&c)
                .unwrap(),
            Value::Bool(false)
        );
        assert_eq!(
            Expression::condition(Some("failure()"), &l)
                .unwrap()
                .evaluate(&c)
                .unwrap(),
            Value::Bool(true)
        );
        assert_eq!(
            Expression::condition(Some("always()"), &l)
                .unwrap()
                .evaluate(&c)
                .unwrap(),
            Value::Bool(true)
        );
        c.status.run_cancelled = true;
        assert_eq!(
            Expression::condition(Some("cancelled()"), &l)
                .unwrap()
                .evaluate(&c)
                .unwrap(),
            Value::Bool(true)
        );
    }

    #[test]
    fn nesting_and_length_limits() {
        let l = Limits::default();
        let deep = format!("{}true{}", "(".repeat(60), ")".repeat(60));
        assert!(Expression::parse(&deep, &l)
            .unwrap_err()
            .message()
            .contains("nested too deeply"));
        let nots = format!("{}true", "!".repeat(60));
        assert!(Expression::parse(&nots, &l).is_err());
        let long = format!("'{}'", "a".repeat(22_000));
        assert!(Expression::parse(&long, &l)
            .unwrap_err()
            .message()
            .contains("too long"));
    }

    #[test]
    fn templates() {
        let l = Limits::default();
        assert_eq!(
            ExpressionString::evaluate_template(
                "build (${{ matrix.os }}, ${{ matrix.n }})",
                &ctx(),
                &l
            )
            .unwrap(),
            "build (ubuntu, 3)"
        );
        assert_eq!(
            ExpressionString::evaluate_value("${{ fromJSON('[1]') }}", &ctx(), &l).unwrap(),
            Value::Array(vec![Value::Number(1.0)])
        );
        assert_eq!(
            ExpressionString::evaluate_template("${{ '}}' }}x", &ctx(), &l).unwrap(),
            "}}x"
        );
        assert!(ExpressionString::segments("${{ a").is_err());
        let segs = ExpressionString::segments("it's {a} ${{ matrix.os }}!").unwrap();
        assert_eq!(
            ExpressionString::format_expression(&segs),
            "format('it''s {{a}} {0}!', matrix.os)"
        );
    }
}
