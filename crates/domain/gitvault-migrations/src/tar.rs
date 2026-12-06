//! The archive container: a gzipped ustar tarball, as `tar -czf <archive>
//! -C <staging> .` makes it (`lib/github/migrator/tar_utils.rb:16-23`).
//! Entries are prefixed `./`, like that command's output.
//!
//! The reader applies the extraction guards of `extract_archive`
//! (`tar_utils.rb:31-127`): links are dropped, dotfiles are dropped (except
//! `*.git` directories that start with a dot), absolute paths and `..` are
//! refused, and `repositories/**/{language,stacks}-stats.cache` is removed.

use std::io::{Read, Write};

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;

use crate::error::MigrationError;

/// A regular file in the archive, by its path relative to the archive root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub data: Vec<u8>,
}

impl Entry {
    pub fn new(path: impl Into<String>, data: impl Into<Vec<u8>>) -> Self {
        Self { path: path.into(), data: data.into() }
    }
}

fn octal(field: &mut [u8], value: u64) {
    let width = field.len() - 1;
    let s = format!("{value:0width$o}");
    field[..width].copy_from_slice(&s.as_bytes()[s.len() - width..]);
    field[width] = 0;
}

fn header(name: &str, size: u64, typeflag: u8, mode: u64) -> Result<[u8; 512], MigrationError> {
    let mut h = [0u8; 512];
    let bytes = name.as_bytes();
    if bytes.len() <= 100 {
        h[..bytes.len()].copy_from_slice(bytes);
    } else {
        // ustar prefix/name split at a slash.
        let split = (0..bytes.len())
            .rev()
            .find(|&i| bytes[i] == b'/' && i <= 155 && bytes.len() - i - 1 <= 100)
            .ok_or_else(|| MigrationError::ExportFailure(format!("path too long for archive: {name}")))?;
        h[..bytes.len() - split - 1].copy_from_slice(&bytes[split + 1..]);
        h[345..345 + split].copy_from_slice(&bytes[..split]);
    }
    octal(&mut h[100..108], mode);
    octal(&mut h[108..116], 0);
    octal(&mut h[116..124], 0);
    octal(&mut h[124..136], size);
    octal(&mut h[136..148], 0);
    h[156] = typeflag;
    h[257..263].copy_from_slice(b"ustar\0");
    h[263..265].copy_from_slice(b"00");
    h[148..156].copy_from_slice(b"        ");
    let sum: u64 = h.iter().map(|&b| b as u64).sum();
    let s = format!("{sum:06o}\0 ");
    h[148..156].copy_from_slice(s.as_bytes());
    Ok(h)
}

/// Writes the entries (and their parent directories) as a `.tar.gz`.
pub fn write_tar_gz(entries: &[Entry]) -> Result<Vec<u8>, MigrationError> {
    let mut tar = Vec::new();
    tar.extend_from_slice(&header("./", 0, b'5', 0o755)?);
    let mut dirs: Vec<String> = Vec::new();
    for e in entries {
        let parts: Vec<&str> = e.path.split('/').collect();
        for i in 1..parts.len() {
            let d = format!("./{}/", parts[..i].join("/"));
            if !dirs.contains(&d) {
                tar.extend_from_slice(&header(&d, 0, b'5', 0o755)?);
                dirs.push(d);
            }
        }
        tar.extend_from_slice(&header(&format!("./{}", e.path), e.data.len() as u64, b'0', 0o644)?);
        tar.extend_from_slice(&e.data);
        let pad = (512 - e.data.len() % 512) % 512;
        tar.extend(std::iter::repeat_n(0u8, pad));
    }
    tar.extend(std::iter::repeat_n(0u8, 1024));
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(&tar).map_err(|e| MigrationError::ExportFailure(e.to_string()))?;
    gz.finish().map_err(|e| MigrationError::ExportFailure(e.to_string()))
}

fn parse_octal(field: &[u8]) -> Option<u64> {
    let s: String = field.iter().take_while(|&&b| b != 0).map(|&b| b as char).collect();
    let s = s.trim();
    if s.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(s, 8).ok()
}

/// Whether `extract_archive` would keep this path.
fn kept(path: &str) -> bool {
    let segments: Vec<&str> = path.split('/').collect();
    for (i, seg) in segments.iter().enumerate() {
        if seg.starts_with('.') && *seg != "." {
            // `recursively_rm_dotfiles` spares `**/.*.git` entries and what is under them.
            if !(seg.ends_with(".git") && i < segments.len()) {
                return false;
            }
        }
    }
    if segments.first() == Some(&"repositories") {
        let last = segments.last().copied().unwrap_or_default();
        if last == "language-stats.cache" || last == "stacks-stats.cache" {
            return false;
        }
    }
    true
}

/// Bounds on what [`read_tar_gz_limited`] decompresses into memory. Legacy
/// extracts to disk with `tar` and has no such bounds; reading in memory
/// needs them, or a small gzip bomb exhausts the process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArchiveLimits {
    /// Uncompressed tar size, headers and padding included.
    pub max_uncompressed: u64,
    /// Tar headers of any type, kept or not.
    pub max_entries: usize,
    /// Uncompressed size over compressed size, checked once the
    /// uncompressed size passes `ratio_floor` (small files compress well).
    pub max_ratio: u64,
    pub ratio_floor: u64,
}

impl Default for ArchiveLimits {
    fn default() -> Self {
        Self { max_uncompressed: 1 << 30, max_entries: 100_000, max_ratio: 200, ratio_floor: 16 << 20 }
    }
}

/// Reads a `.tar.gz` into its regular files, within the default
/// [`ArchiveLimits`]. Paths outside the archive root are an
/// `InvalidArchive`.
pub fn read_tar_gz(bytes: &[u8]) -> Result<Vec<Entry>, MigrationError> {
    read_tar_gz_limited(bytes, ArchiveLimits::default())
}

/// Decompresses at most `limits.max_uncompressed` bytes, failing as soon as
/// a limit is passed rather than after inflating everything.
fn inflate(bytes: &[u8], limits: ArchiveLimits) -> Result<Vec<u8>, MigrationError> {
    let mut decoder = GzDecoder::new(bytes);
    let mut tar = Vec::new();
    let mut chunk = [0u8; 64 * 1024];
    loop {
        let n = decoder.read(&mut chunk).map_err(|_| MigrationError::InvalidArchive)?;
        if n == 0 {
            return Ok(tar);
        }
        tar.extend_from_slice(&chunk[..n]);
        let size = tar.len() as u64;
        if size > limits.max_uncompressed {
            return Err(MigrationError::InvalidArchive);
        }
        if size > limits.ratio_floor && size / (bytes.len().max(1) as u64) > limits.max_ratio {
            return Err(MigrationError::InvalidArchive);
        }
    }
}

/// [`read_tar_gz`] with explicit limits. Passing any limit is an
/// `InvalidArchive`.
pub fn read_tar_gz_limited(bytes: &[u8], limits: ArchiveLimits) -> Result<Vec<Entry>, MigrationError> {
    let tar = inflate(bytes, limits)?;
    let mut out = Vec::new();
    let mut pos = 0;
    let mut headers = 0usize;
    while pos + 512 <= tar.len() {
        let h = &tar[pos..pos + 512];
        if h.iter().all(|&b| b == 0) {
            break;
        }
        headers += 1;
        if headers > limits.max_entries {
            return Err(MigrationError::InvalidArchive);
        }
        // Names end at the first NUL, as tar reads them.
        let field = |f: &[u8]| String::from_utf8_lossy(f.split(|&b| b == 0).next().unwrap_or_default()).into_owned();
        let name = field(&h[..100]);
        let prefix = field(&h[345..500]);
        let full = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
        let size = parse_octal(&h[124..136]).ok_or(MigrationError::InvalidArchive)? as usize;
        let typeflag = h[156];
        pos += 512;
        if pos + size > tar.len() {
            return Err(MigrationError::InvalidArchive);
        }
        let data = tar[pos..pos + size].to_vec();
        pos += size.div_ceil(512) * 512;

        let trimmed = full.trim_start_matches("./");
        if full.starts_with('/') || trimmed.starts_with('/') || trimmed.split('/').any(|s| s == "..") {
            return Err(MigrationError::InvalidArchive);
        }
        // The path the file would have on disk: no empty or `.` segments.
        let path = trimmed.split('/').filter(|s| !s.is_empty() && *s != ".").collect::<Vec<_>>().join("/");
        if (typeflag == b'0' || typeflag == 0) && !path.is_empty() && kept(&path) {
            out.push(Entry { path, data });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let long = format!("repositories/{}/r.git/objects/pack/x", "o".repeat(90));
        let entries = vec![
            Entry::new("schema.json", b"{\"version\":\"1.0.1\"}".to_vec()),
            Entry::new("users_000001.json", b"[]".to_vec()),
            Entry::new(long.clone(), vec![7u8; 1500]),
        ];
        let gz = write_tar_gz(&entries).unwrap();
        assert_eq!(&gz[..2], &[0x1f, 0x8b]);
        assert_eq!(read_tar_gz(&gz).unwrap(), entries);
    }

    #[test]
    fn extraction_guards() {
        let entries = vec![
            Entry::new(".hidden", b"x".to_vec()),
            Entry::new("attachments/.x/y", b"x".to_vec()),
            Entry::new("repositories/o/.r.git/HEAD", b"ref".to_vec()),
            Entry::new("repositories/o/r.git/language-stats.cache", b"m".to_vec()),
            Entry::new("ok.json", b"[]".to_vec()),
        ];
        let read = read_tar_gz(&write_tar_gz(&entries).unwrap()).unwrap();
        let paths: Vec<_> = read.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, ["repositories/o/.r.git/HEAD", "ok.json"]);
    }

    fn gz(raw: &[u8]) -> Vec<u8> {
        let mut gz = GzEncoder::new(Vec::new(), Compression::best());
        gz.write_all(raw).unwrap();
        gz.finish().unwrap()
    }

    #[test]
    fn limits_uncompressed_size() {
        let entries = vec![Entry::new("big.json", vec![b' '; 64 * 1024])];
        let archive = write_tar_gz(&entries).unwrap();
        let tight = ArchiveLimits { max_uncompressed: 32 * 1024, ..ArchiveLimits::default() };
        assert_eq!(read_tar_gz_limited(&archive, tight), Err(MigrationError::InvalidArchive));
        assert_eq!(read_tar_gz(&archive).unwrap(), entries);
    }

    #[test]
    fn limits_entry_count() {
        let entries: Vec<Entry> = (0..5).map(|i| Entry::new(format!("f{i}.json"), b"[]".to_vec())).collect();
        let archive = write_tar_gz(&entries).unwrap();
        let tight = ArchiveLimits { max_entries: 4, ..ArchiveLimits::default() };
        assert_eq!(read_tar_gz_limited(&archive, tight), Err(MigrationError::InvalidArchive));
        assert_eq!(read_tar_gz(&archive).unwrap(), entries);
    }

    /// A gzip bomb: 8 MiB of zeros compresses to a few KiB; the ratio limit
    /// stops it once past the floor, long before the size limit.
    #[test]
    fn limits_compression_ratio() {
        let bomb = gz(&vec![0u8; 8 << 20]);
        assert!(bomb.len() < 64 * 1024);
        let limits = ArchiveLimits { ratio_floor: 1 << 20, max_ratio: 100, ..ArchiveLimits::default() };
        assert_eq!(read_tar_gz_limited(&bomb, limits), Err(MigrationError::InvalidArchive));
    }

    fn tar_of(names: &[&[u8]]) -> Vec<u8> {
        let mut tar = Vec::new();
        for name in names {
            let mut h = header("x", 1, b'0', 0o644).unwrap();
            h[..100].fill(0);
            h[..name.len()].copy_from_slice(name);
            h[148..156].copy_from_slice(b"        ");
            let sum: u64 = h.iter().map(|&b| b as u64).sum();
            h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
            tar.extend_from_slice(&h);
            tar.extend_from_slice(b"x");
            tar.extend(std::iter::repeat_n(0u8, 511));
        }
        tar.extend(std::iter::repeat_n(0u8, 1024));
        gz(&tar)
    }

    /// Found by the gitvault-fuzz `archive` target: `.//etc/passwd` passed
    /// the absolute-path check (made on the name before `./` was trimmed)
    /// and came back as `/etc/passwd`; names kept bytes after a NUL that tar
    /// ignores; `a/./b` and `a//b` were returned as written, not as the
    /// file tar extracts.
    #[test]
    fn paths_are_checked_after_trimming_and_canonical() {
        for name in [&b".//etc/passwd"[..], b"././/x", b"./a/../../b"] {
            assert_eq!(read_tar_gz(&tar_of(&[name])), Err(MigrationError::InvalidArchive), "{name:?}");
        }
        let read = read_tar_gz(&tar_of(&[b"a/./b", b"a//c/", b"d\0/../../e", b"./f"])).unwrap();
        let paths: Vec<_> = read.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, ["a/b", "a/c", "d", "f"]);
    }

    #[test]
    fn rejects_garbage_and_traversal() {
        assert_eq!(read_tar_gz(b"nope"), Err(MigrationError::InvalidArchive));
        let mut tar = header("../evil", 1, b'0', 0o644).unwrap().to_vec();
        tar.extend_from_slice(b"x");
        tar.extend(std::iter::repeat_n(0u8, 511 + 1024));
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(&tar).unwrap();
        assert_eq!(read_tar_gz(&gz.finish().unwrap()), Err(MigrationError::InvalidArchive));
    }
}
