//! Content types of site files, fixed at build time from the file name.

use super::path::SitePath;

/// The content type table. The type is chosen once, when the build stores
/// the file, from the extension of its name; the reader serves the stored
/// value and never derives a type from the request. Unknown extensions are
/// `application/octet-stream`, which browsers download instead of rendering.
pub struct ContentTypes;

impl ContentTypes {
    /// The fallback for unknown extensions.
    pub const DEFAULT: &'static str = "application/octet-stream";

    /// Extension (lowercase) to content type.
    const TABLE: &'static [(&'static str, &'static str)] = &[
        ("html", "text/html; charset=utf-8"),
        ("htm", "text/html; charset=utf-8"),
        ("xhtml", "application/xhtml+xml"),
        ("css", "text/css; charset=utf-8"),
        ("js", "application/javascript; charset=utf-8"),
        ("mjs", "application/javascript; charset=utf-8"),
        ("json", "application/json"),
        ("map", "application/json"),
        ("webmanifest", "application/manifest+json"),
        ("xml", "application/xml"),
        ("rss", "application/rss+xml"),
        ("atom", "application/atom+xml"),
        ("txt", "text/plain; charset=utf-8"),
        ("md", "text/markdown; charset=utf-8"),
        ("markdown", "text/markdown; charset=utf-8"),
        ("csv", "text/csv; charset=utf-8"),
        ("yml", "text/yaml; charset=utf-8"),
        ("yaml", "text/yaml; charset=utf-8"),
        ("svg", "image/svg+xml"),
        ("png", "image/png"),
        ("jpg", "image/jpeg"),
        ("jpeg", "image/jpeg"),
        ("gif", "image/gif"),
        ("webp", "image/webp"),
        ("avif", "image/avif"),
        ("ico", "image/x-icon"),
        ("bmp", "image/bmp"),
        ("woff", "font/woff"),
        ("woff2", "font/woff2"),
        ("ttf", "font/ttf"),
        ("otf", "font/otf"),
        ("eot", "application/vnd.ms-fontobject"),
        ("pdf", "application/pdf"),
        ("wasm", "application/wasm"),
        ("zip", "application/zip"),
        ("gz", "application/gzip"),
        ("mp3", "audio/mpeg"),
        ("ogg", "audio/ogg"),
        ("wav", "audio/wav"),
        ("mp4", "video/mp4"),
        ("webm", "video/webm"),
    ];

    /// The content type of a file.
    ///
    /// # Parameters:
    /// - `path`: the file's path in the site.
    ///
    /// # Returns
    /// The type from the table, or [`ContentTypes::DEFAULT`].
    pub fn for_path(path: &SitePath) -> &'static str {
        let name = path.file_name();
        let Some((stem, ext)) = name.rsplit_once('.') else { return Self::DEFAULT };
        if stem.is_empty() {
            // A dotfile such as `.nojekyll` has no extension.
            return Self::DEFAULT;
        }
        let ext = ext.to_ascii_lowercase();
        Self::TABLE.iter().find(|(e, _)| *e == ext).map_or(Self::DEFAULT, |(_, t)| t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_come_from_the_extension() {
        let t = |p: &str| ContentTypes::for_path(&SitePath::parse(p).unwrap());
        assert_eq!(t("index.html"), "text/html; charset=utf-8");
        assert_eq!(t("a/B.PNG"), "image/png");
        assert_eq!(t("CNAME"), ContentTypes::DEFAULT);
        assert_eq!(t(".nojekyll"), ContentTypes::DEFAULT);
        assert_eq!(t("x.unknown"), ContentTypes::DEFAULT);
        assert_eq!(t("archive.tar.gz"), "application/gzip");
    }
}
