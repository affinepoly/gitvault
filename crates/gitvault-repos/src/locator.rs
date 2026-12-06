//! The legacy network storage layout.
//!
//! * `GitVault::Routing::Hash.route_hash` (lib/github/routing/hash.rb:50-95):
//!   one MD5 block over the first 32 bytes of the input, returning only the
//!   first state word (`A`) as 8 lowercase hex digits. That equals the first
//!   8 hex digits of `md5(input[0, 32])`.
//! * `GitVault::Routing.nw_storage_path` (lib/github/routing.rb:125-137):
//!   `<root>/<h[0]>/nw/<h[0,2]>/<h[2,2]>/<h[4,2]>/<network_id>`.
//! * `RepositoryNetwork#storage_path` (repository_network/storage.rb:38-41),
//!   `#shared_storage_path` = `<storage_path>/network.git` (:46-48).
//! * `Repository#original_shard_path` = `<network storage_path>/<repo_id>.git`
//!   (repository/git_dependency.rb:121-124). Forks live in their root's network.
//!
//! The dev/test `dgitN` host segment (`GitVault::DGit.dev_route`) is not modelled.

use std::path::{Path, PathBuf};

use gitvault_core::RepoId;

use crate::model::NetworkId;

const S: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9,
    14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15,
    21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
];

const K: [u32; 64] = [
    0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
    0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
    0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
    0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
    0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
    0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
    0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
    0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
];

/// `route_hash`: 8 hex digits.
pub fn route_hash(data: &[u8]) -> String {
    let data = &data[..data.len().min(32)];
    let mut block = [0u8; 64];
    block[..data.len()].copy_from_slice(data);
    block[data.len()] = 0x80;
    block[56..].copy_from_slice(&((data.len() as u64) * 8).to_le_bytes());
    let m: Vec<u32> = block
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect();
    let (a0, b0, c0, d0) = (0x67452301u32, 0xefcdab89u32, 0x98badcfeu32, 0x10325476u32);
    let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
    for i in 0..64 {
        let (f, g) = match i {
            0..=15 => ((b & c) | (!b & d), i),
            16..=31 => ((d & b) | (!d & c), (5 * i + 1) % 16),
            32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
            _ => (c ^ (b | !d), (7 * i) % 16),
        };
        let f = f.wrapping_add(a).wrapping_add(K[i]).wrapping_add(m[g]);
        a = d;
        d = c;
        c = b;
        b = b.wrapping_add(f.rotate_left(S[i]));
    }
    let a = a0.wrapping_add(a);
    a.to_le_bytes().iter().map(|x| format!("{x:02x}")).collect()
}

/// `nw_storage_path(network_id:)`.
pub fn nw_storage_path(root: &Path, network: NetworkId) -> PathBuf {
    let id = network.0.to_string();
    let h = route_hash(id.as_bytes());
    root.join(&h[0..1])
        .join("nw")
        .join(&h[0..2])
        .join(&h[2..4])
        .join(&h[4..6])
        .join(id)
}

/// Maps repositories to paths in the network layout. Pure: the caller
/// supplies the network id (from the `RepoStore`).
#[derive(Clone, Debug)]
pub struct NetworkLocator {
    root: PathBuf,
}

impl NetworkLocator {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// `RepositoryNetwork#storage_path`.
    pub fn network_path(&self, network: NetworkId) -> PathBuf {
        nw_storage_path(&self.root, network)
    }

    /// `RepositoryNetwork#shared_storage_path` (`network.git`).
    pub fn shared_path(&self, network: NetworkId) -> PathBuf {
        self.network_path(network).join("network.git")
    }

    /// `Repository#original_shard_path`.
    pub fn repo_path(&self, network: NetworkId, repo: RepoId) -> PathBuf {
        self.network_path(network).join(format!("{repo}.git"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_hash_is_md5_prefix() {
        // md5("117302") = 1dcc5754...; md5("") = d41d8cd9...
        assert_eq!(route_hash(b"117302"), "1dcc5754");
        assert_eq!(route_hash(b""), "d41d8cd9");
        // Input is truncated to 32 bytes.
        let long = [b'a'; 40];
        assert_eq!(route_hash(&long), route_hash(&long[..32]));
    }

    #[test]
    fn paths_match_legacy_examples() {
        // repository_network/storage.rb:37 and git_dependency.rb:119.
        let l = NetworkLocator::new("/data/repositories");
        assert_eq!(
            l.network_path(NetworkId(117302)),
            PathBuf::from("/data/repositories/1/nw/1d/cc/57/117302")
        );
        assert_eq!(
            l.shared_path(NetworkId(117302)),
            PathBuf::from("/data/repositories/1/nw/1d/cc/57/117302/network.git")
        );
        assert_eq!(
            l.repo_path(NetworkId(117302), RepoId::new(1).unwrap()),
            PathBuf::from("/data/repositories/1/nw/1d/cc/57/117302/1.git")
        );
    }
}
