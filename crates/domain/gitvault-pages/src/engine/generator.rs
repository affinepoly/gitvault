//! Site generation: which files of the source tree are published, and
//! storing them.
//!
//! Jekyll is not run (it is Ruby and runs user plugins and Liquid). Sites
//! are published as static files:
//!
//! - With a `.nojekyll` file at the root of the source directory, every
//!   file is published as it is, as legacy does.
//! - Without it, the files Jekyll itself would never copy are left out
//!   (names starting with `_`, `.`, `#` or ending with `~`, except
//!   `.htaccess`, and Jekyll's default excludes such as `Gemfile` and
//!   `node_modules`), so `_config.yml`, `_drafts` and the like are not
//!   published; everything else is copied unprocessed. When the source
//!   looks like a Jekyll site (a `_config.yml`, Jekyll directories, or
//!   files with front matter) the build records
//!   [`SiteGenerator::JEKYLL_WARNING`].
//!
//! Symbolic links are never followed on disk (nothing is checked out): a
//! link is resolved inside the listed tree, and publishes its target's
//! content when the target is a file of the site; any other link fails the
//! build ([`BuildFailure::Symlink`]). Names that cannot be stored safely
//! (control characters, backslashes, `..`, names that are not UTF-8) are
//! left out with a warning, and submodules are not published.

use std::collections::{BTreeMap, HashMap};

use gitvault_core::ids::RepoId;
use gitvault_core::refs::Oid;

use super::content_type::ContentTypes;
use super::limits::{BuildFailure, BuildLimits};
use super::manifest::{Digest, ManifestEntry, SiteManifest};
use super::path::SitePath;
use super::source::{EntryKind, SourceEntry, SourceTree};
use super::store::SiteStore;

/// A file to publish.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedFile {
    /// Where it is served.
    pub path: SitePath,
    /// The blob with its content (the link target's blob for a link).
    pub blob: Oid,
    pub size: u64,
}

/// What a build publishes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SitePlan {
    pub files: Vec<PlannedFile>,
    /// Build warnings (not errors).
    pub warnings: Vec<String>,
    /// The source has a `.nojekyll` file.
    pub nojekyll: bool,
    /// The source looks like a Jekyll site (see the module docs).
    pub jekyll_markers: bool,
}

/// The stored result of a build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredSite {
    /// The manifest's address.
    pub manifest: Digest,
    /// The site has a `404.html`.
    pub four_oh_four: bool,
    /// Files published.
    pub files: usize,
    /// Warnings, including the Jekyll warning when it applies.
    pub warnings: Vec<String>,
}

/// Plans and stores sites. See the module docs.
pub struct SiteGenerator;

impl SiteGenerator {
    /// The warning recorded when a Jekyll site is published as static files.
    pub const JEKYLL_WARNING: &'static str = "Jekyll does not run on this server: the site was published as the files in the repository, without processing Markdown, Liquid, layouts or plugins, and files and directories whose names start with \"_\" or \".\" were left out. Add a .nojekyll file to the source directory to publish every file as it is.";

    /// Longest link target read.
    const MAX_LINK_BYTES: u64 = 4096;
    /// Links followed in a chain.
    const MAX_LINK_HOPS: usize = 8;
    /// Jekyll's default `exclude` list (path prefixes).
    const JEKYLL_EXCLUDES: [&'static str; 10] = [
        ".sass-cache",
        ".jekyll-cache",
        "gemfiles",
        "Gemfile",
        "Gemfile.lock",
        "node_modules",
        "vendor/bundle",
        "vendor/cache",
        "vendor/gems",
        "vendor/ruby",
    ];
    /// Directories that mark a Jekyll site.
    const JEKYLL_DIRS: [&'static str; 6] = ["_layouts", "_includes", "_posts", "_sass", "_data", "_plugins"];

    /// Whether Jekyll would leave a path out of the site.
    ///
    /// # Parameters:
    /// - `path`: a path relative to the source directory.
    ///
    /// # Returns
    /// `true` when a component starts with `_`, `.` or `#` or ends with
    /// `~` (except `.htaccess`), or the path is under a default exclude.
    pub fn jekyll_excludes(path: &SitePath) -> bool {
        let hidden = path.components().any(|c| {
            c != ".htaccess" && (c.starts_with('_') || c.starts_with('.') || c.starts_with('#') || c.ends_with('~'))
        });
        hidden
            || Self::JEKYLL_EXCLUDES
                .iter()
                .any(|e| path.as_str() == *e || path.as_str().starts_with(&format!("{e}/")))
    }

    /// Lists the source directory and decides what to publish, checking
    /// every limit before any file is read.
    ///
    /// # Parameters:
    /// - `source`: the repository reader.
    /// - `repo`: the repository.
    /// - `commit`: the commit to publish.
    /// - `dir`: the source directory (`/` or `/docs`).
    /// - `limits`: the build limits.
    ///
    /// # Returns
    /// The plan.
    ///
    /// # Errors
    /// [`BuildFailure`] for a missing directory, a bad link, a limit, or
    /// [`BuildFailure::System`] on read failures.
    pub async fn plan<T: SourceTree>(
        source: &T,
        repo: RepoId,
        commit: &Oid,
        dir: &str,
        limits: &BuildLimits,
    ) -> Result<SitePlan, BuildFailure> {
        let dir = dir.trim_matches('/');
        let listing = source
            .list(repo, commit, dir)
            .await
            .map_err(|_| BuildFailure::System)?
            .ok_or_else(|| BuildFailure::MissingSourceDirectory { dir: format!("/{dir}") })?;
        if listing.truncated || listing.entries.len() as u64 > limits.max_files.saturating_mul(4).max(1024) {
            return Err(BuildFailure::TooManyFiles { limit: limits.max_files });
        }
        let by_path: HashMap<&str, &SourceEntry> = listing.entries.iter().map(|e| (e.path.as_str(), e)).collect();
        let nojekyll = by_path.get(".nojekyll").is_some_and(|e| e.kind == EntryKind::File);
        let mut plan = SitePlan { nojekyll, ..SitePlan::default() };
        let (mut bad_names, mut submodules) = (0usize, 0usize);
        let mut entries: Vec<&SourceEntry> = listing.entries.iter().collect();
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        for entry in entries {
            if entry.kind == EntryKind::Directory {
                if Self::JEKYLL_DIRS.contains(&entry.path.as_str()) {
                    plan.jekyll_markers = true;
                }
                continue;
            }
            let Ok(path) = SitePath::parse(&entry.path) else {
                bad_names += 1;
                continue;
            };
            if matches!(path.as_str(), "_config.yml" | "_config.yaml" | "_config.toml") {
                plan.jekyll_markers = true;
            }
            if !nojekyll && Self::jekyll_excludes(&path) {
                continue;
            }
            match entry.kind {
                EntryKind::Submodule => submodules += 1,
                EntryKind::File => {
                    plan.files.push(PlannedFile { path, blob: entry.oid.clone(), size: entry.size.unwrap_or(0) })
                }
                EntryKind::Symlink => {
                    let target = Self::follow(source, repo, &by_path, &path, nojekyll).await?;
                    plan.files.push(PlannedFile { path, blob: target.oid.clone(), size: target.size.unwrap_or(0) });
                }
                EntryKind::Directory => {}
            }
        }
        if bad_names > 0 {
            plan.warnings.push(format!(
                "{bad_names} files were not published because their names contain control characters, backslashes or \"..\", or are not UTF-8."
            ));
        }
        if submodules > 0 {
            plan.warnings.push(format!("{submodules} submodules were not published: submodules are not supported."));
        }
        Self::check_limits(&plan, limits)?;
        Ok(plan)
    }

    /// Resolves a link inside the listed tree.
    async fn follow<'e, T: SourceTree>(
        source: &T,
        repo: RepoId,
        by_path: &HashMap<&str, &'e SourceEntry>,
        link: &SitePath,
        nojekyll: bool,
    ) -> Result<&'e SourceEntry, BuildFailure> {
        let bad = || BuildFailure::Symlink { path: link.as_str().to_owned() };
        let mut current = *by_path.get(link.as_str()).ok_or_else(bad)?;
        let mut current_path = link.clone();
        for _ in 0..Self::MAX_LINK_HOPS {
            let raw = source
                .read(repo, &current.oid, Self::MAX_LINK_BYTES)
                .await
                .map_err(|_| BuildFailure::System)?
                .ok_or_else(bad)?;
            let text = std::str::from_utf8(&raw).map_err(|_| bad())?;
            let target = SitePath::resolve_link(current_path.parent(), text).ok_or_else(bad)?;
            if !nojekyll && Self::jekyll_excludes(&target) {
                return Err(bad());
            }
            let entry = *by_path.get(target.as_str()).ok_or_else(bad)?;
            match entry.kind {
                EntryKind::File => return Ok(entry),
                EntryKind::Symlink => {
                    current = entry;
                    current_path = target;
                }
                EntryKind::Directory | EntryKind::Submodule => return Err(bad()),
            }
        }
        Err(bad())
    }

    fn check_limits(plan: &SitePlan, limits: &BuildLimits) -> Result<(), BuildFailure> {
        if plan.files.len() as u64 > limits.max_files {
            return Err(BuildFailure::TooManyFiles { limit: limits.max_files });
        }
        if let Some(f) = plan.files.iter().find(|f| f.size > limits.max_file_bytes) {
            return Err(BuildFailure::FileTooLarge { path: f.path.as_str().to_owned(), limit: limits.max_file_bytes });
        }
        let total = plan.files.iter().fold(0u64, |acc, f| acc.saturating_add(f.size));
        if total > limits.max_site_bytes {
            return Err(BuildFailure::SiteTooLarge { limit: limits.max_site_bytes });
        }
        Ok(())
    }

    /// Whether a file starts with YAML front matter (Jekyll would render it).
    fn has_front_matter(path: &SitePath, data: &[u8]) -> bool {
        let name = path.file_name().to_ascii_lowercase();
        let text_like = [".html", ".htm", ".md", ".markdown", ".xml", ".css", ".scss", ".js", ".json", ".txt"]
            .iter()
            .any(|ext| name.ends_with(ext));
        text_like && (data.starts_with(b"---\n") || data.starts_with(b"---\r\n"))
    }

    /// Reads the planned files and stores them and their manifest.
    ///
    /// # Parameters:
    /// - `source`: the repository reader.
    /// - `store`: the site store.
    /// - `repo`: the repository.
    /// - `plan`: what [`SiteGenerator::plan`] decided.
    /// - `limits`: the build limits (each read is capped again).
    ///
    /// # Returns
    /// The stored manifest and what the build learned.
    ///
    /// # Errors
    /// [`BuildFailure::System`] on read or storage failures; a blob that
    /// turns out larger than its listed size fails as too large.
    pub async fn store<T: SourceTree, S: SiteStore>(
        source: &T,
        store: &S,
        repo: RepoId,
        plan: SitePlan,
        limits: &BuildLimits,
    ) -> Result<StoredSite, BuildFailure> {
        let mut manifest = SiteManifest::default();
        let mut stored: BTreeMap<String, (Digest, u64)> = BTreeMap::new();
        let mut front_matter = false;
        let mut total = 0u64;
        for file in &plan.files {
            let (digest, size) = match stored.get(file.blob.as_str()) {
                Some(d) => d.clone(),
                None => {
                    let data = source
                        .read(repo, &file.blob, limits.max_file_bytes)
                        .await
                        .map_err(|_| BuildFailure::System)?
                        .ok_or_else(|| BuildFailure::FileTooLarge {
                            path: file.path.as_str().to_owned(),
                            limit: limits.max_file_bytes,
                        })?;
                    front_matter |= !plan.nojekyll && Self::has_front_matter(&file.path, &data);
                    let size = data.len() as u64;
                    let digest = store.put_file(data).await.map_err(|_| BuildFailure::System)?;
                    stored.insert(file.blob.as_str().to_owned(), (digest.clone(), size));
                    (digest, size)
                }
            };
            total = total.saturating_add(size);
            if total > limits.max_site_bytes {
                return Err(BuildFailure::SiteTooLarge { limit: limits.max_site_bytes });
            }
            let content_type = ContentTypes::for_path(&file.path).to_owned();
            manifest.files.insert(file.path.clone(), ManifestEntry { digest, size, content_type });
        }
        let four_oh_four = manifest.files.keys().any(|p| p.as_str() == "404.html");
        let digest = store.put_manifest(&manifest).await.map_err(|_| BuildFailure::System)?;
        let mut warnings = plan.warnings;
        if !plan.nojekyll && (plan.jekyll_markers || front_matter) {
            warnings.insert(0, Self::JEKYLL_WARNING.to_owned());
        }
        Ok(StoredSite { manifest: digest, four_oh_four, files: manifest.files.len(), warnings })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::source::{MemEntry, MemSourceTree};
    use crate::engine::store::MemSiteStore;

    fn repo() -> RepoId {
        RepoId::new(1).unwrap()
    }

    fn file(path: &str, content: &str) -> MemEntry {
        MemEntry { path: path.into(), kind: EntryKind::File, content: content.as_bytes().to_vec() }
    }

    fn link(path: &str, target: &str) -> MemEntry {
        MemEntry { path: path.into(), kind: EntryKind::Symlink, content: target.as_bytes().to_vec() }
    }

    async fn plan_of(entries: Vec<MemEntry>, dir: &str, limits: &BuildLimits) -> Result<SitePlan, BuildFailure> {
        let t = MemSourceTree::default();
        let c = t.commit(repo(), "main", entries);
        SiteGenerator::plan(&t, repo(), &c, dir, limits).await
    }

    fn paths(p: &SitePlan) -> Vec<&str> {
        p.files.iter().map(|f| f.path.as_str()).collect()
    }

    #[tokio::test]
    async fn jekyll_rules_without_nojekyll() {
        let p = plan_of(
            vec![
                file("index.html", "<h1>hi</h1>"),
                file("_config.yml", "title: x"),
                file("_drafts/a.md", "draft"),
                file(".env", "SECRET=1"),
                file(".htaccess", "x"),
                file("node_modules/x.js", "x"),
                file("notes~", "x"),
                file("css/site.css", "body{}"),
            ],
            "/",
            &BuildLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(paths(&p), vec![".htaccess", "css/site.css", "index.html"]);
        assert!(p.jekyll_markers && !p.nojekyll);
    }

    #[tokio::test]
    async fn nojekyll_publishes_everything() {
        let p = plan_of(
            vec![file(".nojekyll", ""), file("_app/x.js", "x"), file("index.html", "i")],
            "/",
            &BuildLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(paths(&p), vec![".nojekyll", "_app/x.js", "index.html"]);
        assert!(p.nojekyll);
    }

    #[tokio::test]
    async fn subdirectory_sources() {
        let entries = vec![file("README.md", "r"), file("docs/index.html", "d"), file("docs/a/b.css", "b")];
        let p = plan_of(entries.clone(), "/docs", &BuildLimits::default()).await.unwrap();
        assert_eq!(paths(&p), vec!["a/b.css", "index.html"]);
        let e = plan_of(entries, "/nope", &BuildLimits::default()).await.unwrap_err();
        assert_eq!(e, BuildFailure::MissingSourceDirectory { dir: "/nope".into() });
    }

    #[tokio::test]
    async fn links_resolve_within_the_site() {
        let p = plan_of(
            vec![file("index.html", "i"), link("home.html", "index.html"), link("a/up.html", "../home.html")],
            "/",
            &BuildLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(paths(&p), vec!["a/up.html", "home.html", "index.html"]);
        assert!(p.files.iter().all(|f| f.blob == MemSourceTree::oid_of(b"i")));

        for bad in ["../../etc/passwd", "/etc/passwd", "missing.html", "a", "_config.yml", "loop.html"] {
            let e = plan_of(
                vec![
                    file("index.html", "i"),
                    file("a/x.html", "x"),
                    file("_config.yml", "c"),
                    link("loop.html", "loop.html"),
                    link("evil.html", bad),
                ],
                "/",
                &BuildLimits::default(),
            )
            .await
            .unwrap_err();
            assert_eq!(e, BuildFailure::Symlink { path: "evil.html".into() }, "{bad}");
        }
        // A link out of the source directory escapes the site.
        let e = plan_of(vec![file("secret.txt", "s"), link("docs/s.txt", "../secret.txt")], "/docs", &BuildLimits::default())
            .await
            .unwrap_err();
        assert_eq!(e, BuildFailure::Symlink { path: "s.txt".into() });
    }

    #[tokio::test]
    async fn bad_names_and_submodules_are_skipped_with_warnings() {
        let p = plan_of(
            vec![
                file("index.html", "i"),
                file("evil\nname.html", "x"),
                MemEntry { path: "lib".into(), kind: EntryKind::Submodule, content: vec![] },
            ],
            "/",
            &BuildLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(paths(&p), vec!["index.html"]);
        assert_eq!(p.warnings.len(), 2, "{:?}", p.warnings);
    }

    #[tokio::test]
    async fn limits() {
        let entries = vec![file("a.html", "12345"), file("b.html", "123456")];
        let l = BuildLimits { max_files: 1, ..BuildLimits::default() };
        assert_eq!(plan_of(entries.clone(), "/", &l).await.unwrap_err(), BuildFailure::TooManyFiles { limit: 1 });
        let l = BuildLimits { max_file_bytes: 5, ..BuildLimits::default() };
        assert_eq!(
            plan_of(entries.clone(), "/", &l).await.unwrap_err(),
            BuildFailure::FileTooLarge { path: "b.html".into(), limit: 5 }
        );
        let l = BuildLimits { max_site_bytes: 10, ..BuildLimits::default() };
        assert_eq!(plan_of(entries, "/", &l).await.unwrap_err(), BuildFailure::SiteTooLarge { limit: 10 });
    }

    #[tokio::test]
    async fn stores_files_and_manifest() {
        let t = MemSourceTree::default();
        let c = t.commit(
            repo(),
            "main",
            vec![file("index.html", "---\nlayout: x\n---\nhi"), file("404.html", "nf"), link("copy.html", "404.html")],
        );
        let limits = BuildLimits::default();
        let plan = SiteGenerator::plan(&t, repo(), &c, "/", &limits).await.unwrap();
        let store = MemSiteStore::default();
        let site = SiteGenerator::store(&t, &store, repo(), plan, &limits).await.unwrap();
        assert!(site.four_oh_four);
        assert_eq!(site.files, 3);
        assert_eq!(site.warnings, vec![SiteGenerator::JEKYLL_WARNING.to_owned()]);
        let m = store.manifest(&site.manifest).await.unwrap().unwrap();
        let e = &m.files[&SitePath::parse("copy.html").unwrap()];
        assert_eq!(store.read_file(&e.digest, 100).await.unwrap().unwrap(), b"nf");
        assert_eq!(e.content_type, "text/html; charset=utf-8");
    }
}
