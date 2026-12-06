//! Merge methods, which of them are allowed, and the default commit title and
//! message for each.
//!
//! Sources:
//! - packages/branch_protections/app/models/pull_request/protected_branches_dependency.rb:77-95
//!   (`async_merge_method_statuses`)
//! - packages/branch_protections/app/models/branch_rule_evaluator.rb:232-259
//!   (`ALL_MERGE_METHODS_ALLOWED`, `supported_merge_methods`)
//! - packages/pull_requests/app/models/pull_request.rb:4780-5040 (titles and messages)
//! - lib/configurable/{merge_commit_title,merge_commit_message,squash_merge_commit_title,squash_merge_commit_message}.rb

use crate::text;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MergeMethod {
    Merge,
    Squash,
    Rebase,
}

impl MergeMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Merge => "merge",
            Self::Squash => "squash",
            Self::Rebase => "rebase",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "merge" => Some(Self::Merge),
            "squash" => Some(Self::Squash),
            "rebase" => Some(Self::Rebase),
            _ => None,
        }
    }

    pub const ALL: [MergeMethod; 3] = [Self::Merge, Self::Squash, Self::Rebase];
}

/// Legacy `:allowed`, `:allowed_with_bypass`, `:blocked`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeMethodStatus {
    Allowed,
    AllowedWithBypass,
    Blocked,
}

/// Legacy `Configurable::MergeCommitTitle` (default `MERGE_MESSAGE`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MergeCommitTitle {
    PrTitle,
    #[default]
    MergeMessage,
}

/// Legacy `Configurable::MergeCommitMessage` (default `PR_TITLE`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MergeCommitMessage {
    #[default]
    PrTitle,
    PrBody,
    Blank,
}

/// Legacy `Configurable::SquashMergeCommitTitle` (default `COMMIT_OR_PR_TITLE`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SquashCommitTitle {
    PrTitle,
    #[default]
    CommitOrPrTitle,
}

/// Legacy `Configurable::SquashMergeCommitMessage` (default `COMMIT_MESSAGES`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SquashCommitMessage {
    PrBody,
    #[default]
    CommitMessages,
    Blank,
}

/// Repository merge settings (legacy `merge_commits_allowed?`,
/// `squash_commits_allowed?`, `rebase_commits_allowed?` and the configurables).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoMergeSettings {
    pub allow_merge_commit: bool,
    pub allow_squash: bool,
    pub allow_rebase: bool,
    pub merge_commit_title: MergeCommitTitle,
    pub merge_commit_message: MergeCommitMessage,
    pub squash_title: SquashCommitTitle,
    pub squash_message: SquashCommitMessage,
    /// Legacy `merge_commit_strip_null_bytes` flag (default off).
    pub strip_null_bytes: bool,
    /// Legacy `pull_request_merge_commit_message_chomp` flag (default off).
    pub chomp_commit_message: bool,
}

impl Default for RepoMergeSettings {
    fn default() -> Self {
        Self {
            allow_merge_commit: true,
            allow_squash: true,
            allow_rebase: true,
            merge_commit_title: MergeCommitTitle::default(),
            merge_commit_message: MergeCommitMessage::default(),
            squash_title: SquashCommitTitle::default(),
            squash_message: SquashCommitMessage::default(),
            strip_null_bytes: false,
            chomp_commit_message: false,
        }
    }
}

/// Branch-rule inputs to `supported_merge_methods` for one actor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BranchMergeRules {
    /// `Some(enforced_for_actor)` when required linear history is on. Legacy
    /// treats a missing actor as enforced.
    pub required_linear_history: Option<bool>,
    /// One entry per `pull_request` rule config that the actor cannot skip.
    pub pull_request_rules: Vec<PullRequestMethodRule>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullRequestMethodRule {
    pub allowed_merge_methods: Vec<MergeMethod>,
    /// Legacy `config.can_bypass?(actor, targetable)`.
    pub actor_can_bypass: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MethodStatuses {
    pub merge: MergeMethodStatus,
    pub squash: MergeMethodStatus,
    pub rebase: MergeMethodStatus,
}

impl MethodStatuses {
    pub fn get(&self, m: MergeMethod) -> MergeMethodStatus {
        match m {
            MergeMethod::Merge => self.merge,
            MergeMethod::Squash => self.squash,
            MergeMethod::Rebase => self.rebase,
        }
    }

    fn set(&mut self, m: MergeMethod, s: MergeMethodStatus) {
        match m {
            MergeMethod::Merge => self.merge = s,
            MergeMethod::Squash => self.squash = s,
            MergeMethod::Rebase => self.rebase = s,
        }
    }

    /// Legacy `merge_commit_allowed?(actor:)` etc.: anything but `:blocked`.
    pub fn allows(&self, m: MergeMethod) -> bool {
        self.get(m) != MergeMethodStatus::Blocked
    }
}

/// Legacy `PullRequest#async_merge_method_statuses`: branch rules first
/// (`supported_merge_methods`), then repository settings block what they disallow.
/// `rules` is `None` when the base branch has no rule evaluator.
pub fn merge_method_statuses(
    settings: &RepoMergeSettings,
    rules: Option<&BranchMergeRules>,
) -> MethodStatuses {
    use MergeMethodStatus::*;
    let mut s = MethodStatuses {
        merge: Allowed,
        squash: Allowed,
        rebase: Allowed,
    };
    if let Some(rules) = rules {
        if let Some(enforced) = rules.required_linear_history {
            s.merge = if enforced { Blocked } else { AllowedWithBypass };
        }
        for rule in &rules.pull_request_rules {
            for m in MergeMethod::ALL {
                if rule.allowed_merge_methods.contains(&m) || s.get(m) == Blocked {
                    continue;
                }
                s.set(
                    m,
                    if rule.actor_can_bypass {
                        AllowedWithBypass
                    } else {
                        Blocked
                    },
                );
            }
        }
    }
    if !settings.allow_merge_commit {
        s.merge = Blocked;
    }
    if !settings.allow_squash {
        s.squash = Blocked;
    }
    if !settings.allow_rebase {
        s.rebase = Blocked;
    }
    s
}

/// One commit of the pull request (legacy `changed_commits` entries).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitInfo {
    pub message: String,
    pub is_merge: bool,
    /// Legacy `commit.author_actors`: `(display name, display email)`.
    pub authors: Vec<(String, String)>,
    /// Legacy `commit.sign_off_actor`, already formatted (`"Name <email>"`).
    pub sign_off: Option<String>,
    /// Legacy `commit.agent_session_ids`.
    pub agent_session_ids: Vec<String>,
}

impl CommitInfo {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            is_merge: false,
            authors: vec![],
            sign_off: None,
            agent_session_ids: vec![],
        }
    }
}

/// What the default title and message are computed from.
#[derive(Clone, Debug)]
pub struct MessageContext<'a> {
    pub settings: &'a RepoMergeSettings,
    pub number: u64,
    pub title: &'a str,
    pub body: Option<&'a str>,
    /// `owner_display_login(safe_head_user)`.
    pub head_owner_login: &'a str,
    /// `display_head_ref_name`.
    pub head_ref: &'a str,
    pub commits: &'a [CommitInfo],
    /// Emails of the squash author (the pull request author), lower-cased;
    /// their own co-author trailers are skipped.
    pub author_emails: &'a [String],
    /// Legacy `corrupt?`: the squash message is empty.
    pub corrupt: bool,
}

impl MessageContext<'_> {
    fn strip(&self, s: String) -> String {
        if self.settings.strip_null_bytes {
            s.replace('\0', "")
        } else {
            s
        }
    }

    /// Legacy `pr_title_with_number` (pull_request.rb:4785-4787).
    pub fn pr_title_with_number(&self) -> String {
        format!("{} (#{})", self.title, self.number)
    }

    /// Legacy `pr_title_with_ref_name` (pull_request.rb:4790-4792).
    pub fn pr_title_with_ref_name(&self) -> String {
        format!(
            "Merge pull request #{} from {}/{}",
            self.number, self.head_owner_login, self.head_ref
        )
    }

    /// Legacy `default_merge_commit_title` (pull_request.rb:4860-4873).
    pub fn default_merge_commit_title(&self) -> String {
        let t = match self.settings.merge_commit_title {
            MergeCommitTitle::PrTitle => self.pr_title_with_number(),
            MergeCommitTitle::MergeMessage => self.pr_title_with_ref_name(),
        };
        self.strip(t)
    }

    /// Legacy `default_merge_commit_message` (pull_request.rb:4876-4891).
    pub fn default_merge_commit_message(&self) -> String {
        let m = match self.settings.merge_commit_message {
            MergeCommitMessage::PrTitle => self.title.to_owned(),
            MergeCommitMessage::PrBody => self
                .body
                .map(|b| text::wrap_commit_message(text::exclude_text_from_message(b)))
                .unwrap_or_default(),
            MergeCommitMessage::Blank => String::new(),
        };
        self.strip(m)
    }

    /// Legacy `merging_one_commit?` (pull_request.rb:4894-4910).
    fn one_real_commit(&self) -> Option<&CommitInfo> {
        let mut real = self.commits.iter().filter(|c| !c.is_merge);
        match (real.next(), real.next()) {
            (Some(c), None) => Some(c),
            _ => None,
        }
    }

    /// Legacy `default_squash_commit_title` (pull_request.rb:5018-5032) and
    /// `squash_commit_title_by_commit_quantity` (pull_request.rb:5003-5015).
    pub fn default_squash_commit_title(&self) -> String {
        let t = match self.settings.squash_title {
            SquashCommitTitle::PrTitle => self.pr_title_with_number(),
            SquashCommitTitle::CommitOrPrTitle => {
                let first_line = self
                    .one_real_commit()
                    .and_then(|c| text::ruby_lines(&c.message).first().copied());
                let base = match first_line {
                    Some(line) => line.trim_end().to_owned(),
                    None => self.title.to_owned(),
                };
                format!("{base} (#{})", self.number)
            }
        };
        self.strip(t)
    }

    /// Legacy `default_squash_commit_message` (pull_request.rb:4917-4979).
    pub fn default_squash_commit_message(&self) -> String {
        if self.corrupt {
            return String::new();
        }
        let one = self.one_real_commit();
        let mut message = String::new();
        match self.settings.squash_message {
            SquashCommitMessage::Blank => {}
            SquashCommitMessage::PrBody => {
                if let Some(b) = self.body {
                    message.push_str(&text::wrap_commit_message(text::exclude_text_from_message(
                        b,
                    )));
                }
            }
            SquashCommitMessage::CommitMessages => {
                if let Some(commit) = one {
                    let cleaned = text::message_without_trailers(&commit.message);
                    let lines = text::ruby_lines(&cleaned);
                    let lines: &[&str] = if self.settings.squash_title == SquashCommitTitle::PrTitle
                    {
                        // Drop the first line when it repeats the PR title.
                        match lines.first() {
                            Some(first) if first.trim() == self.title => &lines[1..],
                            _ => &lines[..],
                        }
                    } else {
                        lines.get(1..).unwrap_or(&[])
                    };
                    message.push_str(&lines.concat());
                } else {
                    for c in self.commits {
                        if c.is_merge || c.message.is_empty() {
                            continue;
                        }
                        message.push_str(&format!("* {}\n\n", c.message.trim()));
                    }
                }
            }
        }
        let mut message = message.trim().to_owned();

        let mut sign_offs: Vec<&str> = Vec::new();
        for s in self.commits.iter().filter_map(|c| c.sign_off.as_deref()) {
            if !sign_offs.contains(&s) {
                sign_offs.push(s);
            }
        }
        let co_authors = self.co_authors();
        let mut sessions: Vec<&str> = Vec::new();
        for s in self.commits.iter().flat_map(|c| c.agent_session_ids.iter()) {
            if !sessions.contains(&s.as_str()) {
                sessions.push(s);
            }
        }
        if !message.is_empty()
            && (!sign_offs.is_empty() || !co_authors.is_empty() || !sessions.is_empty())
        {
            if one.is_none() {
                message.push_str("\n\n---------");
            }
            message.push_str("\n\n");
        }
        for s in sign_offs {
            message.push_str(&format!("Signed-off-by: {s}\n"));
        }
        for (name, email) in co_authors {
            message.push_str(&format!("Co-authored-by: {name} <{email}>\n"));
        }
        for s in sessions {
            message.push_str(&format!("Copilot-Session: {s}\n"));
        }
        self.strip(message.trim_end().to_owned())
    }

    /// Legacy `squash_commit_co_author_actors` (pull_request.rb:5479-5498).
    fn co_authors(&self) -> Vec<(String, String)> {
        let mut skip: Vec<String> = self
            .author_emails
            .iter()
            .map(|e| e.to_lowercase())
            .collect();
        let mut out = Vec::new();
        for c in self.commits {
            for (name, email) in &c.authors {
                let lower = email.to_lowercase();
                if skip.contains(&lower) {
                    continue;
                }
                skip.push(lower);
                out.push((name.clone(), email.clone()));
            }
        }
        out
    }

    /// Legacy `determine_merging_message` (pull_request.rb:4800-4815): the
    /// title and message actually used, and whether both are the defaults.
    pub fn determine(
        &self,
        method: MergeMethod,
        title: Option<String>,
        message: Option<String>,
    ) -> (Option<String>, Option<String>, bool) {
        match method {
            MergeMethod::Rebase => (title, message, true),
            MergeMethod::Merge => {
                let t = title.unwrap_or_else(|| self.default_merge_commit_title());
                let m = message.unwrap_or_else(|| self.default_merge_commit_message());
                let defaults = t == self.default_merge_commit_title()
                    && m == self.default_merge_commit_message();
                (Some(t), Some(m), defaults)
            }
            MergeMethod::Squash => {
                let t = title.unwrap_or_else(|| self.default_squash_commit_title());
                let m = message.unwrap_or_else(|| self.default_squash_commit_message());
                let squeeze = |s: &str| {
                    s.chars()
                        .filter(|c| !" \t\r\n".contains(*c))
                        .collect::<String>()
                };
                let defaults = t == self.default_squash_commit_title()
                    && squeeze(&self.default_squash_commit_message()) == squeeze(&m);
                (Some(t), Some(m), defaults)
            }
        }
    }

    /// The full commit message for a merge or squash commit, as legacy
    /// builds it in `perform_merge` / `SquashMerge#perform`:
    /// `"#{title}\n\n#{body}"`, where a blank title falls back to the default
    /// (`message_title.presence`) and a nil body falls back to the default.
    pub fn commit_message(
        &self,
        method: MergeMethod,
        title: Option<&str>,
        body: Option<&str>,
    ) -> String {
        let (t, b) = match method {
            MergeMethod::Squash => (
                title
                    .filter(|t| !t.trim().is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| self.default_squash_commit_title()),
                body.map(str::to_owned)
                    .unwrap_or_else(|| self.default_squash_commit_message()),
            ),
            _ => (
                title
                    .filter(|t| !t.trim().is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| self.default_merge_commit_title()),
                body.map(str::to_owned)
                    .unwrap_or_else(|| self.default_merge_commit_message()),
            ),
        };
        let full = format!("{t}\n\n{b}");
        // Ruby `chomp("")` removes all trailing newlines.
        if self.settings.chomp_commit_message {
            full.trim_end_matches(['\n', '\r']).to_owned()
        } else {
            full
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx<'a>(settings: &'a RepoMergeSettings, commits: &'a [CommitInfo]) -> MessageContext<'a> {
        MessageContext {
            settings,
            number: 42,
            title: "Add feature",
            body: Some("Long body\n<!-- Exclude from commit message -->\nsecret"),
            head_owner_login: "octo",
            head_ref: "feature",
            commits,
            author_emails: &[],
            corrupt: false,
        }
    }

    #[test]
    fn merge_defaults() {
        let s = RepoMergeSettings::default();
        let c = ctx(&s, &[]);
        assert_eq!(
            c.default_merge_commit_title(),
            "Merge pull request #42 from octo/feature"
        );
        assert_eq!(c.default_merge_commit_message(), "Add feature");
        let s = RepoMergeSettings {
            merge_commit_title: MergeCommitTitle::PrTitle,
            merge_commit_message: MergeCommitMessage::PrBody,
            ..Default::default()
        };
        let c = ctx(&s, &[]);
        assert_eq!(c.default_merge_commit_title(), "Add feature (#42)");
        assert_eq!(c.default_merge_commit_message(), "Long body");
        assert_eq!(
            c.commit_message(MergeMethod::Merge, Some(" "), None),
            "Add feature (#42)\n\nLong body"
        );
    }

    #[test]
    fn squash_single_commit() {
        let s = RepoMergeSettings::default();
        let commits = [CommitInfo::new(
            "Fix the bug\n\nDetails here\nSigned-off-by: A <a@x>\n",
        )];
        let c = ctx(&s, &commits);
        assert_eq!(c.default_squash_commit_title(), "Fix the bug (#42)");
        assert_eq!(c.default_squash_commit_message(), "Details here");
    }

    #[test]
    fn squash_multiple_commits_with_trailers() {
        let s = RepoMergeSettings::default();
        let mut a = CommitInfo::new("One\n");
        a.authors = vec![("Bob".into(), "bob@x".into())];
        a.sign_off = Some("Bob <bob@x>".into());
        let b = CommitInfo::new("Two");
        let merge = CommitInfo {
            is_merge: true,
            ..CommitInfo::new("Merge main")
        };
        let commits = [a, merge, b];
        let c = ctx(&s, &commits);
        assert_eq!(c.default_squash_commit_title(), "Add feature (#42)");
        assert_eq!(
            c.default_squash_commit_message(),
            "* One\n\n* Two\n\n---------\n\nSigned-off-by: Bob <bob@x>\nCo-authored-by: Bob <bob@x>"
        );
    }

    #[test]
    fn squash_pr_title_dedupes_first_line() {
        let s = RepoMergeSettings {
            squash_title: SquashCommitTitle::PrTitle,
            ..Default::default()
        };
        let commits = [CommitInfo::new("Add feature\nmore")];
        let c = ctx(&s, &commits);
        assert_eq!(c.default_squash_commit_title(), "Add feature (#42)");
        assert_eq!(c.default_squash_commit_message(), "more");
        let (_, _, defaults) = c.determine(MergeMethod::Squash, None, Some(" more\n".into()));
        assert!(
            defaults,
            "whitespace is ignored when comparing squash messages"
        );
    }

    #[test]
    fn statuses_combine_rules_and_settings() {
        use MergeMethodStatus::*;
        let settings = RepoMergeSettings {
            allow_rebase: false,
            ..Default::default()
        };
        let rules = BranchMergeRules {
            required_linear_history: Some(false),
            pull_request_rules: vec![PullRequestMethodRule {
                allowed_merge_methods: vec![MergeMethod::Merge, MergeMethod::Rebase],
                actor_can_bypass: false,
            }],
        };
        let s = merge_method_statuses(&settings, Some(&rules));
        assert_eq!(
            (s.merge, s.squash, s.rebase),
            (AllowedWithBypass, Blocked, Blocked)
        );
        assert!(s.allows(MergeMethod::Merge));
    }
}
