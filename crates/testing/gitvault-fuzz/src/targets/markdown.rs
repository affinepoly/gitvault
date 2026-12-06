//! Target 1: the markdown renderer and sanitizer (`gitvault-api-meta`).
//!
//! Properties, for both `markdown` and `gfm` mode:
//! - no panic, bounded time and allocation;
//! - every element and attribute of the output is on the sanitizer's
//!   allow-list or is one the post-sanitize filters add (checked against an
//!   independent copy of those lists, both on the re-parsed tree and with a
//!   plain scan of the output text for tag names);
//! - URL attributes carry only the schemes the allow-list permits for them
//!   (so no `javascript:`, `vbscript:` or `data:` in `href`/`src`);
//! - every `id`/`name` has the `user-content-` prefix (the task-list
//!   checkbox's and a text-less heading anchor's empty `id` aside);
//! - `class`, `style`, `rel`, `target` hold only the filters' values.

use gitvault_api_meta::markdown::html::{self, Node};
use gitvault_api_meta::markdown::{render_gfm, render_markdown, IssueRef, MarkdownLookups};

use crate::Rng;

pub const WEB: &str = "https://gitvault.example";

/// Resolves `@mona` and `octo/app#7` (and `#7` in `octo/app`), so that the
/// mention and reference filters run.
pub struct Lookups;

impl MarkdownLookups for Lookups {
    fn user(&self, login: &str) -> Option<String> {
        login.eq_ignore_ascii_case("mona").then(|| "mona".to_owned())
    }
    fn issue(&self, nwo: &str, number: u64) -> Option<IssueRef> {
        (number == 7 && (nwo == "octo/app" || nwo == "octo")).then(|| IssueRef {
            id: 99,
            number,
            name_with_owner: "octo/app".into(),
            owner: "octo".into(),
            pull_request: false,
            html_url: format!("{WEB}/octo/app/issues/7"),
            repo_url: format!("{WEB}/octo/app"),
        })
    }
}

// The sanitizer's lists (`lib/html/pipeline/sanitization_filter.rb` with the
// GitVault changes), copied rather than imported so the oracle does not
// share a bug with the code under test.
const ELEMENTS: &[&str] = &[
    "h1", "h2", "h3", "h4", "h5", "h6", "br", "b", "i", "strong", "em", "a", "pre", "code", "img", "tt", "div", "span",
    "ins", "del", "sup", "sub", "p", "ol", "ul", "table", "thead", "tbody", "tfoot", "blockquote", "mark", "dl", "dt",
    "dd", "kbd", "q", "samp", "var", "hr", "ruby", "rt", "rp", "li", "tr", "td", "th", "s", "strike", "summary",
    "details", "picture", "source", "tracking-block", "tracking-block-omnibar", "copilot-directive", "section",
    "relative-time",
];
const ALL_ATTRS: &[&str] = &[
    "abbr", "accept", "accept-charset", "accesskey", "action", "align", "alt", "axis", "cellpadding", "cellspacing",
    "char", "charoff", "charset", "checked", "clear", "cols", "colspan", "color", "compact", "coords", "datetime", "dir",
    "disabled", "enctype", "for", "frame", "headers", "height", "hreflang", "hspace", "ismap", "label", "lang",
    "maxlength", "media", "method", "multiple", "name", "nohref", "noshade", "nowrap", "open", "prompt", "readonly",
    "rev", "rows", "rowspan", "rules", "scope", "selected", "shape", "size", "span", "start", "summary", "tabindex",
    "title", "type", "usemap", "valign", "value", "width", "itemprop", "id",
];
const ARIA: &[&str] = &["aria-label", "aria-describedby", "aria-labelledby"];
/// Classes the filters set (heading anchors, task lists, mentions, issue
/// references). User markup never keeps a `class`.
const CLASSES: &[&str] = &[
    "markdown-heading", "heading-element", "anchor", "octicon", "octicon-link", "user-mention", "notranslate",
    "issue-link", "js-issue-link", "contains-task-list", "task-list-item", "task-list-item-checkbox",
];
const LINK_DATA: &[&str] = &[
    "data-hovercard-type", "data-hovercard-url", "data-octo-click", "data-octo-dimensions", "data-error-text",
    "data-id", "data-permission-text", "data-url",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Markdown,
    Gfm,
}

fn element_ok(mode: Mode, name: &str) -> bool {
    ELEMENTS.contains(&name) || (mode == Mode::Gfm && (name == "video" || name == "input"))
}

fn sanitizer_attr_ok(el: &str, attr: &str) -> bool {
    ALL_ATTRS.contains(&attr)
        || match el {
            "a" => ["href", "data-footnote-ref", "data-footnote-backref"].contains(&attr) || ARIA.contains(&attr),
            "blockquote" | "del" | "ins" | "q" => attr == "cite",
            "div" => attr == "itemscope" || attr == "itemtype",
            "dl" | "ol" | "ul" | "summary" | "table" => ARIA.contains(&attr),
            "img" => attr == "src" || attr == "longdesc" || ARIA.contains(&attr),
            "pre" => attr == "data-meta",
            "source" => attr == "media" || attr == "srcset",
            "section" => attr == "data-footnotes",
            "video" => ["controls", "muted", "src"].contains(&attr) || ARIA.contains(&attr),
            _ => false,
        }
}

/// Attributes the post-sanitize filters add.
fn filter_attr_ok(el: &str, attr: &str) -> bool {
    match (el, attr) {
        (_, "class") => true,
        ("span", "aria-hidden") => true,
        ("a", "rel" | "target") => true,
        ("a", a) if LINK_DATA.contains(&a) => true,
        ("img", "style") => true,
        ("input", "type" | "id" | "disabled" | "checked" | "aria-label") => true,
        _ => false,
    }
}

/// Allowed schemes for a URL attribute (`relative` for none), or `None`
/// when the attribute is not a URL.
fn url_schemes(mode: Mode, el: &str, attr: &str) -> Option<&'static [&'static str]> {
    const WEB_SCHEMES: &[&str] = &["http", "https", "relative"];
    match (el, attr) {
        ("a", "href") => Some(match mode {
            Mode::Markdown => &["http", "https", "mailto", "xmpp", "relative", "gitvault-windows", "gitvault-mac"],
            Mode::Gfm => &["http", "https", "mailto", "xmpp", "relative", "gitvault-windows", "gitvault-mac", "ghapp"],
        }),
        ("img", "src" | "longdesc") | ("blockquote" | "del" | "ins" | "q", "cite") | ("source", "srcset") => {
            Some(WEB_SCHEMES)
        }
        ("video", "src") => Some(&["https", "relative"]),
        // Filter-made links point at the web host.
        ("a", "data-url" | "data-hovercard-url") => Some(WEB_SCHEMES),
        _ => None,
    }
}

/// The scheme a browser would use: tabs and newlines are removed anywhere,
/// leading C0 controls and spaces are stripped; the scheme is the text
/// before the first `:` if it is a valid scheme and comes before any `/`,
/// `?` or `#`. `None` is a relative URL.
pub fn browser_scheme(value: &str) -> Option<String> {
    let cleaned: String = value
        .trim_start_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    let end = cleaned.find([':', '/', '?', '#'])?;
    if !cleaned[end..].starts_with(':') {
        return None;
    }
    let scheme = &cleaned[..end];
    let valid = scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    // Not a valid scheme: the browser treats the value as a relative path.
    valid.then(|| scheme.to_ascii_lowercase())
}

fn check_tree(mode: Mode, nodes: &[Node], out: &str) {
    let mut stack: Vec<&Node> = nodes.iter().collect();
    while let Some(n) = stack.pop() {
        let Node::Element(e) = n else {
            assert!(!matches!(n, Node::Comment(_)), "comment in output: {out:?}");
            continue;
        };
        let el = e.name.as_str();
        assert!(element_ok(mode, el), "element <{el}> not allowed in output: {out:?}");
        for (k, v) in &e.attrs {
            let k = k.as_str();
            assert!(
                sanitizer_attr_ok(el, k) || filter_attr_ok(el, k),
                "attribute {el}[{k}] not allowed in output: {out:?}"
            );
            if let Some(schemes) = url_schemes(mode, el, k) {
                let scheme = browser_scheme(v);
                let ok = match &scheme {
                    None => schemes.contains(&"relative"),
                    Some(s) => schemes.contains(&s.as_str()),
                };
                assert!(ok, "{el}[{k}] has scheme {scheme:?}: {v:?} in output: {out:?}");
            }
            match k {
                // The task-list checkbox, and a text-less heading's anchor (legacy
                // `prefix_anchor` keeps an empty anchor empty): an empty id names
                // nothing.
                "id" if v.is_empty() && (el == "input" || el == "a") => {}
                "id" | "name" => assert!(v.starts_with("user-content-"), "{el}[{k}]={v:?} lacks the prefix: {out:?}"),
                "class" => assert!(
                    v.split(' ').all(|c| CLASSES.contains(&c)),
                    "{el}[class]={v:?} is not a filter class: {out:?}"
                ),
                "style" => assert_eq!(v, "max-width: 100%;", "img style from user content: {out:?}"),
                "rel" => assert!(
                    v.split(' ').all(|t| ["nofollow", "noopener", "noreferrer"].contains(&t)),
                    "a[rel]={v:?}: {out:?}"
                ),
                "target" => assert_eq!(v, "_blank", "a[target]: {out:?}"),
                "type" if el == "input" => assert_eq!(v, "checkbox", "input type: {out:?}"),
                _ => {}
            }
        }
        stack.extend(e.children.iter());
    }
}

/// An independent scan of the serialized text, as an HTML tokenizer sees
/// it: outside quoted attribute values, every `<` that opens a tag must
/// open an allowed element, and no comment or doctype survives.
fn check_text(mode: Mode, out: &str) {
    let b = out.as_bytes();
    let mut i = 0;
    let mut in_tag = false;
    let mut quote: Option<u8> = None;
    while i < b.len() {
        let c = b[i];
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
        } else if in_tag {
            match c {
                b'"' | b'\'' => quote = Some(c),
                b'>' => in_tag = false,
                _ => {}
            }
        } else if c == b'<' {
            let rest = &b[i + 1..];
            let rest = rest.strip_prefix(b"/").unwrap_or(rest);
            match rest.first() {
                Some(c) if c.is_ascii_alphabetic() => {
                    let end = rest.iter().position(|c| !(c.is_ascii_alphanumeric() || *c == b'-')).unwrap_or(rest.len());
                    let name = String::from_utf8_lossy(&rest[..end]).to_ascii_lowercase();
                    assert!(element_ok(mode, &name), "raw <{name}> in output text: {out:?}");
                    in_tag = true;
                }
                Some(b'!' | b'?') => panic!("markup declaration in output text: {out:?}"),
                _ => {}
            }
        }
        i += 1;
    }
}

fn check_output(mode: Mode, out: &str) {
    check_text(mode, out);
    check_tree(mode, &html::parse(out), out);
}

pub fn check(input: &[u8]) {
    let text = String::from_utf8_lossy(input);
    check_output(Mode::Markdown, &render_markdown(&text, WEB));
    check_output(Mode::Gfm, &render_gfm(&text, WEB, Some("octo/app"), &Lookups));
}

const VOCAB: &[&str] = &[
    // Raw HTML, allowed and not.
    "<div>", "</div>", "<p>", "</p>", "<span>", "<b>", "</b>", "<sup>", "</sup>", "<sub>", "<ul>", "<ol>", "<li>",
    "</li>", "</ul>", "<table>", "<tr>", "<td>", "<th>", "</table>", "<details>", "<summary>", "<picture>",
    "<source srcset=\"", "<video src=\"", "<img src=\"", "<img src=x onerror=alert(1)>", "<a href=\"", "<a name=\"",
    "<a id=\"", "</a>", "<script>", "</script>", "<style>", "</style>", "<svg>", "<math>", "<iframe>", "<noscript>",
    "<template>", "<plaintext>", "<xmp>", "<textarea>", "</textarea>", "<title>", "<form action=\"", "<input ",
    "<base href=\"", "<meta ", "<object data=\"", "<embed src=\"", "<!--", "-->", "<!DOCTYPE html>", "<?xml?>",
    "<![CDATA[", "]]>", "<", ">", "</", "/>", "<h7>", "<tracking-block>", "<relative-time>",
    // Attributes.
    " id=\"", " name=\"", " class=\"", " style=\"", " onclick=\"", " onerror=", " href=", " src=", " rel=\"",
    " target=\"", " srcset=\"", " cite=\"", " data-url=\"", " formaction=\"", " xlink:href=\"", "\"", "'", "=",
    "user-content-", "x", " ",
    // URLs and schemes.
    "javascript:", "JaVaScRiPt:", "java\tscript:", "java\nscript:", "\u{1}javascript:", " javascript:",
    "&#106;avascript:", "&#x6A;avascript:", "javascript&#58;", "javascript&colon;", "vbscript:", "data:",
    "data:text/html,<script>alert(1)</script>", "ghapp://x", "mailto:a@b", "https://gitvault.example/x",
    "https://other.example/", "http://x.y/", "//evil.example/", "/rel", "#frag", "?q", "www.example.com",
    "https://x.example/a(b)c", "alert(1)",
    // Markdown.
    "[", "]", "(", ")", "![", "](", "]: ", "[x]: ", "\n[x]: javascript:alert(1)\n", "[x][x]", "**", "*", "__", "_", "~~",
    "`", "``", "```", "~~~", "\n", "\n\n", "> ", ">", "- ", "* ", "+ ", "1. ", "2) ", "# ", "## ", "###### ", "|", "| --- |",
    "---", "===", "    ", "\t", "\\", "- [ ] ", "- [x] ", "@mona", "@ghost", "#7", "octo/app#7", "octo#7", "GH-7",
    "&amp;", "&lt;", "&gt;", "&quot;", "&#", "&#x", ";", "&nbsp;", "&#0;", "&#x110000;", "<http://a.b>",
    "<javascript:alert(1)>", "<mailto:a@b>", "<a@b.c>",
    // Odd characters.
    "\0", "\r", "\u{FEFF}", "\u{200B}", "\u{2028}", "é", "😀", "\u{10FFFF}",
];

pub fn generate(rng: &mut Rng) -> Vec<u8> {
    let mut s = rng.soup(VOCAB, 96, 4000).into_bytes();
    if rng.one_in(8) {
        rng.mutate(&mut s, 1 << 20);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_schemes() {
        assert_eq!(browser_scheme("java\tscript:x").as_deref(), Some("javascript"));
        assert_eq!(browser_scheme(" \u{1}JAVASCRIPT:x").as_deref(), Some("javascript"));
        assert_eq!(browser_scheme("/a:b"), None);
        assert_eq!(browser_scheme("a b:c"), None);
        assert_eq!(browser_scheme("#x:y"), None);
    }
}
