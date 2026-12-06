//! CommonMark inlines plus the GFM strikethrough and autolink extensions.
//!
//! Follows the reference parser (commonmark.js `inlines.js`): a node list
//! with a delimiter stack for emphasis and a bracket stack for links.

use std::collections::HashMap;

use super::blocks::Options;
use super::entities;
use super::render::{escape_href, escape_html, tagfilter};

/// Normalized label -> (destination, title).
pub type RefMap = HashMap<String, (String, String)>;

#[derive(Clone, Debug)]
enum IKind {
    Root,
    Text(String),
    SoftBreak,
    HardBreak,
    Code(String),
    Html(String),
    Emph,
    Strong,
    Del,
    Link { url: String, title: String },
    Image { url: String, title: String },
}

#[derive(Debug)]
struct INode {
    kind: IKind,
    parent: Option<usize>,
    prev: Option<usize>,
    next: Option<usize>,
    first: Option<usize>,
    last: Option<usize>,
}

struct Delim {
    node: usize,
    ch: u8,
    num: usize,
    orig: usize,
    can_open: bool,
    can_close: bool,
    prev: Option<usize>,
    next: Option<usize>,
}

struct Bracket {
    node: usize,
    image: bool,
    active: bool,
    prev_delim: Option<usize>,
    /// Byte offset just after the `[`.
    index: usize,
}

struct Inline<'a> {
    src: &'a str,
    pos: usize,
    nodes: Vec<INode>,
    delims: Vec<Delim>,
    delim_top: Option<usize>,
    brackets: Vec<Bracket>,
    refmap: &'a RefMap,
    opts: Options,
}

pub fn is_ascii_punct(b: u8) -> bool {
    b.is_ascii_punctuation()
}

fn is_punct(c: char) -> bool {
    c.is_ascii_punctuation() || (!c.is_ascii() && !c.is_alphanumeric() && !c.is_whitespace())
}

/// Backslash escapes and entity references.
pub fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 1 < b.len() && is_ascii_punct(b[i + 1]) {
            out.push(b[i + 1] as char);
            i += 2;
        } else if b[i] == b'&' {
            match entities::match_entity(&s[i..]) {
                Some((t, n)) => {
                    out.push_str(&t);
                    i += n;
                }
                None => {
                    out.push('&');
                    i += 1;
                }
            }
        } else {
            let c = s[i..].chars().next().expect("char");
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

/// Case-folded label with collapsed whitespace.
pub fn normalize_label(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// A link destination at the start of `s`: `(destination, bytes consumed)`.
pub fn parse_link_destination(s: &str) -> Option<(String, usize)> {
    let b = s.as_bytes();
    if b.first() == Some(&b'<') {
        let mut i = 1;
        while i < b.len() {
            match b[i] {
                b'\\' if i + 1 < b.len() && is_ascii_punct(b[i + 1]) => i += 2,
                b'>' => return Some((unescape(&s[1..i]), i + 1)),
                b'<' | b'\n' => return None,
                _ => i += 1,
            }
        }
        return None;
    }
    let mut depth = 0usize;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' if i + 1 < b.len() && is_ascii_punct(b[i + 1]) => i += 2,
            b'(' => {
                depth += 1;
                if depth > 32 {
                    return None;
                }
                i += 1;
            }
            b')' => {
                if depth == 0 {
                    break;
                }
                depth -= 1;
                i += 1;
            }
            c if c <= b' ' => break,
            _ => i += 1,
        }
    }
    if depth != 0 {
        return None;
    }
    Some((unescape(&s[..i]), i))
}

/// A link title at the start of `s`: `(title, bytes consumed)`.
pub fn parse_link_title(s: &str) -> Option<(String, usize)> {
    let b = s.as_bytes();
    let close = match b.first()? {
        b'"' => b'"',
        b'\'' => b'\'',
        b'(' => b')',
        _ => return None,
    };
    let mut i = 1;
    while i < b.len() {
        if b[i] == b'\\' && i + 1 < b.len() && is_ascii_punct(b[i + 1]) {
            i += 2;
            continue;
        }
        if b[i] == close {
            return Some((unescape(&s[1..i]), i + 1));
        }
        if close == b')' && b[i] == b'(' {
            return None;
        }
        i += 1;
    }
    None
}

fn tag_name_len(b: &[u8], i: usize) -> usize {
    if i >= b.len() || !b[i].is_ascii_alphabetic() {
        return 0;
    }
    let mut j = i + 1;
    while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'-') {
        j += 1;
    }
    j - i
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

/// An open or closing tag at the start of `s` (`only_tags`), or also a
/// comment, processing instruction, declaration or CDATA section.
pub fn match_html_tag(s: &str, only_tags: bool) -> Option<usize> {
    let b = s.as_bytes();
    if b.first() != Some(&b'<') {
        return None;
    }
    if !only_tags {
        if let Some(r) = s.strip_prefix("<!--") {
            if r.starts_with('>') || r.starts_with("->") {
                return None;
            }
            return r.find("-->").map(|p| 4 + p + 3);
        }
        if let Some(r) = s.strip_prefix("<?") {
            return r.find("?>").map(|p| 2 + p + 2);
        }
        if let Some(r) = s.strip_prefix("<![CDATA[") {
            return r.find("]]>").map(|p| 9 + p + 3);
        }
        if s.len() > 2 && s.starts_with("<!") && b[2].is_ascii_alphabetic() {
            return s.find('>').map(|p| p + 1);
        }
    }
    if b.get(1) == Some(&b'/') {
        let n = tag_name_len(b, 2);
        if n == 0 {
            return None;
        }
        let i = skip_ws(b, 2 + n);
        return (b.get(i) == Some(&b'>')).then_some(i + 1);
    }
    let n = tag_name_len(b, 1);
    if n == 0 {
        return None;
    }
    let mut i = 1 + n;
    loop {
        let ws = skip_ws(b, i);
        if ws < b.len() && b[ws] == b'>' {
            return Some(ws + 1);
        }
        if ws + 1 < b.len() && b[ws] == b'/' && b[ws + 1] == b'>' {
            return Some(ws + 2);
        }
        if ws == i {
            return None;
        }
        // Attribute name.
        i = ws;
        if i >= b.len() || !(b[i].is_ascii_alphabetic() || b[i] == b'_' || b[i] == b':') {
            return None;
        }
        i += 1;
        while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'_' | b'.' | b':' | b'-')) {
            i += 1;
        }
        // Optional value.
        let eq = skip_ws(b, i);
        if eq < b.len() && b[eq] == b'=' {
            let v = skip_ws(b, eq + 1);
            match b.get(v)? {
                q @ (b'"' | b'\'') => {
                    let end = s[v + 1..].find(*q as char)?;
                    i = v + 1 + end + 1;
                }
                _ => {
                    let mut j = v;
                    while j < b.len() && !b[j].is_ascii_whitespace() && !matches!(b[j], b'"' | b'\'' | b'=' | b'<' | b'>' | b'`') {
                        j += 1;
                    }
                    if j == v {
                        return None;
                    }
                    i = j;
                }
            }
        }
    }
}

/// Renders inline content to HTML.
pub fn render(src: &str, refmap: &RefMap, opts: Options) -> String {
    let mut p = Inline {
        src,
        pos: 0,
        nodes: vec![INode { kind: IKind::Root, parent: None, prev: None, next: None, first: None, last: None }],
        delims: Vec::new(),
        delim_top: None,
        brackets: Vec::new(),
        refmap,
        opts,
    };
    while p.pos < src.len() {
        p.parse_one();
    }
    p.process_emphasis(None);
    p.merge_text(0);
    p.autolink(0);
    let mut out = String::new();
    p.render_children(0, &mut out);
    out
}

impl Inline<'_> {
    fn new_node(&mut self, kind: IKind) -> usize {
        self.nodes.push(INode { kind, parent: None, prev: None, next: None, first: None, last: None });
        self.nodes.len() - 1
    }

    fn append_child(&mut self, parent: usize, child: usize) {
        self.unlink(child);
        self.nodes[child].parent = Some(parent);
        match self.nodes[parent].last {
            Some(l) => {
                self.nodes[l].next = Some(child);
                self.nodes[child].prev = Some(l);
            }
            None => self.nodes[parent].first = Some(child),
        }
        self.nodes[parent].last = Some(child);
    }

    fn insert_after(&mut self, at: usize, n: usize) {
        self.unlink(n);
        let next = self.nodes[at].next;
        let parent = self.nodes[at].parent;
        self.nodes[n].prev = Some(at);
        self.nodes[n].next = next;
        self.nodes[n].parent = parent;
        self.nodes[at].next = Some(n);
        match next {
            Some(x) => self.nodes[x].prev = Some(n),
            None => {
                if let Some(p) = parent {
                    self.nodes[p].last = Some(n);
                }
            }
        }
    }

    fn unlink(&mut self, n: usize) {
        let (prev, next, parent) = (self.nodes[n].prev, self.nodes[n].next, self.nodes[n].parent);
        if let Some(p) = prev {
            self.nodes[p].next = next;
        } else if let Some(par) = parent {
            self.nodes[par].first = next;
        }
        if let Some(x) = next {
            self.nodes[x].prev = prev;
        } else if let Some(par) = parent {
            self.nodes[par].last = prev;
        }
        self.nodes[n].prev = None;
        self.nodes[n].next = None;
        self.nodes[n].parent = None;
    }

    fn push(&mut self, kind: IKind) -> usize {
        let n = self.new_node(kind);
        self.append_child(0, n);
        n
    }

    fn text(&mut self, s: &str) -> usize {
        self.push(IKind::Text(s.to_owned()))
    }

    fn peek(&self) -> Option<u8> {
        self.src.as_bytes().get(self.pos).copied()
    }

    fn parse_one(&mut self) {
        let b = self.src.as_bytes();
        let c = b[self.pos];
        match c {
            b'\n' => {
                self.pos += 1;
                // Trailing spaces on the previous text decide hard vs soft.
                let mut hard = self.opts.hardbreaks;
                if let Some(l) = self.nodes[0].last {
                    if let IKind::Text(t) = &mut self.nodes[l].kind {
                        let trimmed = t.trim_end_matches(' ');
                        if t.len() - trimmed.len() >= 2 {
                            hard = true;
                        }
                        *t = trimmed.to_owned();
                    }
                }
                self.push(if hard { IKind::HardBreak } else { IKind::SoftBreak });
                while self.peek() == Some(b' ') {
                    self.pos += 1;
                }
            }
            b'\\' => {
                self.pos += 1;
                match self.peek() {
                    Some(b'\n') => {
                        self.pos += 1;
                        self.push(IKind::HardBreak);
                        while self.peek() == Some(b' ') {
                            self.pos += 1;
                        }
                    }
                    Some(n) if is_ascii_punct(n) => {
                        self.pos += 1;
                        self.text(&(n as char).to_string());
                    }
                    _ => {
                        self.text("\\");
                    }
                }
            }
            b'`' => self.parse_backticks(),
            b'*' | b'_' | b'~' => self.parse_delims(c),
            b'[' => {
                self.pos += 1;
                let n = self.text("[");
                self.brackets.push(Bracket { node: n, image: false, active: true, prev_delim: self.delim_top, index: self.pos });
            }
            b'!' if b.get(self.pos + 1) == Some(&b'[') => {
                self.pos += 2;
                let n = self.text("![");
                self.brackets.push(Bracket { node: n, image: true, active: true, prev_delim: self.delim_top, index: self.pos });
            }
            b']' => self.parse_close_bracket(),
            b'<' => self.parse_lt(),
            b'&' => match entities::match_entity(&self.src[self.pos..]) {
                Some((t, n)) => {
                    self.pos += n;
                    self.text(&t);
                }
                None => {
                    self.pos += 1;
                    self.text("&");
                }
            },
            _ => {
                let start = self.pos;
                let mut i = self.pos + 1;
                while i < b.len() && !matches!(b[i], b'\n' | b'\\' | b'`' | b'*' | b'_' | b'~' | b'[' | b']' | b'!' | b'<' | b'&') {
                    i += 1;
                }
                // Stay on a char boundary.
                while !self.src.is_char_boundary(i) {
                    i += 1;
                }
                self.pos = i;
                self.text(&self.src[start..i]);
            }
        }
    }

    fn parse_backticks(&mut self) {
        let b = self.src.as_bytes();
        let start = self.pos;
        let n = b[start..].iter().take_while(|&&x| x == b'`').count();
        let after = start + n;
        let mut i = after;
        while i < b.len() {
            if b[i] == b'`' {
                let m = b[i..].iter().take_while(|&&x| x == b'`').count();
                if m == n {
                    let raw = self.src[after..i].replace('\n', " ");
                    let content = if raw.len() >= 2 && raw.starts_with(' ') && raw.ends_with(' ') && !raw.bytes().all(|x| x == b' ') {
                        raw[1..raw.len() - 1].to_owned()
                    } else {
                        raw
                    };
                    self.pos = i + m;
                    self.push(IKind::Code(content));
                    return;
                }
                i += m;
            } else {
                i += 1;
            }
        }
        self.pos = after;
        self.text(&self.src[start..after]);
    }

    fn char_before(&self, i: usize) -> char {
        self.src[..i].chars().next_back().unwrap_or('\n')
    }

    fn char_at(&self, i: usize) -> char {
        self.src[i..].chars().next().unwrap_or('\n')
    }

    fn parse_delims(&mut self, c: u8) {
        let b = self.src.as_bytes();
        let start = self.pos;
        let n = b[start..].iter().take_while(|&&x| x == c).count();
        self.pos += n;
        let before = self.char_before(start);
        let after = self.char_at(self.pos);
        let after_ws = after.is_whitespace();
        let after_p = is_punct(after);
        let before_ws = before.is_whitespace();
        let before_p = is_punct(before);
        let left = !after_ws && (!after_p || before_ws || before_p);
        let right = !before_ws && (!before_p || after_ws || after_p);
        let (can_open, can_close) = if c == b'_' {
            (left && (!right || before_p), right && (!left || after_p))
        } else {
            (left, right)
        };
        let node = self.text(&self.src[start..start + n]);
        if c == b'~' && n > 2 {
            return;
        }
        if can_open || can_close {
            let id = self.delims.len();
            self.delims.push(Delim { node, ch: c, num: n, orig: n, can_open, can_close, prev: self.delim_top, next: None });
            if let Some(t) = self.delim_top {
                self.delims[t].next = Some(id);
            }
            self.delim_top = Some(id);
        }
    }

    fn remove_delim(&mut self, d: usize) {
        let (prev, next) = (self.delims[d].prev, self.delims[d].next);
        if let Some(p) = prev {
            self.delims[p].next = next;
        }
        match next {
            Some(n) => self.delims[n].prev = prev,
            None => self.delim_top = prev,
        }
    }

    fn process_emphasis(&mut self, stack_bottom: Option<usize>) {
        let mut openers_bottom: HashMap<(u8, bool, usize), Option<usize>> = HashMap::new();
        let mut closer = self.delim_top;
        while let Some(c) = closer {
            if self.delims[c].prev == stack_bottom {
                break;
            }
            closer = self.delims[c].prev;
        }
        while let Some(c) = closer {
            if !self.delims[c].can_close {
                closer = self.delims[c].next;
                continue;
            }
            let ch = self.delims[c].ch;
            let key = (ch, self.delims[c].can_open, self.delims[c].orig % 3);
            let bottom = openers_bottom.get(&key).copied().unwrap_or(stack_bottom);
            let mut opener = self.delims[c].prev;
            let mut found = false;
            while let Some(o) = opener {
                if Some(o) == stack_bottom || Some(o) == bottom {
                    break;
                }
                let (od, cd) = (&self.delims[o], &self.delims[c]);
                let odd = ch != b'~'
                    && (cd.can_open || od.can_close)
                    && cd.orig % 3 != 0
                    && (od.orig + cd.orig) % 3 == 0;
                if od.ch == ch && od.can_open && !odd && (ch != b'~' || od.num == cd.num) {
                    found = true;
                    break;
                }
                opener = od.prev;
            }
            let old_closer = c;
            if found {
                let o = opener.expect("opener");
                let use_delims = if ch == b'~' {
                    self.delims[c].num
                } else if self.delims[c].num >= 2 && self.delims[o].num >= 2 {
                    2
                } else {
                    1
                };
                let (on, cn) = (self.delims[o].node, self.delims[c].node);
                self.delims[o].num -= use_delims;
                self.delims[c].num -= use_delims;
                for (n, left) in [(on, self.delims[o].num), (cn, self.delims[c].num)] {
                    if let IKind::Text(t) = &mut self.nodes[n].kind {
                        t.truncate(left);
                    }
                }
                let kind = match (ch, use_delims) {
                    (b'~', _) => IKind::Del,
                    (_, 1) => IKind::Emph,
                    _ => IKind::Strong,
                };
                let wrap = self.new_node(kind);
                let mut tmp = self.nodes[on].next;
                while let Some(t) = tmp {
                    if t == cn {
                        break;
                    }
                    let next = self.nodes[t].next;
                    self.append_child(wrap, t);
                    tmp = next;
                }
                self.insert_after(on, wrap);
                // Remove delimiters between opener and closer.
                let mut d = self.delims[c].prev;
                while let Some(x) = d {
                    if x == o {
                        break;
                    }
                    let p = self.delims[x].prev;
                    self.remove_delim(x);
                    d = p;
                }
                if self.delims[o].num == 0 {
                    self.unlink(on);
                    self.remove_delim(o);
                }
                if self.delims[c].num == 0 {
                    self.unlink(cn);
                    let next = self.delims[c].next;
                    self.remove_delim(c);
                    closer = next;
                }
            } else {
                closer = self.delims[c].next;
                openers_bottom.insert(key, self.delims[old_closer].prev);
                if !self.delims[old_closer].can_open {
                    self.remove_delim(old_closer);
                }
            }
        }
        while let Some(t) = self.delim_top {
            if Some(t) == stack_bottom {
                break;
            }
            self.remove_delim(t);
        }
    }

    fn parse_close_bracket(&mut self) {
        self.pos += 1;
        let start_pos = self.pos;
        let Some(opener) = self.brackets.last() else {
            self.text("]");
            return;
        };
        if !opener.active {
            self.brackets.pop();
            self.text("]");
            return;
        }
        let (image, opener_node, opener_index, prev_delim) = (opener.image, opener.node, opener.index, opener.prev_delim);
        let mut matched: Option<(String, String)> = None;
        let b = self.src.as_bytes();
        // Inline link.
        if b.get(self.pos) == Some(&b'(') {
            let mut i = skip_ws(b, self.pos + 1);
            if let Some((dest, n)) = parse_link_destination(&self.src[i..]) {
                i += n;
                let j = skip_ws(b, i);
                let mut title = String::new();
                let mut k = j;
                if j > i {
                    if let Some((t, n)) = parse_link_title(&self.src[j..]) {
                        title = t;
                        k = skip_ws(b, j + n);
                    }
                }
                if b.get(k) == Some(&b')') {
                    self.pos = k + 1;
                    matched = Some((dest, title));
                }
            }
        }
        // Reference link.
        if matched.is_none() {
            let mut label: Option<String> = None;
            let mut after = start_pos;
            if b.get(self.pos) == Some(&b'[') {
                if let Some(end) = self.src[self.pos + 1..].find(']') {
                    let l = &self.src[self.pos + 1..self.pos + 1 + end];
                    if !l.contains('[') && l.len() <= 999 {
                        after = self.pos + 1 + end + 1;
                        if !l.trim().is_empty() {
                            label = Some(l.to_owned());
                        }
                    }
                }
            }
            let label = label.unwrap_or_else(|| self.src[opener_index..start_pos - 1].to_owned());
            if let Some((d, t)) = self.refmap.get(&normalize_label(&label)) {
                matched = Some((d.clone(), t.clone()));
                self.pos = after;
            } else {
                self.pos = start_pos;
            }
        }
        match matched {
            Some((url, title)) => {
                let node = self.new_node(if image { IKind::Image { url, title } } else { IKind::Link { url, title } });
                let mut tmp = self.nodes[opener_node].next;
                while let Some(t) = tmp {
                    let next = self.nodes[t].next;
                    self.append_child(node, t);
                    tmp = next;
                }
                self.append_child(0, node);
                self.process_emphasis(prev_delim);
                self.brackets.pop();
                self.unlink(opener_node);
                if !image {
                    for br in &mut self.brackets {
                        if !br.image {
                            br.active = false;
                        }
                    }
                }
            }
            None => {
                self.brackets.pop();
                self.text("]");
            }
        }
    }

    fn parse_lt(&mut self) {
        let rest = &self.src[self.pos..];
        if let Some((n, url, text)) = autolink_angle(rest) {
            self.pos += n;
            let link = self.push(IKind::Link { url, title: String::new() });
            let t = self.new_node(IKind::Text(text));
            self.append_child(link, t);
            return;
        }
        if let Some(n) = match_html_tag(rest, false) {
            self.pos += n;
            self.push(IKind::Html(rest[..n].to_owned()));
            return;
        }
        self.pos += 1;
        self.text("<");
    }

    /// Joins adjacent text nodes (left by unmatched delimiters).
    fn merge_text(&mut self, parent: usize) {
        let mut cur = self.nodes[parent].first;
        while let Some(c) = cur {
            if let IKind::Text(_) = self.nodes[c].kind {
                while let Some(n) = self.nodes[c].next {
                    let IKind::Text(t2) = &self.nodes[n].kind else { break };
                    let t2 = t2.clone();
                    if let IKind::Text(t) = &mut self.nodes[c].kind {
                        t.push_str(&t2);
                    }
                    self.unlink(n);
                }
            } else {
                self.merge_text(c);
            }
            cur = self.nodes[c].next;
        }
    }

    /// The GFM autolink extension over text outside links.
    fn autolink(&mut self, parent: usize) {
        let mut cur = self.nodes[parent].first;
        while let Some(c) = cur {
            let next = self.nodes[c].next;
            match &self.nodes[c].kind {
                IKind::Link { .. } | IKind::Image { .. } => {}
                IKind::Text(t) => {
                    let pieces = split_autolinks(t);
                    if pieces.iter().any(|p| p.1.is_some()) {
                        let mut at = c;
                        for (text, link) in pieces {
                            let n = match link {
                                None => self.new_node(IKind::Text(text)),
                                Some(url) => {
                                    let l = self.new_node(IKind::Link { url, title: String::new() });
                                    let t = self.new_node(IKind::Text(text));
                                    self.append_child(l, t);
                                    l
                                }
                            };
                            self.insert_after(at, n);
                            at = n;
                        }
                        self.unlink(c);
                    }
                }
                _ => self.autolink(c),
            }
            cur = next;
        }
    }

    fn plain_text(&self, n: usize, out: &mut String) {
        let mut cur = self.nodes[n].first;
        while let Some(c) = cur {
            match &self.nodes[c].kind {
                IKind::Text(t) | IKind::Code(t) => out.push_str(t),
                IKind::SoftBreak | IKind::HardBreak => out.push('\n'),
                IKind::Html(h) => out.push_str(h),
                _ => self.plain_text(c, out),
            }
            cur = self.nodes[c].next;
        }
    }

    fn render_children(&self, n: usize, out: &mut String) {
        let mut cur = self.nodes[n].first;
        while let Some(c) = cur {
            self.render_node(c, out);
            cur = self.nodes[c].next;
        }
    }

    fn render_node(&self, n: usize, out: &mut String) {
        let wrap = |out: &mut String, tag: &str, s: &Self| {
            out.push_str(&format!("<{tag}>"));
            s.render_children(n, out);
            out.push_str(&format!("</{tag}>"));
        };
        match &self.nodes[n].kind {
            IKind::Root => self.render_children(n, out),
            IKind::Text(t) => out.push_str(&escape_html(t)),
            IKind::SoftBreak => out.push_str(if self.opts.hardbreaks { "<br />\n" } else { "\n" }),
            IKind::HardBreak => out.push_str("<br />\n"),
            IKind::Code(c) => {
                out.push_str("<code>");
                out.push_str(&escape_html(c));
                out.push_str("</code>");
            }
            IKind::Html(h) => out.push_str(&if self.opts.tagfilter { tagfilter(h) } else { h.clone() }),
            IKind::Emph => wrap(out, "em", self),
            IKind::Strong => wrap(out, "strong", self),
            IKind::Del => wrap(out, "del", self),
            IKind::Link { url, title } => {
                out.push_str("<a href=\"");
                out.push_str(&escape_href(url));
                out.push('"');
                if !title.is_empty() {
                    out.push_str(" title=\"");
                    out.push_str(&escape_html(title));
                    out.push('"');
                }
                out.push('>');
                self.render_children(n, out);
                out.push_str("</a>");
            }
            IKind::Image { url, title } => {
                let mut alt = String::new();
                self.plain_text(n, &mut alt);
                out.push_str("<img src=\"");
                out.push_str(&escape_href(url));
                out.push_str("\" alt=\"");
                out.push_str(&escape_html(&alt));
                out.push('"');
                if !title.is_empty() {
                    out.push_str(" title=\"");
                    out.push_str(&escape_html(title));
                    out.push('"');
                }
                out.push_str(" />");
            }
        }
    }
}

/// `<scheme:...>` and `<user@host>`: `(bytes, href, text)`.
fn autolink_angle(s: &str) -> Option<(usize, String, String)> {
    // Stop at the first byte the inner part may not hold rather than
    // searching the whole rest for `>`: that search made a run of `<`
    // quadratic.
    let end = 1 + s.bytes().skip(1).position(|b| b == b'>' || b == b'<' || b <= b' ')?;
    if s.as_bytes()[end] != b'>' {
        return None;
    }
    let inner = &s[1..end];
    if inner.is_empty() {
        return None;
    }
    if let Some(colon) = inner.find(':') {
        let scheme = &inner[..colon];
        let sb = scheme.as_bytes();
        if (2..=32).contains(&sb.len())
            && sb[0].is_ascii_alphabetic()
            && sb.iter().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'))
        {
            return Some((end + 1, inner.to_owned(), inner.to_owned()));
        }
    }
    let (local, domain) = inner.split_once('@')?;
    let local_ok = !local.is_empty() && local.bytes().all(|b| b.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(&b));
    let domain_ok = !domain.is_empty()
        && domain.split('.').all(|l| {
            !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        });
    (local_ok && domain_ok).then(|| (end + 1, format!("mailto:{inner}"), inner.to_owned()))
}

fn valid_domain(d: &str) -> bool {
    let labels: Vec<&str> = d.split('.').collect();
    if labels.len() < 2 || labels.iter().any(|l| l.is_empty()) {
        return false;
    }
    let n = labels.len();
    labels[n - 2..].iter().all(|l| !l.contains('_'))
}

/// Trims trailing punctuation from an extended autolink (cmark-gfm
/// `autolink_delim`).
fn autolink_end(s: &str) -> usize {
    let b = s.as_bytes();
    let mut end = b.iter().position(|&c| c == b'<' || c.is_ascii_whitespace()).unwrap_or(b.len());
    // Counted once and updated as `)` are trimmed: recounting per trimmed
    // character made a link ending in many `)` quadratic.
    let opens = b[..end].iter().filter(|&&x| x == b'(').count();
    let mut closes = b[..end].iter().filter(|&&x| x == b')').count();
    loop {
        if end == 0 {
            return 0;
        }
        let c = b[end - 1];
        if matches!(c, b'?' | b'!' | b'.' | b',' | b':' | b'*' | b'_' | b'~' | b'\'' | b'"') {
            end -= 1;
        } else if c == b')' {
            if closes > opens {
                end -= 1;
                closes -= 1;
            } else {
                return end;
            }
        } else if c == b';' {
            // An entity-like `&name;` goes as a whole: walk back over the
            // alphanumerics only, not to the start of the text.
            let run = b[..end - 1].iter().rev().take_while(|x| x.is_ascii_alphanumeric()).count();
            let a = end - 1 - run;
            if run > 0 && a > 0 && b[a - 1] == b'&' {
                end = a - 1;
            } else {
                end -= 1;
            }
        } else {
            return end;
        }
    }
}

fn domain_len(s: &str) -> usize {
    s.bytes().take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')).count()
}

/// Splits text into `(text, Some(href))` link pieces and plain pieces.
fn split_autolinks(t: &str) -> Vec<(String, Option<String>)> {
    let b = t.as_bytes();
    let mut out: Vec<(String, Option<String>)> = Vec::new();
    let mut last = 0;
    let mut i = 0;
    while i < b.len() {
        let boundary = i == 0 || matches!(b[i - 1], b' ' | b'\t' | b'\n' | b'*' | b'_' | b'~' | b'(');
        let rest = &t[i..];
        let mut found: Option<(usize, String)> = None;
        if boundary {
            let lower = rest.get(..8).unwrap_or(rest).to_ascii_lowercase();
            let (prefix, href_prefix) = if lower.starts_with("www.") {
                (0, "http://")
            } else if lower.starts_with("https://") {
                (8, "")
            } else if lower.starts_with("http://") {
                (7, "")
            } else {
                (usize::MAX, "")
            };
            if prefix != usize::MAX {
                let dl = domain_len(&rest[prefix..]);
                let domain = rest[prefix..prefix + dl].trim_end_matches('.');
                if valid_domain(domain) || (prefix > 0 && !domain.is_empty() && !domain.contains('_')) {
                    let end = autolink_end(rest);
                    if end > prefix + 3 {
                        found = Some((end, format!("{href_prefix}{}", &rest[..end])));
                    }
                }
            }
        }
        if found.is_none() && b[i] == b'@' && i > 0 {
            let start = t[..i].bytes().rev().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'+' | b'-' | b'_')).count();
            let local_start = i - start;
            let dl = domain_len(&t[i + 1..]);
            let mut domain = &t[i + 1..i + 1 + dl];
            domain = domain.trim_end_matches('.');
            if start > 0
                && local_start >= last
                && domain.contains('.')
                && !domain.ends_with('-')
                && !domain.ends_with('_')
                && (local_start == 0 || !b[local_start - 1].is_ascii_alphanumeric())
            {
                let text = &t[local_start..i + 1 + domain.len()];
                if last < local_start {
                    out.push((t[last..local_start].to_owned(), None));
                }
                out.push((text.to_owned(), Some(format!("mailto:{text}"))));
                i = i + 1 + domain.len();
                last = i;
                continue;
            }
        }
        match found {
            Some((len, href)) => {
                if last < i {
                    out.push((t[last..i].to_owned(), None));
                }
                out.push((t[i..i + len].to_owned(), Some(href)));
                i += len;
                last = i;
            }
            None => {
                i += t[i..].chars().next().map_or(1, char::len_utf8);
            }
        }
    }
    if last < t.len() {
        out.push((t[last..].to_owned(), None));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(s: &str) -> String {
        render(s, &RefMap::new(), Options { tagfilter: true, ..Options::default() })
    }

    #[test]
    fn emphasis() {
        assert_eq!(r("*a* **b** ***c***"), "<em>a</em> <strong>b</strong> <em><strong>c</strong></em>");
        assert_eq!(r("snake_case_word"), "snake_case_word");
        assert_eq!(r("_a_ ~~del~~ ~x~"), "<em>a</em> <del>del</del> <del>x</del>");
        assert_eq!(r("**a *b* c**"), "<strong>a <em>b</em> c</strong>");
        assert_eq!(r("*a"), "*a");
    }

    #[test]
    fn code_links_html() {
        assert_eq!(r("`a < b` ``x`y``"), "<code>a &lt; b</code> <code>x`y</code>");
        assert_eq!(r("[t](/u \"ti\") ![i](/p.png)"), "<a href=\"/u\" title=\"ti\">t</a> <img src=\"/p.png\" alt=\"i\" />");
        assert_eq!(r("[*a*](u)"), "<a href=\"u\"><em>a</em></a>");
        assert_eq!(r("<https://x.y> <a@b.co>"), "<a href=\"https://x.y\">https://x.y</a> <a href=\"mailto:a@b.co\">a@b.co</a>");
        assert_eq!(r("a <b>c</b> <script>"), "a <b>c</b> &lt;script>");
        assert_eq!(r("a  \nb\\\nc\nd"), "a<br />\nb<br />\nc\nd");
        assert_eq!(r("\\*x\\* &amp; &copy;"), "*x* &amp; \u{a9}");
    }

    #[test]
    fn extended_autolinks() {
        assert_eq!(r("see www.example.com/a."), "see <a href=\"http://www.example.com/a\">www.example.com/a</a>.");
        assert_eq!(r("(https://x.org/p_q)"), "(<a href=\"https://x.org/p_q\">https://x.org/p_q</a>)");
        assert_eq!(r("mail me@x.io now"), "mail <a href=\"mailto:me@x.io\">me@x.io</a> now");
        assert_eq!(r("[x](https://a.b)"), "<a href=\"https://a.b\">x</a>");
    }
}
