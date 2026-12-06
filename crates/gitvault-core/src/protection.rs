//! Classic branch protections, ported from the legacy rule engine's
//! `protected_branch` provider.
//!
//! Sources (legacy, `/work/decoded`):
//! - `packages/branch_protections/app/models/rule_engine/rule_providers/protected_branch_rule_provider.rb`
//!   (which protection applies, creation filter, bypass levels)
//! - `packages/branch_protections/app/models/protected_branch.rb` (`generate_rules`, matching)
//! - `packages/branch_protections/app/models/rule_engine/rules/*.rb` (each rule and its message)
//! - `packages/rule_engine/app/public/rule_engine/i_rule_suite.rb` (`message`: failed runs joined by " ")
//! - `packages/refs/app/models/git/ref.rb` (`check_rules`)
//!
//! Rules that need data this rewrite does not have yet (pull requests, status
//! checks, the merge queue, signature verification, deployments, review
//! threads) **fail closed**: they reject with the legacy message for the
//! no-data case. Admins can still bypass them where legacy allows. This never
//! allows a write that legacy would block, but it can block writes legacy
//! would allow. See `docs/parity/branch-protection.md`.

use std::collections::HashSet;

/// Who may bypass a rule (legacy enforcement level).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enforcement {
    /// Enforced for everyone except repository admins.
    NonAdmins,
    /// Enforced for everyone, admins included.
    Everyone,
}

/// One classic branch protection rule set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchProtection {
    /// Database id. Ties between wildcard patterns go to the lowest id.
    pub id: u64,
    /// Branch name pattern, without `refs/heads/`, such as `main` or `release/*`.
    pub pattern: String,
    /// Whether the rules also apply when the branch is being created.
    pub create_protected: bool,
    pub required_linear_history: Option<Enforcement>,
    pub merge_queue: Option<Enforcement>,
    pub required_review_thread_resolution: Option<Enforcement>,
    /// Environments that need a successful deployment.
    pub required_deployments: Option<(Enforcement, Vec<String>)>,
    pub required_signatures: Option<Enforcement>,
    pub pull_request: Option<PullRequestRule>,
    /// Required status check contexts.
    pub required_status_checks: Option<(Enforcement, Vec<String>)>,
    /// `Some` blocks force pushes; the set lists actors allowed to force push.
    pub block_force_pushes: Option<HashSet<u64>>,
    pub block_deletions: bool,
    pub lock_branch: Option<Enforcement>,
    /// `Some` restricts pushes to these actor ids. Admins are not exempt.
    pub authorized_actors: Option<HashSet<u64>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullRequestRule {
    pub enforcement: Enforcement,
    /// Actors allowed to bypass the pull request requirement.
    pub allowances: HashSet<u64>,
}

impl BranchProtection {
    /// A protection with no rules enabled, for building in tests and adapters.
    pub fn new(id: u64, pattern: impl Into<String>) -> Self {
        Self {
            id,
            pattern: pattern.into(),
            create_protected: false,
            required_linear_history: None,
            merge_queue: None,
            required_review_thread_resolution: None,
            required_deployments: None,
            required_signatures: None,
            pull_request: None,
            required_status_checks: None,
            block_force_pushes: None,
            block_deletions: false,
            lock_branch: None,
            authorized_actors: None,
        }
    }

    /// Legacy `CONTAINS_WILDCARD = /\*|\?|\\|\[/`.
    pub fn is_wildcard(&self) -> bool {
        self.pattern.contains(['*', '?', '\\', '['])
    }

    /// Legacy `File.fnmatch?("refs/heads/#{name}", ref, File::FNM_PATHNAME)`.
    pub fn matches(&self, qualified_ref: &str) -> bool {
        fnmatch_pathname(&format!("refs/heads/{}", self.pattern), qualified_ref)
    }
}

/// The protection that governs `qualified_ref`: exact patterns before
/// wildcards, then the lowest id. `None` for non-branches or no match.
pub fn select<'a>(protections: &'a [BranchProtection], qualified_ref: &str) -> Option<&'a BranchProtection> {
    if !qualified_ref.starts_with("refs/heads/") {
        return None;
    }
    let mut ordered: Vec<&BranchProtection> = protections.iter().collect();
    ordered.sort_by_key(|p| (p.is_wildcard(), p.id));
    ordered.into_iter().find(|p| p.matches(qualified_ref))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateKind {
    Creation,
    Update,
    Deletion,
}

/// Facts about the update that rules need. Git-derived facts are computed only
/// when a rule asks for them, so they are supplied as closures' results by the
/// caller through `Facts`.
#[derive(Clone, Copy, Debug)]
pub struct Facts {
    pub kind: UpdateKind,
    /// Whether the new value is a descendant of the old one. Only consulted for
    /// `Update`.
    pub fast_forward: bool,
    /// Whether the pushed range (`new` minus `old`, or all of `new` on creation)
    /// contains a merge commit.
    pub contains_merge_commit: bool,
}

/// What a caller must look up before calling `evaluate`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NeededFacts {
    pub fast_forward: bool,
    pub merge_commits: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Actor {
    pub id: Option<u64>,
    pub is_admin: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Allowed,
    /// At least one failed rule cannot be bypassed by this actor. `message` is
    /// the legacy `RuleSuite#message`.
    Rejected { message: String },
}

/// Which facts `evaluate` will read for this protection and update kind.
pub fn needed_facts(protection: &BranchProtection, kind: UpdateKind, ref_exists: bool) -> NeededFacts {
    if !applies(protection, kind, ref_exists) {
        return NeededFacts::default();
    }
    NeededFacts {
        fast_forward: kind == UpdateKind::Update && protection.block_force_pushes.is_some(),
        merge_commits: kind != UpdateKind::Deletion && protection.required_linear_history.is_some(),
    }
}

/// Legacy creation filter: on creation, rules apply only if `create_protected`.
fn applies(protection: &BranchProtection, kind: UpdateKind, ref_exists: bool) -> bool {
    !(kind == UpdateKind::Creation && !ref_exists && !protection.create_protected)
}

struct Run {
    message: String,
    bypassable: bool,
}

/// Evaluates every rule of `protection` in the legacy `generate_rules` order.
pub fn evaluate(protection: &BranchProtection, facts: Facts, ref_exists: bool, actor: Actor) -> Outcome {
    if !applies(protection, facts.kind, ref_exists) {
        return Outcome::Allowed;
    }
    let kind = facts.kind;
    let admin_bypass = |e: Enforcement| e == Enforcement::NonAdmins && actor.is_admin;
    let in_set = |s: &HashSet<u64>| actor.id.is_some_and(|id| s.contains(&id));
    let mut failed: Vec<Run> = Vec::new();
    let mut fail = |message: String, bypassable: bool| failed.push(Run { message, bypassable });

    // required_linear_history: ignores deletions.
    if let Some(e) = protection.required_linear_history {
        if kind != UpdateKind::Deletion && facts.contains_merge_commit {
            fail("This branch must not contain merge commits.".into(), admin_bypass(e));
        }
    }
    // merge_queue: ignores deletions. Fail closed: no merge queue data.
    if let Some(e) = protection.merge_queue {
        if kind != UpdateKind::Deletion {
            fail("Changes must be made through the merge queue".into(), admin_bypass(e));
        }
    }
    // required_review_thread_resolution: ignores creation and deletion. Fail closed.
    if let Some(e) = protection.required_review_thread_resolution {
        if kind == UpdateKind::Update {
            fail("All comments must be resolved.".into(), admin_bypass(e));
        }
    }
    // required_deployments: ignores deletions. Fail closed: none are known.
    if let Some((e, envs)) = &protection.required_deployments {
        if kind != UpdateKind::Deletion && !envs.is_empty() {
            let noun = if envs.len() == 1 { "deployment" } else { "deployments" };
            fail(format!("Missing successful active {} {noun}.", to_sentence(envs)), admin_bypass(*e));
        }
    }
    // required_signatures: ignores deletions. Fail closed: no verification.
    if let Some(e) = protection.required_signatures {
        if kind != UpdateKind::Deletion {
            fail("Commits must have verified signatures.".into(), admin_bypass(e));
        }
    }
    // pull_request: ignores creation and deletion. A direct ref update is not
    // a pull request merge. Fail closed: commits merged through a pull request
    // are not recognised.
    if let Some(pr) = &protection.pull_request {
        if kind == UpdateKind::Update {
            fail("Changes must be made through a pull request.".into(), in_set(&pr.allowances) || admin_bypass(pr.enforcement));
        }
    }
    // required_status_checks: ignores deletions. Fail closed: no statuses are
    // known, so every required check is "expected" (missing).
    if let Some((e, contexts)) = &protection.required_status_checks {
        if kind != UpdateKind::Deletion && !contexts.is_empty() {
            fail(status_checks_message(contexts), admin_bypass(*e));
        }
    }
    // non_fast_forward: ignores creation and deletion. Not admin-bypassable;
    // force-push allowances bypass it.
    if let Some(allowed) = &protection.block_force_pushes {
        if kind == UpdateKind::Update && !facts.fast_forward {
            fail("Cannot force-push to this branch".into(), in_set(allowed));
        }
    }
    // deletion: only deletions. Never bypassable.
    if protection.block_deletions && kind == UpdateKind::Deletion {
        fail("Cannot delete this branch".into(), false);
    }
    // lock_branch: every update type.
    if let Some(e) = protection.lock_branch {
        fail("Cannot change this locked branch".into(), admin_bypass(e));
    }
    // authorization: every update type. Never bypassable.
    if let Some(actors) = &protection.authorized_actors {
        if !in_set(actors) {
            fail(
                format!("You're not authorized to push to this branch. Visit {AUTHORIZATION_DOCS_PLACEHOLDER} for more information."),
                false,
            );
        }
    }

    if failed.is_empty() || failed.iter().all(|r| r.bypassable) {
        return Outcome::Allowed;
    }
    let message = failed.into_iter().map(|r| r.message).collect::<Vec<_>>().join(" ");
    Outcome::Rejected { message }
}

/// Replaced by the API layer with the configured docs URL for
/// `repositories/about-protected-branches` (legacy `DocsUrlConfig.url_for`).
pub const AUTHORIZATION_DOCS_PLACEHOLDER: &str = "{about_protected_branches_url}";

/// Legacy `status_failure_message` when every required check is missing
/// (`adjective_state` of a missing check is "expected").
fn status_checks_message(contexts: &[String]) -> String {
    if contexts.len() == 1 {
        return format!("Required status check \"{}\" is expected.", contexts[0]);
    }
    let n = contexts.len();
    format!("{n} of {n} required status checks are expected.")
}

/// Ruby's `Array#to_sentence` with default connectors.
fn to_sentence(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
    }
}

/// Ruby `File.fnmatch?(pattern, path, File::FNM_PATHNAME)`:
/// - `*` matches any run of characters except `/`;
/// - `?` matches one character except `/`;
/// - `[...]` is a character class (`!` or `^` negates), never matching `/`;
/// - `\` escapes the next character;
/// - `**/` matches zero or more whole directories;
/// - a leading `.` in a path component is only matched by a literal `.`
///   (Ruby's default without `FNM_DOTMATCH`).
pub fn fnmatch_pathname(pattern: &str, path: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let s: Vec<char> = path.chars().collect();
    fn at_component_start(s: &[char], i: usize) -> bool {
        i == 0 || s[i - 1] == '/'
    }
    fn go(p: &[char], s: &[char], pi: usize, si: usize) -> bool {
        if pi == p.len() {
            return si == s.len();
        }
        // `**/` at a component boundary: zero or more directories.
        if p[pi] == '*' && pi + 2 < p.len() + 1 && p.get(pi + 1) == Some(&'*') && p.get(pi + 2) == Some(&'/')
            && (pi == 0 || p[pi - 1] == '/')
        {
            if go(p, s, pi + 3, si) {
                return true;
            }
            let mut i = si;
            while i < s.len() {
                // Hidden directories are not matched by `**/`.
                if at_component_start(s, i) && s[i] == '.' {
                    return false;
                }
                while i < s.len() && s[i] != '/' {
                    i += 1;
                }
                if i == s.len() {
                    return false;
                }
                i += 1;
                if go(p, s, pi + 3, i) {
                    return true;
                }
            }
            return false;
        }
        match p[pi] {
            '*' => {
                if si < s.len() && at_component_start(s, si) && s[si] == '.' {
                    // `*` may match empty here, but not the leading dot.
                    return go(p, s, pi + 1, si);
                }
                let mut i = si;
                loop {
                    if go(p, s, pi + 1, i) {
                        return true;
                    }
                    if i >= s.len() || s[i] == '/' {
                        return false;
                    }
                    i += 1;
                }
            }
            '?' => {
                si < s.len() && s[si] != '/' && !(at_component_start(s, si) && s[si] == '.') && go(p, s, pi + 1, si + 1)
            }
            '[' => {
                if si >= s.len() || s[si] == '/' || (at_component_start(s, si) && s[si] == '.') {
                    return false;
                }
                match class_match(p, pi, s[si]) {
                    Some((matched, next)) => matched && go(p, s, next, si + 1),
                    // Unterminated class: Ruby's fnmatch fails the match.
                    None => false,
                }
            }
            '\\' if pi + 1 < p.len() => si < s.len() && s[si] == p[pi + 1] && go(p, s, pi + 2, si + 1),
            c => si < s.len() && s[si] == c && go(p, s, pi + 1, si + 1),
        }
    }
    /// Returns (matched, index after `]`), or `None` if the class is unterminated.
    fn class_match(p: &[char], start: usize, c: char) -> Option<(bool, usize)> {
        let mut i = start + 1;
        let negate = matches!(p.get(i), Some('!') | Some('^'));
        if negate {
            i += 1;
        }
        let mut matched = false;
        let mut first = true;
        while i < p.len() {
            if p[i] == ']' && !first {
                return Some((matched != negate, i + 1));
            }
            first = false;
            let mut lo = p[i];
            if lo == '\\' && i + 1 < p.len() {
                i += 1;
                lo = p[i];
            }
            if i + 2 < p.len() && p[i + 1] == '-' && p[i + 2] != ']' {
                let mut hi = p[i + 2];
                let mut skip = 3;
                if hi == '\\' && i + 3 < p.len() {
                    hi = p[i + 3];
                    skip = 4;
                }
                if lo <= c && c <= hi {
                    matched = true;
                }
                i += skip;
            } else {
                if lo == c {
                    matched = true;
                }
                i += 1;
            }
        }
        None
    }
    go(&p, &s, 0, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn admin() -> Actor {
        Actor { id: Some(1), is_admin: true }
    }
    fn dev() -> Actor {
        Actor { id: Some(2), is_admin: false }
    }
    fn facts(kind: UpdateKind) -> Facts {
        Facts { kind, fast_forward: true, contains_merge_commit: false }
    }

    #[test]
    fn fnmatch_follows_ruby_pathname_rules() {
        assert!(fnmatch_pathname("refs/heads/main", "refs/heads/main"));
        assert!(fnmatch_pathname("refs/heads/release/*", "refs/heads/release/1.0"));
        assert!(!fnmatch_pathname("refs/heads/release/*", "refs/heads/release/1.0/hotfix"));
        assert!(!fnmatch_pathname("refs/heads/*", "refs/heads/a/b"));
        assert!(fnmatch_pathname("refs/heads/**/*", "refs/heads/a/b"));
        assert!(fnmatch_pathname("refs/heads/**/x", "refs/heads/x"));
        assert!(fnmatch_pathname("refs/heads/v?", "refs/heads/v1"));
        assert!(fnmatch_pathname("refs/heads/v[0-9]", "refs/heads/v7"));
        assert!(!fnmatch_pathname("refs/heads/v[!0-9]", "refs/heads/v7"));
        assert!(fnmatch_pathname("refs/heads/a\\*", "refs/heads/a*"));
        assert!(!fnmatch_pathname("refs/heads/a\\*", "refs/heads/ab"));
        // Leading dots are not matched by wildcards.
        assert!(!fnmatch_pathname("refs/heads/*", "refs/heads/.hidden"));
        assert!(fnmatch_pathname("refs/heads/.*", "refs/heads/.hidden"));
        assert!(!fnmatch_pathname("refs/heads/a[", "refs/heads/a["));
    }

    #[test]
    fn exact_pattern_beats_wildcard_and_lowest_id_breaks_ties() {
        let ps = vec![BranchProtection::new(1, "*"), BranchProtection::new(5, "main"), BranchProtection::new(3, "ma*")];
        assert_eq!(select(&ps, "refs/heads/main").unwrap().id, 5);
        assert_eq!(select(&ps, "refs/heads/master").unwrap().id, 1);
        assert!(select(&ps, "refs/tags/v1").is_none());
    }

    #[test]
    fn creation_is_exempt_unless_create_protected() {
        let mut p = BranchProtection::new(1, "main");
        p.lock_branch = Some(Enforcement::Everyone);
        assert_eq!(evaluate(&p, facts(UpdateKind::Creation), false, dev()), Outcome::Allowed);
        p.create_protected = true;
        assert!(matches!(evaluate(&p, facts(UpdateKind::Creation), false, dev()), Outcome::Rejected { .. }));
    }

    #[test]
    fn force_push_block_ignores_admins_but_honours_allowances() {
        let mut p = BranchProtection::new(1, "main");
        p.block_force_pushes = Some(HashSet::from([2]));
        let non_ff = Facts { kind: UpdateKind::Update, fast_forward: false, contains_merge_commit: false };
        assert_eq!(
            evaluate(&p, non_ff, true, admin()),
            Outcome::Rejected { message: "Cannot force-push to this branch".into() }
        );
        assert_eq!(evaluate(&p, non_ff, true, dev()), Outcome::Allowed);
        assert_eq!(evaluate(&p, facts(UpdateKind::Update), true, admin()), Outcome::Allowed);
    }

    #[test]
    fn deletion_block_is_never_bypassed() {
        let mut p = BranchProtection::new(1, "main");
        p.block_deletions = true;
        assert_eq!(
            evaluate(&p, facts(UpdateKind::Deletion), true, admin()),
            Outcome::Rejected { message: "Cannot delete this branch".into() }
        );
        assert_eq!(evaluate(&p, facts(UpdateKind::Update), true, dev()), Outcome::Allowed);
    }

    #[test]
    fn admins_bypass_non_admin_rules_only() {
        let mut p = BranchProtection::new(1, "main");
        p.pull_request = Some(PullRequestRule { enforcement: Enforcement::NonAdmins, allowances: HashSet::new() });
        assert_eq!(evaluate(&p, facts(UpdateKind::Update), true, admin()), Outcome::Allowed);
        assert_eq!(
            evaluate(&p, facts(UpdateKind::Update), true, dev()),
            Outcome::Rejected { message: "Changes must be made through a pull request.".into() }
        );
        p.pull_request.as_mut().unwrap().enforcement = Enforcement::Everyone;
        assert!(matches!(evaluate(&p, facts(UpdateKind::Update), true, admin()), Outcome::Rejected { .. }));
    }

    #[test]
    fn one_unbypassable_failure_reports_every_failed_rule() {
        let mut p = BranchProtection::new(1, "main");
        p.lock_branch = Some(Enforcement::NonAdmins); // admin can bypass
        p.authorized_actors = Some(HashSet::from([9])); // nobody here can
        let out = evaluate(&p, facts(UpdateKind::Update), true, admin());
        assert_eq!(
            out,
            Outcome::Rejected {
                message: format!(
                    "Cannot change this locked branch You're not authorized to push to this branch. Visit {AUTHORIZATION_DOCS_PLACEHOLDER} for more information."
                )
            }
        );
    }

    #[test]
    fn linear_history_and_fail_closed_messages() {
        let mut p = BranchProtection::new(1, "main");
        p.required_linear_history = Some(Enforcement::Everyone);
        let merge = Facts { kind: UpdateKind::Update, fast_forward: true, contains_merge_commit: true };
        assert_eq!(evaluate(&p, merge, true, dev()), Outcome::Rejected { message: "This branch must not contain merge commits.".into() });

        let mut q = BranchProtection::new(2, "main");
        q.required_status_checks = Some((Enforcement::Everyone, vec!["ci".into()]));
        q.required_deployments = Some((Enforcement::Everyone, vec!["staging".into(), "prod".into()]));
        assert_eq!(
            evaluate(&q, facts(UpdateKind::Update), true, dev()),
            Outcome::Rejected {
                message: "Missing successful active staging and prod deployments. Required status check \"ci\" is expected.".into()
            }
        );
        // Deletions are ignored by both.
        assert_eq!(evaluate(&q, facts(UpdateKind::Deletion), true, dev()), Outcome::Allowed);
    }

    #[test]
    fn needed_facts_are_minimal() {
        let mut p = BranchProtection::new(1, "main");
        assert_eq!(needed_facts(&p, UpdateKind::Update, true), NeededFacts::default());
        p.block_force_pushes = Some(HashSet::new());
        p.required_linear_history = Some(Enforcement::Everyone);
        assert_eq!(needed_facts(&p, UpdateKind::Update, true), NeededFacts { fast_forward: true, merge_commits: true });
        assert_eq!(needed_facts(&p, UpdateKind::Deletion, true), NeededFacts::default());
        assert_eq!(needed_facts(&p, UpdateKind::Creation, false), NeededFacts::default());
    }
}
