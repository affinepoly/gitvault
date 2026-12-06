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
    /// More packet bytes than the reader's limit (see [`AsyncPktReader`]).
    TooLong,
    /// Reading the underlying stream failed.
    Io(String),
}

impl fmt::Display for PktError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PktError::Truncated => f.write_str("truncated pkt-line"),
            PktError::BadHeader => f.write_str("invalid pkt-line length"),
            PktError::TooLong => f.write_str("too many pkt-lines"),
            PktError::Io(e) => write!(f, "read error: {e}"),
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

/// Reads packets one at a time from an async stream, such as a request
/// body, without reading past the packet asked for.
///
/// # Note
/// The total number of bytes read is capped (header and payload), so a
/// client cannot make the server hold an unbounded command list in memory.
/// Whatever follows the last packet read (a receive-pack packfile) stays in
/// the stream for the caller.
pub struct AsyncPktReader<R> {
    inner: R,
    buf: Vec<u8>,
    read: usize,
    limit: usize,
}

impl<R: tokio::io::AsyncRead + Unpin> AsyncPktReader<R> {
    /// A reader over `inner` that reads at most `limit` packet bytes.
    ///
    /// # Parameters:
    /// - `inner`: the stream, positioned at a packet header.
    /// - `limit`: the most bytes (headers included) all packets may take.
    pub fn new(inner: R, limit: usize) -> Self {
        Self { inner, buf: Vec::new(), read: 0, limit }
    }

    /// The next packet.
    ///
    /// # Returns
    /// Ok(None) at the end of the stream before a header, Ok(Some(pkt))
    /// otherwise. The packet borrows the reader's buffer.
    ///
    /// # Errors
    /// [`PktError::Truncated`] when the stream ends inside a packet,
    /// [`PktError::BadHeader`] for an invalid length, [`PktError::TooLong`]
    /// past the limit, [`PktError::Io`] when reading fails.
    pub async fn next_pkt(&mut self) -> Result<Option<Pkt<'_>>, PktError> {
        use tokio::io::AsyncReadExt;
        let mut header = [0u8; 4];
        let mut got = 0;
        while got < 4 {
            let n = self.inner.read(&mut header[got..]).await.map_err(|e| PktError::Io(e.to_string()))?;
            if n == 0 {
                return if got == 0 { Ok(None) } else { Err(PktError::Truncated) };
            }
            got += n;
        }
        let len = std::str::from_utf8(&header)
            .ok()
            .filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|h| usize::from_str_radix(h, 16).ok())
            .ok_or(PktError::BadHeader)?;
        self.read += 4;
        let pkt = match len {
            0 => Pkt::Flush,
            1 => Pkt::Delim,
            2 => Pkt::ResponseEnd,
            3 => return Err(PktError::BadHeader),
            n if n > MAX_PACKET => return Err(PktError::BadHeader),
            n => {
                self.read += n - 4;
                if self.read > self.limit {
                    return Err(PktError::TooLong);
                }
                self.buf.resize(n - 4, 0);
                self.inner.read_exact(&mut self.buf).await.map_err(|e| match e.kind() {
                    std::io::ErrorKind::UnexpectedEof => PktError::Truncated,
                    _ => PktError::Io(e.to_string()),
                })?;
                return Ok(Some(Pkt::Data(&self.buf)));
            }
        };
        if self.read > self.limit {
            return Err(PktError::TooLong);
        }
        Ok(Some(pkt))
    }

    /// The stream, positioned after the last packet read.
    pub fn into_inner(self) -> R {
        self.inner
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

    #[tokio::test]
    async fn async_reader_stops_after_the_packet() {
        let mut out = Vec::new();
        write(&mut out, b"hello\n");
        flush(&mut out);
        out.extend_from_slice(b"PACKrest");
        let mut r = AsyncPktReader::new(&out[..], 100);
        assert_eq!(r.next_pkt().await.unwrap(), Some(Pkt::Data(b"hello\n")));
        assert_eq!(r.next_pkt().await.unwrap(), Some(Pkt::Flush));
        assert_eq!(r.into_inner(), b"PACKrest");
        assert_eq!(AsyncPktReader::new(&b"0010abc"[..], 100).next_pkt().await, Err(PktError::Truncated));
        assert_eq!(AsyncPktReader::new(&b"zz"[..], 100).next_pkt().await, Err(PktError::Truncated));
        assert_eq!(AsyncPktReader::new(&b""[..], 100).next_pkt().await, Ok(None));
        assert_eq!(AsyncPktReader::new(&out[..], 5).next_pkt().await, Err(PktError::TooLong));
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
