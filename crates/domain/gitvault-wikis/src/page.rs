//! Wiki pages: names, filenames and formats (`GitVault::Unsullied::Page`,
//! `lib/github/unsullied/page.rb`, and `PagesCollection`,
//! `lib/github/unsullied/pages_collection.rb`).

/// `PagesCollection::DEFAULT_PAGE_NAME`: the home page, matched case-insensitively.
pub const DEFAULT_PAGE_NAME: &str = "home";
/// `PagesCollection::PREVIEW_NAME`
pub const PREVIEW_NAME: &str = "_Preview";
/// `PagesCollection#create`: longest accepted title, in characters.
pub const MAX_TITLE_LENGTH: usize = 2_000;

/// A renderable markup format (`Page#format`, `PagesCollection::FORMAT_NAMES`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PageFormat {
    Markdown,
    Textile,
    Rdoc,
    Org,
    Creole,
    Rest,
    Asciidoc,
    Pod,
    /// Read-only: `.1`..`.9` man pages render but cannot be created.
    Roff,
    Mediawiki,
}

impl PageFormat {
    /// The formats a page can be created or saved in, in `FORMAT_NAMES` order.
    pub const EDITABLE: [PageFormat; 9] = [
        Self::Markdown,
        Self::Textile,
        Self::Rdoc,
        Self::Org,
        Self::Creole,
        Self::Rest,
        Self::Asciidoc,
        Self::Mediawiki,
        Self::Pod,
    ];

    /// The symbol name (`:markdown`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Markdown => "markdown",
            Self::Textile => "textile",
            Self::Rdoc => "rdoc",
            Self::Org => "org",
            Self::Creole => "creole",
            Self::Rest => "rest",
            Self::Asciidoc => "asciidoc",
            Self::Pod => "pod",
            Self::Roff => "roff",
            Self::Mediawiki => "mediawiki",
        }
    }

    /// An editable format by symbol name (`FORMAT_NAMES[fmt.to_sym]`).
    pub fn parse(s: &str) -> Option<Self> {
        Self::EDITABLE.into_iter().find(|f| f.as_str() == s)
    }

    /// `FORMAT_NAMES` display names.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Markdown => "Markdown",
            Self::Textile => "Textile",
            Self::Rdoc => "RDoc",
            Self::Org => "Org-mode",
            Self::Creole => "Creole",
            Self::Rest => "reStructuredText",
            Self::Asciidoc => "AsciiDoc",
            Self::Mediawiki => "MediaWiki",
            Self::Pod => "Pod",
            Self::Roff => "Roff",
        }
    }

    /// `Page.format_to_extension`. `None` for roff, which has no write extension.
    pub fn extension(self) -> Option<&'static str> {
        Some(match self {
            Self::Markdown => "md",
            Self::Textile => "textile",
            Self::Rdoc => "rdoc",
            Self::Org => "org",
            Self::Creole => "creole",
            Self::Rest => "rest",
            Self::Asciidoc => "asciidoc",
            Self::Pod => "pod",
            Self::Mediawiki => "mediawiki",
            Self::Roff => return None,
        })
    }

    /// `Page#format`: the format of a filename by extension, case-insensitive.
    pub fn from_filename(filename: &str) -> Option<Self> {
        let ext = extname(filename).to_lowercase();
        let ext = ext.strip_prefix('.')?;
        Some(match ext {
            "md" | "mkd" | "mkdn" | "mdown" | "markdown" => Self::Markdown,
            "textile" => Self::Textile,
            "rdoc" => Self::Rdoc,
            "org" => Self::Org,
            "creole" => Self::Creole,
            "rst" | "rest" => Self::Rest,
            "asciidoc" => Self::Asciidoc,
            "pod" => Self::Pod,
            "wiki" | "mediawiki" => Self::Mediawiki,
            e if e.len() == 1 && e.chars().all(|c| c.is_ascii_digit()) => Self::Roff,
            // `.rst.txt` / `.rest.txt`: File.extname is `.txt`, which is not a format.
            _ => return None,
        })
    }
}

/// Ruby `File.extname`: the last `.ext` of the basename, unless the name
/// starts with the only dot or ends with a dot.
pub fn extname(path: &str) -> &str {
    let base = basename(path);
    match base.rfind('.') {
        Some(0) | None => "",
        Some(i) if i == base.len() - 1 => "",
        Some(i) => &base[i..],
    }
}

/// Ruby `File.basename`.
pub fn basename(path: &str) -> &str {
    let p = path.trim_end_matches('/');
    p.rsplit('/').next().unwrap_or(p)
}

/// `Page.bare_name`: the basename without its extension.
pub fn bare_name(path: &str) -> &str {
    let base = basename(path);
    let ext = extname(base);
    &base[..base.len() - ext.len()]
}

/// `Page.stripped_name`: the bare name with `-` read as spaces.
pub fn stripped_name(path: &str) -> String {
    bare_name(path).replace('-', " ")
}

/// `Page.cname`: whitespace, `/`, `<`, `>` and `+` replaced by `sub`.
pub fn cname(name: &str, sub: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_whitespace() || matches!(c, '/' | '<' | '>' | '+') {
            out.push_str(sub);
        } else {
            out.push(c);
        }
    }
    out
}

/// `Page.to_param`: the URL name of a page path.
pub fn to_param(path: &str) -> String {
    cname(bare_name(path), "-")
}

/// `VALID_WIKI_PAGE` (`page.rb:14`): a renderable page filename.
pub fn valid_page_name(filename: &str) -> bool {
    let lower = filename.to_lowercase();
    let Some((stem, _)) = lower.split_once('.') else { return false };
    if stem.is_empty() {
        return false;
    }
    const EXTS: [&str; 17] = [
        "md", "mkd", "mkdn", "mdown", "markdown", "textile", "rdoc", "org", "creole", "rst", "rest", "rst.txt",
        "rest.txt", "asciidoc", "pod", "wiki", "mediawiki",
    ];
    // `^(.+)\.(ext)$`: the greedy stem means any suffix after some dot.
    EXTS.iter().any(|e| lower.len() > e.len() + 1 && lower.ends_with(&format!(".{e}")))
}

/// `WIKI_SIDEBAR` (`/\_sidebar/i`): anywhere in the name.
pub fn is_sidebar(filename: &str) -> bool {
    filename.to_lowercase().contains("_sidebar")
}

/// `WIKI_FOOTER` (`/\_footer/i`).
pub fn is_footer(filename: &str) -> bool {
    filename.to_lowercase().contains("_footer")
}

/// `PagesCollection#special_page?`: names starting with `_`.
pub fn special_page(name: &str) -> bool {
    name.starts_with('_')
}

/// `Page.treat_special_characters_for_saving`: user hyphens become the
/// Unicode hyphen (U+2010) so they survive the `-` to space reading, then
/// [`cname`] with `-`.
pub fn treat_special_characters_for_saving(name: &str) -> String {
    cname(&name.replace('-', "\u{2010}"), "-")
}

/// `Page.make_filename`
pub fn make_filename(name: &str, format: PageFormat) -> String {
    format!("{name}.{}", format.extension().unwrap_or("md"))
}

/// `Page.normalize_newlines`: CRLF to LF, unless the old content used CRLF.
pub fn normalize_newlines(data: &str, old: Option<&str>) -> String {
    if old.is_some_and(|o| o.contains("\r\n")) {
        data.to_owned()
    } else {
        data.replace("\r\n", "\n")
    }
}

/// `PagesCollection#name_match?`: `name` matches the page's bare name with
/// either `_` or `-` standing for the replaced characters, case-insensitively.
pub fn name_match(name: &str, page_path: &str) -> bool {
    let wanted = cname(name, "-").to_lowercase();
    let base = bare_name(page_path);
    ["_", "-"].iter().any(|sub| cname(base, sub).to_lowercase() == wanted)
}

/// A page found in the wiki tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WikiPage {
    /// Full path in the wiki repository, such as `docs/Some-Page.md`.
    pub path: String,
    /// The blob id.
    pub oid: String,
    /// The commit the page was read from (`revision_oid`).
    pub revision: Option<String>,
}

impl WikiPage {
    /// `Page#name`: `Some-Page` for `Some-Page.md`.
    pub fn name(&self) -> &str {
        bare_name(&self.path)
    }

    /// `Page#title`: `Some Page`.
    pub fn title(&self) -> String {
        stripped_name(&self.path).trim().to_owned()
    }

    /// `Page#filename`
    pub fn filename(&self) -> &str {
        basename(&self.path)
    }

    /// `Page#dirname`: `""` at the root.
    pub fn dirname(&self) -> &str {
        match self.path.rfind('/') {
            Some(i) => &self.path[..i],
            None => "",
        }
    }

    pub fn format(&self) -> Option<PageFormat> {
        PageFormat::from_filename(self.filename())
    }

    pub fn to_param(&self) -> String {
        to_param(&self.path)
    }

    /// `Page#default?`: the home page.
    pub fn is_default(&self) -> bool {
        self.name().eq_ignore_ascii_case(DEFAULT_PAGE_NAME)
    }

    /// `Page#rename?`: whether saving under `new_filename` moves the file.
    pub fn is_rename(&self, new_filename: &str) -> bool {
        cname(new_filename, "-") != self.filename() && new_filename != self.filename()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_titles() {
        let p = WikiPage { path: "docs/Some-Page.md".into(), oid: "x".into(), revision: None };
        assert_eq!(p.name(), "Some-Page");
        assert_eq!(p.title(), "Some Page");
        assert_eq!(p.filename(), "Some-Page.md");
        assert_eq!(p.dirname(), "docs");
        assert_eq!(p.format(), Some(PageFormat::Markdown));
        assert_eq!(p.to_param(), "Some-Page");
    }

    #[test]
    fn saving_names() {
        assert_eq!(treat_special_characters_for_saving("My page/one+two"), "My-page-one-two");
        assert_eq!(treat_special_characters_for_saving("a-b"), "a\u{2010}b");
        assert_eq!(make_filename("My-page", PageFormat::Asciidoc), "My-page.asciidoc");
        assert_eq!(make_filename("x", PageFormat::Rest), "x.rest");
    }

    #[test]
    fn formats() {
        assert_eq!(PageFormat::from_filename("A.MKDN"), Some(PageFormat::Markdown));
        assert_eq!(PageFormat::from_filename("a.rst"), Some(PageFormat::Rest));
        assert_eq!(PageFormat::from_filename("a.3"), Some(PageFormat::Roff));
        assert_eq!(PageFormat::from_filename("a.wiki"), Some(PageFormat::Mediawiki));
        assert_eq!(PageFormat::from_filename("a.txt"), None);
        assert_eq!(PageFormat::parse("roff"), None);
        assert_eq!(PageFormat::parse("asciidoc"), Some(PageFormat::Asciidoc));
    }

    #[test]
    fn page_name_rules() {
        assert!(valid_page_name("Home.md"));
        assert!(valid_page_name("notes.rst.txt"));
        assert!(!valid_page_name("image.png"));
        assert!(!valid_page_name(".md"));
        assert!(is_sidebar("_Sidebar.md"));
        assert!(is_footer("_FOOTER.textile"));
        assert!(special_page("_Sidebar"));
        assert!(name_match("Some Page", "Some-Page.md"));
        assert!(name_match("some_page", "Some_Page.md"));
        // Only spaces in the page's own name become `_`; a typed space is `-`.
        assert!(!name_match("some page", "Some_Page.md"));
        assert!(name_match("some page", "Some Page.md"));
        assert!(!name_match("other", "Some-Page.md"));
    }

    #[test]
    fn newlines() {
        assert_eq!(normalize_newlines("a\r\nb", None), "a\nb");
        assert_eq!(normalize_newlines("a\r\nb", Some("x\r\ny")), "a\r\nb");
    }

    #[test]
    fn renames() {
        let p = WikiPage { path: "Old.md".into(), oid: "x".into(), revision: None };
        assert!(!p.is_rename("Old.md"));
        assert!(p.is_rename("New.md"));
        assert!(p.is_rename("Old.textile"));
    }
}
