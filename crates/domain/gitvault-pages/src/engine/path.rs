//! Paths inside a published site.

use std::fmt;

/// A validated path of a file in a site: relative, `/`-separated, no empty,
/// `.` or `..` component, no control character, backslash or NUL, no
/// replacement character (a name that was not UTF-8 in git), at most
/// [`SitePath::MAX_COMPONENT`] bytes per component and [`SitePath::MAX_LEN`]
/// bytes in all.
///
/// Every stored and served path goes through [`SitePath::parse`], so a tree
/// entry or a request can never name something outside the site, and a
/// manifest line can never be split by a newline in a file name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SitePath(String);

/// Why a path was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathError {
    /// Empty, or an empty component (leading, trailing or doubled `/`).
    Empty,
    /// A `.` or `..` component.
    Traversal,
    /// A control character, backslash, NUL or replacement character.
    BadCharacter,
    /// Longer than the limits.
    TooLong,
}

impl SitePath {
    /// Longest accepted path, in bytes.
    pub const MAX_LEN: usize = 1024;
    /// Longest accepted component, in bytes.
    pub const MAX_COMPONENT: usize = 255;

    /// Validates a path.
    ///
    /// # Parameters:
    /// - `raw`: the path, relative to the site root, without a leading `/`.
    ///
    /// # Returns
    /// The path.
    ///
    /// # Errors
    /// [`PathError`] when a rule of [`SitePath`] is broken.
    pub fn parse(raw: &str) -> Result<Self, PathError> {
        if raw.is_empty() {
            return Err(PathError::Empty);
        }
        if raw.len() > Self::MAX_LEN {
            return Err(PathError::TooLong);
        }
        for component in raw.split('/') {
            match component {
                "" => return Err(PathError::Empty),
                "." | ".." => return Err(PathError::Traversal),
                c if c.len() > Self::MAX_COMPONENT => return Err(PathError::TooLong),
                c if c.chars().any(|ch| ch.is_control() || ch == '\\' || ch == '\u{fffd}') => {
                    return Err(PathError::BadCharacter)
                }
                _ => {}
            }
        }
        Ok(Self(raw.to_owned()))
    }

    /// The path as text.
    ///
    /// # Returns
    /// The path, without a leading `/`.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The last component.
    ///
    /// # Returns
    /// The file name.
    pub fn file_name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or(&self.0)
    }

    /// The directory holding the file.
    ///
    /// # Returns
    /// The parent path without a trailing `/`, empty at the root.
    pub fn parent(&self) -> &str {
        self.0.rsplit_once('/').map_or("", |(dir, _)| dir)
    }

    /// The components.
    ///
    /// # Returns
    /// An iterator over the components, root first.
    pub fn components(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }

    /// Resolves a symbolic link target against the link's directory, inside
    /// the site only.
    ///
    /// # Parameters:
    /// - `dir`: the directory of the link (`""` at the root).
    /// - `target`: the link's content.
    ///
    /// # Returns
    /// The path the link names, or `None` when the target is absolute,
    /// climbs above the site root, or is not a valid [`SitePath`].
    pub fn resolve_link(dir: &str, target: &str) -> Option<Self> {
        if target.starts_with('/') || target.is_empty() {
            return None;
        }
        let mut parts: Vec<&str> = dir.split('/').filter(|c| !c.is_empty()).collect();
        for component in target.split('/') {
            match component {
                "" | "." => {}
                ".." => {
                    parts.pop()?;
                }
                c => parts.push(c),
            }
        }
        Self::parse(&parts.join("/")).ok()
    }
}

impl fmt::Display for SitePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_plain_paths() {
        for p in ["index.html", "a/b/c.css", ".nojekyll", "_config.yml", "dir with space/é.html"] {
            assert_eq!(SitePath::parse(p).map(|s| s.as_str().to_owned()), Ok(p.to_owned()));
        }
    }

    #[test]
    fn refuses_traversal_and_bad_names() {
        assert_eq!(SitePath::parse(""), Err(PathError::Empty));
        assert_eq!(SitePath::parse("/etc/passwd"), Err(PathError::Empty));
        assert_eq!(SitePath::parse("a//b"), Err(PathError::Empty));
        assert_eq!(SitePath::parse("a/"), Err(PathError::Empty));
        assert_eq!(SitePath::parse("../x"), Err(PathError::Traversal));
        assert_eq!(SitePath::parse("a/./b"), Err(PathError::Traversal));
        assert_eq!(SitePath::parse("a/..\\b"), Err(PathError::BadCharacter));
        assert_eq!(SitePath::parse("evil\nname"), Err(PathError::BadCharacter));
        assert_eq!(SitePath::parse("tab\there"), Err(PathError::BadCharacter));
        assert_eq!(SitePath::parse("c1\u{85}"), Err(PathError::BadCharacter));
        assert_eq!(SitePath::parse("lossy\u{fffd}"), Err(PathError::BadCharacter));
        assert_eq!(SitePath::parse(&"a".repeat(256)), Err(PathError::TooLong));
        assert_eq!(SitePath::parse(&"a/".repeat(600)), Err(PathError::TooLong));
    }

    #[test]
    fn links_resolve_inside_the_site_only() {
        let r = |dir, t| SitePath::resolve_link(dir, t).map(|p| p.as_str().to_owned());
        assert_eq!(r("", "index.html"), Some("index.html".into()));
        assert_eq!(r("a/b", "../c.txt"), Some("a/c.txt".into()));
        assert_eq!(r("a", "./x/../y"), Some("a/y".into()));
        assert_eq!(r("a", "../../etc/passwd"), None);
        assert_eq!(r("", "../secret"), None);
        assert_eq!(r("a", "/etc/passwd"), None);
        assert_eq!(r("a", ""), None);
        assert_eq!(r("", "a\nb"), None);
    }
}
