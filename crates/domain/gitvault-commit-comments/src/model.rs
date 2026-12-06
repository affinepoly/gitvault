//! The commit comment record and its validations
//! (`packages/pull_requests/app/models/commit_comment.rb`, cited as `cc.rb`).

use gitvault_core::ids::RepoId;
use gitvault_timeline::error::FieldError;
use gitvault_timeline::ids::UserId;

/// `MYSQL_UNICODE_BLOB_LIMIT` (lib/github/config/mysql.rb:253), the body
/// bytesize cap (cc.rb:52).
pub const BODY_MAX_BYTES: usize = 262_144;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CommitCommentId(pub u64);

/// A stored `commit_comments` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitComment {
    pub id: CommitCommentId,
    pub repo: RepoId,
    /// `None` when the author was deleted (legacy ghost).
    pub user: Option<UserId>,
    /// The commented commit, as stored. The deprecated create route stores
    /// whatever the client sent.
    pub commit_id: String,
    pub body: String,
    /// `nil` rather than blank (`path=`, cc.rb:208-210).
    pub path: Option<String>,
    /// Diff position; cleared with `line` when `path` is nil
    /// (`clear_blank_path_line`, cc.rb:653-659).
    pub position: Option<i64>,
    pub line: Option<i64>,
    /// Unix seconds.
    pub created_at: i64,
    pub updated_at: i64,
    /// `user_hidden`: the author is spammy (`Spam::Spammable`).
    pub user_hidden: bool,
}

impl CommitComment {
    /// `inline?` (cc.rb:595-597): a path and a position.
    pub fn is_inline(&self) -> bool {
        self.path.is_some() && self.position.is_some()
    }

    /// `url_fragment` (cc.rb:243-245).
    pub fn url_fragment(&self) -> String {
        if self.is_inline() {
            format!("r{}", self.id.0)
        } else {
            format!("commitcomment-{}", self.id.0)
        }
    }

    /// `hide_from_user?` / `filter_spam_for(viewer)`: a spammy author's
    /// content is visible only to that author. (Site admins also see it in
    /// legacy; there is no site admin principal here.)
    pub fn hidden_from(&self, viewer: Option<UserId>) -> bool {
        self.user_hidden && (viewer.is_none() || viewer != self.user)
    }

    /// `authored_by?`.
    pub fn authored_by(&self, user: Option<UserId>) -> bool {
        user.is_some() && user == self.user
    }
}

/// The raw `position` parameter, before ActiveRecord casts it. The
/// numericality check runs on the value before the cast (cc.rb:51).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PositionInput {
    /// Absent, null or blank: not validated.
    #[default]
    Absent,
    /// A number, or a numeric string; cast to the integer column.
    Number(i64),
    /// Present but not numeric: "is not a number".
    NotANumber,
}

/// The attributes a create request sets (`attr(data, :path, :position,
/// :line, :commit_id, :body)`, app/api/repository_commit_comments.rb:84,108).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewCommitComment {
    pub repo: RepoId,
    pub user: UserId,
    pub commit_id: Option<String>,
    pub body: Option<String>,
    pub path: Option<String>,
    pub position: PositionInput,
    pub line: Option<i64>,
}

/// One `ContentAuthorizer::CommitCommentAuthorizer` error
/// (packages/pull_requests/app/models/content_authorizer/commit_comment_authorizer.rb:19-37),
/// in that priority order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentDenial {
    /// `ContentAuthorizationError::EmailVerificationRequired`; not for deletes.
    EmailVerificationRequired,
    /// `ContentAuthorizationError::RepoArchived`.
    RepoArchived,
    /// `ContentAuthorizationError::RepoLocked` (locked for migration).
    RepoLocked,
}

impl ContentDenial {
    /// `message` (lib/authorization/email_verification_required.rb:11,
    /// content_authorization_error/repo_archived.rb:11, repo_locked.rb:11).
    pub fn message(self) -> &'static str {
        match self {
            Self::EmailVerificationRequired => "At least one email address must be verified to do that.",
            Self::RepoArchived => "Repository was archived so is read-only.",
            Self::RepoLocked => "Repository has been locked for migration.",
        }
    }

    /// `documentation_url` path under the help site, when the error has one.
    pub fn help_path(self) -> Option<&'static str> {
        match self {
            Self::EmailVerificationRequired => Some("/articles/adding-an-email-address-to-your-gitvault-account"),
            _ => None,
        }
    }
}

/// The content operation (`ContentAuthorizer::VALID_OPERATIONS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentOperation {
    Create,
    Update,
    Delete,
}

/// `CommitCommentAuthorizer#errors` (commit_comment_authorizer.rb:19-37) for
/// the given facts. Email verification is not required to delete
/// (`operations_requiring_verified_email`, lib/authorization/content_authorizer.rb:177).
pub fn content_denials(
    op: ContentOperation,
    must_verify_email: bool,
    archived: bool,
    locked_on_migration: bool,
) -> Vec<ContentDenial> {
    let mut out = Vec::new();
    if must_verify_email && op != ContentOperation::Delete {
        out.push(ContentDenial::EmailVerificationRequired);
    }
    if archived {
        out.push(ContentDenial::RepoArchived);
    }
    if locked_on_migration {
        out.push(ContentDenial::RepoLocked);
    }
    out
}

/// `ContentAuthorizer#error_messages` (content_authorizer.rb): each message
/// with its first letter downcased and the final period stripped, joined
/// with `to_sentence`, then `upcase_first`.
pub fn content_error_messages(denials: &[ContentDenial]) -> String {
    let parts: Vec<String> = denials
        .iter()
        .map(|d| {
            let m = d.message().strip_suffix('.').unwrap_or(d.message());
            let mut c = m.chars();
            match c.next() {
                Some(f) => f.to_lowercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect();
    let joined = to_sentence(&parts);
    let mut c = joined.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// ActiveSupport `Array#to_sentence`.
pub fn to_sentence(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [init @ .., last] => format!("{}, and {last}", init.join(", ")),
    }
}

/// The active repository interaction limit, when it applies to the actor
/// (`restricted_by_repository_checks`,
/// packages/pull_requests/app/models/interaction_ban_validation.rb:50-72).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InteractionLimit {
    SockpuppetDisallowed,
    ContributorsOnly,
    CollaboratorsOnly,
}

impl InteractionLimit {
    pub fn message(self) -> &'static str {
        match self {
            Self::SockpuppetDisallowed => {
                "could not be created. Interactions on this repository have been restricted from new users."
            }
            Self::ContributorsOnly => {
                "could not be created. Interactions on this repository have been restricted to prior contributors only."
            }
            Self::CollaboratorsOnly => {
                "could not be created. Interactions on this repository have been restricted to collaborators only."
            }
        }
    }
}

/// Facts the write validations read from other domains. The caller resolves
/// them for the acting user (`modifying_user`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WriteFacts {
    /// `modifying_user.mannequin?`: skips the lock and authorization checks
    /// (cc.rb:600, :709).
    pub actor_is_mannequin: bool,
    /// The commit exists and `!commit.can_comment?(modifying_user)`
    /// (cc.rb:599-604; `Commit#can_comment?`,
    /// packages/commits/app/models/commit.rb:1351-1358). See [`can_comment`].
    pub commit_locked_for_actor: bool,
    /// `ContentAuthorizer` errors for the operation, in priority order.
    pub content: Vec<ContentDenial>,
    /// Create only: the author is blocked by the repository owner or the
    /// commit's committer or author (cc.rb:647-651).
    pub author_blocked: bool,
    /// An interaction limit that applies (public repository, actor cannot
    /// push and is not exempt). `None` when interaction limits are disabled.
    pub interaction_limit: Option<InteractionLimit>,
    /// The actor is under an interaction ban and not exempt; the value is
    /// `distance_of_time_in_words(now, expiry)`, such as `"about 1 hour"`
    /// (interaction_ban_validation.rb:39-47).
    pub suspended_for: Option<String>,
}

/// `Commit#can_comment?` (commit.rb:1351-1358): readable and unlocked, or
/// writable in an unarchived repository. `actor_is_user` is false for
/// anything that is not a `User`.
pub fn can_comment(actor_is_user: bool, readable: bool, commit_locked: bool, writable: bool, archived: bool) -> bool {
    (actor_is_user && readable && !commit_locked) || (writable && !archived)
}

/// Rails `blank?` for a string.
fn blank(s: &str) -> bool {
    s.chars().all(char::is_whitespace)
}

fn body_size(errs: &mut Vec<FieldError>, body: &str) {
    if body.len() > BODY_MAX_BYTES {
        errs.push(FieldError::new(
            "body",
            format!("is too long (maximum is {} characters)", BODY_MAX_BYTES / 4),
        ));
    }
}

/// The shared tail of both validation runs: the lock, then the content
/// authorization (cc.rb:53-54).
fn lock_and_authorization(errs: &mut Vec<FieldError>, f: &WriteFacts) {
    if f.commit_locked_for_actor && !f.actor_is_mannequin {
        errs.push(FieldError::new("commit_id", "has been locked"));
    }
    if !f.actor_is_mannequin && !f.content.is_empty() {
        errs.push(FieldError::new("base", content_error_messages(&f.content)));
    }
}

fn interaction(errs: &mut Vec<FieldError>, f: &WriteFacts) {
    if let Some(l) = f.interaction_limit {
        errs.push(FieldError::new("base", l.message()));
    }
    if let Some(d) = &f.suspended_for {
        errs.push(FieldError::new(
            "base",
            format!(
                "ability has been suspended for {d}. If you believe this is in error, please contact GitVault support"
            ),
        ));
    }
}

/// Create validations, in legacy order (cc.rb:49-56):
/// presence of `commit_id` and `body` ("can't be blank"), numericality of
/// `position` when present ("is not a number"), body bytesize, commit lock,
/// content authorization, blocked author, interaction limits.
pub fn validate_create(c: &NewCommitComment, f: &WriteFacts) -> Result<(), Vec<FieldError>> {
    let mut errs = Vec::new();
    if c.commit_id.as_deref().is_none_or(blank) {
        errs.push(FieldError::new("commit_id", "can't be blank"));
    }
    let body = c.body.as_deref().unwrap_or("");
    if blank(body) {
        errs.push(FieldError::new("body", "can't be blank"));
    }
    if c.position == PositionInput::NotANumber {
        errs.push(FieldError::new("position", "is not a number"));
    }
    body_size(&mut errs, body);
    lock_and_authorization(&mut errs, f);
    if f.author_blocked {
        errs.push(FieldError::new("user", "is blocked"));
    }
    interaction(&mut errs, f);
    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs)
    }
}

/// Update validations for `update_body` (cc.rb:49-57): body presence, size
/// (only when changed, `BytesizeValidator`), lock, content authorization,
/// and the editor's interaction ability when the body changed.
pub fn validate_update(current: &CommitComment, body: &str, f: &WriteFacts) -> Result<(), Vec<FieldError>> {
    let mut errs = Vec::new();
    if blank(body) {
        errs.push(FieldError::new("body", "can't be blank"));
    }
    let changed = body != current.body;
    if changed {
        body_size(&mut errs, body);
    }
    lock_and_authorization(&mut errs, f);
    if changed {
        interaction(&mut errs, f);
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs)
    }
}

/// The attributes as saved: `path=` stores blank as nil (cc.rb:208-210) and
/// `clear_blank_path_line` drops `line` and `position` without a path
/// (cc.rb:653-659).
pub fn normalized(c: &NewCommitComment) -> (Option<String>, Option<i64>, Option<i64>) {
    let path = c.path.clone().filter(|p| !blank(p));
    let position = match c.position {
        PositionInput::Number(n) => Some(n),
        _ => None,
    };
    if path.is_none() {
        (None, None, None)
    } else {
        (path, position, c.line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> RepoId {
        RepoId::new(1).unwrap()
    }

    fn new(body: Option<&str>) -> NewCommitComment {
        NewCommitComment {
            repo: repo(),
            user: UserId(7),
            commit_id: Some("a".repeat(40)),
            body: body.map(str::to_owned),
            path: None,
            position: PositionInput::Absent,
            line: None,
        }
    }

    fn msgs(e: Vec<FieldError>) -> Vec<String> {
        e.iter().map(FieldError::full_message).collect()
    }

    #[test]
    fn create_messages_in_legacy_order() {
        let mut c = new(Some("  "));
        c.commit_id = None;
        c.position = PositionInput::NotANumber;
        let f = WriteFacts {
            commit_locked_for_actor: true,
            content: vec![ContentDenial::RepoArchived, ContentDenial::RepoLocked],
            author_blocked: true,
            interaction_limit: Some(InteractionLimit::CollaboratorsOnly),
            suspended_for: Some("about 1 hour".into()),
            ..WriteFacts::default()
        };
        assert_eq!(
            msgs(validate_create(&c, &f).unwrap_err()),
            vec![
                "Commit id can't be blank",
                "Body can't be blank",
                "Position is not a number",
                "Commit id has been locked",
                "Repository was archived so is read-only and repository has been locked for migration",
                "User is blocked",
                "could not be created. Interactions on this repository have been restricted to collaborators only.",
                "ability has been suspended for about 1 hour. If you believe this is in error, please contact GitVault support",
            ]
        );
    }

    #[test]
    fn mannequins_skip_lock_and_authorization() {
        let f = WriteFacts {
            actor_is_mannequin: true,
            commit_locked_for_actor: true,
            content: vec![ContentDenial::RepoArchived],
            ..WriteFacts::default()
        };
        assert!(validate_create(&new(Some("hi")), &f).is_ok());
    }

    #[test]
    fn body_size_only_when_changed_on_update() {
        let big = "x".repeat(BODY_MAX_BYTES + 1);
        let c = CommitComment {
            id: CommitCommentId(1),
            repo: repo(),
            user: Some(UserId(7)),
            commit_id: "a".repeat(40),
            body: big.clone(),
            path: None,
            position: None,
            line: None,
            created_at: 0,
            updated_at: 0,
            user_hidden: false,
        };
        assert!(validate_update(&c, &big, &WriteFacts::default()).is_ok());
        let longer = format!("{big}y");
        assert_eq!(
            msgs(validate_update(&c, &longer, &WriteFacts::default()).unwrap_err()),
            vec!["Body is too long (maximum is 65536 characters)"]
        );
        let f = WriteFacts { suspended_for: Some("2 days".into()), ..WriteFacts::default() };
        assert!(validate_update(&c, &big, &f).is_ok(), "interaction is checked only when the body changes");
    }

    #[test]
    fn path_rules() {
        let mut c = new(Some("x"));
        c.path = Some("".into());
        c.position = PositionInput::Number(3);
        c.line = Some(4);
        assert_eq!(normalized(&c), (None, None, None));
        c.path = Some("a.rb".into());
        assert_eq!(normalized(&c), (Some("a.rb".into()), Some(3), Some(4)));
    }

    #[test]
    fn sentences_and_denials() {
        assert_eq!(to_sentence(&["a".into(), "b".into(), "c".into()]), "a, b, and c");
        assert_eq!(
            content_denials(ContentOperation::Delete, true, true, false),
            vec![ContentDenial::RepoArchived]
        );
        assert_eq!(
            content_error_messages(&[ContentDenial::EmailVerificationRequired]),
            "At least one email address must be verified to do that"
        );
    }

    #[test]
    fn visibility_and_fragment() {
        let mut c = CommitComment {
            id: CommitCommentId(9),
            repo: repo(),
            user: Some(UserId(7)),
            commit_id: "a".repeat(40),
            body: "b".into(),
            path: Some("p".into()),
            position: Some(1),
            line: None,
            created_at: 0,
            updated_at: 0,
            user_hidden: true,
        };
        assert_eq!(c.url_fragment(), "r9");
        assert!(c.hidden_from(None));
        assert!(c.hidden_from(Some(UserId(8))));
        assert!(!c.hidden_from(Some(UserId(7))));
        c.position = None;
        assert_eq!(c.url_fragment(), "commitcomment-9");
        assert!(can_comment(true, true, false, false, true));
        assert!(!can_comment(true, true, true, true, true));
    }
}
