//! Author association badge (`OWNER`, `MEMBER`, ...), computed as a pure
//! function over facts the caller has already loaded.
//!
//! Legacy: packages/issues/app/models/comment_author_association.rb and its
//! base packages/collaboration/app/models/author_association_base.rb. Gist
//! comments are out of scope (no gist domain here).

/// What the association is computed for. Legacy branches on
/// `comment.is_a?(Issue)` / `PullRequest`: the first-timer badges only ever
/// apply to an issue or PR body, never to an `IssueComment`
/// (comment_author_association.rb:106, :130).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Associable {
    /// An `IssueComment` (or review comment).
    Comment,
    /// The body of an issue. `has_pull_request` is `issue.pull_request.present?`.
    Issue { has_pull_request: bool },
    /// The body of a pull request.
    PullRequest,
}

/// Facts about the author, repository and viewer. Every field maps to one
/// legacy loader call; the caller resolves them (or passes `false`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AssociationFacts {
    /// `false` when the author is deleted (ghost): `comment.user` is nil.
    pub author_present: bool,
    /// `user.mannequin?` (:16).
    pub author_is_mannequin: bool,
    /// `user.is_a?(Bot)` (:108, :133).
    pub author_is_bot: bool,
    /// The repository is owned by an organization (:29, :45).
    pub repo_owned_by_org: bool,
    /// `repository.adminable_by?(author)` (:48). Only used for user-owned repos.
    pub author_is_repo_admin: bool,
    /// `VisibleOrganizationMemberCheck(viewer, org, author)` (:32): the author
    /// is a member of the owning org that the viewer is allowed to see.
    pub author_is_visible_org_member: bool,
    /// `repository.owner_id == comment.user_id` (:76).
    pub author_is_repo_owner: bool,
    /// `repository.member?(author)`: a collaborator (:79).
    pub author_is_repo_member: bool,
    /// `repository.contributor?(author)`: has commits in the default branch (:92).
    pub author_is_contributor: bool,
    /// `ContributorOpenPullRequestCount(repo, author)` (author_association_base.rb:21).
    pub author_open_pr_count_in_repo: u64,
    /// `PullRequestCount(author)`, site-wide (author_association_base.rb:25).
    pub author_pr_count_sitewide: u64,
    /// A viewer is signed in (:105, :129).
    pub viewer_present: bool,
    /// `repository.owner_id == viewer.id` (:158).
    pub viewer_is_repo_owner: bool,
    /// The owner is an org and the viewer is a member (:164).
    pub viewer_is_org_member: bool,
    /// `repository.member?(viewer)` (:166, :170).
    pub viewer_is_repo_member: bool,
}

/// The badge. `to_s` in legacy upcases the symbol (author_association_base.rb:12).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AuthorAssociation {
    Mannequin,
    Owner,
    Member,
    Collaborator,
    Contributor,
    FirstTimer,
    FirstTimeContributor,
    None,
}

impl AuthorAssociation {
    /// REST / GraphQL spelling (author_association_base.rb:12-14).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mannequin => "MANNEQUIN",
            Self::Owner => "OWNER",
            Self::Member => "MEMBER",
            Self::Collaborator => "COLLABORATOR",
            Self::Contributor => "CONTRIBUTOR",
            Self::FirstTimer => "FIRST_TIMER",
            Self::FirstTimeContributor => "FIRST_TIME_CONTRIBUTOR",
            Self::None => "NONE",
        }
    }
}

/// The individual checks, each a port of one `async_*?` method.
struct Checks<'a> {
    on: Associable,
    f: &'a AssociationFacts,
}

impl Checks<'_> {
    /// comment_author_association.rb:15-19.
    fn mannequin(&self) -> bool {
        self.f.author_present && self.f.author_is_mannequin
    }
    /// :41-52. Org-owned repos never show OWNER; `adminable_by?(nil)` is false.
    fn owner(&self) -> bool {
        !self.f.repo_owned_by_org && self.f.author_present && self.f.author_is_repo_admin
    }
    /// :25-35.
    fn member(&self) -> bool {
        self.f.repo_owned_by_org && self.f.author_is_visible_org_member
    }
    /// :72-82. The owner check runs on ids, so it holds even for a ghost author.
    fn collaborator(&self) -> bool {
        self.f.author_is_repo_owner || (self.f.author_present && self.f.author_is_repo_member)
    }
    /// :88-94.
    fn contributor(&self) -> bool {
        self.f.author_present && self.f.author_is_contributor
    }
    /// :157-174.
    fn viewer_can_see_first_time_contributors(&self) -> bool {
        self.f.viewer_is_repo_owner
            || (self.f.repo_owned_by_org && self.f.viewer_is_org_member)
            || self.f.viewer_is_repo_member
    }
    /// :104-126. Note: the "sitewide" count is unused there; the repo-scoped
    /// open PR count is what decides.
    fn first_time_contributor(&self) -> bool {
        if !self.f.viewer_present || self.f.author_is_bot {
            return false;
        }
        let has_pull = match self.on {
            Associable::Comment => return false,
            Associable::Issue { has_pull_request } => has_pull_request,
            Associable::PullRequest => true,
        };
        has_pull
            && self.viewer_can_see_first_time_contributors()
            && !self.contributor()
            && self.f.author_open_pr_count_in_repo > 0
    }
    /// :128-150. Only an `Issue` qualifies (a `PullRequest` object does not);
    /// a ghost author yields nil, i.e. false (:144).
    fn first_timer(&self) -> bool {
        if !self.f.viewer_present || self.f.author_is_bot {
            return false;
        }
        let Associable::Issue { has_pull_request: true } = self.on else { return false };
        self.viewer_can_see_first_time_contributors()
            && !self.contributor()
            && self.f.author_present
            && self.f.author_pr_count_sitewide == 1
    }
}

/// `async_to_sym` (author_association_base.rb:37-67): used by the REST API
/// (app/api/issues.rb:525) and GraphQL. Mannequin wins over everything.
pub fn author_association(on: Associable, facts: &AssociationFacts) -> AuthorAssociation {
    let c = Checks { on, f: facts };
    if c.mannequin() {
        AuthorAssociation::Mannequin
    } else if c.owner() {
        AuthorAssociation::Owner
    } else if c.member() {
        AuthorAssociation::Member
    } else if c.collaborator() {
        AuthorAssociation::Collaborator
    } else if c.contributor() {
        AuthorAssociation::Contributor
    } else if c.first_timer() {
        AuthorAssociation::FirstTimer
    } else if c.first_time_contributor() {
        AuthorAssociation::FirstTimeContributor
    } else {
        AuthorAssociation::None
    }
}

/// `async_to_sym_candidate` (author_association_base.rb:69-101): used by the
/// issue page prefiller (packages/issues/app/models/issue_prefiller.rb:137).
/// Differs from [`author_association`] only in checking OWNER and MEMBER
/// before MANNEQUIN.
pub fn author_association_candidate(on: Associable, facts: &AssociationFacts) -> AuthorAssociation {
    let c = Checks { on, f: facts };
    if c.owner() {
        AuthorAssociation::Owner
    } else if c.member() {
        AuthorAssociation::Member
    } else if c.mannequin() {
        AuthorAssociation::Mannequin
    } else {
        author_association(on, facts)
    }
}
