//! Target 1: markdown renderer and sanitizer.

use std::time::Duration;

use gitvault_fuzz::alloc::CountingAlloc;
use gitvault_fuzz::targets::markdown;
use gitvault_fuzz::{assert_linearish, run, Target};

#[global_allocator]
static A: CountingAlloc = CountingAlloc;

#[test]
fn fuzz_markdown() {
    let t = Target::new("markdown", 400).max_case(Duration::from_secs(10)).max_alloc(|n| 256 * n + (16 << 20));
    run(t, markdown::generate, markdown::check);
    // Deep and wide nesting: time grows about linearly with the input.
    for unit in [
        "<div>", "</div>", "> ", "- ", "  - x\n", "1. ", "[", "]", "](", "![", "*", "**a", "_a", "*a_", "`", "``a", "<", "&#",
        "|", "| a |\n", "<sup>", "<ul><li>", "<a href=\"/x\">", "[a](b", "<b><i>", "\\", "~~", "@mona ", "#7 ", "<!--",
        "<a ", "x\n", "\n", "    x\n", "```\n", "> - ", "[x]: /u\n",
    ] {
        assert_linearish("markdown", unit, |s| {
            markdown::check(s.as_bytes());
        });
    }
    // Runs at the end of an autolink, trimmed back one byte at a time.
    for (prefix, unit) in [("www.x.com/", ")"), ("https://x.co/", ")"), ("www.x.com/", "a;"), ("www.x.com/", "&a;"), ("www.x.com/", ".")] {
        assert_linearish(&format!("markdown after {prefix:?}"), unit, |s| {
            markdown::check(format!("{prefix}{s}").as_bytes());
        });
    }
}
