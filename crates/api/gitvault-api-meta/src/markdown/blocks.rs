//! CommonMark block structure with the GFM table extension, rendered to HTML
//! the way cmark-gfm does with `GITVAULT_PRE_LANG` (and optionally
//! `FULL_INFO_STRING`, `HARDBREAKS`).
//!
//! The algorithm follows the reference parser (commonmark.js `blocks.js`):
//! open blocks are matched line by line, then new block starts are tried,
//! then the rest of the line is added to the tip. Tabs in the line prefix
//! are expanded to spaces (tab stop 4) instead of being tracked as partial
//! columns.

use std::collections::HashMap;

use super::inlines::{self, normalize_label, parse_link_destination, parse_link_title, RefMap};
use super::render::{escape_html, tagfilter};

#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    /// `:HARDBREAKS`: every soft line break renders as `<br />`.
    pub hardbreaks: bool,
    /// `:FULL_INFO_STRING`: the info string after the language becomes
    /// `data-meta`.
    pub full_info_string: bool,
    /// The `tagfilter` extension.
    pub tagfilter: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Align {
    None,
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ListData {
    ordered: bool,
    bullet: u8,
    delim: u8,
    start: u64,
    marker_offset: usize,
    padding: usize,
    tight: bool,
}

#[derive(Clone, Debug)]
struct Fence {
    ch: u8,
    len: usize,
    offset: usize,
}

#[derive(Clone, Debug)]
enum Kind {
    Document,
    BlockQuote,
    List(ListData),
    Item(ListData),
    Paragraph,
    Heading(u8),
    ThematicBreak,
    Code { fence: Option<Fence>, info: String },
    Html(u8),
    Table { aligns: Vec<Align>, header: Vec<String>, rows: Vec<Vec<String>> },
}

#[derive(Debug)]
struct Block {
    kind: Kind,
    parent: Option<usize>,
    children: Vec<usize>,
    open: bool,
    content: String,
    last_line_blank: bool,
    last_line_checked: bool,
    start_line: usize,
    removed: bool,
}

struct Parser {
    blocks: Vec<Block>,
    tip: usize,
    oldtip: usize,
    last_matched: usize,
    all_closed: bool,
    line: String,
    line_number: usize,
    offset: usize,
    next_nonspace: usize,
    indent: usize,
    indented: bool,
    blank: bool,
    refmap: RefMap,
}

const BLOCK_TAGS: &[&str] = &[
    "address", "article", "aside", "base", "basefont", "blockquote", "body", "caption", "center", "col", "colgroup", "dd",
    "details", "dialog", "dir", "div", "dl", "dt", "fieldset", "figcaption", "figure", "footer", "form", "frame",
    "frameset", "h1", "h2", "h3", "h4", "h5", "h6", "head", "header", "hr", "html", "iframe", "legend", "li", "link",
    "main", "menu", "menuitem", "nav", "noframes", "ol", "optgroup", "option", "p", "param", "search", "section",
    "summary", "table", "tbody", "td", "tfoot", "th", "thead", "title", "tr", "track", "ul",
];

/// The deepest container nesting (block quotes, lists and their items) the
/// parser opens. Past it, `>` and list markers are text, so the recursive
/// renderer stays within a worker thread's stack whatever the input.
/// Rendered as HTML, this is also deeper than the HTML parser keeps
/// (`html::MAX_DEPTH`), so nothing visible is lost.
const MAX_CONTAINER_DEPTH: usize = 256;

/// Renders a document to HTML.
pub fn to_html(text: &str, opts: Options) -> String {
    let mut p = Parser {
        blocks: vec![new_block(Kind::Document, None, 0)],
        tip: 0,
        oldtip: 0,
        last_matched: 0,
        all_closed: true,
        line: String::new(),
        line_number: 0,
        offset: 0,
        next_nonspace: 0,
        indent: 0,
        indented: false,
        blank: false,
        refmap: HashMap::new(),
    };
    let text = text.replace("\r\n", "\n").replace('\r', "\n").replace('\0', "\u{fffd}");
    let mut lines: Vec<&str> = text.split('\n').collect();
    if text.ends_with('\n') {
        lines.pop();
    }
    for l in lines {
        p.line_number += 1;
        p.incorporate_line(&expand_prefix_tabs(l));
    }
    while p.tip != 0 {
        p.finalize(p.tip);
    }
    p.finalize(0);
    let mut out = String::new();
    p.render_children(0, &mut out, false, opts);
    out
}

fn new_block(kind: Kind, parent: Option<usize>, line: usize) -> Block {
    Block {
        kind,
        parent,
        children: Vec::new(),
        open: true,
        content: String::new(),
        last_line_blank: false,
        last_line_checked: false,
        start_line: line,
        removed: false,
    }
}

/// Expands tabs in the leading run of whitespace and container markers.
fn expand_prefix_tabs(l: &str) -> String {
    if !l.contains('\t') {
        return l.to_owned();
    }
    let mut out = String::with_capacity(l.len() + 8);
    let mut col = 0;
    let mut in_prefix = true;
    for c in l.chars() {
        if in_prefix && c == '\t' {
            let n = 4 - col % 4;
            out.extend(std::iter::repeat_n(' ', n));
            col += n;
            continue;
        }
        if !matches!(c, ' ' | '>' | '*' | '+' | '-' | '.' | ')' | '0'..='9') {
            in_prefix = false;
        }
        out.push(c);
        col += 1;
    }
    out
}

fn is_space_or_tab(b: u8) -> bool {
    b == b' ' || b == b'\t'
}

fn rest_is_blank(s: &str) -> bool {
    s.bytes().all(|b| b == b' ' || b == b'\t')
}

fn can_contain(parent: &Kind, child: &Kind) -> bool {
    match parent {
        Kind::Document | Kind::BlockQuote | Kind::Item(_) => !matches!(child, Kind::Item(_)),
        Kind::List(_) => matches!(child, Kind::Item(_)),
        _ => false,
    }
}

fn accepts_lines(k: &Kind) -> bool {
    matches!(k, Kind::Paragraph | Kind::Code { .. } | Kind::Html(_) | Kind::Table { .. })
}

impl Parser {
    fn peek(&self) -> Option<u8> {
        self.line.as_bytes().get(self.next_nonspace).copied()
    }

    fn rest(&self) -> &str {
        &self.line[self.next_nonspace.min(self.line.len())..]
    }

    fn find_next_nonspace(&mut self) {
        let b = self.line.as_bytes();
        let mut i = self.offset;
        while i < b.len() && b[i] == b' ' {
            i += 1;
        }
        self.next_nonspace = i;
        self.indent = i - self.offset;
        self.indented = self.indent >= 4;
        self.blank = i >= b.len();
    }

    fn advance_next_nonspace(&mut self) {
        self.offset = self.next_nonspace;
    }

    fn advance(&mut self, n: usize) {
        self.offset = (self.offset + n).min(self.line.len());
    }

    fn last_child(&self, b: usize) -> Option<usize> {
        self.blocks[b].children.last().copied()
    }

    fn add_child(&mut self, kind: Kind) -> usize {
        while !can_contain(&self.blocks[self.tip].kind, &kind) {
            self.finalize(self.tip);
        }
        let id = self.blocks.len();
        self.blocks.push(new_block(kind, Some(self.tip), self.line_number));
        self.blocks[self.tip].children.push(id);
        self.tip = id;
        id
    }

    fn add_line(&mut self) {
        let s = self.line[self.offset.min(self.line.len())..].to_owned();
        let tip = self.tip;
        if let Kind::Table { header, rows, .. } = &mut self.blocks[tip].kind {
            if s.trim().is_empty() {
                return;
            }
            let mut cells = split_row(&s);
            cells.resize(header.len(), String::new());
            rows.push(cells);
            return;
        }
        self.blocks[tip].content.push_str(&s);
        self.blocks[tip].content.push('\n');
    }

    fn close_unmatched_blocks(&mut self) {
        if !self.all_closed {
            while self.oldtip != self.last_matched {
                let parent = self.blocks[self.oldtip].parent.expect("parent");
                self.finalize(self.oldtip);
                self.oldtip = parent;
            }
            self.all_closed = true;
        }
    }

    fn incorporate_line(&mut self, ln: &str) {
        self.line = ln.to_owned();
        self.offset = 0;
        let mut container = 0;
        self.oldtip = self.tip;
        let mut all_matched = true;
        while let Some(last) = self.last_child(container) {
            if !self.blocks[last].open {
                break;
            }
            container = last;
            self.find_next_nonspace();
            match self.continue_block(container) {
                0 => {}
                1 => {
                    all_matched = false;
                }
                _ => return,
            }
            if !all_matched {
                container = self.blocks[container].parent.expect("parent");
                break;
            }
        }
        self.all_closed = container == self.oldtip;
        self.last_matched = container;

        let mut matched_leaf = !matches!(self.blocks[container].kind, Kind::Paragraph) && accepts_lines(&self.blocks[container].kind);
        while !matched_leaf {
            self.find_next_nonspace();
            if !self.indented && !self.peek().is_some_and(|c| b"#`~*+_=<>-|:0123456789".contains(&c)) {
                self.advance_next_nonspace();
                break;
            }
            match self.try_starts(container) {
                0 => {
                    self.advance_next_nonspace();
                    break;
                }
                1 => container = self.tip,
                _ => {
                    container = self.tip;
                    matched_leaf = true;
                }
            }
        }

        if !self.all_closed && !self.blank && matches!(self.blocks[self.tip].kind, Kind::Paragraph) {
            self.add_line();
            return;
        }
        self.close_unmatched_blocks();
        if self.blank {
            if let Some(lc) = self.last_child(container) {
                self.blocks[lc].last_line_blank = true;
            }
        }
        let b = &self.blocks[container];
        let last_line_blank = self.blank
            && !(matches!(b.kind, Kind::BlockQuote)
                || matches!(&b.kind, Kind::Code { fence: Some(_), .. })
                || (matches!(b.kind, Kind::Item(_)) && b.children.is_empty() && b.start_line == self.line_number));
        let mut cont = Some(container);
        while let Some(c) = cont {
            self.blocks[c].last_line_blank = last_line_blank;
            cont = self.blocks[c].parent;
        }
        if accepts_lines(&self.blocks[container].kind) {
            if matches!(self.blocks[container].kind, Kind::Table { .. }) && self.blank {
                return;
            }
            self.add_line();
            if let Kind::Html(t) = self.blocks[container].kind {
                if (1..=5).contains(&t) && html_block_ends(t, &self.line[self.offset.min(self.line.len())..]) {
                    self.finalize(container);
                }
            }
        } else if self.offset < self.line.len() && !self.blank {
            self.add_child(Kind::Paragraph);
            self.advance_next_nonspace();
            self.add_line();
        }
    }

    /// 0: matched, 1: not matched, 2: line consumed.
    fn continue_block(&mut self, c: usize) -> u8 {
        match self.blocks[c].kind.clone() {
            Kind::Document | Kind::List(_) => 0,
            Kind::BlockQuote => {
                if !self.indented && self.peek() == Some(b'>') {
                    self.advance_next_nonspace();
                    self.advance(1);
                    if self.line.as_bytes().get(self.offset).is_some_and(|&b| is_space_or_tab(b)) {
                        self.advance(1);
                    }
                    0
                } else {
                    1
                }
            }
            Kind::Item(d) => {
                if self.blank {
                    if self.blocks[c].children.is_empty() {
                        return 1;
                    }
                    self.advance_next_nonspace();
                    0
                } else if self.indent >= d.marker_offset + d.padding {
                    self.advance(d.marker_offset + d.padding);
                    0
                } else {
                    1
                }
            }
            Kind::Heading(_) | Kind::ThematicBreak => 1,
            Kind::Code { fence: Some(f), .. } => {
                let rest = self.rest();
                let b = rest.as_bytes();
                let n = b.iter().take_while(|&&x| x == f.ch).count();
                if self.indent <= 3 && n >= f.len && n >= 3 && rest_is_blank(&rest[n..]) {
                    self.finalize(c);
                    return 2;
                }
                let lb = self.line.as_bytes();
                let mut i = f.offset;
                while i > 0 && self.offset < lb.len() && lb[self.offset] == b' ' {
                    self.offset += 1;
                    i -= 1;
                }
                0
            }
            Kind::Code { fence: None, .. } => {
                if self.indent >= 4 {
                    self.advance(4);
                    0
                } else if self.blank {
                    self.advance_next_nonspace();
                    0
                } else {
                    1
                }
            }
            Kind::Html(t) => {
                if self.blank && (t == 6 || t == 7) {
                    1
                } else {
                    0
                }
            }
            Kind::Paragraph => {
                if self.blank {
                    1
                } else {
                    0
                }
            }
            Kind::Table { .. } => {
                let rest = self.rest();
                if self.blank
                    || (!self.indented
                        && (rest.starts_with('>') || rest.starts_with("```") || rest.starts_with("~~~") || atx_level(rest).is_some()))
                {
                    1
                } else {
                    0
                }
            }
        }
    }

    /// 0: no start, 1: container start, 2: leaf start.
    /// Containers from the document down to `b`.
    fn depth(&self, mut b: usize) -> usize {
        let mut n = 0;
        while let Some(p) = self.blocks[b].parent {
            n += 1;
            b = p;
        }
        n
    }

    fn try_starts(&mut self, container: usize) -> u8 {
        let in_para = matches!(self.blocks[container].kind, Kind::Paragraph);
        let rest = self.rest().to_owned();
        let room = self.depth(container) + 2 <= MAX_CONTAINER_DEPTH;
        if !self.indented {
            // Block quote.
            if room && rest.starts_with('>') {
                self.advance_next_nonspace();
                self.advance(1);
                if self.line.as_bytes().get(self.offset).is_some_and(|&b| is_space_or_tab(b)) {
                    self.advance(1);
                }
                self.close_unmatched_blocks();
                self.add_child(Kind::BlockQuote);
                return 1;
            }
            // ATX heading.
            if let Some(level) = atx_level(&rest) {
                self.close_unmatched_blocks();
                let id = self.add_child(Kind::Heading(level));
                self.blocks[id].content = strip_atx(&rest[level as usize..]);
                self.offset = self.line.len();
                return 2;
            }
            // Fenced code.
            let b = rest.as_bytes();
            if !b.is_empty() && (b[0] == b'`' || b[0] == b'~') {
                let n = b.iter().take_while(|&&x| x == b[0]).count();
                let info = &rest[n..];
                if n >= 3 && !(b[0] == b'`' && info.contains('`')) {
                    self.close_unmatched_blocks();
                    let info = inlines::unescape(info.trim());
                    self.add_child(Kind::Code { fence: Some(Fence { ch: b[0], len: n, offset: self.indent }), info });
                    self.offset = self.line.len();
                    return 2;
                }
            }
            // HTML block.
            if rest.starts_with('<') {
                if let Some(t) = html_block_start(&rest) {
                    if t != 7 || !in_para {
                        self.close_unmatched_blocks();
                        self.add_child(Kind::Html(t));
                        return 2;
                    }
                }
            }
            // Setext heading.
            if in_para && !rest.is_empty() && (rest.starts_with('=') || rest.starts_with('-')) {
                let ch = rest.as_bytes()[0];
                let n = rest.bytes().take_while(|&x| x == ch).count();
                if rest_is_blank(&rest[n..]) {
                    self.close_unmatched_blocks();
                    self.extract_refs(container);
                    if !self.blocks[container].content.trim().is_empty() {
                        let c = self.blocks[container].content.trim_end().to_owned();
                        self.blocks[container].content = c;
                        self.blocks[container].kind = Kind::Heading(if ch == b'=' { 1 } else { 2 });
                        self.offset = self.line.len();
                        return 2;
                    }
                }
            }
            // Thematic break.
            if is_thematic_break(&rest) {
                self.close_unmatched_blocks();
                self.add_child(Kind::ThematicBreak);
                self.offset = self.line.len();
                return 2;
            }
            // GFM table: the paragraph's last line is the header row.
            if in_para && self.blocks[container].open {
                if let Some(aligns) = delimiter_row(&rest) {
                    let content = self.blocks[container].content.clone();
                    let trimmed = content.trim_end_matches('\n');
                    let (before, last) = match trimmed.rfind('\n') {
                        Some(i) => (&trimmed[..i + 1], &trimmed[i + 1..]),
                        None => ("", trimmed),
                    };
                    let header = split_row(last);
                    if header.len() == aligns.len() && (last.contains('|') || rest.contains('|')) {
                        let before = before.to_owned();
                        self.blocks[container].content = before;
                        self.close_unmatched_blocks();
                        self.finalize(container);
                        self.add_child(Kind::Table { aligns, header, rows: Vec::new() });
                        self.offset = self.line.len();
                        return 2;
                    }
                }
            }
        }
        // List item.
        if room && (!self.indented || matches!(self.blocks[container].kind, Kind::List(_))) {
            if let Some(d) = self.parse_list_marker(container) {
                self.close_unmatched_blocks();
                let tip_matches = match &self.blocks[self.tip].kind {
                    Kind::List(l) => l.ordered == d.ordered && l.bullet == d.bullet && l.delim == d.delim,
                    _ => false,
                };
                if !tip_matches {
                    self.add_child(Kind::List(d.clone()));
                }
                self.add_child(Kind::Item(d));
                return 1;
            }
        }
        // Indented code.
        if self.indented && !matches!(self.blocks[self.tip].kind, Kind::Paragraph) && !self.blank {
            self.advance(4);
            self.close_unmatched_blocks();
            self.add_child(Kind::Code { fence: None, info: String::new() });
            return 2;
        }
        0
    }

    fn parse_list_marker(&mut self, container: usize) -> Option<ListData> {
        if self.indent >= 4 {
            return None;
        }
        let in_para = matches!(self.blocks[container].kind, Kind::Paragraph);
        let rest = self.rest();
        let b = rest.as_bytes();
        let (ordered, bullet, delim, start, marker_len) = match b.first()? {
            c @ (b'*' | b'+' | b'-') => (false, *c, 0, 0, 1),
            c if c.is_ascii_digit() => {
                let n = b.iter().take_while(|x| x.is_ascii_digit()).count();
                if n > 9 || n >= b.len() || !(b[n] == b'.' || b[n] == b')') {
                    return None;
                }
                let start: u64 = rest[..n].parse().ok()?;
                if in_para && start != 1 {
                    return None;
                }
                (true, 0, b[n], start, n + 1)
            }
            _ => return None,
        };
        if marker_len < b.len() && !is_space_or_tab(b[marker_len]) {
            return None;
        }
        if in_para && rest_is_blank(&rest[marker_len..]) {
            return None;
        }
        let marker_offset = self.indent;
        self.advance_next_nonspace();
        self.advance(marker_len);
        let after_marker = self.offset;
        let lb = self.line.as_bytes();
        let mut spaces = 0;
        while after_marker + spaces < lb.len() && lb[after_marker + spaces] == b' ' && spaces < 5 {
            spaces += 1;
        }
        let blank_item = after_marker + spaces >= lb.len();
        let padding = if !(1..5).contains(&spaces) || blank_item {
            if spaces >= 1 {
                self.offset = after_marker + 1;
            }
            marker_len + 1
        } else {
            self.offset = after_marker + spaces;
            marker_len + spaces
        };
        Some(ListData { ordered, bullet, delim, start, marker_offset, padding, tight: true })
    }

    fn extract_refs(&mut self, b: usize) {
        // Walks an offset and cuts the content once: copying the rest of
        // the paragraph after every definition made many definitions in one
        // paragraph quadratic.
        let content = std::mem::take(&mut self.blocks[b].content);
        let mut at = 0;
        while content[at..].starts_with('[') {
            let Some((n, label, dest, title)) = parse_reference(&content[at..]) else { break };
            let key = normalize_label(&label);
            if !key.is_empty() {
                self.refmap.entry(key).or_insert((dest, title));
            }
            at += n;
        }
        self.blocks[b].content = if at == 0 { content } else { content[at..].to_owned() };
    }

    fn finalize(&mut self, b: usize) {
        if !self.blocks[b].open {
            return;
        }
        self.blocks[b].open = false;
        match self.blocks[b].kind.clone() {
            Kind::Paragraph => {
                self.extract_refs(b);
                if self.blocks[b].content.trim().is_empty() {
                    self.blocks[b].removed = true;
                }
            }
            Kind::Code { fence: Some(_), .. } => {
                // The opening line (the info string) was added as an empty line.
                let c = &self.blocks[b].content;
                let rest = c.find('\n').map_or(String::new(), |i| c[i + 1..].to_owned());
                self.blocks[b].content = rest;
            }
            Kind::Code { fence: None, .. } => {
                let content = self.blocks[b].content.clone();
                let mut lines: Vec<&str> = content.split('\n').collect();
                while lines.last().is_some_and(|l| rest_is_blank(l)) {
                    lines.pop();
                }
                let mut c = lines.join("\n");
                if !c.is_empty() {
                    c.push('\n');
                }
                self.blocks[b].content = c;
            }
            Kind::List(mut d) => {
                let items = self.blocks[b].children.clone();
                let mut tight = true;
                'outer: for (i, &item) in items.iter().enumerate() {
                    let has_next = i + 1 < items.len();
                    if self.ends_with_blank_line(item) && has_next {
                        tight = false;
                        break;
                    }
                    let subs = self.blocks[item].children.clone();
                    for (j, &sub) in subs.iter().enumerate() {
                        if self.ends_with_blank_line(sub) && (has_next || j + 1 < subs.len()) {
                            tight = false;
                            break 'outer;
                        }
                    }
                }
                d.tight = tight;
                self.blocks[b].kind = Kind::List(d);
            }
            _ => {}
        }
        if let Some(p) = self.blocks[b].parent {
            self.tip = p;
        }
    }

    fn ends_with_blank_line(&mut self, mut b: usize) -> bool {
        loop {
            if self.blocks[b].last_line_blank {
                return true;
            }
            let is_list = matches!(self.blocks[b].kind, Kind::List(_) | Kind::Item(_));
            if !self.blocks[b].last_line_checked && is_list {
                self.blocks[b].last_line_checked = true;
                match self.blocks[b].children.last() {
                    Some(&c) => b = c,
                    None => return false,
                }
            } else {
                self.blocks[b].last_line_checked = true;
                return false;
            }
        }
    }

    // ------------------------------------------------------------ render

    fn render_children(&self, b: usize, out: &mut String, tight: bool, opts: Options) {
        for &c in &self.blocks[b].children {
            if !self.blocks[c].removed {
                self.render_block(c, out, tight, opts);
            }
        }
    }

    fn inline(&self, s: &str, opts: Options) -> String {
        inlines::render(s, &self.refmap, opts)
    }

    fn render_block(&self, b: usize, out: &mut String, tight: bool, opts: Options) {
        let blk = &self.blocks[b];
        match &blk.kind {
            Kind::Document => self.render_children(b, out, false, opts),
            Kind::Paragraph => {
                let text = self.inline(blk.content.trim(), opts);
                if tight {
                    out.push_str(&text);
                } else {
                    cr(out);
                    out.push_str("<p>");
                    out.push_str(&text);
                    out.push_str("</p>\n");
                }
            }
            Kind::Heading(l) => {
                cr(out);
                out.push_str(&format!("<h{l}>{}</h{l}>\n", self.inline(blk.content.trim(), opts)));
            }
            Kind::ThematicBreak => {
                cr(out);
                out.push_str("<hr />\n");
            }
            Kind::Code { info, .. } => {
                cr(out);
                let mut words = info.splitn(2, [' ', '\t']);
                let lang = words.next().unwrap_or("");
                let meta = words.next().map(str::trim).unwrap_or("");
                if lang.is_empty() {
                    out.push_str("<pre><code>");
                } else {
                    out.push_str("<pre lang=\"");
                    out.push_str(&escape_html(lang));
                    out.push('"');
                    if opts.full_info_string && !meta.is_empty() {
                        out.push_str(" data-meta=\"");
                        out.push_str(&escape_html(meta));
                        out.push('"');
                    }
                    out.push_str("><code>");
                }
                out.push_str(&escape_html(&blk.content));
                out.push_str("</code></pre>\n");
            }
            Kind::Html(_) => {
                cr(out);
                let c = if opts.tagfilter { tagfilter(&blk.content) } else { blk.content.clone() };
                out.push_str(&c);
            }
            Kind::BlockQuote => {
                cr(out);
                out.push_str("<blockquote>\n");
                self.render_children(b, out, false, opts);
                cr(out);
                out.push_str("</blockquote>\n");
            }
            Kind::List(d) => {
                cr(out);
                if !d.ordered {
                    out.push_str("<ul>\n");
                } else if d.start == 1 {
                    out.push_str("<ol>\n");
                } else {
                    out.push_str(&format!("<ol start=\"{}\">\n", d.start));
                }
                for &item in &blk.children {
                    cr(out);
                    out.push_str("<li>");
                    self.render_children(item, out, d.tight, opts);
                    out.push_str("</li>\n");
                }
                out.push_str(if d.ordered { "</ol>\n" } else { "</ul>\n" });
            }
            Kind::Item(_) => self.render_children(b, out, tight, opts),
            Kind::Table { aligns, header, rows } => {
                cr(out);
                out.push_str("<table>\n<thead>\n<tr>\n");
                let cell = |out: &mut String, tag: &str, i: usize, text: &str| {
                    out.push('<');
                    out.push_str(tag);
                    match aligns.get(i).copied().unwrap_or(Align::None) {
                        Align::Left => out.push_str(" align=\"left\""),
                        Align::Center => out.push_str(" align=\"center\""),
                        Align::Right => out.push_str(" align=\"right\""),
                        Align::None => {}
                    }
                    out.push('>');
                    out.push_str(&self.inline(text, opts));
                    out.push_str(&format!("</{tag}>\n"));
                };
                for (i, h) in header.iter().enumerate() {
                    cell(out, "th", i, h);
                }
                out.push_str("</tr>\n</thead>\n");
                if !rows.is_empty() {
                    out.push_str("<tbody>\n");
                    for r in rows {
                        out.push_str("<tr>\n");
                        for (i, c) in r.iter().enumerate() {
                            cell(out, "td", i, c);
                        }
                        out.push_str("</tr>\n");
                    }
                    out.push_str("</tbody>\n");
                }
                out.push_str("</table>\n");
            }
        }
    }
}

fn cr(out: &mut String) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
}

fn atx_level(rest: &str) -> Option<u8> {
    let b = rest.as_bytes();
    let n = b.iter().take_while(|&&x| x == b'#').count();
    if (1..=6).contains(&n) && (n == b.len() || is_space_or_tab(b[n])) {
        Some(n as u8)
    } else {
        None
    }
}

/// Removes the optional closing sequence of an ATX heading.
fn strip_atx(s: &str) -> String {
    let s = s.trim_matches([' ', '\t']);
    if s.bytes().all(|b| b == b'#') {
        return String::new();
    }
    let t = s.trim_end_matches('#');
    if t.len() < s.len() && (t.ends_with(' ') || t.ends_with('\t')) {
        return t.trim_end_matches([' ', '\t']).to_owned();
    }
    s.to_owned()
}

fn is_thematic_break(rest: &str) -> bool {
    let b = rest.as_bytes();
    let Some(&c) = b.first() else { return false };
    if !matches!(c, b'*' | b'_' | b'-') {
        return false;
    }
    let mut n = 0;
    for &x in b {
        if x == c {
            n += 1;
        } else if !is_space_or_tab(x) {
            return false;
        }
    }
    n >= 3
}

fn html_block_start(s: &str) -> Option<u8> {
    let lower = s.to_ascii_lowercase();
    for t in ["script", "pre", "textarea", "style"] {
        if let Some(r) = lower.strip_prefix('<').and_then(|x| x.strip_prefix(t)) {
            if r.is_empty() || r.starts_with([' ', '\t', '>']) {
                return Some(1);
            }
        }
    }
    if s.starts_with("<!--") {
        return Some(2);
    }
    if s.starts_with("<?") {
        return Some(3);
    }
    if s.len() > 2 && s.starts_with("<!") && s.as_bytes()[2].is_ascii_alphabetic() {
        return Some(4);
    }
    if s.starts_with("<![CDATA[") {
        return Some(5);
    }
    let after = lower.strip_prefix("</").or_else(|| lower.strip_prefix('<'))?;
    let n = after.bytes().take_while(|b| b.is_ascii_alphanumeric()).count();
    if n > 0 && BLOCK_TAGS.contains(&&after[..n]) {
        let r = &after[n..];
        if r.is_empty() || r.starts_with([' ', '\t', '>']) || r.starts_with("/>") {
            return Some(6);
        }
    }
    if let Some(len) = inlines::match_html_tag(s, true) {
        if rest_is_blank(&s[len..]) {
            return Some(7);
        }
    }
    None
}

fn html_block_ends(t: u8, line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    match t {
        1 => ["</script>", "</pre>", "</style>", "</textarea>"].iter().any(|e| lower.contains(e)),
        2 => line.contains("-->"),
        3 => line.contains("?>"),
        4 => line.contains('>'),
        5 => line.contains("]]>"),
        _ => false,
    }
}

/// Cells of a table row: outer pipes dropped, `\|` unescaped.
fn split_row(line: &str) -> Vec<String> {
    let s = line.trim();
    let s = s.strip_prefix('|').unwrap_or(s);
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut chars = s.chars().peekable();
    let mut trailing_pipe = false;
    while let Some(c) = chars.next() {
        trailing_pipe = false;
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                cur.push('|');
                chars.next();
            }
            '|' => {
                cells.push(cur.trim().to_owned());
                cur = String::new();
                trailing_pipe = true;
            }
            c => cur.push(c),
        }
    }
    if !trailing_pipe || !cur.trim().is_empty() {
        cells.push(cur.trim().to_owned());
    }
    cells
}

fn delimiter_row(line: &str) -> Option<Vec<Align>> {
    if !line.contains('-') {
        return None;
    }
    let cells = split_row(line);
    let mut aligns = Vec::new();
    for c in cells {
        let left = c.starts_with(':');
        let right = c.ends_with(':') && c.len() > 1;
        let inner = c.trim_start_matches(':').trim_end_matches(':');
        if inner.is_empty() || !inner.bytes().all(|b| b == b'-') {
            return None;
        }
        aligns.push(match (left, right) {
            (true, true) => Align::Center,
            (true, false) => Align::Left,
            (false, true) => Align::Right,
            _ => Align::None,
        });
    }
    Some(aligns)
}

/// A link reference definition at the start of `s`:
/// `(bytes consumed, label, destination, title)`.
fn parse_reference(s: &str) -> Option<(usize, String, String, String)> {
    let b = s.as_bytes();
    // Label.
    let mut i = 1;
    while i < b.len() && b[i] != b']' {
        if b[i] == b'\\' {
            i += 1;
        } else if b[i] == b'[' {
            return None;
        }
        i += 1;
    }
    if i >= b.len() || i > 1000 {
        return None;
    }
    let label = s[1..i].to_owned();
    if label.trim().is_empty() {
        return None;
    }
    i += 1;
    if b.get(i) != Some(&b':') {
        return None;
    }
    i += 1;
    i = skip_ws_one_newline(s, i);
    let (dest, n) = parse_link_destination(&s[i..])?;
    if n == 0 && !s[i..].starts_with("<>") {
        return None;
    }
    i += n;
    let before_title = i;
    let j = skip_ws_one_newline(s, i);
    if j > i {
        if let Some((title, n)) = parse_link_title(&s[j..]) {
            let k = j + n;
            let eol = s[k..].find('\n').map_or(s.len(), |p| k + p);
            if rest_is_blank(&s[k..eol]) {
                return Some(((eol + 1).min(s.len()), label, dest, title));
            }
        }
    }
    let eol = s[before_title..].find('\n').map_or(s.len(), |p| before_title + p);
    if !rest_is_blank(&s[before_title..eol]) {
        return None;
    }
    Some(((eol + 1).min(s.len()), label, dest, String::new()))
}

fn skip_ws_one_newline(s: &str, mut i: usize) -> usize {
    let b = s.as_bytes();
    let mut newline = false;
    while i < b.len() && (is_space_or_tab(b[i]) || (b[i] == b'\n' && !newline)) {
        if b[i] == b'\n' {
            newline = true;
        }
        i += 1;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    fn html(s: &str) -> String {
        to_html(s, Options { tagfilter: true, ..Options::default() })
    }

    #[test]
    fn blocks() {
        assert_eq!(html("# Hi #\n\npara\nline"), "<h1>Hi</h1>\n<p>para\nline</p>\n");
        assert_eq!(html("Title\n==="), "<h1>Title</h1>\n");
        assert_eq!(html("***"), "<hr />\n");
        assert_eq!(html("```rust extra\nfn x() {}\n```"), "<pre lang=\"rust\"><code>fn x() {}\n</code></pre>\n");
        assert_eq!(html("    code\n\n    more\n\n"), "<pre><code>code\n\nmore\n</code></pre>\n");
        assert_eq!(html("> quote\nlazy"), "<blockquote>\n<p>quote\nlazy</p>\n</blockquote>\n");
        assert_eq!(html("- a\n- b"), "<ul>\n<li>a</li>\n<li>b</li>\n</ul>\n");
        assert_eq!(html("- a\n\n- b"), "<ul>\n<li>\n<p>a</p>\n</li>\n<li>\n<p>b</p>\n</li>\n</ul>\n");
        assert_eq!(html("3. a\n4. b"), "<ol start=\"3\">\n<li>a</li>\n<li>b</li>\n</ol>\n");
        assert_eq!(html("- a\n  - b"), "<ul>\n<li>a\n<ul>\n<li>b</li>\n</ul>\n</li>\n</ul>\n");
        assert_eq!(html("<div>\n*x*\n</div>"), "<div>\n*x*\n</div>\n");
        assert_eq!(html("[x]: /u \"t\"\n\n[x]"), "<p><a href=\"/u\" title=\"t\">x</a></p>\n");
    }

    #[test]
    fn tables() {
        assert_eq!(
            html("| a | b |\n|:-|-:|\n| 1 | 2 |\n| 3 |"),
            "<table>\n<thead>\n<tr>\n<th align=\"left\">a</th>\n<th align=\"right\">b</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td align=\"left\">1</td>\n<td align=\"right\">2</td>\n</tr>\n<tr>\n<td align=\"left\">3</td>\n<td align=\"right\"></td>\n</tr>\n</tbody>\n</table>\n"
        );
        assert_eq!(html("x\n---"), "<h2>x</h2>\n");
    }

    #[test]
    fn full_info_string() {
        let o = Options { full_info_string: true, ..Options::default() };
        assert_eq!(to_html("```js a b\nx\n```", o), "<pre lang=\"js\" data-meta=\"a b\"><code>x\n</code></pre>\n");
    }
}
