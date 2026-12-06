//! `@user` and `@org/team` mention parsing.
//!
//! Sources:
//! - `lib/github/html/mention_filter.rb:27-37` (`MentionPattern`, the user
//!   regex used by notifications) and `:18-23` (`MentionLogins`, ignored).
//! - `lib/html/pipeline/@mention_filter.rb:66` (`IGNORE_PARENTS = pre code a style`).
//! - `lib/github/html/team_mention_filter.rb:32-79` (`MentionPattern`,
//!   `BusinessTeamMentionPattern`, `IGNORE_PARENTS = pre code a`).
//! - `lib/github/mention_diff.rb` (added/removed users and teams between the
//!   previous and current body).
//!
//! Legacy renders markdown to HTML and scans text nodes outside the ignored
//! elements. There is no markdown renderer here, so `text_segments`
//! approximates the text nodes: it drops fenced and indented code blocks,
//! code spans, inline links, autolinks, bare URLs and raw `<a>`, `<pre>`,
//! `<code>`, `<style>` elements. Blockquotes are not excluded (legacy does
//! not exclude them either). Each segment is scanned on its own, so `^`
//! matches at a segment start as it does at a text node start.

use std::collections::BTreeSet;

/// Logins that link to the mentions help page instead of mentioning a user.
pub const MENTION_LOGINS: [&str; 4] = ["mention", "mentions", "mentioned", "mentioning"];

/// Max mentions resolved per post in public places when mention-spam
/// prevention is on (`MENTION_LIMIT`, mention_filter.rb:40). Not enforced by
/// the parser: the resolver decides (see crate gaps).
pub const MENTION_LIMIT: usize = 50;

/// A mentioned team. `org` is empty for enterprise (business) teams, whose
/// `team` slug keeps the `ent:` prefix as legacy captures it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TeamMention {
    pub org: String,
    pub team: String,
}

/// Mentions found in a body, in first-seen order, deduplicated
/// case-insensitively.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mentions {
    pub users: Vec<String>,
    pub teams: Vec<TeamMention>,
}

pub fn parse_mentions(markdown: &str) -> Mentions {
    let mut out = Mentions::default();
    let mut seen_u = BTreeSet::new();
    let mut seen_t = BTreeSet::new();
    for seg in text_segments(markdown) {
        for login in mentioned_logins_in(&seg) {
            if seen_u.insert(login.to_ascii_lowercase()) {
                out.users.push(login);
            }
        }
        for t in mentioned_teams_in(&seg) {
            if seen_t.insert((t.org.to_ascii_lowercase(), t.team.to_ascii_lowercase())) {
                out.teams.push(t);
            }
        }
    }
    out
}

/// `MentionDiff`: what a body edit adds or removes. Comparison is on
/// lowercased names (legacy compares the resolved User/Team records).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MentionDiff {
    pub added_users: Vec<String>,
    pub removed_users: Vec<String>,
    pub added_teams: Vec<TeamMention>,
    pub removed_teams: Vec<TeamMention>,
}

pub fn mention_diff(old: &str, new: &str) -> MentionDiff {
    let o = parse_mentions(old);
    let n = parse_mentions(new);
    let lu = |v: &[String]| v.iter().map(|s| s.to_ascii_lowercase()).collect::<BTreeSet<_>>();
    let lt = |v: &[TeamMention]| {
        v.iter().map(|t| (t.org.to_ascii_lowercase(), t.team.to_ascii_lowercase())).collect::<BTreeSet<_>>()
    };
    let (ou, nu, ot, nt) = (lu(&o.users), lu(&n.users), lt(&o.teams), lt(&n.teams));
    let key = |t: &TeamMention| (t.org.to_ascii_lowercase(), t.team.to_ascii_lowercase());
    MentionDiff {
        added_users: n.users.iter().filter(|u| !ou.contains(&u.to_ascii_lowercase())).cloned().collect(),
        removed_users: o.users.iter().filter(|u| !nu.contains(&u.to_ascii_lowercase())).cloned().collect(),
        added_teams: n.teams.iter().filter(|t| !ot.contains(&key(t))).cloned().collect(),
        removed_teams: o.teams.iter().filter(|t| !nt.contains(&key(t))).cloned().collect(),
    }
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// `GitVault::HTML::MentionFilter::MentionPattern` applied with `gsub` over
/// one text node, skipping `MENTION_LOGINS`:
///
/// ```text
/// (?:^|[^a-zA-Z0-9_`])
/// @((?>[a-z0-9][a-z0-9-]*_[a-zA-Z0-9]+|[a-z0-9][a-z0-9-]*))
/// (?!\/)
/// (?=\.+[ \t\W]|\.+$|[^0-9a-zA-Z_.`]|$)      # flags: /ix
/// ```
pub fn mentioned_logins_in(text: &str) -> Vec<String> {
    let s: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut last_end = 0usize;
    let mut p = 0usize;
    while p < s.len() {
        if s[p] != '@' {
            p += 1;
            continue;
        }
        // Prefix: zero-width ^ at p, or one consumed char at p-1 not yet matched.
        let line_start = p == 0 || s[p - 1] == '\n';
        let prefix_ok = (line_start && p >= last_end)
            || (p > last_end && !(is_word(s[p - 1]) || s[p - 1] == '`'));
        if !prefix_ok {
            p += 1;
            continue;
        }
        let i = p + 1;
        if i >= s.len() || !s[i].is_ascii_alphanumeric() {
            p += 1;
            continue;
        }
        let mut j = i + 1;
        while j < s.len() && (s[j].is_ascii_alphanumeric() || s[j] == '-') {
            j += 1;
        }
        // Atomic alternation: the EMU form wins when it matches, no backtracking.
        let mut end = j;
        if j + 1 < s.len() && s[j] == '_' && s[j + 1].is_ascii_alphanumeric() {
            end = j + 2;
            while end < s.len() && s[end].is_ascii_alphanumeric() {
                end += 1;
            }
        }
        if login_follow_ok(&s, end) {
            let login: String = s[i..end].iter().collect();
            if !MENTION_LOGINS.contains(&login.to_ascii_lowercase().as_str()) {
                out.push(login);
            }
            last_end = end;
            p = end;
        } else {
            p += 1;
        }
    }
    out
}

fn login_follow_ok(s: &[char], end: usize) -> bool {
    let next = s.get(end).copied();
    if next == Some('/') {
        return false;
    }
    let mut k = 0;
    while s.get(end + k) == Some(&'.') {
        k += 1;
    }
    if k >= 2 {
        return true;
    }
    if k == 1 {
        return match s.get(end + 1) {
            None => true,
            Some(c) => !is_word(*c),
        };
    }
    match next {
        None | Some('\n') => true,
        Some(c) => !(is_word(c) || c == '.' || c == '`'),
    }
}

/// `TeamMentionFilter.mentioned_teams_in!`: `MentionPattern` then, when the
/// text contains `@/`, `BusinessTeamMentionPattern`.
///
/// ```text
/// (?<=^|\W)@([a-z0-9][a-z0-9-]*)\/([a-z0-9][a-z0-9\-_]*)\b    # /ix
/// (?<=^|\W)@/(ent:[a-z0-9][a-z0-9\-_]*)\b                    # /ix
/// ```
pub fn mentioned_teams_in(text: &str) -> Vec<TeamMention> {
    let s: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    scan_teams(&s, false, &mut out);
    if text.contains("@/") {
        scan_teams(&s, true, &mut out);
    }
    out
}

fn scan_teams(s: &[char], business: bool, out: &mut Vec<TeamMention>) {
    let mut p = 0;
    let mut last_end = 0;
    while p < s.len() {
        let behind_ok = p == 0 || s[p - 1] == '\n' || !is_word(s[p - 1]);
        if s[p] != '@' || p < last_end || !behind_ok {
            p += 1;
            continue;
        }
        let parsed = if business { business_at(s, p) } else { org_team_at(s, p) };
        match parsed {
            Some((m, end)) => {
                out.push(m);
                last_end = end;
                p = end;
            }
            None => p += 1,
        }
    }
}

/// `[a-z0-9][a-z0-9\-_]*\b` from `q`: the longest run that ends on a word boundary.
fn slug_with_boundary(s: &[char], q: usize) -> Option<usize> {
    if !s.get(q).is_some_and(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let mut r = q + 1;
    while r < s.len() && (s[r].is_ascii_alphanumeric() || s[r] == '-' || s[r] == '_') {
        r += 1;
    }
    let boundary = |pos: usize| {
        let before = pos > 0 && is_word(s[pos - 1]);
        let after = s.get(pos).is_some_and(|c| is_word(*c));
        before != after
    };
    (q + 1..=r).rev().find(|&e| boundary(e))
}

fn org_team_at(s: &[char], p: usize) -> Option<(TeamMention, usize)> {
    let i = p + 1;
    if !s.get(i).is_some_and(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let mut j = i + 1;
    while j < s.len() && (s[j].is_ascii_alphanumeric() || s[j] == '-') {
        j += 1;
    }
    if s.get(j) != Some(&'/') {
        return None;
    }
    let end = slug_with_boundary(s, j + 1)?;
    Some((TeamMention { org: s[i..j].iter().collect(), team: s[j + 1..end].iter().collect() }, end))
}

fn business_at(s: &[char], p: usize) -> Option<(TeamMention, usize)> {
    if s.get(p + 1) != Some(&'/') {
        return None;
    }
    let pre: String = s.get(p + 2..p + 6)?.iter().collect();
    if !pre.eq_ignore_ascii_case("ent:") {
        return None;
    }
    let end = slug_with_boundary(s, p + 6)?;
    Some((TeamMention { org: String::new(), team: s[p + 2..end].iter().collect() }, end))
}

// ---- markdown approximation ------------------------------------------------

/// Text that would end up in HTML text nodes outside `pre`, `code`, `a` and
/// `style`. See the module docs for what is approximated.
pub fn text_segments(markdown: &str) -> Vec<String> {
    let mut blocks: Vec<String> = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    let mut prev_blank = true;
    let mut in_indented = false;
    let flush = |cur: &mut Vec<&str>, blocks: &mut Vec<String>| {
        if !cur.is_empty() {
            blocks.push(cur.join("\n"));
            cur.clear();
        }
    };
    for line in markdown.lines() {
        let trimmed = line.trim_start_matches(' ');
        let indent = line.len() - trimmed.len();
        if let Some((ch, n)) = fence {
            let run = trimmed.chars().take_while(|c| *c == ch).count();
            if indent <= 3 && run >= n && trimmed[run * ch.len_utf8()..].trim().is_empty() {
                fence = None;
            }
            continue;
        }
        if indent <= 3 {
            for ch in ['`', '~'] {
                let run = trimmed.chars().take_while(|c| *c == ch).count();
                if run >= 3 && !(ch == '`' && trimmed[run..].contains('`')) {
                    fence = Some((ch, run));
                }
            }
            if fence.is_some() {
                flush(&mut cur, &mut blocks);
                prev_blank = true;
                in_indented = false;
                continue;
            }
        }
        let blank = line.trim().is_empty();
        let indented_code = !blank && (indent >= 4 || line.starts_with('\t')) && (prev_blank || in_indented);
        if indented_code {
            flush(&mut cur, &mut blocks);
            in_indented = true;
            continue;
        }
        if blank {
            flush(&mut cur, &mut blocks);
        } else {
            in_indented = false;
            cur.push(line);
        }
        prev_blank = blank;
    }
    flush(&mut cur, &mut blocks);
    blocks.iter().flat_map(|b| inline_segments(b)).filter(|s| !s.is_empty()).collect()
}

fn inline_segments(block: &str) -> Vec<String> {
    let s: Vec<char> = block.chars().collect();
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if let Some(skip_to) = excluded_span(&s, i) {
            out.push(std::mem::take(&mut cur));
            i = skip_to;
            continue;
        }
        cur.push(c);
        i += 1;
    }
    out.push(cur);
    out
}

fn starts_with_ci(s: &[char], i: usize, pat: &str) -> bool {
    let n = pat.chars().count();
    i + n <= s.len() && s[i..i + n].iter().collect::<String>().eq_ignore_ascii_case(pat)
}

fn find_from(s: &[char], from: usize, pat: &str) -> Option<usize> {
    (from..s.len()).find(|&k| starts_with_ci(s, k, pat))
}

/// If an excluded inline construct starts at `i`, returns the index after it.
fn excluded_span(s: &[char], i: usize) -> Option<usize> {
    let c = s[i];
    if c == '\\' && s.get(i + 1).is_some_and(|n| *n == '`') {
        return None;
    }
    if c == '`' {
        let n = s[i..].iter().take_while(|c| **c == '`').count();
        let mut k = i + n;
        while k < s.len() {
            if s[k] == '`' {
                let m = s[k..].iter().take_while(|c| **c == '`').count();
                if m == n {
                    return Some(k + m);
                }
                k += m;
            } else {
                k += 1;
            }
        }
        return None;
    }
    if c == '<' {
        for tag in ["a", "pre", "code", "style"] {
            let open = format!("<{tag}");
            let after = s.get(i + open.len()).copied();
            if starts_with_ci(s, i, &open) && matches!(after, Some('>') | Some(' ') | Some('\t') | Some('\n')) {
                let close = format!("</{tag}>");
                return Some(find_from(s, i, &close).map(|k| k + close.len()).unwrap_or(s.len()));
            }
        }
        if starts_with_ci(s, i + 1, "http://") || starts_with_ci(s, i + 1, "https://") || starts_with_ci(s, i + 1, "mailto:") {
            if let Some(k) = (i + 1..s.len()).find(|&k| s[k] == '>' || s[k].is_whitespace()) {
                if s[k] == '>' {
                    return Some(k + 1);
                }
            }
        }
        return None;
    }
    if c == '[' {
        // Inline link [text](url): rendered as <a>, so its text is ignored.
        let mut depth = 0;
        let mut k = i;
        while k < s.len() {
            match s[k] {
                '[' => depth += 1,
                ']' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                '\n' if k + 1 < s.len() && s[k + 1] == '\n' => return None,
                _ => {}
            }
            k += 1;
        }
        if k < s.len() && s.get(k + 1) == Some(&'(') {
            let close = (k + 2..s.len()).find(|&m| s[m] == ')')?;
            return Some(close + 1);
        }
        return None;
    }
    // GFM bare URL autolinks, only at a word start.
    let word_start = i == 0 || !is_word(s[i - 1]);
    if word_start && (starts_with_ci(s, i, "http://") || starts_with_ci(s, i, "https://") || starts_with_ci(s, i, "www.")) {
        let k = (i..s.len()).find(|&k| s[k].is_whitespace() || s[k] == '<').unwrap_or(s.len());
        return Some(k);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn users(t: &str) -> Vec<String> {
        parse_mentions(t).users
    }

    #[test]
    fn user_pattern_basics() {
        assert_eq!(mentioned_logins_in("@alice hi @bob-2, cc @Carol."), ["alice", "bob-2", "Carol"]);
        assert_eq!(mentioned_logins_in("email a@b.com"), Vec::<String>::new());
        assert_eq!(mentioned_logins_in("@alice/x and `@bob` and @-x"), Vec::<String>::new());
        assert_eq!(mentioned_logins_in("@emu_Corp1 x"), ["emu_Corp1"]);
        assert_eq!(mentioned_logins_in("@a.b"), Vec::<String>::new());
        assert_eq!(mentioned_logins_in("@abc..x"), ["abc"]);
        assert_eq!(mentioned_logins_in("@abc.\n@d"), ["abc", "d"]);
        assert_eq!(mentioned_logins_in("@mention @Mentioned @real"), ["real"]);
        assert_eq!(mentioned_logins_in("@a@b"), ["a"]);
        assert_eq!(mentioned_logins_in("@a @b"), ["a", "b"]);
        assert_eq!(mentioned_logins_in("x_@a (@b)"), ["b"]);
    }

    #[test]
    fn emu_alternative_is_atomic() {
        // alt1 matches "foo_bar" then lookahead fails on "`": no fallback to "foo".
        assert_eq!(mentioned_logins_in("@foo_bar`"), Vec::<String>::new());
        // "foo_" has no alnum after "_": alt2 gives "foo", then "_" fails the lookahead.
        assert_eq!(mentioned_logins_in("@foo_ x"), Vec::<String>::new());
    }

    #[test]
    fn team_pattern() {
        let t = mentioned_teams_in("ping @acme/core-team, and @acme/x- and @/ent:Ops_1 ok");
        assert_eq!(
            t,
            vec![
                TeamMention { org: "acme".into(), team: "core-team".into() },
                TeamMention { org: "acme".into(), team: "x".into() },
                TeamMention { org: "".into(), team: "ent:Ops_1".into() },
            ]
        );
        assert!(mentioned_teams_in("a@acme/core").is_empty());
        assert!(mentioned_logins_in("@acme/core").is_empty());
    }

    #[test]
    fn markdown_exclusions() {
        let md = "hi @a\n\n```\n@b\n```\n\n    @c indented\n\nuse `@d` [see @e](http://x) <a href=x>@f</a>\nhttps://x.com/@g\n> quoted @h\n~~~\n@i";
        assert_eq!(users(md), ["a", "h"]);
        // segment start counts as line start, like a text node after a code span
        assert_eq!(users("`x`@j"), ["j"]);
    }

    #[test]
    fn dedupe_and_diff() {
        assert_eq!(users("@Al @al @bo"), ["Al", "bo"]);
        let d = mention_diff("@a @b @o/t", "@b @c @o/t @o/u");
        assert_eq!(d.added_users, ["c"]);
        assert_eq!(d.removed_users, ["a"]);
        assert_eq!(d.added_teams, vec![TeamMention { org: "o".into(), team: "u".into() }]);
        assert!(d.removed_teams.is_empty());
    }
}
