//! The archive command: codeload URLs, archive names and prefixes.
//!
//! Ported from `packages/git/app/models/git_repository/archive_command.rb`
//! (`ArchiveCommand`) and `legacy_archive_command.rb`
//! (`LegacyArchiveCommand`), which the API always uses: the API asks for
//! `legacy.tar.gz` and `legacy.zip` (`app/api/repository_contents.rb:350,362`,
//! `Repository::ArchiveCommandDependency#archive_command`).

use gitvault_core::ports::RefEntry;

/// The two archive kinds the API links to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiveFormat {
    /// `legacy.tar.gz`.
    TarGz,
    /// `legacy.zip`.
    Zip,
}

impl ArchiveFormat {
    /// `LegacyArchiveCommand#codeload_type` (`legacy_archive_command.rb:6`).
    pub fn codeload_type(self) -> &'static str {
        match self {
            Self::TarGz => "legacy.tar.gz",
            Self::Zip => "legacy.zip",
        }
    }

    /// `@type` once `legacy.` is stripped (`archive_command_dependency.rb`).
    pub fn ext(self) -> &'static str {
        match self {
            Self::TarGz => "tar.gz",
            Self::Zip => "zip",
        }
    }

    /// `ArchiveCommand#to_hash[:mime_type]` (`archive_command.rb:125`).
    pub fn mime_type(self) -> &'static str {
        match self {
            Self::TarGz => "application/x-gzip",
            Self::Zip => "application/zip",
        }
    }

    /// The `git archive --format` value.
    pub fn git_format(self) -> &'static str {
        self.ext()
    }

    /// The `alt_prefix` segment (`repository_contents.rb:350,362`).
    pub fn api_name(self) -> &'static str {
        match self {
            Self::TarGz => "tarball",
            Self::Zip => "zipball",
        }
    }
}

/// `ArchiveCommand::TOKEN_EXPIRATION` (`archive_command.rb:25`): 5 minutes.
pub const TOKEN_EXPIRATION_SECS: i64 = 300;

/// `ArchiveCommand.token_scope` (`archive_command.rb:29`) for a repository,
/// whose `token_scope` is `name_with_owner` (`repository.rb:1191`).
pub fn token_scope(owner: &str, name: &str) -> String {
    format!("Repository:Archive:{owner}/{name}")
}

/// `UrlHelper.escape_path` (`app/helpers/url_helper.rb:70`): every byte
/// outside `[a-zA-Z0-9-_!.*'()]` is `%XX`.
pub fn escape_path(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || b"-_!.*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `UrlHelper.escape_branch` (`url_helper.rb:106`): `escape_path`, then
/// `/` and `:` are put back.
pub fn escape_branch(s: &str) -> String {
    escape_path(s).replace("%2F", "/").replace("%3A", ":")
}

/// `ArchiveCommand#codeload_url` (`archive_command.rb:95-112`) without the
/// token: `<codeload>/<owner>/<name>/<type>/<escaped commitish>`.
pub fn codeload_url(codeload_base: &str, owner: &str, name: &str, format: ArchiveFormat, commitish: &str) -> String {
    format!("{codeload_base}/{owner}/{name}/{}/{}", format.codeload_type(), escape_branch(commitish))
}

/// The outcome of `ArchiveCommand.find_a_single_ref` (`archive_command.rb:52`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SingleRef {
    Found(String),
    NotFound,
    /// `RefnameConflictError`: the qualified names of every ref with that
    /// short name.
    Ambiguous(Vec<String>),
}

/// The short name GitRPC gives a branch or tag (`Ref#name`). Other refs are
/// not part of `repo.refs`.
fn short_name(full: &str) -> Option<&str> {
    full.strip_prefix("refs/heads/").or_else(|| full.strip_prefix("refs/tags/"))
}

/// `find_a_single_ref`: a full name is looked up as is; a short name must
/// match exactly one branch or tag. `refs` is every ref of the repository.
pub fn find_a_single_ref(refs: &[RefEntry], rev: &str) -> SingleRef {
    if rev.starts_with("refs/") {
        return match refs.iter().find(|r| r.name.as_str() == rev) {
            Some(r) => SingleRef::Found(r.name.as_str().to_owned()),
            None => SingleRef::NotFound,
        };
    }
    let variants: Vec<String> =
        refs.iter().filter(|r| short_name(r.name.as_str()) == Some(rev)).map(|r| r.name.as_str().to_owned()).collect();
    match variants.len() {
        0 => SingleRef::NotFound,
        1 => SingleRef::Found(variants.into_iter().next().expect("one")),
        _ => SingleRef::Ambiguous(variants),
    }
}

/// `repo.refs.find(rev)`: a full name, or a branch then tag short name.
pub fn ref_exists(refs: &[RefEntry], rev: &str) -> bool {
    refs.iter().any(|r| {
        let n = r.name.as_str();
        n == rev || n.strip_prefix("refs/heads/") == Some(rev) || n.strip_prefix("refs/tags/") == Some(rev)
    })
}

/// The `gsub` pair shared by `dist_tag` and `LegacyArchiveCommand#tag`
/// (`legacy_archive_command.rb:22-23`): characters outside
/// `[a-zA-Z0-9-_.]` become `-`, then runs of `-` collapse.
pub fn sanitize_tag(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let c = if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '-' };
        if c == '-' && out.ends_with('-') {
            continue;
        }
        out.push(c);
    }
    out
}

/// Abbreviation length: 7 for public repositories, 40 otherwise
/// (`legacy_archive_command.rb:15,33,75`).
pub fn abbrev_len(public: bool) -> usize {
    if public {
        7
    } else {
        40
    }
}

/// `LegacyArchiveCommand#fallback_tag_name` (`legacy_archive_command.rb:74`).
pub fn fallback_tag_name(commitish: &str, commit_oid: &str, public: bool) -> String {
    let n = abbrev_len(public).min(commit_oid.len());
    format!("{commitish}-{}", &commit_oid[..n])
}

/// `LegacyArchiveCommand#filename` (`legacy_archive_command.rb:10`).
/// `describe` is `recent_tag_name`, else the fallback is used.
pub fn legacy_filename(owner: &str, name: &str, describe: Option<&str>, fallback: &str, format: ArchiveFormat) -> String {
    let tag = sanitize_tag(describe.unwrap_or(fallback));
    format!("{owner}-{name}-{tag}.{}", format.ext())
}

/// `LegacyArchiveCommand#prefix` (`legacy_archive_command.rb:14`). `oid` is
/// `commitish_oid`: the tag object for an annotated tag's target, else the
/// commit.
pub fn legacy_prefix(owner: &str, name: &str, oid: &str, public: bool) -> String {
    let oid = if public { &oid[..7.min(oid.len())] } else { oid };
    format!("{owner}-{name}-{oid}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitvault_core::refs::{ObjectType, Oid, RefName};

    fn entry(name: &str) -> RefEntry {
        RefEntry {
            name: RefName::new(name).unwrap(),
            oid: Oid::new("1111111111111111111111111111111111111111").unwrap(),
            object_type: ObjectType::Commit,
        }
    }

    #[test]
    fn escapes_like_url_helper() {
        assert_eq!(escape_branch("a +b/c"), "a%20%2Bb/c");
        assert_eq!(escape_branch("person:feature/#23-skidoo"), "person:feature/%2323-skidoo");
        assert_eq!(escape_branch(""), "");
    }

    #[test]
    fn single_ref_rules() {
        let refs = [entry("refs/heads/main"), entry("refs/heads/v1"), entry("refs/tags/v1"), entry("refs/pull/1/head")];
        assert_eq!(find_a_single_ref(&refs, "main"), SingleRef::Found("refs/heads/main".into()));
        assert_eq!(
            find_a_single_ref(&refs, "v1"),
            SingleRef::Ambiguous(vec!["refs/heads/v1".into(), "refs/tags/v1".into()])
        );
        assert_eq!(find_a_single_ref(&refs, "refs/pull/1/head"), SingleRef::Found("refs/pull/1/head".into()));
        assert_eq!(find_a_single_ref(&refs, "refs/heads/nope"), SingleRef::NotFound);
        assert_eq!(find_a_single_ref(&refs, "1/head"), SingleRef::NotFound);
        assert!(ref_exists(&refs, "main") && !ref_exists(&refs, "nope"));
    }

    #[test]
    fn names() {
        assert_eq!(sanitize_tag("v1.0/rc 1++x"), "v1.0-rc-1-x");
        let oid = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(fallback_tag_name("main", oid, true), "main-0123456");
        assert_eq!(legacy_filename("octo", "hello", Some("v1-2-gabc"), "x", ArchiveFormat::Zip), "octo-hello-v1-2-gabc.zip");
        assert_eq!(legacy_prefix("octo", "hello", oid, true), "octo-hello-0123456");
        assert_eq!(legacy_prefix("octo", "hello", oid, false), format!("octo-hello-{oid}"));
        assert_eq!(
            codeload_url("https://codeload.example", "octo", "hello", ArchiveFormat::TarGz, "refs/heads/a b"),
            "https://codeload.example/octo/hello/legacy.tar.gz/refs/heads/a%20b"
        );
    }
}
