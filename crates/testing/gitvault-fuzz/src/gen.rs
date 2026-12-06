//! A seeded xorshift generator and byte-level mutations.
//!
//! No property-testing crate is in the offline registry, so inputs come
//! from this small deterministic generator: the same seed always gives the
//! same input, which is what makes a failure reproducible
//! (`GITVAULT_FUZZ_SEED`).

/// xorshift64* (Vigna). Not for cryptography.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        // splitmix64 of the seed, so that nearby seeds diverge at once.
        let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        Rng((z ^ (z >> 31)) | 1)
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in `0..n` (`0` when `n` is 0).
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next_u64() % n as u64) as usize
        }
    }

    /// Uniform in `lo..=hi`.
    pub fn range(&mut self, lo: usize, hi: usize) -> usize {
        lo + self.below(hi - lo + 1)
    }

    /// True with probability `1/n`.
    pub fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }

    /// A length skewed towards small values but sometimes up to `max`.
    pub fn len(&mut self, max: usize) -> usize {
        match self.below(8) {
            0..=4 => self.below(max.min(16) + 1),
            5 | 6 => self.below(max.min(256) + 1),
            _ => self.below(max + 1),
        }
    }

    pub fn bytes(&mut self, max: usize) -> Vec<u8> {
        let n = self.len(max);
        (0..n).map(|_| self.next_u64() as u8).collect()
    }

    /// A value from the boundaries integer parsers get wrong.
    pub fn interesting_u64(&mut self) -> u64 {
        *self.pick(&[
            0,
            1,
            2,
            3,
            4,
            0x7f,
            0x80,
            0xff,
            0x100,
            0x7fff,
            0x8000,
            0xffff,
            0x1_0000,
            0x7fff_ffff,
            0x8000_0000,
            0xffff_ffff,
            0x1_0000_0000,
            i64::MAX as u64,
            u64::MAX,
        ])
    }

    /// Applies 1 to 4 random byte-level mutations (libFuzzer's basic set).
    pub fn mutate(&mut self, data: &mut Vec<u8>, max_len: usize) {
        for _ in 0..self.range(1, 4) {
            match self.below(9) {
                0 if !data.is_empty() => {
                    let i = self.below(data.len());
                    data[i] ^= 1 << self.below(8);
                }
                1 if !data.is_empty() => {
                    let i = self.below(data.len());
                    data[i] = self.next_u64() as u8;
                }
                2 => {
                    let i = self.below(data.len() + 1);
                    let n = self.len(32);
                    let ins: Vec<u8> = (0..n).map(|_| self.next_u64() as u8).collect();
                    data.splice(i..i, ins);
                }
                3 if !data.is_empty() => {
                    let i = self.below(data.len());
                    let n = self.below(data.len() - i + 1);
                    data.drain(i..i + n);
                }
                4 if !data.is_empty() => {
                    // Duplicate a chunk somewhere else.
                    let i = self.below(data.len());
                    let n = self.below((data.len() - i).min(64) + 1);
                    let chunk = data[i..i + n].to_vec();
                    let at = self.below(data.len() + 1);
                    data.splice(at..at, chunk);
                }
                5 if !data.is_empty() => {
                    let n = self.below(data.len() + 1);
                    data.truncate(n);
                }
                6 if data.len() >= 4 => {
                    // An interesting integer, big- or little-endian.
                    let i = self.below(data.len() - 3);
                    let v = self.interesting_u64() as u32;
                    let b = if self.one_in(2) { v.to_be_bytes() } else { v.to_le_bytes() };
                    data[i..i + 4].copy_from_slice(&b);
                }
                7 if !data.is_empty() => {
                    let i = self.below(data.len());
                    data[i] = *self.pick(&[0, b'0', b'/', b'.', b'\\', b'%', b'<', b'>', b'"', b'\'', b'\n', 0xff, 0x80]);
                }
                _ => {
                    let i = self.below(data.len() + 1);
                    let b = self.next_u64() as u8;
                    data.insert(i, b);
                }
            }
        }
        data.truncate(max_len);
    }

    /// Concatenates random picks from `vocab`, sometimes repeating one many
    /// times (deep or wide nesting).
    pub fn soup(&mut self, vocab: &[&str], max_tokens: usize, max_repeat: usize) -> String {
        let mut out = String::new();
        for _ in 0..self.len(max_tokens) {
            let t = *self.pick(vocab);
            if self.one_in(24) {
                let n = self.len(max_repeat);
                out.push_str(&t.repeat(n));
            } else {
                out.push_str(t);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic() {
        let a: Vec<u64> = { let mut r = Rng::new(7); (0..4).map(|_| r.next_u64()).collect() };
        let b: Vec<u64> = { let mut r = Rng::new(7); (0..4).map(|_| r.next_u64()).collect() };
        assert_eq!(a, b);
        assert_ne!(Rng::new(7).next_u64(), Rng::new(8).next_u64());
    }

    #[test]
    fn mutate_respects_max_len() {
        let mut r = Rng::new(1);
        let mut d = vec![0u8; 10];
        for _ in 0..1000 {
            r.mutate(&mut d, 64);
            assert!(d.len() <= 64);
        }
    }
}
