//! A small HTML fragment model: a tolerant parser for the renderer's output
//! (which includes raw HTML from the source) and the serializer.
//!
//! Legacy parses with Goomba (gumbo) between the markdown step and the
//! sanitizer (`lib/github/goomba.rb`, `WarpPipe`). This parser covers what a
//! fragment needs: void elements, raw-text elements, implied end tags for
//! `p`, `li`, `dt`/`dd` and table rows/cells, and stray end tags. It does not
//! implement the full HTML5 tree construction algorithm (foster parenting,
//! the adoption agency, formatting-element reconstruction).

use super::entities;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    Element(Element),
    Text(String),
    Comment(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
}

impl Element {
    pub fn new(name: &str) -> Self {
        Self { name: name.to_owned(), attrs: Vec::new(), children: Vec::new() }
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    /// Sets an attribute, keeping its position when it exists.
    pub fn set_attr(&mut self, name: &str, value: impl Into<String>) {
        let value = value.into();
        match self.attrs.iter_mut().find(|(k, _)| k == name) {
            Some(e) => e.1 = value,
            None => self.attrs.push((name.to_owned(), value)),
        }
    }

    pub fn with_attr(mut self, name: &str, value: impl Into<String>) -> Self {
        self.set_attr(name, value);
        self
    }

    pub fn with_children(mut self, children: Vec<Node>) -> Self {
        self.children = children;
        self
    }

    /// `element["class"] = [element["class"], klass].compact.join(" ")`.
    pub fn add_class(&mut self, class: &str) {
        let v = match self.attr("class") {
            Some(c) => format!("{c} {class}"),
            None => class.to_owned(),
        };
        self.set_attr("class", v);
    }

    /// Concatenated text of all descendants.
    pub fn text_content(&self) -> String {
        let mut s = String::new();
        collect_text(&self.children, &mut s);
        s
    }
}

fn collect_text(nodes: &[Node], out: &mut String) {
    for n in nodes {
        match n {
            Node::Text(t) => out.push_str(t),
            Node::Element(e) => collect_text(&e.children, out),
            Node::Comment(_) => {}
        }
    }
}

pub const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr",
];

const RAW_TEXT: &[&str] = &["script", "style", "textarea", "title", "xmp", "iframe", "noembed", "noframes", "plaintext"];

/// Starting one of these closes an open `p` that is the current node.
const CLOSES_P: &[&str] = &[
    "address", "article", "aside", "blockquote", "details", "div", "dl", "fieldset", "figcaption", "figure", "footer",
    "form", "h1", "h2", "h3", "h4", "h5", "h6", "header", "hr", "main", "menu", "nav", "ol", "p", "pre", "section",
    "table", "ul",
];

pub fn is_void(name: &str) -> bool {
    VOID.contains(&name)
}

/// Parses a fragment.
pub fn parse(input: &str) -> Vec<Node> {
    let mut b = Builder { stack: vec![Element::new("#root")] };
    let bytes = input.as_bytes();
    let mut i = 0;
    let mut text_start = 0;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let rest = &input[i..];
        let tok = lex_markup(rest);
        let Some((tok, len)) = tok else {
            i += 1;
            continue;
        };
        if text_start < i {
            b.text(&entities::decode(&input[text_start..i]));
        }
        i += len;
        match tok {
            Tok::Comment(c) => b.append(Node::Comment(c)),
            Tok::Ignored => {}
            Tok::End(name) => b.end(&name),
            Tok::Start { name, attrs, self_closing } => {
                let raw = RAW_TEXT.contains(&name.as_str());
                b.start(&name, attrs, self_closing);
                if raw && !self_closing {
                    let close = find_ci(&input[i..], &format!("</{name}"));
                    let end = close.map_or(input.len(), |c| i + c);
                    let content = &input[i..end];
                    if !content.is_empty() {
                        let t = if name == "textarea" || name == "title" { entities::decode(content) } else { content.to_owned() };
                        b.text(&t);
                    }
                    b.end(&name);
                    i = end;
                    if close.is_some() {
                        // Skip `</name ... >`.
                        i += input[i..].find('>').map_or(input.len() - i, |p| p + 1);
                    }
                }
            }
        }
        text_start = i;
    }
    if text_start < bytes.len() {
        b.text(&entities::decode(&input[text_start..]));
    }
    b.finish()
}

fn find_ci(hay: &str, needle: &str) -> Option<usize> {
    let h = hay.as_bytes();
    let n = needle.as_bytes();
    if n.len() > h.len() {
        return None;
    }
    (0..=h.len() - n.len()).find(|&i| h[i..i + n.len()].eq_ignore_ascii_case(n))
}

enum Tok {
    Start { name: String, attrs: Vec<(String, String)>, self_closing: bool },
    End(String),
    Comment(String),
    Ignored,
}

/// Lexes markup at the start of `s` (which begins with `<`). `None` means
/// the `<` is text.
fn lex_markup(s: &str) -> Option<(Tok, usize)> {
    let b = s.as_bytes();
    if let Some(rest) = s.strip_prefix("<!--") {
        let (body, end) = match rest.find("-->") {
            Some(p) => (&rest[..p], 4 + p + 3),
            None => (rest, s.len()),
        };
        return Some((Tok::Comment(body.to_owned()), end));
    }
    if b.len() > 1 && (b[1] == b'!' || b[1] == b'?') {
        let end = s.find('>').map_or(s.len(), |p| p + 1);
        return Some((Tok::Ignored, end));
    }
    let (closing, start) = if b.len() > 1 && b[1] == b'/' { (true, 2) } else { (false, 1) };
    if start >= b.len() || !b[start].is_ascii_alphabetic() {
        if closing && start < b.len() && b[start] == b'>' {
            return Some((Tok::Ignored, 3));
        }
        return None;
    }
    let mut i = start;
    while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'/' && b[i] != b'>' {
        i += 1;
    }
    let name = s[start..i].to_ascii_lowercase();
    if closing {
        let end = s[i..].find('>').map_or(s.len(), |p| i + p + 1);
        return Some((Tok::End(name), end));
    }
    let mut attrs: Vec<(String, String)> = Vec::new();
    let mut self_closing = false;
    loop {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            if b[i] == b'/' && i + 1 < b.len() && b[i + 1] == b'>' {
                self_closing = true;
            }
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        if b[i] == b'>' {
            i += 1;
            break;
        }
        let ns = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'/' && b[i] != b'>' && (b[i] != b'=' || i == ns) {
            i += 1;
        }
        let aname = s[ns..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                let vs = i + 1;
                let ve = s[vs..].find(q as char).map_or(s.len(), |p| vs + p);
                value = entities::decode(&s[vs..ve]);
                i = (ve + 1).min(s.len());
            } else {
                let vs = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                    i += 1;
                }
                value = entities::decode(&s[vs..i]);
            }
        }
        if !aname.is_empty() && !attrs.iter().any(|(k, _)| *k == aname) {
            attrs.push((aname, value));
        }
    }
    Some((Tok::Start { name, attrs, self_closing }, i))
}

struct Builder {
    stack: Vec<Element>,
}

/// The deepest element nesting the parser builds (libxml2's default
/// `xmlParserMaxDepth`, which Nokogiri-based legacy parsing inherits). A
/// start tag past it is dropped and its content joins the deepest open
/// element, so the tree, and every recursive walk over it (sanitizer,
/// filters, serializer), stays bounded whatever the input.
pub const MAX_DEPTH: usize = 256;

impl Builder {
    fn current(&self) -> &str {
        &self.stack.last().expect("root").name
    }

    fn append(&mut self, n: Node) {
        let top = self.stack.last_mut().expect("root");
        if let (Node::Text(t), Some(Node::Text(prev))) = (&n, top.children.last_mut()) {
            prev.push_str(t);
            return;
        }
        top.children.push(n);
    }

    fn text(&mut self, t: &str) {
        if !t.is_empty() {
            self.append(Node::Text(t.to_owned()));
        }
    }

    fn pop(&mut self) {
        if self.stack.len() > 1 {
            let e = self.stack.pop().expect("open element");
            self.append(Node::Element(e));
        }
    }

    fn has_open(&self, name: &str, stop_at: &[&str]) -> bool {
        for e in self.stack.iter().rev() {
            if e.name == name {
                return true;
            }
            if stop_at.contains(&e.name.as_str()) {
                return false;
            }
        }
        false
    }

    fn close_until(&mut self, name: &str) {
        while self.stack.len() > 1 {
            let done = self.current() == name;
            self.pop();
            if done {
                break;
            }
        }
    }

    fn start(&mut self, name: &str, attrs: Vec<(String, String)>, self_closing: bool) {
        if CLOSES_P.contains(&name) && self.current() == "p" {
            self.pop();
        }
        match name {
            "li" if self.has_open("li", &["ul", "ol"]) => self.close_until("li"),
            "dt" | "dd" => {
                if self.has_open("dd", &["dl"]) {
                    self.close_until("dd");
                } else if self.has_open("dt", &["dl"]) {
                    self.close_until("dt");
                }
            }
            "tr" if self.has_open("tr", &["table"]) => self.close_until("tr"),
            "td" | "th" => {
                if self.has_open("td", &["tr", "table"]) {
                    self.close_until("td");
                } else if self.has_open("th", &["tr", "table"]) {
                    self.close_until("th");
                }
            }
            "thead" | "tbody" | "tfoot" => {
                for s in ["thead", "tbody", "tfoot"] {
                    if self.has_open(s, &["table"]) {
                        self.close_until(s);
                    }
                }
            }
            _ => {}
        }
        let el = Element { name: name.to_owned(), attrs, children: Vec::new() };
        if is_void(name) || self_closing && !RAW_TEXT.contains(&name) {
            self.append(Node::Element(el));
        } else if self.stack.len() <= MAX_DEPTH {
            self.stack.push(el);
        }
    }

    fn end(&mut self, name: &str) {
        if name == "br" {
            self.append(Node::Element(Element::new("br")));
            return;
        }
        if is_void(name) {
            return;
        }
        if self.stack.iter().skip(1).any(|e| e.name == name) {
            self.close_until(name);
        } else if name == "p" {
            self.append(Node::Element(Element::new("p")));
        }
    }

    fn finish(mut self) -> Vec<Node> {
        while self.stack.len() > 1 {
            self.pop();
        }
        self.stack.pop().expect("root").children
    }
}

/// Text escaping on output: `&`, `<`, `>` and no-break space.
pub fn escape_text(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            c => out.push(c),
        }
    }
}

/// Attribute escaping on output: `&`, `"` and no-break space.
pub fn escape_attr(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            c => out.push(c),
        }
    }
}

pub fn serialize(nodes: &[Node]) -> String {
    let mut out = String::new();
    serialize_into(nodes, &mut out, false);
    out
}

fn serialize_into(nodes: &[Node], out: &mut String, raw: bool) {
    for n in nodes {
        match n {
            Node::Text(t) if raw => out.push_str(t),
            Node::Text(t) => escape_text(t, out),
            Node::Comment(c) => {
                out.push_str("<!--");
                out.push_str(c);
                out.push_str("-->");
            }
            Node::Element(e) => serialize_element(e, out),
        }
    }
}

pub fn serialize_element(e: &Element, out: &mut String) {
    out.push('<');
    out.push_str(&e.name);
    for (k, v) in &e.attrs {
        out.push(' ');
        out.push_str(k);
        out.push_str("=\"");
        escape_attr(v, out);
        out.push('"');
    }
    out.push('>');
    if is_void(&e.name) {
        return;
    }
    let raw = matches!(e.name.as_str(), "script" | "style" | "xmp" | "iframe" | "noembed" | "noframes" | "plaintext");
    serialize_into(&e.children, out, raw);
    out.push_str("</");
    out.push_str(&e.name);
    out.push('>');
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round(s: &str) -> String {
        serialize(&parse(s))
    }

    #[test]
    fn parses_and_serializes() {
        assert_eq!(round("<p>a &amp; <b>b</b></p>\n"), "<p>a &amp; <b>b</b></p>\n");
        assert_eq!(round("<img src=\"x\" alt=\"a&quot;b\" />"), "<img src=\"x\" alt=\"a&quot;b\">");
        assert_eq!(round("<br />x<hr>"), "<br>x<hr>");
        assert_eq!(round("<ul><li>a<li>b</ul>"), "<ul><li>a</li><li>b</li></ul>");
        assert_eq!(round("a < b"), "a &lt; b");
        assert_eq!(round("<script>if (a<b) x()</script>"), "<script>if (a<b) x()</script>");
        assert_eq!(round("</div>x"), "x");
        assert_eq!(round("<A HREF='u' Title=t>x</a>"), "<a href=\"u\" title=\"t\">x</a>");
        assert_eq!(round("<!-- c -->"), "<!-- c -->");
        assert_eq!(round("<p>a<div>b</div>"), "<p>a</p><div>b</div>");
    }

    fn depth(nodes: &[Node]) -> usize {
        nodes
            .iter()
            .map(|n| match n {
                Node::Element(e) => 1 + depth(&e.children),
                _ => 0,
            })
            .max()
            .unwrap_or(0)
    }

    #[test]
    fn nesting_is_capped() {
        let deep = format!("{}x{}", "<div>".repeat(100_000), "</div>".repeat(100_000));
        let nodes = parse(&deep);
        assert_eq!(depth(&nodes), MAX_DEPTH);
        assert!(serialize(&nodes).contains('x'));
    }
}
