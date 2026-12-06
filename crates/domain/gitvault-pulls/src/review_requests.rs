//! Review requests (legacy `ReviewRequest`,
//! packages/pull_requests/app/models/review_request.rb).

use gitvault_issues::ids::{PullRequestId, TeamId, UserId};

use crate::error::{FieldError, PullError};
use crate::reviews::ReviewId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ReviewRequestId(pub u64);

/// Legacy polymorphic `reviewer` (`reviewer_type` `User`, `Team`, `BusinessTeam`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reviewer {
    User(UserId),
    Team(TeamId),
    /// Enterprise team; not otherwise modelled.
    BusinessTeam(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewRequest {
    pub id: ReviewRequestId,
    pub pull: PullRequestId,
    pub reviewer: Reviewer,
    /// Reviews that fulfilled this request (legacy `pull_request_reviews`
    /// through `pull_request_reviews_review_requests`).
    pub fulfilled_by: Vec<ReviewId>,
    /// Legacy `dismissed_at` set.
    pub dismissed: bool,
    pub dismissed_via_assignment: bool,
}

impl ReviewRequest {
    /// Legacy `pending?` (review_request.rb:612-614): no review fulfilled it.
    pub fn is_pending(&self) -> bool {
        self.fulfilled_by.is_empty()
    }

    /// Legacy `dismiss` (review_request.rb:631-635).
    pub fn dismiss(&mut self, via_assignment: bool) {
        self.dismissed_via_assignment = via_assignment;
        self.dismissed = true;
    }
}

/// Facts the request validations read.
#[derive(Clone, Copy, Debug)]
pub struct RequestFacts {
    pub pull_author: UserId,
    /// Reviewer is a bot or the ghost user (exempt from the collaborator check).
    pub reviewer_is_bot_or_ghost: bool,
    /// Legacy `pull_request.can_request_review_from?(reviewer)`.
    pub reviewer_is_collaborator: bool,
    /// Repository is owned by an organization.
    pub repo_in_org: bool,
    /// The team belongs to (or, for enterprise teams, is associated with) the
    /// repository's organization.
    pub team_in_repo_org: bool,
}

/// Legacy validations on create (review_request.rb:60-65, 659-698), in order:
/// team organization, collaborator, one pending request per reviewer.
pub fn validate_request(
    reviewer: Reviewer,
    existing: &[ReviewRequest],
    f: RequestFacts,
) -> Result<(), PullError> {
    let mut errors = Vec::new();
    match reviewer {
        Reviewer::User(_) => {}
        Reviewer::BusinessTeam(_) if !f.repo_in_org => {
            errors.push(FieldError::new("reviewer", "must be in an organization"))
        }
        Reviewer::BusinessTeam(_) if !f.team_in_repo_org => errors.push(FieldError::new(
            "reviewer",
            "must be associated with repository organization",
        )),
        Reviewer::Team(_) if !f.repo_in_org => {
            errors.push(FieldError::new("reviewer", "must be in an organization"))
        }
        Reviewer::Team(_) if !f.team_in_repo_org => {
            errors.push(FieldError::new("reviewer", "must be in same organization"))
        }
        _ => {}
    }
    if !f.reviewer_is_bot_or_ghost {
        if reviewer == Reviewer::User(f.pull_author) {
            errors.push(FieldError::new("reviewer", "cannot be PR author"));
        } else if !f.reviewer_is_collaborator {
            errors.push(FieldError::new("reviewer", "must be a collaborator"));
        }
    }
    if existing
        .iter()
        .any(|r| r.reviewer == reviewer && r.is_pending() && !r.dismissed)
    {
        errors.push(FieldError::new(
            "reviewer",
            "can only have one pending request per pull request",
        ));
    }
    PullError::invalid(errors)
}

/// Marks the requests a submitted review fulfils: the reviewer's own user
/// request, and team requests for teams the reviewer belongs to.
pub fn fulfil(
    requests: &mut [ReviewRequest],
    review: ReviewId,
    reviewer: UserId,
    is_member: impl Fn(TeamId, UserId) -> bool,
) {
    for r in requests
        .iter_mut()
        .filter(|r| r.is_pending() && !r.dismissed)
    {
        let matches = match r.reviewer {
            Reviewer::User(u) => u == reviewer,
            Reviewer::Team(t) => is_member(t, reviewer),
            Reviewer::BusinessTeam(_) => false,
        };
        if matches {
            r.fulfilled_by.push(review);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> RequestFacts {
        RequestFacts {
            pull_author: UserId(7),
            reviewer_is_bot_or_ghost: false,
            reviewer_is_collaborator: true,
            repo_in_org: true,
            team_in_repo_org: true,
        }
    }

    fn msgs(r: Result<(), PullError>) -> Vec<String> {
        match r {
            Err(PullError::Validation(e)) => e.into_iter().map(|e| e.full_message()).collect(),
            _ => vec![],
        }
    }

    #[test]
    fn validations() {
        assert_eq!(
            msgs(validate_request(Reviewer::User(UserId(7)), &[], facts())),
            vec!["Reviewer cannot be PR author"]
        );
        let f = RequestFacts {
            repo_in_org: false,
            ..facts()
        };
        assert_eq!(
            msgs(validate_request(Reviewer::Team(TeamId(1)), &[], f)),
            vec!["Reviewer must be in an organization"]
        );
        let existing = [ReviewRequest {
            id: ReviewRequestId(1),
            pull: PullRequestId(1),
            reviewer: Reviewer::User(UserId(8)),
            fulfilled_by: vec![],
            dismissed: false,
            dismissed_via_assignment: false,
        }];
        assert_eq!(
            msgs(validate_request(
                Reviewer::User(UserId(8)),
                &existing,
                facts()
            )),
            vec!["Reviewer can only have one pending request per pull request"]
        );
    }

    #[test]
    fn reviews_fulfil_user_and_team_requests() {
        let mk = |id, reviewer| ReviewRequest {
            id: ReviewRequestId(id),
            pull: PullRequestId(1),
            reviewer,
            fulfilled_by: vec![],
            dismissed: false,
            dismissed_via_assignment: false,
        };
        let mut reqs = vec![
            mk(1, Reviewer::User(UserId(8))),
            mk(2, Reviewer::Team(TeamId(3))),
            mk(3, Reviewer::User(UserId(9))),
        ];
        fulfil(&mut reqs, ReviewId(5), UserId(8), |t, u| {
            t == TeamId(3) && u == UserId(8)
        });
        assert!(!reqs[0].is_pending() && !reqs[1].is_pending() && reqs[2].is_pending());
    }
}
