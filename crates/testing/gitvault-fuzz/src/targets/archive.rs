//! Target 2: the migration archive reader (`gitvault-migrations`, gzipped
//! ustar).
//!
//! Properties of `read_tar_gz_limited` under tight limits:
//! - no panic; an error is always `InvalidArchive`;
//! - the limits hold: at most `max_entries` entries, at most
//!   `max_uncompressed` bytes of file data, and the reader never inflates
//!   far past the limits (bounded allocation, checked by the runner);
//! - every returned path stays inside the archive root: relative, no `..`,
//!   no empty, `.` or NUL-containing segment;
//! - only regular files come back (links and directories are dropped).

use std::io::Write;

use flate2::write::GzEncoder;
use flate2::Compression;
use gitvault_migrations::error::MigrationError;
use gitvault_migrations::tar::{read_tar_gz_limited, ArchiveLimits};

use crate::Rng;

pub const LIMITS: ArchiveLimits =
    ArchiveLimits { max_uncompressed: 1 << 20, max_entries: 64, max_ratio: 50, ratio_floor: 64 << 10 };

/// The most a case may allocate: the uncompressed limit plus one 64 KiB
/// inflate chunk, the copied entry data (bounded by the same limit), and
/// slack for the decoder state and the entry list.
pub fn max_alloc(input_len: usize) -> usize {
    3 * LIMITS.max_uncompressed as usize + input_len + (4 << 20)
}

pub fn check_path(path: &str) {
    assert!(!path.is_empty(), "empty path");
    assert!(!path.starts_with('/'), "absolute path {path:?}");
    for seg in path.split('/') {
        assert!(!seg.is_empty() && seg != "." && seg != "..", "path {path:?} has segment {seg:?}");
        assert!(!seg.contains('\0'), "path {path:?} has a NUL");
    }
}

pub fn check(input: &[u8]) {
    match read_tar_gz_limited(input, LIMITS) {
        Err(e) => assert_eq!(e, MigrationError::InvalidArchive),
        Ok(entries) => {
            assert!(entries.len() <= LIMITS.max_entries, "{} entries", entries.len());
            let total: usize = entries.iter().map(|e| e.data.len()).sum();
            assert!(total as u64 <= LIMITS.max_uncompressed, "{total} bytes of data");
            for e in &entries {
                check_path(&e.path);
            }
        }
    }
}

const NAMES: &[&str] = &[
    "schema.json", "users_000001.json", "repositories/o/r.git/HEAD", "repositories/o/.r.git/HEAD",
    "repositories/o/r.git/language-stats.cache", "attachments/a.png", ".hidden", "a/.x/y", "..", "../evil", "a/../../b",
    "/etc/passwd", "//etc/passwd", "./", ".", "./a", ".//etc/passwd", "././a", "a//b", "a/./b", "a\0b", "a/", "\\..\\x",
    "C:\\x", "%2e%2e/x", "é", "",
];

fn octal(field: &mut [u8], value: u64) {
    let width = field.len() - 1;
    let s = format!("{value:0width$o}");
    let s = &s.as_bytes()[s.len().saturating_sub(width)..];
    field[..s.len()].copy_from_slice(s);
    field[width] = 0;
}

fn header(rng: &mut Rng, name: &[u8], prefix: &[u8], size: u64, typeflag: u8) -> [u8; 512] {
    let mut h = [0u8; 512];
    let n = name.len().min(100);
    h[..n].copy_from_slice(&name[..n]);
    let p = prefix.len().min(155);
    h[345..345 + p].copy_from_slice(&prefix[..p]);
    octal(&mut h[100..108], 0o644);
    octal(&mut h[124..136], size);
    if rng.one_in(16) {
        // A size field that is not plain octal.
        let junk: &[u8] = rng.pick(&[&b"99999999999\0"[..], b"-1\0", b"+7\0", b" 1 \0", b"\xff\xff", b"77777777777 ", b"7777777777777"]);
        let n = junk.len().min(12);
        h[124..124 + n].copy_from_slice(&junk[..n]);
    }
    h[156] = typeflag;
    h[257..263].copy_from_slice(b"ustar\0");
    h[263..265].copy_from_slice(b"00");
    h[148..156].copy_from_slice(b"        ");
    let sum: u64 = h.iter().map(|&b| u64::from(b)).sum();
    let s = format!("{sum:06o}\0 ");
    h[148..156].copy_from_slice(s.as_bytes());
    h
}

fn tar(rng: &mut Rng) -> Vec<u8> {
    let mut out = Vec::new();
    for _ in 0..rng.len(80) {
        let name = if rng.one_in(4) {
            let parts: Vec<&str> = (0..rng.range(1, 4)).map(|_| *rng.pick(NAMES)).collect();
            parts.join("/").into_bytes()
        } else if rng.one_in(10) {
            rng.bytes(120)
        } else {
            rng.pick(NAMES).as_bytes().to_vec()
        };
        let prefix: Vec<u8> = if rng.one_in(6) { rng.pick(NAMES).as_bytes().to_vec() } else { Vec::new() };
        let any = rng.next_u64() as u8;
        let typeflag = *rng.pick(&[b'0', b'0', b'0', 0, b'1', b'2', b'5', b'L', b'x', b'g', b'7', b'S', any]);
        let size = match rng.below(6) {
            0 => rng.interesting_u64() & 0o77777777777,
            1 => rng.below(70_000) as u64,
            _ => rng.len(1024) as u64,
        };
        out.extend_from_slice(&header(rng, &name, &prefix, size, typeflag));
        // Write the declared data (or less: a truncated archive).
        let have = if rng.one_in(10) { rng.below(size.min(1 << 20) as usize + 1) } else { size.min(1 << 18) as usize };
        let fill = if rng.one_in(2) { 0 } else { rng.next_u64() as u8 };
        out.extend(std::iter::repeat_n(fill, have));
        out.extend(std::iter::repeat_n(0u8, (512 - have % 512) % 512));
    }
    if rng.one_in(3) {
        // A bomb tail: a long zero run compresses to almost nothing.
        out.extend(std::iter::repeat_n(0u8, rng.pick(&[1usize << 16, 1 << 20, 3 << 20]).to_owned()));
    }
    out.extend(std::iter::repeat_n(0u8, 1024));
    out
}

pub fn gzip(raw: &[u8], level: u32) -> Vec<u8> {
    let mut gz = GzEncoder::new(Vec::new(), Compression::new(level));
    gz.write_all(raw).unwrap();
    gz.finish().unwrap()
}

pub fn generate(rng: &mut Rng) -> Vec<u8> {
    let mut raw = tar(rng);
    if rng.one_in(4) {
        // Mutate the tar stream before compressing (the CRC stays valid).
        rng.mutate(&mut raw, 8 << 20);
    }
    let mut gz = gzip(&raw, rng.below(10) as u32);
    if rng.one_in(8) {
        // A second gzip member, or garbage after the first.
        let extra = if rng.one_in(2) { gzip(&tar(rng), 6) } else { rng.bytes(64) };
        gz.extend_from_slice(&extra);
    }
    if rng.one_in(6) {
        rng.mutate(&mut gz, 8 << 20);
    }
    gz
}
