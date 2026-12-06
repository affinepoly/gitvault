//! Node filters that run after the sanitizer (`lib/github/goomba/*.rb`).

use super::html::{Element, Node};
use super::{IssueRef, MarkdownLookups};

// ------------------------------------------------------------ EmptyAnchorFilter

/// `a` without `href`, `id` or `name` is replaced by its children
/// (`lib/github/html/empty_anchor_filter.rb`).
pub fn empty_anchors(nodes: Vec<Node>) -> Vec<Node> {
    let mut out = Vec::new();
    for n in nodes {
        match n {
            Node::Element(mut e) => {
                let children = empty_anchors(std::mem::take(&mut e.children));
                if e.name == "a" && e.attr("href").is_none() && e.attr("id").is_none() && e.attr("name").is_none() {
                    out.extend(children);
                } else {
                    e.children = children;
                    out.push(Node::Element(e));
                }
            }
            n => out.push(n),
        }
    }
    out
}

// ------------------------------------------------------------ TableOfContentsFilter

/// `TableOfContentsFilter` (`lib/github/goomba/table_of_contents_filter.rb`):
/// headings get `class="heading-element"`, a `markdown-heading` wrapper and
/// a permalink anchor `user-content-<slug>`.
pub fn heading_anchors(nodes: &mut [Node]) {
    let mut seen: Vec<String> = Vec::new();
    let mut last_uniq: Vec<(String, usize)> = Vec::new();
    walk_headings(nodes, &mut seen, &mut last_uniq);
}

fn heading_id(text: &str) -> String {
    // PUNCTUATION_REGEXP = /[^\p{Word}\- ]/u, then spaces to dashes.
    text.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-' || *c == ' ')
        .map(|c| if c == ' ' { '-' } else { c })
        .collect()
}

fn heading_text(e: &Element) -> String {
    fn go(nodes: &[Node], out: &mut String) {
        for n in nodes {
            match n {
                Node::Text(t) => out.push_str(t),
                Node::Element(e) if e.name != "sup" => go(&e.children, out),
                _ => {}
            }
        }
    }
    let mut s = String::new();
    go(&e.children, &mut s);
    s
}

fn walk_headings(nodes: &mut [Node], seen: &mut Vec<String>, last_uniq: &mut Vec<(String, usize)>) {
    for n in nodes.iter_mut() {
        let Node::Element(e) = n else { continue };
        let is_heading = matches!(e.name.as_str(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6");
        if !is_heading {
            walk_headings(&mut e.children, seen, last_uniq);
            continue;
        }
        if e.children.is_empty() {
            continue;
        }
        let id = heading_id(&e.text_content());
        let mut uniq = last_uniq.iter().find(|(k, _)| *k == id).map_or(0, |(_, v)| *v);
        let anchor = loop {
            let a = if uniq > 0 { format!("{id}-{uniq}") } else { id.clone() };
            uniq += 1;
            if !seen.contains(&a) {
                break a;
            }
        };
        match last_uniq.iter_mut().find(|(k, _)| *k == id) {
            Some(e) => e.1 = uniq,
            None => last_uniq.push((id.clone(), uniq)),
        }
        seen.push(anchor.clone());
        let text = heading_text(e);
        let mut heading = std::mem::replace(e, Element::new("div"));
        heading.set_attr("class", "heading-element");
        let prefixed = if anchor.is_empty() { String::new() } else { format!("user-content-{anchor}") };
        let icon = Element::new("span").with_attr("aria-hidden", "true").with_attr("class", "octicon octicon-link");
        let link = Element::new("a")
            .with_attr("id", prefixed)
            .with_attr("class", "anchor")
            .with_attr("aria-label", format!("Permalink: {text}"))
            .with_attr("href", format!("#{anchor}"))
            .with_children(vec![Node::Element(icon)]);
        *e = Element::new("div")
            .with_attr("class", "markdown-heading")
            .with_children(vec![Node::Element(heading), Node::Element(link)]);
    }
}

// ------------------------------------------------------------ ImageMaxWidthFilter

const MAX_HEIGHT_WIDTH: u64 = 2000;

fn numeric(s: Option<&str>) -> Option<u64> {
    s.filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit())).and_then(|v| v.parse().ok())
}

/// Ruby `String#to_i`.
fn to_i(s: &str) -> u64 {
    let t = s.trim_start();
    t.bytes().take_while(|b| b.is_ascii_digit()).fold(0u64, |a, b| a.saturating_mul(10).saturating_add(u64::from(b - b'0')))
}

fn scheme(url: &str) -> Option<String> {
    let u = url.trim();
    for (i, c) in u.char_indices() {
        match c {
            ':' if i > 0 => return Some(u[..i].to_ascii_lowercase()),
            'a'..='z' | 'A'..='Z' => {}
            '0'..='9' | '+' | '-' | '.' if i > 0 => {}
            _ => return None,
        }
    }
    None
}

fn fix_image(img: &mut Element) {
    let (w, h) = (numeric(img.attr("width")), numeric(img.attr("height")));
    if let (Some(w), Some(h)) = (w, h) {
        let max = w.max(h);
        if w > 0 && h > 0 && max > MAX_HEIGHT_WIDTH {
            let scale = MAX_HEIGHT_WIDTH as f64 / max as f64;
            img.set_attr("width", ((w as f64 * scale).round() as u64).to_string());
            img.set_attr("height", ((h as f64 * scale).round() as u64).to_string());
        }
    } else {
        for a in ["height", "width"] {
            if img.attr(a).is_some_and(|v| to_i(v) > MAX_HEIGHT_WIDTH) {
                img.set_attr(a, MAX_HEIGHT_WIDTH.to_string());
            }
        }
    }
}

fn image_style(img: &Element) -> String {
    let mut style = String::from("max-width: 100%;");
    if let Some(hs) = img.attr("height") {
        let h = to_i(hs);
        if h > 0 && (hs == h.to_string() || hs.ends_with("px")) {
            style.push_str(&format!(" height: auto; max-height: {h}px;"));
        }
    }
    style
}

/// `ImageMaxWidthFilter` (`lib/github/goomba/image_max_width_filter.rb`):
/// caps sizes, adds `max-width: 100%` and links the image to its source
/// unless it already sits in a link.
pub fn image_max_width(nodes: &mut [Node]) {
    images(nodes, false, true);
}

fn images(nodes: &mut [Node], in_link: bool, top: bool) {
    for n in nodes.iter_mut() {
        let Node::Element(e) = n else { continue };
        if e.name != "img" {
            let link = in_link || e.name == "a";
            images(&mut e.children, link, false);
            continue;
        }
        fix_image(e);
        let src = e.attr("src").unwrap_or("").to_owned();
        if !matches!(scheme(&src).as_deref(), None | Some("http" | "https")) {
            continue;
        }
        let style = image_style(e);
        e.set_attr("style", style);
        if in_link {
            continue;
        }
        let img = std::mem::replace(e, Element::new("a"));
        let a = Element::new("a")
            .with_attr("target", "_blank")
            .with_attr("rel", "noopener noreferrer")
            .with_attr("href", src)
            .with_children(vec![Node::Element(img)]);
        *e = if top { Element::new("p").with_children(vec![Node::Element(a)]) } else { a };
    }
}

// ------------------------------------------------------------ RelNofollowFilter

fn host(href: &str) -> Option<String> {
    let h = href.trim();
    let after = match h.find("//") {
        Some(i) if h[..i].is_empty() || (h[..i].ends_with(':') && scheme(h).is_some()) => &h[i + 2..],
        _ => return None,
    };
    let end = after.find(['/', '?', '#']).unwrap_or(after.len());
    let auth = &after[..end];
    let auth = auth.rsplit_once('@').map_or(auth, |(_, h)| h);
    let host = if auth.starts_with('[') { auth.split(']').next().map(|x| format!("{x}]")).unwrap_or_default() } else { auth.split(':').next().unwrap_or("").to_owned() };
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// `RelNofollowFilter` (`lib/github/html/rel_nofollow_filter.rb`): links to
/// other hosts get `rel="nofollow"`.
pub fn rel_nofollow(nodes: &mut [Node], own_host: &str) {
    for n in nodes.iter_mut() {
        let Node::Element(e) = n else { continue };
        if e.name == "a" {
            if let Some(h) = e.attr("href").and_then(host) {
                let own = own_host.to_ascii_lowercase();
                if !(h == own || h.ends_with(&format!(".{own}"))) {
                    let rel = match e.attr("rel") {
                        Some(r) => format!("{r} nofollow"),
                        None => "nofollow".to_owned(),
                    };
                    e.set_attr("rel", rel);
                }
            }
        }
        rel_nofollow(&mut e.children, own_host);
    }
}

// ------------------------------------------------------------ TaskListFilter

/// `ItemPatternParser` (`lib/task_list/filter.rb:40-66`): the byte length
/// of the matched prefix and whether the box is checked.
fn task_item(text: &str) -> Option<(usize, bool)> {
    let is_space = |c: char| c.is_whitespace();
    let mut it = text.char_indices().peekable();
    let skip_ws = |it: &mut std::iter::Peekable<std::str::CharIndices>| {
        while it.peek().is_some_and(|(_, c)| is_space(*c)) {
            it.next();
        }
    };
    let try_at = |start: usize| -> Option<(usize, bool)> {
        let s = &text[start..];
        let s2 = s.trim_start_matches(is_space);
        let off = start + (s.len() - s2.len());
        let mut cs = s2.char_indices();
        if cs.next()?.1 != '[' {
            return None;
        }
        let (_, mid) = cs.next()?;
        let (ci, close) = cs.next()?;
        if close != ']' {
            return None;
        }
        let checked = match mid {
            'x' | 'X' => true,
            c if is_space(c) => false,
            _ => return None,
        };
        let end = off + ci + 1;
        text[end..].chars().next().filter(|c| is_space(*c))?;
        Some((end, checked))
    };
    // Optional list prefix `\s*[-+*]` or `\s*\d+\.`.
    skip_ws(&mut it);
    if let Some(&(i, c)) = it.peek() {
        if matches!(c, '-' | '+' | '*') {
            if let Some(m) = try_at(i + 1) {
                return Some(m);
            }
        } else if c.is_ascii_digit() {
            let digits = text[i..].bytes().take_while(u8::is_ascii_digit).count();
            if text[i + digits..].starts_with('.') {
                if let Some(m) = try_at(i + digits + 1) {
                    return Some(m);
                }
            }
        }
    }
    try_at(0)
}

fn checkbox(checked: bool) -> Element {
    let mut e = Element::new("input")
        .with_attr("type", "checkbox")
        .with_attr("id", "")
        .with_attr("disabled", "")
        .with_attr("class", "task-list-item-checkbox")
        .with_attr("aria-label", if checked { "Completed task" } else { "Incomplete task" });
    if checked {
        e.set_attr("checked", "");
    }
    e
}

/// The first text node of an item (skipping a lone newline, then into a
/// leading `p`): `(path)` of indexes.
fn first_text_path(li: &Element) -> Option<Vec<usize>> {
    let mut i = 0;
    if matches!(li.children.first(), Some(Node::Text(t)) if t == "\n") {
        i = 1;
    }
    match li.children.get(i)? {
        Node::Text(_) => Some(vec![i]),
        Node::Element(p) if p.name == "p" => matches!(p.children.first(), Some(Node::Text(_))).then(|| vec![i, 0]),
        _ => None,
    }
}

/// `TaskListFilter` (`lib/github/goomba/task_list_filter.rb`).
pub fn task_lists(nodes: &mut [Node]) {
    for n in nodes.iter_mut() {
        let Node::Element(e) = n else { continue };
        if e.name == "ul" || e.name == "ol" {
            let mut any = false;
            for c in e.children.iter_mut() {
                let Node::Element(li) = c else { continue };
                if li.name != "li" {
                    continue;
                }
                let Some(path) = first_text_path(li) else { continue };
                let (parent, idx) = if path.len() == 2 {
                    let Node::Element(p) = &mut li.children[path[0]] else { continue };
                    (&mut p.children, path[1])
                } else {
                    (&mut li.children, path[0])
                };
                let Node::Text(t) = &parent[idx] else { continue };
                let Some((len, checked)) = task_item(t) else { continue };
                let rest = t[len..].to_owned();
                parent.splice(idx..=idx, [Node::Element(checkbox(checked)), Node::Text(rest)]);
                li.add_class("task-list-item");
                any = true;
            }
            if any {
                e.add_class("contains-task-list");
            }
        }
        task_lists(&mut e.children);
    }
}

// ------------------------------------------------------------ mentions and references

const IGNORE_PARENTS: &[&str] = &["pre", "code", "a", "style"];

/// Applies `f` to every text node outside [`IGNORE_PARENTS`]; `f` returns
/// replacement nodes when it changed something.
fn map_text(nodes: &mut Vec<Node>, f: &mut dyn FnMut(&str) -> Option<Vec<Node>>) {
    let mut i = 0;
    while i < nodes.len() {
        match &mut nodes[i] {
            Node::Text(t) => {
                if let Some(rep) = f(t) {
                    let n = rep.len();
                    nodes.splice(i..=i, rep);
                    i += n;
                    continue;
                }
            }
            Node::Element(e) if !IGNORE_PARENTS.contains(&e.name.as_str()) => map_text(&mut e.children, f),
            _ => {}
        }
        i += 1;
    }
}

const MENTION_LOGINS: &[&str] = &["mention", "mentions", "mentioned", "mentioning"];

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// `MentionPattern` (`lib/github/html/mention_filter.rb:27-37`) at an `@`:
/// the login and its end.
fn mention_at(t: &str, at: usize) -> Option<(String, usize)> {
    let b = t.as_bytes();
    if at > 0 && (is_word(b[at - 1]) || b[at - 1] == b'`') {
        return None;
    }
    let s = at + 1;
    if s >= b.len() || !b[s].is_ascii_alphanumeric() {
        return None;
    }
    let mut e = s + 1;
    while e < b.len() && (b[e].is_ascii_alphanumeric() || b[e] == b'-') {
        e += 1;
    }
    // `_suffix` for EMU logins.
    if e + 1 < b.len() && b[e] == b'_' && b[e + 1].is_ascii_alphanumeric() {
        e += 1;
        while e < b.len() && b[e].is_ascii_alphanumeric() {
            e += 1;
        }
    }
    let next = b.get(e).copied();
    let ok = match next {
        None => true,
        Some(b'/') => false,
        Some(b'.') => {
            let mut j = e;
            while j < b.len() && b[j] == b'.' {
                j += 1;
            }
            j == b.len() || b[j] == b'\n' || b[j] == b' ' || b[j] == b'\t' || !is_word(b[j])
        }
        Some(c) => !(c.is_ascii_alphanumeric() || c == b'_' || c == b'`'),
    };
    ok.then(|| (t[s..e].to_owned(), e))
}

fn mention_link(web_base: &str, login: &str) -> Element {
    Element::new("a")
        .with_attr("class", "user-mention notranslate")
        .with_attr("data-hovercard-type", "user")
        .with_attr("data-hovercard-url", format!("/users/{login}/hovercard"))
        .with_attr("data-octo-click", "hovercard-link-click")
        .with_attr("data-octo-dimensions", "link_type:self")
        .with_attr("href", format!("{web_base}/{login}"))
        .with_children(vec![Node::Text(format!("@{login}"))])
}

/// `MentionFilter` plus the async user lookup
/// (`lib/github/goomba/mention_filter.rb`,
/// `lib/github/goomba/async/mention_filter.rb:66-90`): an `@login` of an
/// existing user becomes a profile link.
pub fn mentions(nodes: &mut Vec<Node>, lookups: &dyn MarkdownLookups, web_base: &str) {
    map_text(nodes, &mut |t| {
        if !t.contains('@') {
            return None;
        }
        let mut out: Vec<Node> = Vec::new();
        let mut last = 0;
        let mut i = 0;
        let b = t.as_bytes();
        while i < b.len() {
            if b[i] == b'@' {
                if let Some((login, end)) = mention_at(t, i) {
                    if !MENTION_LOGINS.contains(&login.to_ascii_lowercase().as_str()) {
                        if let Some(display) = lookups.user(&login) {
                            if last < i {
                                out.push(Node::Text(t[last..i].to_owned()));
                            }
                            out.push(Node::Element(mention_link(web_base, &display)));
                            last = end;
                        }
                    }
                    i = end;
                    continue;
                }
            }
            i += 1;
        }
        if last == 0 {
            return None;
        }
        if last < t.len() {
            out.push(Node::Text(t[last..].to_owned()));
        }
        Some(out)
    });
}

fn issue_link(r: &IssueRef, text: String) -> Element {
    let kind = if r.pull_request { "pull" } else { "issues" };
    Element::new("a")
        .with_attr("class", "issue-link js-issue-link")
        .with_attr("data-error-text", "Failed to load title")
        .with_attr("data-id", r.id.to_string())
        .with_attr("data-permission-text", "Title is private")
        .with_attr("data-url", format!("{}/issues/{}", r.repo_url, r.number))
        .with_attr("data-hovercard-type", if r.pull_request { "pull_request" } else { "issue" })
        .with_attr("data-hovercard-url", format!("/{}/{kind}/{}/hovercard", r.name_with_owner, r.number))
        .with_attr("href", r.html_url.clone())
        .with_children(vec![Node::Text(text)])
}

/// `owner(/repo)?` ending just before `i`'s marker: NAME_OR_NWO / NWO.
fn nwo_before(t: &str, end: usize, need_slash: bool) -> Option<usize> {
    let b = t.as_bytes();
    let mut s = end;
    while s > 0 && (is_word(b[s - 1]) || matches!(b[s - 1], b'-' | b'.' | b'/')) {
        s -= 1;
    }
    let cand = &t[s..end];
    let (owner, repo) = match cand.split_once('/') {
        Some((o, r)) => (o, Some(r)),
        None => (cand, None),
    };
    if owner.is_empty() || owner.starts_with('-') || owner.ends_with('-') || owner.contains("--") || owner.contains('.') {
        return None;
    }
    if !owner.bytes().all(|c| is_word(c) || c == b'-') {
        return None;
    }
    match repo {
        Some(r) if r.is_empty() || r.contains('/') => None,
        None if need_slash => None,
        _ => {
            // LEADER: start, whitespace or one of `([{:`.
            let ok = s == 0 || matches!(b[s - 1], b' ' | b'\t' | b'\n' | b'(' | b'[' | b'{' | b':');
            ok.then_some(s)
        }
    }
}

/// `IssueMentionFilter` (`lib/github/html/issue_mention_filter.rb`):
/// `owner/repo#N` everywhere, and with a context repository also `owner#N`
/// and bare `#N` / `GH-N`.
pub fn issue_references(nodes: &mut Vec<Node>, lookups: &dyn MarkdownLookups, context: Option<&str>) {
    map_text(nodes, &mut |t| {
        let b = t.as_bytes();
        if !b.iter().any(|&c| c == b'#' || c == b'-') {
            return None;
        }
        let mut out: Vec<Node> = Vec::new();
        let mut last = 0;
        let mut i = 0;
        while i < b.len() {
            // Marker `#` or `gh-` followed by a number with a word boundary.
            let mlen = if b[i] == b'#' {
                1
            } else if b.len() >= i + 3 && b[i..i + 3].eq_ignore_ascii_case(b"gh-") {
                3
            } else {
                0
            };
            if mlen == 0 {
                i += 1;
                continue;
            }
            let ds = i + mlen;
            let de = ds + b[ds..].iter().take_while(|c| c.is_ascii_digit()).count();
            if de == ds || (de < b.len() && is_word(b[de])) {
                i += 1;
                continue;
            }
            let Ok(number) = t[ds..de].parse::<u64>() else {
                i += 1;
                continue;
            };
            let qualified = nwo_before(t, i, context.is_none()).filter(|&s| s >= last && s < i);
            let hit = match qualified {
                Some(s) => {
                    let nwo = &t[s..i];
                    lookups.issue(nwo, number).map(|r| {
                        let shown = if context.is_none() || nwo.contains('/') { r.name_with_owner.clone() } else { r.owner.clone() };
                        (s, r, format!("{shown}#{number}"))
                    })
                }
                None => {
                    let leader_ok = i == 0 || !is_word(b[i - 1]);
                    match context {
                        Some(ctx) if leader_ok => lookups.issue(ctx, number).map(|r| (i, r, t[i..de].to_owned())),
                        _ => None,
                    }
                }
            };
            match hit {
                Some((s, r, text)) => {
                    if last < s {
                        out.push(Node::Text(t[last..s].to_owned()));
                    }
                    out.push(Node::Element(issue_link(&r, text)));
                    last = de;
                    i = de;
                }
                None => i = de,
            }
        }
        if last == 0 {
            return None;
        }
        if last < t.len() {
            out.push(Node::Text(t[last..].to_owned()));
        }
        Some(out)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_items() {
        assert_eq!(task_item("[ ] a"), Some((3, false)));
        assert_eq!(task_item("  [x] a"), Some((5, true)));
        assert_eq!(task_item("[x]a"), None);
        assert_eq!(task_item("[y] a"), None);
    }

    #[test]
    fn mention_pattern() {
        assert_eq!(mention_at("hi @mona.", 3), Some(("mona".into(), 8)));
        assert_eq!(mention_at("a@b.c", 1), None);
        assert_eq!(mention_at("@mona/x", 0), None);
        assert_eq!(mention_at("@x_emu ok", 0), Some(("x_emu".into(), 6)));
    }

    #[test]
    fn hosts() {
        assert_eq!(host("https://User@Ex.com:8/x"), Some("ex.com".into()));
        assert_eq!(host("//cdn.x/y"), Some("cdn.x".into()));
        assert_eq!(host("/rel"), None);
        assert_eq!(host("mailto:a@b"), None);
        assert_eq!(heading_id("Hello, World! v1.0_x"), "hello-world-v10_x");
    }
}
