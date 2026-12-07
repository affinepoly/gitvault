//! A bounded YAML reader: the event parser of `yaml-rust2` feeding an
//! explicit stack, so limits apply while parsing and nothing recurses.
//!
//! Refused: anchors and aliases (no expansion attacks), tags other than
//! the standard `!!str`, `!!int`, `!!float`, `!!bool`, `!!null`, `!!seq`
//! and `!!map`, non-scalar or duplicate mapping keys, more than one
//! document, and input over the size, depth or node limits.

use yaml_rust2::parser::{Event, Parser, Tag};
use yaml_rust2::scanner::{Marker, TScalarStyle};

use crate::error::WorkflowError;
use crate::limits::Limits;
use crate::value::Value;

/// What a YAML node holds.
#[derive(Clone, Debug, PartialEq)]
pub enum NodeKind {
    /// `null`, `~` or an empty value.
    Null,
    /// A plain `true` or `false`.
    Bool(bool),
    /// A plain integer or float.
    Number(f64),
    /// Any other scalar; quoted scalars are always strings.
    String(String),
    /// A sequence.
    Sequence(Vec<Node>),
    /// A mapping with string keys, in file order.
    Mapping(Vec<(String, Node)>),
}

/// A YAML node and where it starts in the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// The content.
    pub kind: NodeKind,
    /// 1-based line.
    pub line: usize,
    /// 1-based column.
    pub column: usize,
}

impl Node {
    /// Parses one YAML document within the limits.
    ///
    /// # Parameters:
    /// - `source`: the YAML text.
    /// - `limits`: size, depth and node limits.
    ///
    /// # Returns
    /// The root node; `Null` for an empty document.
    ///
    /// # Errors
    /// Malformed YAML, a refused construct (see the module docs), or a
    /// limit exceeded.
    pub fn parse(source: &str, limits: &Limits) -> Result<Node, WorkflowError> {
        if source.len() > limits.max_bytes {
            return Err(WorkflowError::new(format!(
                "The workflow file is too large: {} bytes, the maximum is {} bytes",
                source.len(),
                limits.max_bytes
            )));
        }
        Builder::new(*limits).run(source)
    }

    /// A node at a position.
    ///
    /// # Parameters:
    /// - `kind`: the content.
    /// - `line`: 1-based line.
    /// - `column`: 1-based column.
    ///
    /// # Returns
    /// The node.
    pub fn new(kind: NodeKind, line: usize, column: usize) -> Self {
        Self { kind, line, column }
    }

    /// An error positioned at this node.
    ///
    /// # Parameters:
    /// - `message`: what is wrong.
    ///
    /// # Returns
    /// The error.
    pub fn error(&self, message: impl Into<String>) -> WorkflowError {
        WorkflowError::at(self.line, self.column, message)
    }

    /// The scalar as text: strings as-is, booleans `true`/`false`, numbers
    /// formatted as expressions do.
    ///
    /// # Returns
    /// The text; `None` for null, sequences and mappings.
    pub fn scalar_string(&self) -> Option<String> {
        match &self.kind {
            NodeKind::String(s) => Some(s.clone()),
            NodeKind::Bool(b) => Some(b.to_string()),
            NodeKind::Number(n) => Some(Value::format_number(*n)),
            _ => None,
        }
    }

    /// The scalar as text, or an error naming `what`.
    ///
    /// # Parameters:
    /// - `what`: the key, for the message.
    ///
    /// # Returns
    /// The text.
    ///
    /// # Errors
    /// When the node is not a non-null scalar.
    pub fn expect_string(&self, what: &str) -> Result<String, WorkflowError> {
        self.scalar_string()
            .ok_or_else(|| self.error(format!("Expected a string value for '{what}'")))
    }

    /// The mapping entries.
    ///
    /// # Returns
    /// The entries, or `None` when this is not a mapping.
    pub fn as_mapping(&self) -> Option<&[(String, Node)]> {
        match &self.kind {
            NodeKind::Mapping(m) => Some(m),
            _ => None,
        }
    }

    /// The sequence items.
    ///
    /// # Returns
    /// The items, or `None` when this is not a sequence.
    pub fn as_sequence(&self) -> Option<&[Node]> {
        match &self.kind {
            NodeKind::Sequence(s) => Some(s),
            _ => None,
        }
    }

    /// The value of a mapping key.
    ///
    /// # Parameters:
    /// - `key`: the key (exact match).
    ///
    /// # Returns
    /// The value, or `None`.
    pub fn get(&self, key: &str) -> Option<&Node> {
        self.as_mapping()?
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }

    /// Converts the node to a value (no expression evaluation).
    ///
    /// # Returns
    /// The value.
    pub fn to_value(&self) -> Value {
        match &self.kind {
            NodeKind::Null => Value::Null,
            NodeKind::Bool(b) => Value::Bool(*b),
            NodeKind::Number(n) => Value::Number(*n),
            NodeKind::String(s) => Value::String(s.clone()),
            NodeKind::Sequence(s) => Value::Array(s.iter().map(Node::to_value).collect()),
            NodeKind::Mapping(m) => {
                Value::Object(m.iter().map(|(k, v)| (k.clone(), v.to_value())).collect())
            }
        }
    }
}

/// One open collection on the builder's stack.
enum Frame {
    Seq {
        items: Vec<Node>,
        line: usize,
        column: usize,
    },
    Map {
        entries: Vec<(String, Node)>,
        key: Option<(String, usize, usize)>,
        line: usize,
        column: usize,
    },
}

/// Turns parser events into nodes.
struct Builder {
    limits: Limits,
    stack: Vec<Frame>,
    root: Option<Node>,
    nodes: usize,
    documents: usize,
}

impl Builder {
    fn new(limits: Limits) -> Self {
        Self {
            limits,
            stack: Vec::new(),
            root: None,
            nodes: 0,
            documents: 0,
        }
    }

    fn pos(m: &Marker) -> (usize, usize) {
        (m.line().max(1), m.col() + 1)
    }

    fn run(mut self, source: &str) -> Result<Node, WorkflowError> {
        let mut parser = Parser::new_from_str(source);
        loop {
            let (event, mark) = parser.next_token().map_err(|e| {
                let (l, c) = Self::pos(e.marker());
                WorkflowError::at(l, c, format!("Invalid YAML: {}", e.info()))
            })?;
            let (line, column) = Self::pos(&mark);
            match event {
                Event::StreamEnd => break,
                Event::StreamStart | Event::Nothing | Event::DocumentEnd => {}
                Event::DocumentStart => {
                    self.documents += 1;
                    if self.documents > 1 {
                        return Err(WorkflowError::at(
                            line,
                            column,
                            "A workflow file must hold exactly one YAML document",
                        ));
                    }
                }
                Event::Alias(_) => {
                    return Err(WorkflowError::at(
                        line,
                        column,
                        "YAML aliases are not supported in workflow files",
                    ));
                }
                Event::Scalar(text, style, anchor, tag) => {
                    Self::refuse_anchor(anchor, line, column)?;
                    let kind = Self::scalar(text, style, tag.as_ref(), line, column)?;
                    self.push(Node::new(kind, line, column))?;
                }
                Event::SequenceStart(anchor, tag) => {
                    Self::refuse_anchor(anchor, line, column)?;
                    Self::check_tag(tag.as_ref(), &["seq"], line, column)?;
                    self.open(
                        Frame::Seq {
                            items: Vec::new(),
                            line,
                            column,
                        },
                        line,
                        column,
                    )?;
                }
                Event::MappingStart(anchor, tag) => {
                    Self::refuse_anchor(anchor, line, column)?;
                    Self::check_tag(tag.as_ref(), &["map"], line, column)?;
                    self.open(
                        Frame::Map {
                            entries: Vec::new(),
                            key: None,
                            line,
                            column,
                        },
                        line,
                        column,
                    )?;
                }
                Event::SequenceEnd | Event::MappingEnd => {
                    let node = match self.stack.pop() {
                        Some(Frame::Seq {
                            items,
                            line,
                            column,
                        }) => Node::new(NodeKind::Sequence(items), line, column),
                        Some(Frame::Map {
                            entries,
                            line,
                            column,
                            ..
                        }) => Node::new(NodeKind::Mapping(entries), line, column),
                        None => {
                            return Err(WorkflowError::at(line, column, "Invalid YAML structure"))
                        }
                    };
                    self.push(node)?;
                }
            }
        }
        Ok(self.root.unwrap_or_else(|| Node::new(NodeKind::Null, 1, 1)))
    }

    fn refuse_anchor(anchor: usize, line: usize, column: usize) -> Result<(), WorkflowError> {
        if anchor != 0 {
            return Err(WorkflowError::at(
                line,
                column,
                "YAML anchors are not supported in workflow files",
            ));
        }
        Ok(())
    }

    fn check_tag(
        tag: Option<&Tag>,
        allowed: &[&str],
        line: usize,
        column: usize,
    ) -> Result<Option<String>, WorkflowError> {
        let Some(tag) = tag else { return Ok(None) };
        if tag.handle == "tag:yaml.org,2002:" && allowed.contains(&tag.suffix.as_str()) {
            return Ok(Some(tag.suffix.clone()));
        }
        Err(WorkflowError::at(
            line,
            column,
            format!("Unsupported YAML tag '{}{}'", tag.handle, tag.suffix),
        ))
    }

    fn scalar(
        text: String,
        style: TScalarStyle,
        tag: Option<&Tag>,
        line: usize,
        column: usize,
    ) -> Result<NodeKind, WorkflowError> {
        let tag = Self::check_tag(tag, &["str", "int", "float", "bool", "null"], line, column)?;
        if tag.as_deref() == Some("str") || style != TScalarStyle::Plain {
            return Ok(NodeKind::String(text));
        }
        let resolved = Self::resolve_plain(&text);
        match tag.as_deref() {
            None => Ok(resolved),
            Some("int") | Some("float") if matches!(resolved, NodeKind::Number(_)) => Ok(resolved),
            Some("bool") if matches!(resolved, NodeKind::Bool(_)) => Ok(resolved),
            Some("null") if matches!(resolved, NodeKind::Null) => Ok(resolved),
            Some(t) => Err(WorkflowError::at(
                line,
                column,
                format!("The value does not match its tag '!!{t}'"),
            )),
        }
    }

    /// YAML 1.2 core schema resolution of a plain scalar.
    fn resolve_plain(text: &str) -> NodeKind {
        match text {
            "" | "~" | "null" | "Null" | "NULL" => return NodeKind::Null,
            "true" | "True" | "TRUE" => return NodeKind::Bool(true),
            "false" | "False" | "FALSE" => return NodeKind::Bool(false),
            ".inf" | ".Inf" | ".INF" | "+.inf" | "+.Inf" | "+.INF" => {
                return NodeKind::Number(f64::INFINITY)
            }
            "-.inf" | "-.Inf" | "-.INF" => return NodeKind::Number(f64::NEG_INFINITY),
            ".nan" | ".NaN" | ".NAN" => return NodeKind::Number(f64::NAN),
            _ => {}
        }
        if let Some(h) = text.strip_prefix("0x") {
            if !h.is_empty() && h.bytes().all(|b| b.is_ascii_hexdigit()) {
                if let Ok(v) = u64::from_str_radix(h, 16) {
                    return NodeKind::Number(v as f64);
                }
            }
        }
        if let Some(o) = text.strip_prefix("0o") {
            if !o.is_empty() && o.bytes().all(|b| (b'0'..=b'7').contains(&b)) {
                if let Ok(v) = u64::from_str_radix(o, 8) {
                    return NodeKind::Number(v as f64);
                }
            }
        }
        if Self::is_core_number(text) {
            if let Ok(v) = text.parse::<f64>() {
                return NodeKind::Number(v);
            }
        }
        NodeKind::String(text.to_string())
    }

    /// `[-+]?(\.[0-9]+|[0-9]+(\.[0-9]*)?)([eE][-+]?[0-9]+)?`
    fn is_core_number(t: &str) -> bool {
        let b = t.as_bytes();
        let mut i = 0;
        if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
            i += 1;
        }
        let int_start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        let int_digits = i - int_start;
        let mut frac_digits = 0;
        if i < b.len() && b[i] == b'.' {
            i += 1;
            let s = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            frac_digits = i - s;
        }
        if int_digits == 0 && frac_digits == 0 {
            return false;
        }
        if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
            i += 1;
            if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
                i += 1;
            }
            let s = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            if i == s {
                return false;
            }
        }
        i == b.len()
    }

    fn count(&mut self, line: usize, column: usize) -> Result<(), WorkflowError> {
        self.nodes += 1;
        if self.nodes > self.limits.max_nodes {
            return Err(WorkflowError::at(
                line,
                column,
                format!(
                    "The workflow file has too many YAML nodes, the maximum is {}",
                    self.limits.max_nodes
                ),
            ));
        }
        Ok(())
    }

    fn open(&mut self, frame: Frame, line: usize, column: usize) -> Result<(), WorkflowError> {
        self.count(line, column)?;
        if let Some(Frame::Map { key: None, .. }) = self.stack.last() {
            return Err(WorkflowError::at(
                line,
                column,
                "Mapping keys must be strings",
            ));
        }
        if self.stack.len() >= self.limits.max_depth {
            return Err(WorkflowError::at(
                line,
                column,
                format!(
                    "The workflow file is nested too deeply, the maximum depth is {}",
                    self.limits.max_depth
                ),
            ));
        }
        self.stack.push(frame);
        Ok(())
    }

    /// Adds a finished node to the open collection (or makes it the root).
    fn push(&mut self, node: Node) -> Result<(), WorkflowError> {
        let is_scalar = !matches!(node.kind, NodeKind::Sequence(_) | NodeKind::Mapping(_));
        if is_scalar {
            self.count(node.line, node.column)?;
        }
        match self.stack.last_mut() {
            None => {
                if self.root.is_some() {
                    return Err(node.error("A workflow file must hold exactly one YAML document"));
                }
                self.root = Some(node);
            }
            Some(Frame::Seq { items, .. }) => items.push(node),
            Some(Frame::Map { entries, key, .. }) => match key.take() {
                None => {
                    let k = match &node.kind {
                        NodeKind::Null => return Err(node.error("Mapping keys must not be empty")),
                        _ if is_scalar => node.scalar_string().unwrap_or_default(),
                        _ => return Err(node.error("Mapping keys must be strings")),
                    };
                    if entries.iter().any(|(e, _)| *e == k) {
                        return Err(node.error(format!("'{k}' is already defined")));
                    }
                    *key = Some((k, node.line, node.column));
                }
                Some((k, _, _)) => entries.push((k, node)),
            },
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> Result<Node, WorkflowError> {
        Node::parse(s, &Limits::default())
    }

    #[test]
    fn scalars_follow_the_core_schema() {
        let n = parse("a: on\nb: yes\nc: 1.5\nd: '1'\ne: ~\nf: true\ng: 0x1f\nh: 1.10\n").unwrap();
        assert_eq!(n.get("a").unwrap().kind, NodeKind::String("on".into()));
        assert_eq!(n.get("b").unwrap().kind, NodeKind::String("yes".into()));
        assert_eq!(n.get("c").unwrap().kind, NodeKind::Number(1.5));
        assert_eq!(n.get("d").unwrap().kind, NodeKind::String("1".into()));
        assert_eq!(n.get("e").unwrap().kind, NodeKind::Null);
        assert_eq!(n.get("f").unwrap().kind, NodeKind::Bool(true));
        assert_eq!(n.get("g").unwrap().kind, NodeKind::Number(31.0));
        assert_eq!(n.get("h").unwrap().kind, NodeKind::Number(1.1));
        let on = parse("on: push").unwrap();
        assert!(on.get("on").is_some());
    }

    #[test]
    fn anchors_and_aliases_are_refused() {
        let laughs = "a: &a [x, x, x, x, x, x, x, x, x]\nb: &b [*a, *a, *a, *a, *a, *a, *a, *a, *a]\nc: [*b, *b, *b, *b, *b, *b, *b, *b, *b]\n";
        let e = parse(laughs).unwrap_err();
        assert!(e.message().contains("anchors"), "{e}");
        assert!(parse("a: *x\n").is_err());
        assert!(parse("a: &x 1\n")
            .unwrap_err()
            .message()
            .contains("anchors"));
    }

    #[test]
    fn limits_apply() {
        let deep = format!("{}1{}", "[".repeat(100), "]".repeat(100));
        assert!(parse(&deep)
            .unwrap_err()
            .message()
            .contains("nested too deeply"));
        let big = "a".repeat(600 * 1024);
        assert!(parse(&big).unwrap_err().message().contains("too large"));
        let many = format!("[{}]", vec!["1"; 200].join(","));
        let small = Limits {
            max_nodes: 100,
            ..Limits::default()
        };
        assert!(Node::parse(&many, &small)
            .unwrap_err()
            .message()
            .contains("too many"));
        // A huge flat document stays bounded by the node limit.
        let huge = format!("[{}]", vec!["[1]"; 60_000].join(","));
        assert!(parse(&huge).unwrap_err().message().contains("too many"));
    }

    #[test]
    fn keys_and_documents() {
        assert!(parse("a: 1\na: 2\n")
            .unwrap_err()
            .message()
            .contains("already defined"));
        assert!(parse("[a]: 1\n")
            .unwrap_err()
            .message()
            .contains("keys must be strings"));
        assert!(parse("a: 1\n---\nb: 2\n")
            .unwrap_err()
            .message()
            .contains("one YAML document"));
        assert!(parse("a: !custom 1\n")
            .unwrap_err()
            .message()
            .contains("Unsupported YAML tag"));
        assert_eq!(
            parse("a: !!str 1\n").unwrap().get("a").unwrap().kind,
            NodeKind::String("1".into())
        );
        let e = parse("a: [1\n").unwrap_err();
        assert!(e.line().is_some());
    }
}
