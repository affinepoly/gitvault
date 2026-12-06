//! Who can see and edit a wiki (`Repository::WikiDependency`,
//! `packages/wikis/app/models/repository/wiki_dependency.rb`, cited `WD`),
//! and the content checks before a write (`ContentAuthorizer::WikiAuthorizer`,
//! `Unsullied::Page.prevent_unwanted_edit!`, `page.rb:708`).

/// The repository columns and facts the wiki rules read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WikiSettings {
    /// `repositories.has_wiki`: the wiki feature is on.
    pub has_wiki: bool,
    /// `repositories.world_writable_wiki`: anyone may edit, not only pushers.
    pub world_writable_wiki: bool,
}

impl WikiSettings {
    /// `wiki_access_to_pushers` (WD): only pushers edit.
    pub fn access_to_pushers(&self) -> bool {
        !self.world_writable_wiki
    }

    /// `wiki_access_to_pushers=` (WD): `"0"` and false open the wiki.
    pub fn set_access_to_pushers(&mut self, only_for_pushers: bool) {
        self.world_writable_wiki = !only_for_pushers;
    }
}

/// What is known about the caller for one repository. `can_pull` and
/// `can_push` come from the core authorizer on the *parent* repository, so a
/// narrowing credential narrows wiki access too.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WikiAccess {
    /// A signed-in user (`user.is_a?(User)`), not anonymous and not a bot.
    pub signed_in_user: bool,
    pub can_pull: bool,
    pub can_push: bool,
}

/// `wiki_writable_by?` (WD): with an open wiki, any signed-in user of a
/// public repository, otherwise readers; with a closed wiki, pushers.
pub fn wiki_writable_by(s: &WikiSettings, repo_public: bool, a: &WikiAccess) -> bool {
    if s.world_writable_wiki {
        (repo_public && a.signed_in_user) || a.can_pull
    } else {
        a.can_push
    }
}

/// `wiki_world_writable?` (WD).
pub fn wiki_world_writable(s: &WikiSettings, repo_public: bool) -> bool {
    repo_public && s.world_writable_wiki
}

/// `show_wiki?` (WD): the wiki tab. Needs the feature and plan, then an open
/// wiki (the column, not the public check), write access, or existing pages.
pub fn show_wiki(s: &WikiSettings, plan_supports_wikis: bool, writable: bool, has_pages: bool) -> bool {
    if !(s.has_wiki && plan_supports_wikis) {
        return false;
    }
    s.world_writable_wiki || writable || has_pages
}

/// `WikisController` upsell when the plan lacks wikis on a private repository.
pub fn upgrade_message(plan_name: &str) -> String {
    format!("Upgrade to {plan_name} or make this repository public to enable this feature.")
}

/// A content operation (`ContentAuthorizer::VALID_OPERATIONS` plus `:revert`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WikiOperation {
    New,
    Create,
    Edit,
    Update,
    Delete,
    Destroy,
    Revert,
}

impl WikiOperation {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Create => "create",
            Self::Edit => "edit",
            Self::Update => "update",
            Self::Delete => "delete",
            Self::Destroy => "destroy",
            Self::Revert => "revert",
        }
    }

    /// `WikiAuthorizer.operations_requiring_verified_email`: the base list
    /// drops delete and destroy, the wiki list adds them back with revert,
    /// so every operation needs a verified email.
    pub fn requires_verified_email(self) -> bool {
        true
    }
}

/// The caller facts the content checks read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContentActor {
    pub id: u64,
    /// `actor.must_verify_email?`: verification is enforced and none is verified.
    pub must_verify_email: bool,
    pub spammy: bool,
    /// `user.blocked_by?(wiki.repository.owner)`.
    pub blocked_by_owner: bool,
    /// `user.has_primary_email?`
    pub has_primary_email: bool,
}

/// `ContentAuthorizationError::EmailVerificationRequired#message`
pub const EMAIL_VERIFICATION_REQUIRED: &str = "At least one email address must be verified to do that.";
/// `Page.prevent_blocked_edit!` (`page.rb:718`).
pub const BLOCKED_BY_OWNER: &str = "Users cannot edit repositories owned by users who have blocked them";
/// `PagesCollection#create`, `Page#update`, `#remove`, `#revert`.
pub const NO_PRIMARY_EMAIL: &str = "User has no primary email address";

/// `prevent_unwanted_edit!` (`page.rb:708`): blocked users first, then the
/// content authorizer's errors joined as `error_messages` does. The primary
/// email check that follows in every writer is [`check_primary_email`].
pub fn prevent_unwanted_edit(
    actor: &ContentActor,
    repo_owner_id: u64,
    op: WikiOperation,
    spam_checks_enabled: bool,
) -> Result<(), String> {
    if actor.blocked_by_owner {
        return Err(BLOCKED_BY_OWNER.into());
    }
    let mut errors: Vec<String> = Vec::new();
    if actor.must_verify_email && op.requires_verified_email() {
        errors.push(EMAIL_VERIFICATION_REQUIRED.into());
    }
    if spam_checks_enabled && actor.spammy && repo_owner_id != actor.id {
        errors.push(format!("Spammy users cannot {} wiki pages they don't own.", op.as_str()));
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(error_messages(&errors))
    }
}

/// `ContentAuthorizer#error_messages`: each message with a lowercase first
/// letter and no trailing period, joined by `Array#to_sentence`, then the
/// first letter upcased.
pub fn error_messages(errors: &[String]) -> String {
    let parts: Vec<String> = errors
        .iter()
        .map(|m| {
            let m = m.strip_suffix('.').unwrap_or(m);
            let mut c = m.chars();
            match c.next() {
                Some(f) if f.is_ascii_uppercase() => f.to_ascii_lowercase().to_string() + c.as_str(),
                _ => m.to_owned(),
            }
        })
        .collect();
    let sentence = match parts.len() {
        0 => String::new(),
        1 => parts[0].clone(),
        2 => format!("{} and {}", parts[0], parts[1]),
        n => format!("{}, and {}", parts[..n - 1].join(", "), parts[n - 1]),
    };
    let mut c = sentence.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => sentence,
    }
}

/// The primary email check in every writer.
pub fn check_primary_email(actor: &ContentActor) -> Result<(), String> {
    if actor.has_primary_email {
        Ok(())
    } else {
        Err(NO_PRIMARY_EMAIL.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open() -> WikiSettings {
        WikiSettings { has_wiki: true, world_writable_wiki: true }
    }

    #[test]
    fn writable_rules() {
        let anyone = WikiAccess { signed_in_user: true, ..Default::default() };
        let reader = WikiAccess { signed_in_user: true, can_pull: true, can_push: false };
        let pusher = WikiAccess { signed_in_user: true, can_pull: true, can_push: true };
        assert!(wiki_writable_by(&open(), true, &anyone));
        assert!(!wiki_writable_by(&open(), false, &anyone));
        assert!(wiki_writable_by(&open(), false, &reader));
        assert!(!wiki_writable_by(&open(), true, &WikiAccess::default()));
        let closed = WikiSettings { has_wiki: true, world_writable_wiki: false };
        assert!(!wiki_writable_by(&closed, true, &reader));
        assert!(wiki_writable_by(&closed, true, &pusher));
    }

    #[test]
    fn show_rules() {
        assert!(show_wiki(&open(), true, false, false));
        assert!(!show_wiki(&open(), false, true, true));
        let closed = WikiSettings { has_wiki: true, world_writable_wiki: false };
        assert!(!show_wiki(&closed, true, false, false));
        assert!(show_wiki(&closed, true, false, true));
        assert!(!show_wiki(&WikiSettings::default(), true, true, true));
        let mut s = WikiSettings::default();
        s.set_access_to_pushers(false);
        assert!(!s.access_to_pushers());
    }

    #[test]
    fn content_checks() {
        let a = ContentActor { id: 5, must_verify_email: true, spammy: true, ..Default::default() };
        assert_eq!(
            prevent_unwanted_edit(&a, 1, WikiOperation::Delete, true),
            Err("At least one email address must be verified to do that and spammy users cannot delete wiki pages they don't own".into())
        );
        assert_eq!(prevent_unwanted_edit(&a, 5, WikiOperation::Edit, false), Err("At least one email address must be verified to do that".into()));
        let blocked = ContentActor { blocked_by_owner: true, ..a };
        assert_eq!(prevent_unwanted_edit(&blocked, 1, WikiOperation::Edit, true), Err(BLOCKED_BY_OWNER.into()));
        assert_eq!(check_primary_email(&ContentActor::default()), Err(NO_PRIMARY_EMAIL.into()));
    }
}
