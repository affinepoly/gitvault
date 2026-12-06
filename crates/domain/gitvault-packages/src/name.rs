//! Package naming rules.
//!
//! The name grammar of each ecosystem (npm scopes, Maven coordinates, OCI
//! repository names) is enforced by the registry protocols, which are not
//! ported (see [`crate::ports::RegistryProtocol`]). What the metadata layer
//! enforces is ported here.

/// Prefix of the name a deleted package or version is renamed to
/// (`"deleted_#{SecureRandom.uuid}"`, registry/package.rb:483,
/// package_version.rb:360).
pub const DELETED_PREFIX: &str = "deleted_";

/// `Registry::Package#normalize_name_characters` (registry/package.rb:395-402):
/// drop every character that is not `[[:word:]]`, `[[:blank:]]` or
/// `[[:punct:]]`, then `squish` (trim, and collapse whitespace runs to one
/// space).
///
/// `[[:punct:]]` is approximated as ASCII punctuation (Onigmo's ASCII
/// `[[:punct:]]`, which includes the symbols `$+<=>^`|~`); non-ASCII
/// punctuation is dropped here where legacy keeps it.
pub fn normalize(name: &str) -> String {
    let kept: String = name
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '_' || *c == ' ' || *c == '\t' || c.is_ascii_punctuation())
        .collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Validation errors on a package record, with legacy full messages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameError {
    /// `validates_presence_of :name`.
    Blank,
    /// `check_registry_package_name` (registry/package.rb:439-449): the
    /// owner already has a package of this type and name linked to another
    /// repository.
    TakenByAnotherRepository,
}

impl NameError {
    /// The ActiveRecord full message.
    pub fn full_message(&self) -> &'static str {
        match self {
            NameError::Blank => "Name can't be blank",
            NameError::TakenByAnotherRepository => "Registry package is already associated with another repository",
        }
    }

    /// The user-facing message of the publish path
    /// (`app/platform/mutations/create_package_version.rb:209`).
    pub fn user_safe_message(&self, name: &str) -> String {
        match self {
            NameError::Blank => self.full_message().to_owned(),
            NameError::TakenByAnotherRepository => {
                format!("Package \"{name}\" is already associated with another repository.")
            }
        }
    }
}

/// Validates a (normalized) name for a new v1 package.
pub fn validate(name: &str) -> Result<(), NameError> {
    if name.trim().is_empty() {
        return Err(NameError::Blank);
    }
    Ok(())
}

/// The name a deleted record gets: `deleted_<token>`.
pub fn deleted_name(token: &str) -> String {
    format!("{DELETED_PREFIX}{token}")
}

/// Whether `name` is the deleted name for restore `token`. The v1 registry
/// matches the whole name (`find_by(name: "deleted_#{token}")`,
/// packages.rb:868); the v2 path matches a substring
/// (`pkg.name.include?`, packages.rb:951).
pub fn matches_restore_token(name: &str, token: &str, substring: bool) -> bool {
    let want = deleted_name(token);
    if substring {
        name.contains(&want)
    } else {
        name == want
    }
}

/// The restore token of a deleted name (what follows `deleted_`).
pub fn restore_token(deleted: &str) -> Option<&str> {
    deleted.strip_prefix(DELETED_PREFIX)
}

/// `PackageRegistryHelper.formatted_package_name` (package_registry_helper.rb:47-51):
/// a container migrated from the Docker registry is named
/// `<repository>/<image>`; the repository prefix is dropped for display.
pub fn formatted(package_name: &str, repo_name: Option<&str>) -> String {
    match repo_name {
        Some(r) if !r.is_empty() => package_name.replace(&format!("{r}/"), ""),
        _ => package_name.to_owned(),
    }
}

/// The container name of a v1 Docker image after migration
/// (`"#{package.repository.name}/#{package_name}"`, packages.rb:486).
pub fn migrated_container_name(repo_name: &str, image: &str) -> String {
    format!("{repo_name}/{image}")
}

/// `string_param!` (packages.rb:1494-1503): a required path parameter must
/// match `\A\S+\z`.
pub fn is_present_param(s: &str) -> bool {
    !s.is_empty() && !s.chars().any(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_drops_controls_and_squishes() {
        assert_eq!(normalize("  my\u{0}pkg \n\t name  "), "mypkg name");
        assert_eq!(normalize("@scope/pkg-1.0_x"), "@scope/pkg-1.0_x");
        assert_eq!(normalize("caf\u{e9}"), "caf\u{e9}");
    }

    #[test]
    fn validation_messages() {
        assert_eq!(validate("  ").unwrap_err().full_message(), "Name can't be blank");
        assert_eq!(
            NameError::TakenByAnotherRepository.user_safe_message("x"),
            "Package \"x\" is already associated with another repository."
        );
        assert!(validate("ok").is_ok());
    }

    #[test]
    fn tokens_and_formatting() {
        let n = deleted_name("abc");
        assert_eq!(n, "deleted_abc");
        assert_eq!(restore_token(&n), Some("abc"));
        assert!(matches_restore_token("deleted_abc", "abc", false));
        assert!(!matches_restore_token("deleted_abcd", "abc", false));
        assert!(matches_restore_token("deleted_abcd", "abc", true));
        assert_eq!(formatted("repo/img", Some("repo")), "img");
        assert_eq!(formatted("repo/img", None), "repo/img");
        assert_eq!(migrated_container_name("repo", "img"), "repo/img");
        assert!(is_present_param("a"));
        assert!(!is_present_param("a b"));
        assert!(!is_present_param(""));
    }
}
