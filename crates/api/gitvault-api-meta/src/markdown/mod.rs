//! Markdown rendering for `POST /markdown` and `/markdown/raw`
//! (`app/api/markdown.rb:177-199`).
//!
//! Two pipelines, as in `lib/github/goomba.rb`:
//!
//! - `markdown` mode (`SimplePipeline`, :1177): CommonMark with the GFM
//!   table, strikethrough, autolink and tagfilter extensions, raw HTML kept
//!   for the sanitizer (`:UNSAFE`); `EmptyAnchorFilter`; the `ALLOWLIST`
//!   sanitizer; heading anchors (`TableOfContentsFilter`); image max width;
//!   `rel="nofollow"` on links to other hosts.
//! - `gfm` mode (`MarkdownPipeline`, :316): the same extensions plus hard
//!   line breaks and `FULL_INFO_STRING`; the `WITH_VIDEO` + `ghapp`
//!   sanitizer; task lists; `@mentions` and issue references resolved
//!   through [`MarkdownLookups`]; image max width; `rel="nofollow"`.
//!
//! No markdown crate is in the offline registry, so the parser is local
//! (`blocks`, `inlines`). Not ported: footnotes, emoji shortcodes, syntax
//! highlighting, camo image proxying, alerts (`> [!NOTE]`), math, and the
//! other node filters of the legacy pipelines.

pub mod blocks;
pub mod entities;
pub mod filters;
pub mod html;
pub mod inlines;
pub mod render;
pub mod sanitize;

use blocks::Options;
use sanitize::Allowlist;

/// An issue or pull request a reference resolves to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueRef {
    /// Database id (`data-id`).
    pub id: u64,
    pub number: u64,
    /// `name_with_display_owner`, such as `octo/app`.
    pub name_with_owner: String,
    /// `owner_display_login`.
    pub owner: String,
    pub pull_request: bool,
    /// `Issue#url`: `.../issues/N` or `.../pull/N`.
    pub html_url: String,
    /// `repository.permalink`, such as `https://gitvault.com/octo/app`.
    pub repo_url: String,
}

/// Lookups the `gfm` pipeline needs. Implementations decide visibility for
/// the current viewer (legacy: `Platform::Loaders` and `issue_reference`).
pub trait MarkdownLookups: Send + Sync {
    /// The display login of an existing user, matched case-insensitively.
    fn user(&self, login: &str) -> Option<String>;
    /// Issue `number` in repository `nwo` (`owner/repo`, or a bare owner
    /// meaning that owner's repository of the same name as the context).
    fn issue(&self, nwo: &str, number: u64) -> Option<IssueRef>;
}

/// Lookups that resolve nothing.
pub struct NoLookups;

impl MarkdownLookups for NoLookups {
    fn user(&self, _: &str) -> Option<String> {
        None
    }
    fn issue(&self, _: &str, _: u64) -> Option<IssueRef> {
        None
    }
}

fn host_of(web_base: &str) -> String {
    let s = web_base.split_once("//").map_or(web_base, |(_, r)| r);
    s.split(['/', ':']).next().unwrap_or("").to_owned()
}

/// `markdown` mode.
pub fn render_markdown(text: &str, web_base: &str) -> String {
    let html = blocks::to_html(text, Options { hardbreaks: false, full_info_string: false, tagfilter: true });
    let nodes = filters::empty_anchors(html::parse(&html));
    let mut nodes = sanitize::sanitize(nodes, &Allowlist::markdown());
    filters::heading_anchors(&mut nodes);
    filters::image_max_width(&mut nodes);
    filters::rel_nofollow(&mut nodes, &host_of(web_base));
    html::serialize(&nodes).trim_end_matches('\n').to_owned()
}

/// `gfm` mode. `context` is the repository (`owner/repo`) the viewer may
/// read, when one was given.
pub fn render_gfm(text: &str, web_base: &str, context: Option<&str>, lookups: &dyn MarkdownLookups) -> String {
    let html = blocks::to_html(text, Options { hardbreaks: true, full_info_string: true, tagfilter: true });
    let mut nodes = sanitize::sanitize(html::parse(&html), &Allowlist::gfm());
    filters::task_lists(&mut nodes);
    filters::mentions(&mut nodes, lookups, web_base);
    filters::issue_references(&mut nodes, lookups, context);
    filters::image_max_width(&mut nodes);
    filters::rel_nofollow(&mut nodes, &host_of(web_base));
    html::serialize(&nodes).trim_end_matches('\n').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WEB: &str = "https://gitvault.example";

    struct Lookups;
    impl MarkdownLookups for Lookups {
        fn user(&self, login: &str) -> Option<String> {
            (login.eq_ignore_ascii_case("mona")).then(|| "mona".to_owned())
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

    #[test]
    fn markdown_mode() {
        assert_eq!(render_markdown("Hello **world**", WEB), "<p>Hello <strong>world</strong></p>");
        assert_eq!(
            render_markdown("# Hi there", WEB),
            "<div class=\"markdown-heading\"><h1 class=\"heading-element\">Hi there</h1><a id=\"user-content-hi-there\" class=\"anchor\" aria-label=\"Permalink: Hi there\" href=\"#hi-there\"><span aria-hidden=\"true\" class=\"octicon octicon-link\"></span></a></div>"
        );
        assert_eq!(
            render_markdown("[x](https://other.example/) [y](https://gitvault.example/z)", WEB),
            "<p><a href=\"https://other.example/\" rel=\"nofollow\">x</a> <a href=\"https://gitvault.example/z\">y</a></p>"
        );
        assert_eq!(render_markdown("<script>alert(1)</script>\n\n<b onclick=\"x\">b</b>", WEB), "&lt;script&gt;alert(1)&lt;/script&gt;\n<p><b>b</b></p>");
        assert_eq!(
            render_markdown("![a](/i.png)", WEB),
            "<p><a target=\"_blank\" rel=\"noopener noreferrer\" href=\"/i.png\"><img src=\"/i.png\" alt=\"a\" style=\"max-width: 100%;\"></a></p>"
        );
        assert_eq!(render_markdown("[x](javascript:alert(1))", WEB), "<p>x</p>");
    }

    /// Deeply nested 400 KB bodies render on a 2 MiB stack (a tokio
    /// worker's) in both modes instead of overflowing it.
    #[test]
    fn deep_nesting_does_not_overflow_the_stack() {
        const N: usize = 400_000 / 5;
        let inputs = [
            "<div>".repeat(N),
            format!("{}x", ">".repeat(400_000)),
            format!("{}x", "> ".repeat(200_000)),
            (0..600).map(|i| format!("{}- x\n", "  ".repeat(i))).collect::<String>(),
            "- ".repeat(200_000),
            "[".repeat(400_000),
            "*".repeat(400_000),
            "<sup>".repeat(N),
            "<a href=\"/x\">".repeat(N / 3),
        ];
        let handle = std::thread::Builder::new()
            .stack_size(2 << 20)
            .spawn(move || {
                for input in &inputs {
                    let _ = render_markdown(input, WEB);
                    let _ = render_gfm(input, WEB, None, &NoLookups);
                }
            })
            .unwrap();
        handle.join().expect("rendering overflowed or panicked");
    }

    /// Found by the gitvault-fuzz `markdown` target's scaling check: a run
    /// of `<` without `>` searched the rest of the text for `>` at every
    /// `<`, and an autolink ending in many `)` recounted the parentheses at
    /// every trimmed one, and each link reference definition copied the
    /// rest of its paragraph; all were quadratic (128 KiB took seconds). Each
    /// input here took tens of seconds before.
    #[test]
    fn long_runs_render_in_linear_time() {
        let inputs = [
            "<".repeat(400_000),
            format!("www.x.com/{}", ")".repeat(400_000)),
            format!("https://x.co/{}", "a;".repeat(200_000)),
            "[x]: /u\n".repeat(50_000),
        ];
        let start = std::time::Instant::now();
        for input in &inputs {
            let _ = render_markdown(input, WEB);
            let _ = render_gfm(input, WEB, None, &NoLookups);
        }
        // Generous for unoptimized builds; quadratic took minutes.
        assert!(start.elapsed() < std::time::Duration::from_secs(20), "{:?}", start.elapsed());
        // Same output as before for the trimming rules.
        assert_eq!(render_markdown("[a]: /x\n[b]: /y\ntext [a] [b]", WEB), "<p>text <a href=\"/x\">a</a> <a href=\"/y\">b</a></p>");
        assert_eq!(render_gfm("<a b", WEB, None, &NoLookups), "<p>&lt;a b</p>");
        assert_eq!(render_gfm("<x:y<z>", WEB, None, &NoLookups), "<p>&lt;x:y</p>");
        assert_eq!(render_gfm("<a@b.co>", WEB, None, &NoLookups), "<p><a href=\"mailto:a@b.co\">a@b.co</a></p>");
        assert_eq!(
            render_gfm("www.x.com/(a))) x www.z.com/d&x; https://x.co/a;;b;", WEB, None, &NoLookups),
            "<p><a href=\"http://www.x.com/(a)\" rel=\"nofollow\">www.x.com/(a)</a>)) x <a href=\"http://www.z.com/d\" rel=\"nofollow\">www.z.com/d</a>&amp;x; <a href=\"https://x.co/a;;b\" rel=\"nofollow\">https://x.co/a;;b</a>;</p>"
        );
    }

    #[test]
    fn gfm_mode() {
        assert_eq!(render_gfm("a\nb", WEB, None, &NoLookups), "<p>a<br>\nb</p>");
        assert_eq!(
            render_gfm("- [x] done\n- [ ] todo", WEB, None, &NoLookups),
            "<ul class=\"contains-task-list\">\n<li class=\"task-list-item\"><input type=\"checkbox\" id=\"\" disabled=\"\" class=\"task-list-item-checkbox\" aria-label=\"Completed task\" checked=\"\"> done</li>\n<li class=\"task-list-item\"><input type=\"checkbox\" id=\"\" disabled=\"\" class=\"task-list-item-checkbox\" aria-label=\"Incomplete task\"> todo</li>\n</ul>"
        );
        assert_eq!(
            render_gfm("hi @Mona and @ghost", WEB, None, &Lookups),
            "<p>hi <a class=\"user-mention notranslate\" data-hovercard-type=\"user\" data-hovercard-url=\"/users/mona/hovercard\" data-octo-click=\"hovercard-link-click\" data-octo-dimensions=\"link_type:self\" href=\"https://gitvault.example/mona\">@mona</a> and @ghost</p>"
        );
        let link = "<a class=\"issue-link js-issue-link\" data-error-text=\"Failed to load title\" data-id=\"99\" data-permission-text=\"Title is private\" data-url=\"https://gitvault.example/octo/app/issues/7\" data-hovercard-type=\"issue\" data-hovercard-url=\"/octo/app/issues/7/hovercard\" href=\"https://gitvault.example/octo/app/issues/7\">";
        assert_eq!(render_gfm("see octo/app#7 and #7", WEB, None, &Lookups), format!("<p>see {link}octo/app#7</a> and #7</p>"));
        assert_eq!(render_gfm("fixes #7", WEB, Some("octo/app"), &Lookups), format!("<p>fixes {link}#7</a></p>"));
        assert_eq!(render_gfm("`@mona #7`", WEB, Some("octo/app"), &Lookups), "<p><code>@mona #7</code></p>");
        assert_eq!(render_gfm("```rb x\n1\n```", WEB, None, &NoLookups), "<pre lang=\"rb\" data-meta=\"x\"><code>1\n</code></pre>");
    }
}
