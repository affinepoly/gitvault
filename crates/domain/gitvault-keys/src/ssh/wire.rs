//! RFC 4251 wire encoding: `uint32`, `string`, `mpint`.
//!
//! Ports `SSHData::Encoding` (vendor `ssh_data-2.0.0/lib/ssh_data/encoding.rb`):
//! `decode_string`, `decode_mpint` (OpenSSL `BN_mpi2bn`, which does not
//! enforce minimal length) and `encode_mpint` (minimal two's complement).

use num_bigint::{BigInt, Sign};

use super::DecodeError;

/// A cursor over wire-encoded bytes.
pub struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    pub fn is_empty(&self) -> bool {
        self.pos >= self.buf.len()
    }

    pub fn remaining(&self) -> &'a [u8] {
        &self.buf[self.pos.min(self.buf.len())..]
    }

    pub fn u8(&mut self) -> Result<u8, DecodeError> {
        let b = *self.buf.get(self.pos).ok_or(DecodeError::TooShort)?;
        self.pos += 1;
        Ok(b)
    }

    pub fn u32(&mut self) -> Result<u32, DecodeError> {
        let end = self.pos.checked_add(4).ok_or(DecodeError::TooShort)?;
        let s = self.buf.get(self.pos..end).ok_or(DecodeError::TooShort)?;
        self.pos = end;
        Ok(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
    }

    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8], DecodeError> {
        let end = self.pos.checked_add(n).ok_or(DecodeError::TooShort)?;
        let s = self.buf.get(self.pos..end).ok_or(DecodeError::TooShort)?;
        self.pos = end;
        Ok(s)
    }

    /// `decode_string`.
    pub fn string(&mut self) -> Result<&'a [u8], DecodeError> {
        let n = self.u32()? as usize;
        self.bytes(n)
    }

    /// `decode_mpint`: two's complement, big-endian.
    pub fn mpint(&mut self) -> Result<BigInt, DecodeError> {
        let raw = self.string()?;
        Ok(BigInt::from_signed_bytes_be(raw))
    }
}

/// Appends an SSH `string`.
pub fn put_string(out: &mut Vec<u8>, s: &[u8]) {
    out.extend_from_slice(&(s.len() as u32).to_be_bytes());
    out.extend_from_slice(s);
}

/// Appends an SSH `mpint` in minimal form (`BN#to_s(0)`): zero is empty, a
/// positive value with the high bit set gets a leading zero byte.
pub fn put_mpint(out: &mut Vec<u8>, n: &BigInt) {
    let bytes = if n.sign() == Sign::NoSign { Vec::new() } else { n.to_signed_bytes_be() };
    put_string(out, &bytes);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mpint_round_trip() {
        for v in [0i64, 1, 127, 128, 255, 256, -1, -129] {
            let n = BigInt::from(v);
            let mut out = Vec::new();
            put_mpint(&mut out, &n);
            assert_eq!(Reader::new(&out).mpint().unwrap(), n, "{v}");
        }
        let mut out = Vec::new();
        put_mpint(&mut out, &BigInt::from(128));
        assert_eq!(out, [0, 0, 0, 2, 0, 0x80]);
    }

    #[test]
    fn short_data() {
        assert_eq!(Reader::new(&[0, 0, 0, 5, 1]).string(), Err(DecodeError::TooShort));
    }
}
