//! Build limits and the build failures users see.

use std::time::Duration;

/// Limits of one build. Every limit is checked from the tree listing (git
/// reports blob sizes without inflating them) before any file is read, so
/// an oversized or highly compressible tree is refused without being
/// unpacked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildLimits {
    /// Largest published site, in bytes (sum of the published files).
    pub max_site_bytes: u64,
    /// Most published files.
    pub max_files: u64,
    /// Largest published file, in bytes.
    pub max_file_bytes: u64,
    /// Longest build (listing, reading and storing files).
    pub timeout: Duration,
}

impl Default for BuildLimits {
    /// 1 GiB sites (the documented Pages limit; legacy configures the
    /// builder with `pages_site_size_limit`, 10 GiB), 100,000 files, 100 MiB
    /// per file (the push limit for one file) and 11 minutes, legacy's
    /// `page-build` timeout (`builder.rb`).
    fn default() -> Self {
        Self {
            max_site_bytes: 1024 * 1024 * 1024,
            max_files: 100_000,
            max_file_bytes: 100 * 1024 * 1024,
            timeout: Duration::from_secs(11 * 60),
        }
    }
}

/// Why a build failed. [`BuildFailure::message`] is what the build's
/// `error.message` shows; system failures never leak internal details
/// (legacy `report_error_to_user` passes only its own messages through).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildFailure {
    /// The build ran past [`BuildLimits::timeout`].
    Timeout,
    /// The published files add up to more than the limit.
    SiteTooLarge { limit: u64 },
    /// More files than the limit (or a tree too large to list).
    TooManyFiles { limit: u64 },
    /// One file is larger than the limit.
    FileTooLarge { path: String, limit: u64 },
    /// A symbolic link that does not name a file inside the site.
    Symlink { path: String },
    /// The configured source directory is not in the commit.
    MissingSourceDirectory { dir: String },
    /// A newer build of the same site was activated first.
    Superseded,
    /// The deployment was cancelled while the build ran.
    Cancelled,
    /// Storage, git or another internal failure.
    System,
}

impl BuildFailure {
    /// Legacy `Builder::BuildTimeout` message (`builder.rb`).
    pub const TIMEOUT_MESSAGE: &'static str = "Page build timed out. Please try again later.";
    /// Legacy generic message (`report_error_to_user`, `Page#fail_build`).
    pub const SYSTEM_MESSAGE: &'static str = "Page build failed.";

    /// The message recorded on the build.
    ///
    /// # Returns
    /// The user-facing text. File names are quoted with Rust escapes, so a
    /// name cannot inject markup or line breaks.
    pub fn message(&self) -> String {
        match self {
            BuildFailure::Timeout => Self::TIMEOUT_MESSAGE.into(),
            BuildFailure::SiteTooLarge { limit } => {
                format!("The site is larger than the maximum published site size of {limit} bytes.")
            }
            BuildFailure::TooManyFiles { limit } => format!("The site has more than the maximum of {limit} files."),
            BuildFailure::FileTooLarge { path, limit } => {
                format!("The file {path:?} is larger than the maximum file size of {limit} bytes.")
            }
            BuildFailure::Symlink { path } => {
                format!("The symbolic link {path:?} targets a file which does not exist within your site source.")
            }
            BuildFailure::MissingSourceDirectory { dir } => {
                format!("The source directory {dir:?} does not exist in the published commit.")
            }
            BuildFailure::Superseded => "Page build was superseded by a newer build.".into(),
            BuildFailure::Cancelled | BuildFailure::System => Self::SYSTEM_MESSAGE.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages() {
        assert_eq!(BuildFailure::Timeout.message(), "Page build timed out. Please try again later.");
        assert_eq!(BuildFailure::System.message(), "Page build failed.");
        let m = BuildFailure::Symlink { path: "a\nb".into() }.message();
        assert!(m.contains("\"a\\nb\""), "{m}");
    }
}
