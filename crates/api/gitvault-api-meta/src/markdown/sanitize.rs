//! The sanitizer allow-list.
//!
//! Ports `HTML::Pipeline::SanitizationFilter::ALLOWLIST`
//! (`lib/html/pipeline/sanitization_filter.rb:39-116`) with the GitVault
//! changes in `lib/github/html.rb:192-216` (`rel`, `target` and `vspace`
//! dropped from every list; `id` on all elements; `section` with
//! `data-footnotes`; `relative-time`; footnote attributes on `a`),
//! `WITH_VIDEO` (`:213`), the `ghapp` anchor scheme the markdown pipeline
//! adds (`lib/github/goomba.rb:162-171`) and the `h7`/`h8` removal of
//! `lib/github/goomba/sanitizer.rb:11-16`.
//!
//! Semantics follow the Sanitize gem: an element outside the list is
//! replaced by its sanitized children, except the elements whose contents
//! are always removed; comments are dropped; an attribute outside the list
//! is dropped; a URL attribute with a protocol list keeps only listed
//! schemes (or `relative`). The two transformers unwrap `li` outside a list
//! and table parts outside a table.
//!
//! The goomba settings every markdown sanitizer gets (`lib/github/goomba.rb:146,
//! 233-238`) apply too: `id` and `name` values are prefixed with
//! [`NAME_PREFIX`] (no user content can clobber page DOM names), an `a`
//! left with none of `href`, `id`, `name` is unwrapped
//! (`require_any_attributes`), and `sup`/`sub` nest at most 2 deep and
//! `ul`/`ol` at most 10 (`limit_nesting`; deeper ones are unwrapped).

use super::html::{Element, Node};

/// `GitVault::Goomba::NAME_PREFIX` (`goomba.rb:146`).
pub const NAME_PREFIX: &str = "user-content-";

/// `limit_nesting` (`goomba.rb:235-238`).
const NESTING_LIMITS: &[(&str, usize)] = &[("sup", 2), ("sub", 2), ("ul", 10), ("ol", 10)];

/// Elements whose contents go with them (Sanitize `remove_contents` plus
/// the elements Sanitize always empties).
const REMOVE_CONTENTS: &[&str] =
    &["script", "iframe", "math", "noembed", "noframes", "noscript", "plaintext", "style", "svg", "xmp", "template"];

const BASE_ELEMENTS: &[&str] = &[
    "h1", "h2", "h3", "h4", "h5", "h6", "br", "b", "i", "strong", "em", "a", "pre", "code", "img", "tt", "div", "span",
    "ins", "del", "sup", "sub", "p", "ol", "ul", "table", "thead", "tbody", "tfoot", "blockquote", "mark", "dl", "dt",
    "dd", "kbd", "q", "samp", "var", "hr", "ruby", "rt", "rp", "li", "tr", "td", "th", "s", "strike", "summary",
    "details", "picture", "source", "tracking-block", "tracking-block-omnibar", "copilot-directive",
    // lib/github/html.rb:203-204
    "section", "relative-time",
];

const ARIA: &[&str] = &["aria-label", "aria-describedby", "aria-labelledby"];

/// `attributes[:all]` without `rel`, `target`, `vspace`, plus `id`.
const ALL_ATTRS: &[&str] = &[
    "abbr", "accept", "accept-charset", "accesskey", "action", "align", "alt", "axis", "cellpadding", "cellspacing",
    "char", "charoff", "charset", "checked", "clear", "cols", "colspan", "color", "compact", "coords", "datetime", "dir",
    "disabled", "enctype", "for", "frame", "headers", "height", "hreflang", "hspace", "ismap", "label", "lang",
    "maxlength", "media", "method", "multiple", "name", "nohref", "noshade", "nowrap", "open", "prompt", "readonly",
    "rev", "rows", "rowspan", "rules", "scope", "selected", "shape", "size", "span", "start", "summary", "tabindex",
    "title", "type", "usemap", "valign", "value", "width", "itemprop", "id",
];

/// One allow-list.
#[derive(Clone, Debug)]
pub struct Allowlist {
    pub video: bool,
    /// Extra `a href` schemes (`ghapp` for the markdown pipeline).
    pub extra_anchor_schemes: &'static [&'static str],
}

impl Allowlist {
    /// `GitVault::HTML::ALLOWLIST` (the `markdown` mode, SimplePipeline).
    pub fn markdown() -> Self {
        Self { video: false, extra_anchor_schemes: &[] }
    }

    /// `WITH_VIDEO` plus `ghapp` (the `gfm` mode, MarkdownPipeline).
    pub fn gfm() -> Self {
        Self { video: true, extra_anchor_schemes: &["ghapp"] }
    }

    fn element_allowed(&self, name: &str) -> bool {
        BASE_ELEMENTS.contains(&name) || (self.video && name == "video")
    }

    fn attr_allowed(&self, el: &str, attr: &str) -> bool {
        if ALL_ATTRS.contains(&attr) {
            return true;
        }
        match el {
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

    /// `None` when the attribute has no protocol rule.
    fn protocols(&self, el: &str, attr: &str) -> Option<Vec<&'static str>> {
        const WEB: &[&str] = &["http", "https", "relative"];
        match (el, attr) {
            ("a", "href") => {
                let mut v = vec!["http", "https", "mailto", "xmpp", "relative", "gitvault-windows", "gitvault-mac"];
                v.extend_from_slice(self.extra_anchor_schemes);
                Some(v)
            }
            ("blockquote" | "del" | "ins" | "q", "cite") | ("source", "srcset") | ("img", "src" | "longdesc") => Some(WEB.to_vec()),
            // GitVault.ssl? is assumed.
            ("video", "src") => Some(vec!["https", "relative"]),
            _ => None,
        }
    }
}

/// Sanitize's protocol test: the scheme is the text before the first `:`
/// that comes before any `/` or `#`; control characters and whitespace are
/// ignored, as browsers ignore them.
fn protocol_allowed(value: &str, allowed: &[&str]) -> bool {
    let cleaned: String = value.chars().filter(|c| !c.is_ascii_control() && !c.is_whitespace()).collect();
    let lower = cleaned.to_ascii_lowercase();
    let lower = lower.replace("&#58;", ":");
    for (i, c) in lower.char_indices() {
        match c {
            '/' | '#' => break,
            ':' => return allowed.contains(&&lower[..i]),
            _ => {}
        }
    }
    allowed.contains(&"relative")
}

pub fn sanitize(nodes: Vec<Node>, list: &Allowlist) -> Vec<Node> {
    let mut ancestors: Vec<String> = Vec::new();
    clean(nodes, list, &mut ancestors)
}

fn clean(nodes: Vec<Node>, list: &Allowlist, ancestors: &mut Vec<String>) -> Vec<Node> {
    let mut out = Vec::with_capacity(nodes.len());
    for n in nodes {
        match n {
            Node::Text(t) => out.push(Node::Text(t)),
            Node::Comment(_) => {}
            Node::Element(e) => clean_element(e, list, ancestors, &mut out),
        }
    }
    out
}

fn clean_element(e: Element, list: &Allowlist, ancestors: &mut Vec<String>, out: &mut Vec<Node>) {
    let name = e.name.as_str();
    let allowed = list.element_allowed(name);
    if !allowed && REMOVE_CONTENTS.contains(&name) {
        return;
    }
    let has = |a: &[String], names: &[&str]| a.iter().any(|x| names.contains(&x.as_str()));
    let orphan_li = name == "li" && !has(ancestors, &["ul", "ol"]);
    let orphan_table = ["thead", "tbody", "tfoot", "tr", "td", "th"].contains(&name) && !has(ancestors, &["table"]);
    let too_deep = NESTING_LIMITS
        .iter()
        .any(|(tag, max)| *tag == name && ancestors.iter().filter(|a| a.as_str() == name).count() >= *max);
    if !allowed || orphan_li || orphan_table || too_deep {
        out.extend(clean(e.children, list, ancestors));
        return;
    }
    let mut attrs = Vec::new();
    for (k, v) in e.attrs {
        if !list.attr_allowed(name, &k) {
            continue;
        }
        if let Some(p) = list.protocols(name, &k) {
            if !protocol_allowed(&v, &p) {
                continue;
            }
        }
        let v = if (k == "id" || k == "name") && !v.starts_with(NAME_PREFIX) { format!("{NAME_PREFIX}{v}") } else { v };
        attrs.push((k, v));
    }
    // require_any_attributes(:a, "href", "id", "name")
    if name == "a" && !attrs.iter().any(|(k, _)| k == "href" || k == "id" || k == "name") {
        out.extend(clean(e.children, list, ancestors));
        return;
    }
    ancestors.push(e.name.clone());
    let children = clean(e.children, list, ancestors);
    ancestors.pop();
    out.push(Node::Element(Element { name: e.name, attrs, children }));
}

#[cfg(test)]
mod tests {
    use super::super::html::{parse, serialize};
    use super::*;

    fn s(h: &str) -> String {
        serialize(&sanitize(parse(h), &Allowlist::markdown()))
    }

    /// Legacy's allow-list, transcribed: `HTML::Pipeline::SanitizationFilter::ALLOWLIST`
    /// (`lib/html/pipeline/sanitization_filter.rb:43-100`) as written there.
    mod legacy {
        pub const ELEMENTS: &[&str] = &[
            "h1", "h2", "h3", "h4", "h5", "h6", "h7", "h8", "br", "b", "i", "strong", "em", "a", "pre", "code", "img", "tt",
            "div", "span", "ins", "del", "sup", "sub", "p", "ol", "ul", "table", "thead", "tbody", "tfoot", "blockquote",
            "mark", "dl", "dt", "dd", "kbd", "q", "samp", "var", "hr", "ruby", "rt", "rp", "li", "tr", "td", "th", "s",
            "strike", "summary", "details", "picture", "source", "tracking-block", "tracking-block-omnibar",
            "copilot-directive",
        ];
        const ARIA: &[&str] = &["aria-label", "aria-describedby", "aria-labelledby"];
        pub fn per_element() -> Vec<(&'static str, Vec<&'static str>)> {
            let with_aria = |v: &[&'static str]| [v, ARIA].concat();
            vec![
                ("a", with_aria(&["href"])),
                ("blockquote", vec!["cite"]),
                ("del", vec!["cite"]),
                ("div", vec!["itemscope", "itemtype"]),
                ("dl", ARIA.to_vec()),
                ("img", with_aria(&["src", "longdesc"])),
                ("ins", vec!["cite"]),
                ("ol", ARIA.to_vec()),
                ("pre", vec!["data-meta"]),
                ("q", vec!["cite"]),
                ("source", vec!["media", "srcset"]),
                ("summary", ARIA.to_vec()),
                ("table", ARIA.to_vec()),
                ("ul", ARIA.to_vec()),
                ("video", with_aria(&["controls", "muted", "src"])),
            ]
        }
        pub const ALL: &[&str] = &[
            "abbr", "accept", "accept-charset", "accesskey", "action", "align", "alt", "axis", "cellpadding",
            "cellspacing", "char", "charoff", "charset", "checked", "clear", "cols", "colspan", "color", "compact",
            "coords", "datetime", "dir", "disabled", "enctype", "for", "frame", "headers", "height", "hreflang", "hspace",
            "ismap", "label", "lang", "maxlength", "media", "method", "multiple", "name", "nohref", "noshade", "nowrap",
            "open", "prompt", "readonly", "rel", "rev", "rows", "rowspan", "rules", "scope", "selected", "shape", "size",
            "span", "start", "summary", "tabindex", "target", "title", "type", "usemap", "valign", "value", "vspace",
            "width", "itemprop",
        ];
        pub const ANCHOR_SCHEMES: &[&str] =
            &["http", "https", "mailto", "xmpp", "relative", "gitvault-windows", "gitvault-mac"];
        pub const WEB: &[&str] = &["http", "https", "relative"];
    }

    /// The GitVault customizations applied to the transcribed table
    /// (`lib/github/html.rb:192-213`, `goomba/sanitizer.rb:11-16`,
    /// `goomba.rb:162-171`), then every element and attribute name either
    /// side mentions (plus dangerous probes) compared with [`Allowlist`].
    #[test]
    fn allowlist_matches_legacy_goomba() {
        for (list, video, ghapp) in [(Allowlist::markdown(), false, false), (Allowlist::gfm(), true, true)] {
            // Elements: h7/h8 removed (goomba sanitizer), section and
            // relative-time added, video with WITH_VIDEO.
            let mut elements: Vec<&str> =
                legacy::ELEMENTS.iter().copied().filter(|e| *e != "h7" && *e != "h8").collect();
            elements.extend(["section", "relative-time"]);
            if video {
                elements.push("video");
            }
            // Attributes: rel/target/vspace rejected everywhere, id on all,
            // section data-footnotes, footnote attributes on a.
            let strip = |v: &[&'static str]| -> Vec<&'static str> {
                v.iter().copied().filter(|a| !["rel", "target", "vspace"].contains(a)).collect()
            };
            let mut all = strip(legacy::ALL);
            all.push("id");
            let mut per: Vec<(&str, Vec<&str>)> = legacy::per_element().into_iter().map(|(e, v)| (e, strip(&v))).collect();
            per.push(("section", vec!["data-footnotes"]));
            per.iter_mut().find(|(e, _)| *e == "a").unwrap().1.extend(["data-footnote-ref", "data-footnote-backref"]);

            let probes_el = ["script", "style", "iframe", "object", "embed", "form", "input", "svg", "math", "h7", "h8", "video", "base", "meta", "link"];
            let mut names: Vec<&str> = legacy::ELEMENTS.to_vec();
            names.extend(probes_el);
            names.extend(BASE_ELEMENTS);
            names.extend(["section", "relative-time"]);
            for e in names {
                assert_eq!(list.element_allowed(e), elements.contains(&e), "element {e} (video={video})");
            }

            let probes_attr = ["onclick", "onerror", "style", "rel", "target", "vspace", "srcdoc", "formaction", "data-x"];
            let mut attrs: Vec<&str> = legacy::ALL.to_vec();
            attrs.extend(probes_attr);
            attrs.extend(["id", "data-footnotes", "data-footnote-ref", "data-footnote-backref"]);
            for (_, v) in legacy::per_element() {
                attrs.extend(v);
            }
            for e in elements.iter().copied().chain(["video"]) {
                let own = per.iter().find(|(x, _)| *x == e).map(|(_, v)| v.clone()).unwrap_or_default();
                for a in &attrs {
                    let want = all.contains(a) || own.contains(a);
                    assert_eq!(list.attr_allowed(e, a), want, "attribute {e}[{a}]");
                }
            }

            // Protocols.
            let mut anchor = legacy::ANCHOR_SCHEMES.to_vec();
            if ghapp {
                anchor.push("ghapp");
            }
            assert_eq!(list.protocols("a", "href"), Some(anchor));
            for (e, a) in [("blockquote", "cite"), ("del", "cite"), ("ins", "cite"), ("q", "cite"), ("source", "srcset"), ("img", "src"), ("img", "longdesc")] {
                assert_eq!(list.protocols(e, a), Some(legacy::WEB.to_vec()), "{e}[{a}]");
            }
            // GitVault.ssl?
            assert_eq!(list.protocols("video", "src"), Some(vec!["https", "relative"]));
            assert_eq!(list.protocols("div", "title"), None);
        }
    }

    #[test]
    fn names_are_prefixed() {
        assert_eq!(s("<div id=\"x\">a</div>"), "<div id=\"user-content-x\">a</div>");
        assert_eq!(s("<a name=\"top\">t</a>"), "<a name=\"user-content-top\">t</a>");
        assert_eq!(s("<a id=\"user-content-y\">t</a>"), "<a id=\"user-content-y\">t</a>");
    }

    #[test]
    fn anchors_need_href_id_or_name() {
        assert_eq!(s("<a title=\"t\">x</a>"), "x");
        assert_eq!(s("<a href=\"javascript:alert(1)\">x</a>"), "x");
        assert_eq!(s("<a href=\"/ok\">x</a>"), "<a href=\"/ok\">x</a>");
    }

    #[test]
    fn nesting_limits() {
        assert_eq!(s("<sup><sup><sup>x</sup></sup></sup>"), "<sup><sup>x</sup></sup>");
        let lists = format!("{}x{}", "<ul><li>".repeat(12), "</li></ul>".repeat(12));
        let out = s(&lists);
        assert_eq!(out.matches("<ul>").count(), 10);
        assert!(out.contains('x'));
    }

    #[test]
    fn allowlist() {
        assert_eq!(s("<script>alert(1)</script><b onclick=x>b</b>"), "<b>b</b>");
        assert_eq!(s("<a href=\"javascript:alert(1)\" rel=x target=_blank>x</a>"), "x");
        assert_eq!(s("<a href=\"java\tscript:x\">x</a>"), "x");
        assert_eq!(s("<a href=\"/rel\" id=i>x</a><a href=\"mailto:a@b\">m</a>"), "<a href=\"/rel\" id=\"user-content-i\">x</a><a href=\"mailto:a@b\">m</a>");
        assert_eq!(s("<img src=\"data:x\" alt=a>"), "<img alt=\"a\">");
        assert_eq!(s("<custom>keep <i>me</i></custom><style>x</style>"), "keep <i>me</i>");
        assert_eq!(s("<li>a</li><td>b</td>"), "ab");
        assert_eq!(s("<!-- c --><video src=x></video>"), "");
        assert_eq!(serialize(&sanitize(parse("<video src=\"https://v\"></video>"), &Allowlist::gfm())), "<video src=\"https://v\"></video>");
        assert_eq!(s("<div style=\"x\" class=c itemscope>d</div>"), "<div itemscope=\"\">d</div>");
    }
}
