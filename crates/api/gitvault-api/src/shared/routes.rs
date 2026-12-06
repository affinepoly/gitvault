//! Splat routes that legacy shares with more specific routes.
//!
//! Sinatra tries routes in definition order and compiles `*` to a lazy
//! `(.*?)` anchored at both ends. `app/api/repository_commits.rb` defines
//! `commits/*/branches-where-head` (line 125) and `commits/*/pulls` (149)
//! before `commits/*` (178), and `app/api/repository_branches.rb` defines
//! every `branches/*/protection...` and `branches/*/push_control` route
//! (232-1051) before `branches/*` (1218). So a path ending in one of those
//! suffixes never reaches get-commit or get-branch, even when a ref or branch
//! name would make it a valid one.
//!
//! axum cannot express "splat, but not ending in X", so the catch-all
//! handlers check [`claimed`] and step aside. The more specific endpoints are
//! not ported yet; until they are, such a path is a plain 404 instead of
//! being misread as a ref.

/// GET suffixes owned by other routes under `/repositories/{id}/commits/*`
/// (`repository_commits.rb`, `check_runs.rb:46`, `check_suites.rb:79`,
/// `repository_commit_comments.rb:54`).
pub const COMMIT_SUFFIXES: &[&str] = &["/branches-where-head", "/pulls", "/check-runs", "/check-suites", "/comments"];

/// GET suffixes owned by other routes under `/repositories/{id}/branches/*`
/// (`repository_branches.rb`).
pub const BRANCH_SUFFIXES: &[&str] = &[
    "/protection",
    "/protection/enforce_admins",
    "/protection/required_pull_request_reviews",
    "/protection/required_signatures",
    "/protection/required_status_checks",
    "/protection/required_status_checks/contexts",
    "/protection/restrictions",
    "/protection/restrictions/apps",
    "/protection/restrictions/teams",
    "/protection/restrictions/users",
    "/push_control",
];

/// Whether a more specific legacy route owns this splat.
pub fn claimed(splat: &str, suffixes: &[&str]) -> bool {
    suffixes.iter().any(|s| splat.ends_with(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suffixes_need_a_leading_segment_separator() {
        assert!(claimed("abc123/pulls", COMMIT_SUFFIXES));
        assert!(claimed("feature/x/branches-where-head", COMMIT_SUFFIXES));
        assert!(!claimed("pulls", COMMIT_SUFFIXES));
        assert!(!claimed("main", COMMIT_SUFFIXES));
        assert!(claimed("release/1.0/protection/restrictions/users", BRANCH_SUFFIXES));
        assert!(!claimed("protection", BRANCH_SUFFIXES));
        assert!(!claimed("feature/protections", BRANCH_SUFFIXES));
    }
}
