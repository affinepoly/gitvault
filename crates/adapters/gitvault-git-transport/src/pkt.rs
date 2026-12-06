//! pkt-line framing (git `Documentation/gitprotocol-common.txt`).
//!
//! A packet is four lowercase hex digits giving the total length (header
//! included) followed by the payload. `0000` is a flush, `0001` a delimiter
//! and `0002` a response end (protocol v2).

use std::fmt;

/// Largest packet git accepts, header included (`LARGE_PACKET_MAX`).
pub const MAX_PACKET: usize = 65520;
/// Largest payload of one packet.
pub const MAX_PAYLOAD: usize = MAX_PACKET - 4;

pub const FLUSH: &[u8] = b"0000";

/// One packet read from a buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pkt<'a> {
    Data(&'a [u8]),
    Flush,
    Delim,
    ResponseEnd,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PktError {
    /// The buffer ended inside a packet.
    Truncated,
    /// The length header is not four hex digits, or is 3 (invalid).
    BadHeader,
}

impl fmt::Display for PktError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PktError::Truncated => f.write_str("truncated pkt-line"),
            PktError::BadHeader => f.write_str("invalid pkt-line length"),
        }
    }
}

impl std::error::Error for PktError {}

/// Appends `payload` as one packet. Panics if it exceeds [`MAX_PAYLOAD`];
/// callers split larger data (see [`write_sideband`]).
pub fn write(out: &mut Vec<u8>, payload: &[u8]) {
    assert!(payload.len() <= MAX_PAYLOAD, "pkt-line payload too large");
    out.extend_from_slice(format!("{:04x}", payload.len() + 4).as_bytes());
    out.extend_from_slice(payload);
}

/// Appends a flush packet.
pub fn flush(out: &mut Vec<u8>) {
    out.extend_from_slice(FLUSH);
}

/// Appends `data` on side-band channel `band` (1 data, 2 progress, 3 error),
/// split so that every packet stays within `max_packet` bytes (1000 for
/// `side-band`, [`MAX_PACKET`] for `side-band-64k`).
pub fn write_sideband(out: &mut Vec<u8>, band: u8, data: &[u8], max_packet: usize) {
    let chunk = max_packet - 5;
    for part in data.chunks(chunk) {
        let mut payload = Vec::with_capacity(part.len() + 1);
        payload.push(band);
        payload.extend_from_slice(part);
        write(out, &payload);
    }
}

/// Reads packets from a byte buffer.
pub struct PktReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> PktReader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    /// The next packet, or `None` at the end of the buffer.
    pub fn next_pkt(&mut self) -> Result<Option<Pkt<'a>>, PktError> {
        if self.pos == self.buf.len() {
            return Ok(None);
        }
        let header = self.buf.get(self.pos..self.pos + 4).ok_or(PktError::Truncated)?;
        let len = std::str::from_utf8(header)
            .ok()
            .filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|h| usize::from_str_radix(h, 16).ok())
            .ok_or(PktError::BadHeader)?;
        let pkt = match len {
            0 => Pkt::Flush,
            1 => Pkt::Delim,
            2 => Pkt::ResponseEnd,
            3 => return Err(PktError::BadHeader),
            // git dies with "protocol error: bad line length" on a packet
            // over LARGE_PACKET_MAX (`pkt-line.c`).
            n if n > MAX_PACKET => return Err(PktError::BadHeader),
            n => {
                let data = self.buf.get(self.pos + 4..self.pos + n).ok_or(PktError::Truncated)?;
                self.pos += n;
                return Ok(Some(Pkt::Data(data)));
            }
        };
        self.pos += 4;
        Ok(Some(pkt))
    }

    /// Bytes not consumed yet (for a receive-pack request: the packfile).
    pub fn position(&self) -> usize {
        self.pos
    }
}

/// Strips one trailing `\n`, as git does for text packets.
pub fn trim_lf(data: &[u8]) -> &[u8] {
    data.strip_suffix(b"\n").unwrap_or(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let mut out = Vec::new();
        write(&mut out, b"hello\n");
        flush(&mut out);
        out.extend_from_slice(b"PACKrest");
        assert_eq!(&out[..10], b"000ahello\n");
        let mut r = PktReader::new(&out);
        assert_eq!(r.next_pkt().unwrap(), Some(Pkt::Data(b"hello\n")));
        assert_eq!(r.next_pkt().unwrap(), Some(Pkt::Flush));
        assert_eq!(&out[r.position()..], b"PACKrest");
    }

    #[test]
    fn rejects_bad_headers() {
        assert_eq!(PktReader::new(b"zzzz").next_pkt(), Err(PktError::BadHeader));
        assert_eq!(PktReader::new(b"0003").next_pkt(), Err(PktError::BadHeader));
        assert_eq!(PktReader::new(b"0010abc").next_pkt(), Err(PktError::Truncated));
        assert_eq!(PktReader::new(b"00").next_pkt(), Err(PktError::Truncated));
    }

    /// Found by the gitvault-fuzz `receive_pack` target: a length header
    /// over git's LARGE_PACKET_MAX (`fff1` to `ffff`) was accepted, so a
    /// command line could carry a ref name too long to echo back in a
    /// report packet.
    #[test]
    fn rejects_packets_over_large_packet_max() {
        let mut big = format!("{:04x}", MAX_PACKET).into_bytes();
        big.extend(std::iter::repeat_n(b'x', MAX_PAYLOAD));
        assert_eq!(PktReader::new(&big).next_pkt().unwrap(), Some(Pkt::Data(&big[4..])));
        for len in [MAX_PACKET + 1, 0xffff] {
            let mut over = format!("{len:04x}").into_bytes();
            over.extend(std::iter::repeat_n(b'x', len - 4));
            assert_eq!(PktReader::new(&over).next_pkt(), Err(PktError::BadHeader), "{len:04x}");
        }
    }

    #[test]
    fn sideband_splits() {
        let mut out = Vec::new();
        write_sideband(&mut out, 2, &[b'x'; 2000], 1000);
        let mut r = PktReader::new(&out);
        let mut total = 0;
        while let Some(Pkt::Data(d)) = r.next_pkt().unwrap() {
            assert_eq!(d[0], 2);
            assert!(d.len() + 4 <= 1000);
            total += d.len() - 1;
        }
        assert_eq!(total, 2000);
    }
}
