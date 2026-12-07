//! Site manifests (path to stored content) and activations (which manifest
//! a site serves).

use std::collections::BTreeMap;

use sha2::{Digest as _, Sha256};

use super::path::SitePath;

/// A SHA-256 content address, 64 lowercase hex digits.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Digest(String);

impl Digest {
    /// Hashes content.
    ///
    /// # Parameters:
    /// - `data`: the bytes.
    ///
    /// # Returns
    /// Their digest.
    pub fn of(data: &[u8]) -> Self {
        Self(hex::encode(Sha256::digest(data)))
    }

    /// Parses a digest.
    ///
    /// # Parameters:
    /// - `raw`: 64 hex digits.
    ///
    /// # Returns
    /// The digest (lowercased), or `None` for anything else.
    pub fn parse(raw: &str) -> Option<Self> {
        (raw.len() == 64 && raw.bytes().all(|b| b.is_ascii_hexdigit())).then(|| Self(raw.to_ascii_lowercase()))
    }

    /// The hex form.
    ///
    /// # Returns
    /// 64 lowercase hex digits.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One published file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestEntry {
    /// Where the content is stored.
    pub digest: Digest,
    /// Its size in bytes.
    pub size: u64,
    /// The content type chosen at build time.
    pub content_type: String,
}

/// The files of one deployment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SiteManifest {
    /// Files by path.
    pub files: BTreeMap<SitePath, ManifestEntry>,
}

impl SiteManifest {
    const HEADER: &'static str = "gitvault-pages-manifest 1";

    /// The text form: a header line, then one `<digest> <size>
    /// <content-type>\t<path>` line per file, sorted by path. Paths are
    /// [`SitePath`]s (no control characters), so lines cannot be forged.
    ///
    /// # Returns
    /// The encoded manifest.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = String::from(Self::HEADER);
        out.push('\n');
        for (path, e) in &self.files {
            out.push_str(&format!("{} {} {}\t{}\n", e.digest.as_str(), e.size, e.content_type, path.as_str()));
        }
        out.into_bytes()
    }

    /// Parses the text form, revalidating every path and digest.
    ///
    /// # Parameters:
    /// - `raw`: what [`SiteManifest::encode`] wrote.
    ///
    /// # Returns
    /// The manifest, or `None` when anything is malformed.
    pub fn decode(raw: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(raw).ok()?;
        let mut lines = text.split('\n');
        if lines.next()? != Self::HEADER {
            return None;
        }
        let mut files = BTreeMap::new();
        for line in lines.filter(|l| !l.is_empty()) {
            let (meta, path) = line.split_once('\t')?;
            let mut parts = meta.splitn(3, ' ');
            let digest = Digest::parse(parts.next()?)?;
            let size = parts.next()?.parse().ok()?;
            let content_type = parts.next()?.to_owned();
            let path = SitePath::parse(path).ok()?;
            files.insert(path, ManifestEntry { digest, size, content_type });
        }
        Some(Self { files })
    }

    /// Total size of the files.
    ///
    /// # Returns
    /// Bytes.
    pub fn total_bytes(&self) -> u64 {
        self.files.values().map(|e| e.size).sum()
    }
}

/// What a site serves: the manifest of its active deployment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Activation {
    /// Orders activations of one site: an activation replaces the current
    /// one only when its sequence is higher (the build job id, increasing
    /// with every request, so the last requested commit wins).
    pub sequence: u64,
    /// The manifest served.
    pub manifest: Digest,
    /// The `pages_deployments` row.
    pub deployment_id: u64,
    /// The commit built.
    pub commit: String,
}

impl Activation {
    const HEADER: &'static str = "gitvault-pages-site 1";

    /// The text form, for pointer files.
    ///
    /// # Returns
    /// The encoded activation.
    pub fn encode(&self) -> Vec<u8> {
        format!(
            "{}\nsequence {}\nmanifest {}\ndeployment {}\ncommit {}\n",
            Self::HEADER,
            self.sequence,
            self.manifest.as_str(),
            self.deployment_id,
            self.commit
        )
        .into_bytes()
    }

    /// Parses the text form.
    ///
    /// # Parameters:
    /// - `raw`: what [`Activation::encode`] wrote.
    ///
    /// # Returns
    /// The activation, or `None` when malformed.
    pub fn decode(raw: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(raw).ok()?;
        let mut lines = text.lines();
        if lines.next()? != Self::HEADER {
            return None;
        }
        let mut field = |name: &str| lines.next()?.strip_prefix(name)?.strip_prefix(' ').map(str::to_owned);
        let sequence = field("sequence")?.parse().ok()?;
        let manifest = Digest::parse(&field("manifest")?)?;
        let deployment_id = field("deployment")?.parse().ok()?;
        let commit = field("commit")?;
        if !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        Some(Self { sequence, manifest, deployment_id, commit })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_round_trips() {
        let mut m = SiteManifest::default();
        m.files.insert(
            SitePath::parse("a b/index.html").unwrap(),
            ManifestEntry { digest: Digest::of(b"x"), size: 1, content_type: "text/html; charset=utf-8".into() },
        );
        assert_eq!(SiteManifest::decode(&m.encode()), Some(m.clone()));
        let mut forged = m.encode();
        forged.extend_from_slice(format!("{} 1 text/html\t../etc/passwd\n", Digest::of(b"y").as_str()).as_bytes());
        assert_eq!(SiteManifest::decode(&forged), None);
    }

    #[test]
    fn activation_round_trips() {
        let a = Activation { sequence: 7, manifest: Digest::of(b"m"), deployment_id: 3, commit: "ab".repeat(20) };
        assert_eq!(Activation::decode(&a.encode()), Some(a));
        assert_eq!(Activation::decode(b"junk"), None);
    }
}
