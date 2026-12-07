//! Reading published sites: host and path to a stored file.

use std::future::Future;

use gitvault_core::error::StorageError;

use super::manifest::{ManifestEntry, SiteManifest};
use super::path::SitePath;
use super::store::SiteStore;

/// A site a host names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SiteRef {
    /// `pages.id`.
    pub page_id: u64,
    /// Whether the site is public. Private sites need the Pages
    /// authentication flow, which is not built: they are not served.
    pub public: bool,
}

/// Which site a host serves (legacy `pages-router`).
pub trait SiteDirectory: Send + Sync {
    /// The user or organization site (`<login>.<pages host>` repository).
    ///
    /// # Parameters:
    /// - `login`: the owner login, lowercase.
    ///
    /// # Returns
    /// The site, or `None`.
    ///
    /// # Errors
    /// On storage failures.
    fn user_site<'a>(&'a self, login: &'a str) -> impl Future<Output = Result<Option<SiteRef>, StorageError>> + Send + 'a;

    /// A project site.
    ///
    /// # Parameters:
    /// - `login`: the owner login, lowercase.
    /// - `repo`: the repository name, as in the URL.
    ///
    /// # Returns
    /// The site, or `None`.
    ///
    /// # Errors
    /// On storage failures.
    fn project_site<'a>(&'a self, login: &'a str, repo: &'a str) -> impl Future<Output = Result<Option<SiteRef>, StorageError>> + Send + 'a;

    /// The site with this custom domain (`pages.cname`, whose uniqueness and
    /// domain verification the CNAME rules enforce when it is set).
    ///
    /// # Parameters:
    /// - `host`: the host, lowercase, without port.
    ///
    /// # Returns
    /// The site, or `None`.
    ///
    /// # Errors
    /// On storage failures.
    fn custom_domain<'a>(&'a self, host: &'a str) -> impl Future<Output = Result<Option<SiteRef>, StorageError>> + Send + 'a;
}

/// A file to serve.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServedFile {
    /// 200, or 404 for the site's `404.html`.
    pub status: u16,
    /// The content type stored at build time.
    pub content_type: String,
    pub body: Vec<u8>,
}

/// The read port of published sites. Serving hosts (item 7) call it;
/// the content type comes from the stored manifest, never from the
/// request.
pub trait PagesSiteReader: Send + Sync {
    /// Resolves a request to a file.
    ///
    /// # Parameters:
    /// - `host`: the `Host` header.
    /// - `path`: the request path, percent-encoded, starting with `/`
    ///   (a query is ignored).
    ///
    /// # Returns
    /// The file, the site's `404.html` with status 404, or `None` when
    /// there is no such site or page.
    ///
    /// # Errors
    /// On storage failures.
    fn resolve<'a>(&'a self, host: &'a str, path: &'a str) -> impl Future<Output = Result<Option<ServedFile>, StorageError>> + Send + 'a;
}

/// [`PagesSiteReader`] over a [`SiteDirectory`] and a [`SiteStore`].
///
/// Hosts: `<login>.<pages host>` serves the project site named by the first
/// path segment when there is one, else the owner's user site; any other
/// host is looked up as a custom domain. Paths: `/` and `/dir/` serve
/// `index.html`; `/name` also tries `name.html` and `name/index.html`.
/// Paths are percent-decoded once and must be valid UTF-8 and a valid
/// [`SitePath`], so `..`, encoded slashes in a component and control
/// characters find nothing.
pub struct SiteReader<D, S> {
    pub directory: D,
    pub sites: S,
    /// The Pages host (`GitVault.pages_host_name_v2`), such as
    /// `gitvault.io`.
    pub pages_host: String,
    /// Largest file served.
    pub max_file_bytes: u64,
}

impl<D: SiteDirectory, S: SiteStore> SiteReader<D, S> {
    /// Percent-decodes a path.
    fn decode(raw: &str) -> Option<String> {
        let bytes = raw.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' {
                let hex = raw.get(i + 1..i + 3)?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            } else {
                out.push(bytes[i]);
                i += 1;
            }
        }
        String::from_utf8(out).ok()
    }

    fn host_name(host: &str) -> String {
        let h = host.trim().trim_end_matches('.').to_ascii_lowercase();
        match h.rsplit_once(':') {
            Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) && !name.contains(':') => name.to_owned(),
            _ => h,
        }
    }

    /// The site and the path inside it.
    async fn site<'p>(&self, host: &str, path: &'p str) -> Result<Option<(SiteRef, &'p str)>, StorageError> {
        let host = Self::host_name(host);
        let suffix = format!(".{}", self.pages_host.to_ascii_lowercase());
        if let Some(login) = host.strip_suffix(&suffix).filter(|l| !l.is_empty() && !l.contains('.')) {
            let (first, rest) = match path.split_once('/') {
                Some((f, r)) => (f, Some(r)),
                None => (path, None),
            };
            if !first.is_empty() {
                if let Some(name) = Self::decode(first) {
                    if let Some(site) = self.directory.project_site(login, &name).await? {
                        return Ok(Some((site, rest.unwrap_or(""))));
                    }
                }
            }
            return Ok(self.directory.user_site(login).await?.map(|s| (s, path)));
        }
        Ok(self.directory.custom_domain(&host).await?.map(|s| (s, path)))
    }

    /// The manifest entry for a path in a site.
    fn lookup<'m>(manifest: &'m SiteManifest, path: &str) -> Option<&'m ManifestEntry> {
        let find = |p: &str| SitePath::parse(p).ok().and_then(|sp| manifest.files.get(&sp));
        if path.is_empty() || path.ends_with('/') {
            return find(&format!("{path}index.html"));
        }
        find(path).or_else(|| find(&format!("{path}.html"))).or_else(|| find(&format!("{path}/index.html")))
    }

    async fn read(&self, status: u16, e: &ManifestEntry) -> Result<Option<ServedFile>, StorageError> {
        let Some(body) = self.sites.read_file(&e.digest, self.max_file_bytes).await? else { return Ok(None) };
        Ok(Some(ServedFile { status, content_type: e.content_type.clone(), body }))
    }

    async fn find(&self, host: &str, raw_path: &str) -> Result<Option<ServedFile>, StorageError> {
        let raw_path = raw_path.split(['?', '#']).next().unwrap_or("");
        let Some(trimmed) = raw_path.strip_prefix('/') else { return Ok(None) };
        let Some((site, inner)) = self.site(host, trimmed).await? else { return Ok(None) };
        if !site.public {
            return Ok(None);
        }
        let Some(active) = self.sites.active(site.page_id).await? else { return Ok(None) };
        let Some(manifest) = self.sites.manifest(&active.manifest).await? else { return Ok(None) };
        if let Some(e) = Self::decode(inner).and_then(|p| Self::lookup(&manifest, &p).cloned()) {
            return self.read(200, &e).await;
        }
        match SitePath::parse("404.html").ok().and_then(|p| manifest.files.get(&p).cloned()) {
            Some(e) => self.read(404, &e).await,
            None => Ok(None),
        }
    }
}

impl<D: SiteDirectory, S: SiteStore> PagesSiteReader for SiteReader<D, S> {
    fn resolve<'a>(&'a self, host: &'a str, path: &'a str) -> impl Future<Output = Result<Option<ServedFile>, StorageError>> + Send + 'a {
        self.find(host, path)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::engine::manifest::Activation;
    use crate::engine::store::MemSiteStore;

    #[derive(Default)]
    struct Dir {
        users: HashMap<String, SiteRef>,
        projects: HashMap<(String, String), SiteRef>,
        domains: HashMap<String, SiteRef>,
    }

    impl SiteDirectory for Dir {
        fn user_site<'a>(&'a self, login: &'a str) -> impl Future<Output = Result<Option<SiteRef>, StorageError>> + Send + 'a {
            std::future::ready(Ok(self.users.get(login).copied()))
        }
        fn project_site<'a>(&'a self, l: &'a str, r: &'a str) -> impl Future<Output = Result<Option<SiteRef>, StorageError>> + Send + 'a {
            std::future::ready(Ok(self.projects.get(&(l.to_owned(), r.to_owned())).copied()))
        }
        fn custom_domain<'a>(&'a self, host: &'a str) -> impl Future<Output = Result<Option<SiteRef>, StorageError>> + Send + 'a {
            std::future::ready(Ok(self.domains.get(host).copied()))
        }
    }

    async fn site(store: &MemSiteStore, page: u64, files: &[(&str, &str)]) {
        let mut m = SiteManifest::default();
        for (p, body) in files {
            let digest = store.put_file(body.as_bytes().to_vec()).await.unwrap();
            let path = SitePath::parse(p).unwrap();
            let content_type = crate::engine::content_type::ContentTypes::for_path(&path).to_owned();
            m.files.insert(path, ManifestEntry { digest, size: body.len() as u64, content_type });
        }
        let d = store.put_manifest(&m).await.unwrap();
        let a = Activation { sequence: 1, manifest: d, deployment_id: 1, commit: "a".repeat(40) };
        assert!(store.activate(page, &a).await.unwrap());
    }

    #[tokio::test]
    async fn resolves_hosts_and_paths() {
        let store = MemSiteStore::default();
        site(&store, 1, &[("index.html", "user"), ("404.html", "nf"), ("about.html", "about")]).await;
        site(&store, 2, &[("index.html", "proj"), ("docs/index.html", "docs"), ("a b.txt", "space")]).await;
        site(&store, 3, &[("index.html", "private")]).await;
        let mut dir = Dir::default();
        dir.users.insert("octo".into(), SiteRef { page_id: 1, public: true });
        dir.projects.insert(("octo".into(), "hello".into()), SiteRef { page_id: 2, public: true });
        dir.projects.insert(("octo".into(), "secret".into()), SiteRef { page_id: 3, public: false });
        dir.domains.insert("www.example.com".into(), SiteRef { page_id: 2, public: true });
        let r = SiteReader { directory: dir, sites: store, pages_host: "gitvault.io".into(), max_file_bytes: 1 << 20 };
        let get = |h: &'static str, p: &'static str| {
            let r = &r;
            async move { r.resolve(h, p).await.unwrap().map(|f| (f.status, String::from_utf8(f.body).unwrap(), f.content_type)) }
        };
        assert_eq!(get("octo.gitvault.io", "/").await.unwrap().1, "user");
        assert_eq!(get("OCTO.gitvault.io:443", "/about").await.unwrap().1, "about");
        assert_eq!(get("octo.gitvault.io", "/hello/").await.unwrap().1, "proj");
        assert_eq!(get("octo.gitvault.io", "/hello").await.unwrap().1, "proj");
        assert_eq!(get("octo.gitvault.io", "/hello/docs").await.unwrap().1, "docs");
        assert_eq!(get("octo.gitvault.io", "/hello/a%20b.txt").await.unwrap().1, "space");
        assert_eq!(get("octo.gitvault.io", "/hello/a%20b.txt").await.unwrap().2, "text/plain; charset=utf-8");
        assert_eq!(get("www.example.com", "/docs/?x=1").await.unwrap().1, "docs");
        let nf = get("octo.gitvault.io", "/missing").await.unwrap();
        assert_eq!((nf.0, nf.1.as_str()), (404, "nf"));
        assert_eq!(get("octo.gitvault.io", "/secret/").await, None, "private sites are not served");
        assert_eq!(get("other.gitvault.io", "/").await, None);
        assert_eq!(get("www.example.com", "/hello/../../etc/passwd").await, None);
        assert_eq!(get("www.example.com", "/docs%2f..%2findex.html").await, None);
        assert_eq!(get("www.example.com", "/%00").await, None);
        assert_eq!(get("www.example.com", "/%ff").await, None);
        assert_eq!(get("evil.com", "/").await, None);
    }
}
