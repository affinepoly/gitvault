//! Small Ruby string helpers the legacy messages depend on.

/// Legacy `PullRequest::CommitMessageWrapper#wrap`
/// (packages/pull_requests/app/models/pull_request/commit_message_wrapper.rb):
/// wraps lines longer than 72 characters at word boundaries, leaving fenced
/// code blocks alone.
pub fn wrap_commit_message(message: &str) -> String {
    const GIT_CONVENTION: usize = 72;
    let mut result: Vec<String> = Vec::new();
    let mut fenced = false;
    for line in ruby_split_lines(message) {
        if line.starts_with("```") {
            fenced = !fenced;
        }
        if fenced || line.chars().count() <= GIT_CONVENTION {
            result.push(line.to_owned());
        } else {
            let mut buf = String::new();
            for word in line.split_whitespace() {
                // Ruby: `if (buf.size + word.size) > GIT_CONVENTION - 1`. An
                // empty `buf` is still pushed, as in legacy.
                if buf.chars().count() + word.chars().count() > GIT_CONVENTION - 1 {
                    result.push(std::mem::take(&mut buf));
                    buf.push_str(word);
                } else {
                    if !buf.is_empty() {
                        buf.push(' ');
                    }
                    buf.push_str(word);
                }
            }
            if !buf.is_empty() {
                result.push(buf);
            }
        }
    }
    result.join("\n")
}

/// Ruby `str.split(/\r?\n/)`: trailing empty fields are dropped.
fn ruby_split_lines(s: &str) -> Vec<&str> {
    let mut parts: Vec<&str> = s
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    while parts.last().is_some_and(|p| p.is_empty()) {
        parts.pop();
    }
    parts
}

/// Ruby `String#lines`: splits after each `\n`, keeping it.
pub fn ruby_lines(s: &str) -> Vec<&str> {
    s.split_inclusive('\n').collect()
}

/// Legacy `exclude_text_from_message` without the `omit_pr_body_commits`
/// flag (pull_request.rb:4982-4998): everything after the first
/// `<!-- Exclude from commit message -->` is dropped.
pub fn exclude_text_from_message(body: &str) -> &str {
    const TAG: &str = "<!-- Exclude from commit message -->";
    match body.find(TAG) {
        // Ruby `split(tag).first` is nil when the body starts with the tag.
        Some(i) => &body[..i],
        None => body,
    }
}

/// Legacy `Commit#message_without_authored_by_or_signed_off_trailers`
/// (packages/commits/app/models/commit.rb:1068-1074), approximated line by
/// line: removes `Co-authored-by:` / `Signed-off-by:` lines that carry an
/// `<email>` and `Copilot-Session:` lines, then strips.
pub fn message_without_trailers(message: &str) -> String {
    let kept: Vec<&str> = message
        .split_inclusive('\n')
        .map(|line| {
            let lower = line.to_ascii_lowercase();
            let is_person = (lower.starts_with("co-authored-by:")
                || lower.starts_with("signed-off-by:"))
                && line.contains('<')
                && line.contains('>');
            if is_person || lower.starts_with("copilot-session:") {
                if line.ends_with('\n') {
                    "\n"
                } else {
                    ""
                }
            } else {
                line
            }
        })
        .collect();
    kept.concat().trim().to_owned()
}

/// ActiveSupport `pluralize` for the fixed English words legacy uses.
pub fn pluralize(count: usize, singular: &str, plural: &str) -> String {
    if count == 1 {
        singular.to_owned()
    } else {
        plural.to_owned()
    }
}

/// ActiveSupport `Array#to_sentence` with explicit connectors.
pub fn to_sentence(items: &[String], words: &str, two: &str, last: &str) -> String {
    match items {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a}{two}{b}"),
        [rest @ .., z] => format!("{}{last}{z}", rest.join(words)),
    }
}

/// ActiveSupport `String#squish`.
pub fn squish(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_long_lines_but_not_fences() {
        let long = "word ".repeat(20);
        let wrapped = wrap_commit_message(&format!("{long}\n```\n{long}\n```\n\n"));
        let lines: Vec<&str> = wrapped.lines().collect();
        assert!(lines[0].len() <= 71);
        assert_eq!(lines[1], "word word word word word word");
        assert_eq!(lines[2], "```");
        assert_eq!(lines[3], long);
        assert_eq!(
            lines.len(),
            5,
            "trailing empty lines are dropped like Ruby split"
        );
    }

    #[test]
    fn exclusion_tag_cuts_the_body() {
        assert_eq!(
            exclude_text_from_message("keep\n<!-- Exclude from commit message -->\ndrop"),
            "keep\n"
        );
    }

    #[test]
    fn trailers_are_removed() {
        let m = "Fix\n\nbody\nSigned-off-by: A <a@x>\nCo-authored-by: B <b@x>\n";
        assert_eq!(message_without_trailers(m), "Fix\n\nbody");
    }

    #[test]
    fn sentences() {
        let v = |xs: &[&str]| xs.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            to_sentence(&v(&["a", "b"]), ", ", " and/or ", ", and/or "),
            "a and/or b"
        );
        assert_eq!(
            to_sentence(&v(&["a", "b", "c"]), ", ", " and/or ", ", and/or "),
            "a, b, and/or c"
        );
    }
}
