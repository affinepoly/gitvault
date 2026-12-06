//! NIST curve point checks for ECDSA public keys.
//!
//! Legacy builds an `OpenSSL::PKey::EC` from the key bytes
//! (`ssh_data-2.0.0/lib/ssh_data/public_key/ecdsa.rb:83-87`); OpenSSL refuses
//! a point that is not on the curve. This module does the same check with
//! plain integer arithmetic: an uncompressed point must satisfy
//! `y^2 = x^3 - 3x + b (mod p)`, a compressed point needs `x^3 - 3x + b` to
//! be a square (all three primes are 3 mod 4).

use num_bigint::BigUint;
use num_traits::{One, Zero};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Curve {
    P256,
    P384,
    P521,
}

impl Curve {
    /// The SSH curve name (`nistp256`, ...).
    pub fn ssh_name(self) -> &'static str {
        match self {
            Curve::P256 => "nistp256",
            Curve::P384 => "nistp384",
            Curve::P521 => "nistp521",
        }
    }

    pub fn from_ssh_name(name: &[u8]) -> Option<Self> {
        match name {
            b"nistp256" => Some(Curve::P256),
            b"nistp384" => Some(Curve::P384),
            b"nistp521" => Some(Curve::P521),
            _ => None,
        }
    }

    /// Field element size in bytes.
    pub fn field_len(self) -> usize {
        match self {
            Curve::P256 => 32,
            Curve::P384 => 48,
            Curve::P521 => 66,
        }
    }

    pub fn bits(self) -> u32 {
        match self {
            Curve::P256 => 256,
            Curve::P384 => 384,
            Curve::P521 => 521,
        }
    }

    fn params(self) -> (BigUint, BigUint) {
        let hex = |s: &str| BigUint::parse_bytes(s.as_bytes(), 16).expect("constant");
        match self {
            Curve::P256 => (
                hex("ffffffff00000001000000000000000000000000ffffffffffffffffffffffff"),
                hex("5ac635d8aa3a93e7b3ebbd55769886bc651d06b0cc53b0f63bce3c3e27d2604b"),
            ),
            Curve::P384 => (
                hex("fffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffeffffffff0000000000000000ffffffff"),
                hex("b3312fa7e23ee7e4988e056be3f82d19181d9c6efe8141120314088f5013875ac656398d8a2ed19d2a85c8edd3ec2aef"),
            ),
            Curve::P521 => (
                (BigUint::one() << 521u32) - BigUint::one(),
                hex("0051953eb9618e1c9a1f929a21a0b68540eea2da725b99b315f3b8b489918ef109e156193951ec7e937b1652c0bd3bb1bf073573df883d2c34f1ef451fd46b503f00"),
            ),
        }
    }

    /// Whether `point` (SEC1, compressed or uncompressed) lies on the curve.
    pub fn valid_point(self, point: &[u8]) -> bool {
        let n = self.field_len();
        let (p, b) = self.params();
        let rhs = |x: &BigUint| -> BigUint {
            let three_x = (x * 3u32) % &p;
            let x3 = x.modpow(&BigUint::from(3u32), &p);
            ((x3 + &p - three_x) + &b) % &p
        };
        match point.first() {
            Some(4) if point.len() == 1 + 2 * n => {
                let x = BigUint::from_bytes_be(&point[1..=n]);
                let y = BigUint::from_bytes_be(&point[1 + n..]);
                if x >= p || y >= p {
                    return false;
                }
                (&y * &y) % &p == rhs(&x)
            }
            Some(2 | 3) if point.len() == 1 + n => {
                let x = BigUint::from_bytes_be(&point[1..]);
                if x >= p {
                    return false;
                }
                let a = rhs(&x);
                if a.is_zero() {
                    return true;
                }
                // Euler's criterion.
                let e = (&p - BigUint::one()) >> 1u32;
                a.modpow(&e, &p).is_one()
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generator_points_are_valid() {
        let g256 = "046b17d1f2e12c4247f8bce6e563a440f277037d812deb33a0f4a13945d898c2964fe342e2fe1a7f9b8ee7eb4a7c0f9e162bce33576b315ececbb6406837bf51f5";
        let p = (0..g256.len()).step_by(2).map(|i| u8::from_str_radix(&g256[i..i + 2], 16).unwrap()).collect::<Vec<_>>();
        assert!(Curve::P256.valid_point(&p));
        let mut bad = p.clone();
        bad[64] ^= 1;
        assert!(!Curve::P256.valid_point(&bad));
        let mut compressed = vec![0x03];
        compressed.extend_from_slice(&p[1..33]);
        assert!(Curve::P256.valid_point(&compressed));
        assert!(!Curve::P256.valid_point(&[0]));
    }
}
