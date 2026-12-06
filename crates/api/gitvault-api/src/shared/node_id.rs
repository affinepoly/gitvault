//! Global relay node ids: `<prefix>_` + URL-safe base64 (no padding) of a
//! MessagePack array whose first element is the template index, 0
//! (`app/platform/objects/base/node.rb`, `async_global_id`).

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;

use gitvault_core::ids::RepoId;

/// MessagePack unsigned integer in its smallest encoding.
pub fn msgpack_uint(buf: &mut Vec<u8>, n: u64) {
    match n {
        0..=0x7f => buf.push(n as u8),
        0x80..=0xff => buf.extend_from_slice(&[0xcc, n as u8]),
        0x100..=0xffff => {
            buf.push(0xcd);
            buf.extend_from_slice(&(n as u16).to_be_bytes());
        }
        0x1_0000..=0xffff_ffff => {
            buf.push(0xce);
            buf.extend_from_slice(&(n as u32).to_be_bytes());
        }
        _ => {
            buf.push(0xcf);
            buf.extend_from_slice(&n.to_be_bytes());
        }
    }
}

/// MessagePack `str` in its smallest encoding.
pub fn msgpack_str(buf: &mut Vec<u8>, s: &[u8]) {
    let len = s.len();
    match len {
        0..=31 => buf.push(0xa0 | len as u8),
        32..=0xff => buf.extend_from_slice(&[0xd9, len as u8]),
        0x100..=0xffff => {
            buf.push(0xda);
            buf.extend_from_slice(&(len as u16).to_be_bytes());
        }
        _ => {
            buf.push(0xdb);
            buf.extend_from_slice(&(len as u32).to_be_bytes());
        }
    }
    buf.extend_from_slice(s);
}

/// MessagePack `bin` in its smallest encoding.
pub fn msgpack_bin(buf: &mut Vec<u8>, s: &[u8]) {
    let len = s.len();
    match len {
        0..=0xff => buf.extend_from_slice(&[0xc4, len as u8]),
        0x100..=0xffff => {
            buf.push(0xc5);
            buf.extend_from_slice(&(len as u16).to_be_bytes());
        }
        _ => {
            buf.push(0xc6);
            buf.extend_from_slice(&(len as u32).to_be_bytes());
        }
    }
    buf.extend_from_slice(s);
}

fn finish(prefix: &str, buf: &[u8]) -> String {
    format!("{prefix}_{}", URL_SAFE_NO_PAD.encode(buf))
}

/// Template `[0, id]`: repositories (`R`), users (`U`), organizations (`O`)
/// (`app/platform/objects/repository.rb:35`, `user.rb:33`,
/// `organization.rb:27`).
pub fn node_id(prefix: &str, id: u64) -> String {
    let mut buf = vec![0x92, 0x00];
    msgpack_uint(&mut buf, id);
    finish(prefix, &buf)
}

/// Template `[0, repo_id, oid]`: commits (`C`), blobs (`B`), tags (`TA`),
/// trees (`TREE`). Oids are 40 or 64 ASCII characters, always packed as
/// `str8`.
pub fn object_node_id(prefix: &str, repo: RepoId, oid: &str) -> String {
    let mut buf = vec![0x93, 0x00];
    msgpack_uint(&mut buf, repo.get());
    buf.extend_from_slice(&[0xd9, oid.len() as u8]);
    buf.extend_from_slice(oid.as_bytes());
    finish(prefix, &buf)
}

/// Template `[0, repo_id, id]`: releases (`RE`, `app/platform/objects/release.rb:10`).
pub fn repo_scoped_node_id(prefix: &str, repo: RepoId, id: u64) -> String {
    let mut buf = vec![0x93, 0x00];
    msgpack_uint(&mut buf, repo.get());
    msgpack_uint(&mut buf, id);
    finish(prefix, &buf)
}

/// Template `[0, repo_id, qualified_name]`: refs (`REF`). The name is a `str`
/// when ASCII and a `bin` otherwise (see `encode::ref_node_id`).
pub fn ref_node_id(repo: RepoId, qualified_name: &str) -> String {
    let mut buf = Vec::with_capacity(qualified_name.len() + 16);
    buf.push(0x93);
    msgpack_uint(&mut buf, 0);
    msgpack_uint(&mut buf, repo.get());
    let bytes = qualified_name.as_bytes();
    if qualified_name.is_ascii() {
        msgpack_str(&mut buf, bytes);
    } else {
        msgpack_bin(&mut buf, bytes);
    }
    finish("REF", &buf)
}
