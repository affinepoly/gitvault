//! `GitVault::Migrator::SchemaVersion` (`lib/github/migrator/schema_version.rb`).

/// The first version of gh-migrator.
pub const INITIAL_RELEASE: &str = "1.0.0";
/// Correctly includes wikis.
pub const WIKI: &str = "1.0.1";
/// The archive includes attachments.
pub const ATTACHABLE: &str = "1.1.0";
/// The archive may include `urls.json` for the URL translator.
pub const URL_TRANSLATION: &str = "1.2.0";

pub const VERSIONS: [&str; 4] = [INITIAL_RELEASE, WIKI, ATTACHABLE, URL_TRANSLATION];

/// `can_import?`.
pub fn can_import(version: &str) -> bool {
    VERSIONS.contains(&version)
}

/// `can_translate_urls?`.
pub fn can_translate_urls(version: &str) -> bool {
    version == URL_TRANSLATION
}

/// `for_export`: as low as possible, so more destinations can import it.
pub fn for_export(has_attachments: bool) -> &'static str {
    if has_attachments {
        ATTACHABLE
    } else {
        WIKI
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(can_import("1.0.0") && can_import("1.2.0"));
        assert!(!can_import("2.0.0"));
        assert!(can_translate_urls("1.2.0") && !can_translate_urls("1.1.0"));
        assert_eq!(for_export(true), "1.1.0");
        assert_eq!(for_export(false), "1.0.1");
    }
}
