//! Repository identity and sharding (fundamental 02).

use std::fmt;

/// Globally unique, opaque repository identifier. Never reused, never reinterpreted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RepoId(u64);

impl RepoId {
    /// Wraps a raw id. Zero is reserved and rejected.
    pub fn new(raw: u64) -> Option<Self> {
        (raw != 0).then_some(Self(raw))
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for RepoId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Number of shards in a keyspace. Always at least one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShardCount(u32);

impl ShardCount {
    pub fn new(n: u32) -> Option<Self> {
        (n >= 1).then_some(Self(n))
    }

    pub fn get(self) -> u32 {
        self.0
    }
}

/// Index of a shard, in `0..ShardCount`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shard(u32);

impl Shard {
    pub fn index(self) -> u32 {
        self.0
    }
}

/// Proof that a query is scoped to a single repository. Required by every
/// per-repository storage operation, so an unscoped query does not compile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RepoScope {
    repo: RepoId,
    shard: Shard,
}

impl RepoScope {
    pub fn new(repo: RepoId, shards: ShardCount) -> Self {
        Self { repo, shard: shard_for(repo, shards) }
    }

    pub fn repo(&self) -> RepoId {
        self.repo
    }

    pub fn shard(&self) -> Shard {
        self.shard
    }
}

/// Deterministic placement of a repository. Uses SplitMix64 finalization so
/// adjacent ids spread across shards. This is a placeholder until the hash
/// function is decided (fundamental 02, open question 1); it is not
/// compatible with Vitess's hash vindex yet.
pub fn shard_for(repo: RepoId, shards: ShardCount) -> Shard {
    let mut z = repo.get().wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    Shard((z % u64::from(shards.get())) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_repo_id_is_rejected() {
        assert!(RepoId::new(0).is_none());
        assert_eq!(RepoId::new(7).unwrap().get(), 7);
    }

    #[test]
    fn zero_shards_is_rejected() {
        assert!(ShardCount::new(0).is_none());
    }

    #[test]
    fn placement_is_deterministic_and_in_range() {
        let n = ShardCount::new(16).unwrap();
        for raw in 1..1000u64 {
            let r = RepoId::new(raw).unwrap();
            let s = shard_for(r, n);
            assert!(s.index() < 16);
            assert_eq!(s, shard_for(r, n));
        }
    }

    #[test]
    fn placement_spreads_across_shards() {
        let n = ShardCount::new(8).unwrap();
        let mut seen = [false; 8];
        for raw in 1..200u64 {
            seen[shard_for(RepoId::new(raw).unwrap(), n).index() as usize] = true;
        }
        assert!(seen.iter().all(|&s| s), "every shard should receive some repos");
    }

    #[test]
    fn scope_carries_repo_and_its_shard() {
        let n = ShardCount::new(4).unwrap();
        let r = RepoId::new(42).unwrap();
        let scope = RepoScope::new(r, n);
        assert_eq!(scope.repo(), r);
        assert_eq!(scope.shard(), shard_for(r, n));
    }
}
