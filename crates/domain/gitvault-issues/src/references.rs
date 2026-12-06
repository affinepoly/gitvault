//! Issue references in Markdown text and commit messages, and closing
//! keywords (legacy `GitVault::HTML::IssueMentionFilter`,
//! lib/github/html/issue_mention_filter.rb).
//!
//! Recognised forms, as the filter's patterns:
//!
//! - `#12`, `gh-12` (`KEYWORD_ISSUE_REFERENCE`): this repository;
//! - `owner/repo#12`, `owner/repo/issues/12`, `owner/repo/pull/12`, and
//!   `owner#12` (`REPO_ISSUE_REFERENCE`; `owner#12` names the owner's
//!   repository of the same name as this one, legacy `find_repository`);
//! - full URLs `https://<host>/owner/repo/issues/12` (or `/pull/12`).
//!
//! A reference is a closing one when the text before it ends with
//! `close[sd]?`, `fix(e[sd])?` or `resolve[sd]?`, optionally followed by a
//! colon (`CLOSE_TEXT`, case-insensitive, on a word boundary).
//!
//! Text inside fenced code blocks, inline code spans and links is skipped,
//! as the filter skips text under `pre`, `code` and `a` elements.
//! `discussions/` references are not issue references.

/// A reference to an issue or pull request found in text.
///
/// # Note
/// Build them with [`IssueReference::parse_all`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueReference {
    /// The repository owner's login, when the reference names one.
    pub owner: Option<String>,
    /// The repository name, when the reference names one. `owner` without
    /// `repo` is the `owner#12` form.
    pub repo: Option<String>,
    /// The issue or pull request number.
    pub number: u64,
    /// Preceded by a closing keyword.
    pub close: bool,
}

impl IssueReference {
    /// Whether the reference names no repository (`#12` / `gh-12`).
    ///
    /// # Returns
    /// `true` for a reference to the repository the text belongs to.
    pub fn is_local(&self) -> bool {
        self.owner.is_none() && self.repo.is_none()
    }

    fn is_word(c: char) -> bool {
        c.is_alphanumeric() || c == '_'
    }

    /// Whether text ends with a closing keyword (legacy `CLOSE_TEXT`).
    ///
    /// # Parameters:
    /// - `before`: the text before a reference.
    ///
    /// # Note
    /// Matches `\b(close[sd]?|fix(e[sd])?|resolve[sd]?)\s*:?\s*\z`,
    /// case-insensitively.
    ///
    /// # Returns
    /// `true` when the reference after `before` is a closing one.
    pub fn ends_with_close_keyword(before: &str) -> bool {
        let t = before.trim_end();
        let t = t.strip_suffix(':').map_or(t, str::trim_end);
        let lower = t.to_lowercase();
        const WORDS: [&str; 9] = ["closes", "closed", "close", "fixes", "fixed", "fix", "resolves", "resolved", "resolve"];
        WORDS.iter().any(|w| {
            lower.ends_with(w) && {
                let head = &lower[..lower.len() - w.len()];
                !head.chars().next_back().is_some_and(Self::is_word)
            }
        })
    }

    /// `NAME_OR_NWO`: `\w+(?:-\w+)*(?:/[.\w-]+)?`. Returns `(owner_or_name,
    /// repo)`.
    fn parse_name_or_nwo(s: &str) -> Option<(String, Option<String>)> {
        let (first, rest) = match s.split_once('/') {
            Some((a, b)) => (a, Some(b)),
            None => (s, None),
        };
        let name_ok = !first.is_empty()
            && first.split('-').all(|part| !part.is_empty() && part.chars().all(Self::is_word));
        if !name_ok {
            return None;
        }
        match rest {
            None => Some((first.to_owned(), None)),
            Some(r) if !r.is_empty() && r.chars().all(|c| Self::is_word(c) || c == '.' || c == '-') => {
                Some((first.to_owned(), Some(r.to_owned())))
            }
            Some(_) => None,
        }
    }

    /// Removes fenced code blocks and inline code spans (replaced by spaces so
    /// offsets and word boundaries stay meaningful) and Markdown link targets.
    fn visible_text(text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut fenced = false;
        for line in text.split_inclusive('\n') {
            let trimmed = line.trim_start();
            if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
                fenced = !fenced;
                out.push_str(&" ".repeat(line.len().saturating_sub(1)));
                if line.ends_with('\n') {
                    out.push('\n');
                }
                continue;
            }
            if fenced {
                out.extend(line.chars().map(|c| if c == '\n' { '\n' } else { ' ' }));
                continue;
            }
            // Inline code spans.
            let mut in_code = false;
            for c in line.chars() {
                if c == '`' {
                    in_code = !in_code;
                    out.push(' ');
                } else if in_code && c != '\n' {
                    out.push(' ');
                } else {
                    out.push(c);
                }
            }
        }
        out
    }

    /// Every issue reference in a text (see the module docs).
    ///
    /// # Parameters:
    /// - `text`: Markdown, or a commit message.
    ///
    /// # Returns
    /// The references in order of appearance, duplicates kept.
    pub fn parse_all(text: &str) -> Vec<IssueReference> {
        let text = Self::visible_text(text);
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let mut out = Vec::new();
        let mut i = 0;
        while i < chars.len() {
            let (pos, c) = chars[i];
            // The marker and where the number starts.
            let marker = if c == '#' {
                Some((1, false))
            } else if text[pos..].len() >= 3 && text[pos..pos + 3].eq_ignore_ascii_case("gh-") {
                Some((3, false))
            } else if text[pos..].starts_with("/issues/") {
                Some((8, true))
            } else if text[pos..].starts_with("/pull/") {
                Some((6, true))
            } else {
                None
            };
            let Some((mlen, path_marker)) = marker else {
                i += 1;
                continue;
            };
            let num_start = pos + mlen;
            let digits: String = text[num_start..].chars().take_while(|d| d.is_ascii_digit()).collect();
            let num_end = num_start + digits.len();
            // `(\d+)\b`: a word character may not follow.
            if digits.is_empty() || text[num_end..].chars().next().is_some_and(Self::is_word) {
                i += 1;
                continue;
            }
            let Ok(number) = digits.parse::<u64>() else {
                i += 1;
                continue;
            };
            // The token before the marker: `[\w./-]*` (plus `:` for URLs).
            let token_start = text[..pos]
                .char_indices()
                .rev()
                .take_while(|(_, ch)| Self::is_word(*ch) || matches!(ch, '.' | '/' | '-' | ':'))
                .last()
                .map_or(pos, |(p, _)| p);
            let token = &text[token_start..pos];
            let reference = if let Some(after_scheme) = token.find("://").map(|s| &token[s + 3..]) {
                // A full URL: host/owner/repo.
                let segs: Vec<&str> = after_scheme.split('/').collect();
                match (path_marker, segs.as_slice()) {
                    (true, [_host, owner, repo]) => Self::parse_name_or_nwo(&format!("{owner}/{repo}"))
                        .map(|(o, r)| (o, r, &text[..token_start])),
                    _ => None,
                }
            } else if token.is_empty() {
                None
            } else {
                // `LEADER`: start, whitespace or one of `([{:` before the name.
                let leader_ok = text[..token_start].chars().next_back().is_none_or(|ch| ch.is_whitespace() || "([{:".contains(ch));
                let token = token.trim_start_matches(':');
                if leader_ok {
                    Self::parse_name_or_nwo(token).map(|(o, r)| (o, r, &text[..token_start]))
                } else {
                    None
                }
            };
            match reference {
                Some((owner, repo, before)) => {
                    if path_marker && repo.is_none() {
                        i += 1;
                        continue;
                    }
                    out.push(IssueReference { owner: Some(owner), repo, number, close: Self::ends_with_close_keyword(before) });
                }
                None if !path_marker => {
                    // Bare `#N` / `gh-N`: `KEYWORD_LEADER` is start or a
                    // non-word character.
                    let prev = text[..pos].chars().next_back();
                    if prev.is_none_or(|ch| !Self::is_word(ch)) && token.is_empty() {
                        out.push(IssueReference {
                            owner: None,
                            repo: None,
                            number,
                            close: Self::ends_with_close_keyword(&text[..pos]),
                        });
                    }
                }
                None => {}
            }
            // Continue after the number.
            while i < chars.len() && chars[i].0 < num_end {
                i += 1;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(owner: Option<&str>, repo: Option<&str>, number: u64, close: bool) -> IssueReference {
        IssueReference { owner: owner.map(Into::into), repo: repo.map(Into::into), number, close }
    }

    #[test]
    fn bare_references_and_closing_keywords() {
        assert_eq!(IssueReference::parse_all("Closes #2"), vec![r(None, None, 2, true)]);
        assert_eq!(IssueReference::parse_all("fixes: #3, see #4"), vec![r(None, None, 3, true), r(None, None, 4, false)]);
        assert_eq!(IssueReference::parse_all("Resolved gh-5."), vec![r(None, None, 5, true)]);
        assert_eq!(IssueReference::parse_all("FIXED #6\nclose #7"), vec![r(None, None, 6, true), r(None, None, 7, true)]);
        assert_eq!(IssueReference::parse_all("prefix#8 #9abc"), vec![r(Some("prefix"), None, 8, false)]);
        assert_eq!(IssueReference::parse_all("enclose #1"), vec![r(None, None, 1, false)]);
        assert_eq!(IssueReference::parse_all("(#10)"), vec![r(None, None, 10, false)]);
    }

    #[test]
    fn qualified_references() {
        assert_eq!(IssueReference::parse_all("closes octo/hello#2"), vec![r(Some("octo"), Some("hello"), 2, true)]);
        assert_eq!(IssueReference::parse_all("see octo/hello/issues/3"), vec![r(Some("octo"), Some("hello"), 3, false)]);
        assert_eq!(
            IssueReference::parse_all("Fixes https://gitvault.test/octo/my.repo/pull/4"),
            vec![r(Some("octo"), Some("my.repo"), 4, true)]
        );
        assert_eq!(IssueReference::parse_all("x/discussions/5"), vec![]);
    }

    #[test]
    fn code_is_skipped() {
        assert_eq!(IssueReference::parse_all("`closes #1` and\n```\nfixes #2\n```\nfixes #3"), vec![r(None, None, 3, true)]);
    }
}
