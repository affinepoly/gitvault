//! Byte-exact encodings the legacy API exposes to clients.


use gitvault_core::ids::RepoId;

#[cfg(test)]
use crate::shared::node_id::{msgpack_str, msgpack_uint};
#[cfg(test)]
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};

/// `Api::LegacyEncode.encode` (`app/api/legacy_encode.rb`): percent-encode every
/// byte outside Ruby's `URI::UNSAFE` safe set, with upper-case hex. `/` is safe,
/// so ref names keep their slashes in URLs.
pub fn legacy_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        let safe = b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'-' | b'_'
                    | b'.'
                    | b'!'
                    | b'~'
                    | b'*'
                    | b'\''
                    | b'('
                    | b')'
                    | b';'
                    | b'/'
                    | b'?'
                    | b':'
                    | b'@'
                    | b'&'
                    | b'='
                    | b'+'
                    | b'$'
                    | b','
                    | b'['
                    | b']'
            );
        if safe {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The `node_id` of a ref: `REF_` + URL-safe base64 (no padding) of the
/// MessagePack array `[0, repository_id, qualified_name]`.
///
/// Source: `app/platform/objects/ref.rb` (`implements_node templates:
/// [[:rr, :repository_id, :qualified_name]], as: "REF"`) and
/// `app/platform/objects/base/node.rb` (`async_global_id`: the template index
/// replaces the prefix symbol, then `MessagePack.pack` and `urlsafe_encode64`
/// with `=` padding removed).
///
/// The name is packed as a msgpack `str` when it is ASCII and as `bin`
/// otherwise. That follows Ruby's string encoding for these values: the
/// qualified name is built by interpolating a UTF-8 prefix with the git name,
/// which stays UTF-8 for ASCII names and becomes binary for non-ASCII bytes.
/// The non-ASCII case is inferred from the code, not observed.
pub fn ref_node_id(repo: RepoId, qualified_name: &str) -> String {
    crate::shared::node_id::ref_node_id(repo, qualified_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_encode_keeps_slashes_and_escapes_unsafe_bytes() {
        assert_eq!(legacy_encode("refs/heads/main"), "refs/heads/main");
        assert_eq!(
            legacy_encode("refs/heads/a b#c%"),
            "refs/heads/a%20b%23c%25"
        );
        assert_eq!(legacy_encode("refs/heads/é"), "refs/heads/%C3%A9");
    }

    #[test]
    fn node_id_packs_index_repo_id_and_name() {
        let repo = RepoId::new(1).unwrap();
        // msgpack: 93 00 01 af "refs/heads/main" (15 bytes, fixstr)
        let mut expected = vec![0x93, 0x00, 0x01, 0xaf];
        expected.extend_from_slice(b"refs/heads/main");
        assert_eq!(
            ref_node_id(repo, "refs/heads/main"),
            format!("REF_{}", URL_SAFE_NO_PAD.encode(expected))
        );
    }

    #[test]
    fn node_id_uses_minimal_integer_widths() {
        let mut buf = Vec::new();
        msgpack_uint(&mut buf, 127);
        msgpack_uint(&mut buf, 128);
        msgpack_uint(&mut buf, 70_000);
        assert_eq!(buf, [0x7f, 0xcc, 0x80, 0xce, 0x00, 0x01, 0x11, 0x70]);
    }

    #[test]
    fn long_names_use_str8() {
        let name = format!("refs/heads/{}", "a".repeat(30));
        let mut buf = Vec::new();
        msgpack_str(&mut buf, name.as_bytes());
        assert_eq!(&buf[..2], &[0xd9, name.len() as u8]);
    }
}
