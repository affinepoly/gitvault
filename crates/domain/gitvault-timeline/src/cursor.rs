//! Timeline cursors: `CursorGenerator.generate_cursor(key, version: :v2)`
//! (app/platform/connection_wrappers/cursor_generator.rb:25-35), i.e.
//! `Base64.urlsafe_encode64("cursor:v2:" + MessagePack.pack([ms, prio, id]))`.
//! Byte-compatible so cursors issued by legacy keep working.

use crate::error::TimelineError;

/// `[timestamp_ms, sort_priority, id_string]`
/// (packages/pull_requests/app/models/timeline/placeholder.rb:87-93).
/// Ordering is Ruby's `Array#<=>`: element-wise, and the id compares as a
/// *string* (`"10" < "9"`), exactly as legacy does.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CursorKey {
    pub millis: i64,
    pub priority: i64,
    pub id: String,
}

const PREFIX: &[u8] = b"cursor:v2:";

pub fn encode(key: &CursorKey) -> String {
    let mut raw = PREFIX.to_vec();
    raw.push(0x93); // fixarray(3)
    pack_int(&mut raw, key.millis);
    pack_int(&mut raw, key.priority);
    pack_str(&mut raw, key.id.as_bytes());
    b64_encode(&raw)
}

/// `resolve_cursor` (cursor_generator.rb:57-79) restricted to v2 cursors of
/// the timeline shape. Anything else is `BadCursor`.
pub fn decode(cursor: &str) -> Result<CursorKey, TimelineError> {
    let raw = b64_decode(cursor).ok_or(TimelineError::BadCursor)?;
    let body = raw.strip_prefix(PREFIX).ok_or(TimelineError::BadCursor)?;
    let mut r = Reader { b: body, i: 0 };
    if r.byte()? != 0x93 {
        return Err(TimelineError::BadCursor);
    }
    let millis = r.int()?;
    let priority = r.int()?;
    let id = r.str()?;
    Ok(CursorKey { millis, priority, id })
}

fn pack_int(out: &mut Vec<u8>, v: i64) {
    if (0..=0x7f).contains(&v) {
        out.push(v as u8);
    } else if (-32..0).contains(&v) {
        out.push(v as i8 as u8);
    } else if v > 0 {
        let u = v as u64;
        if u <= 0xff {
            out.extend([0xcc, u as u8]);
        } else if u <= 0xffff {
            out.push(0xcd);
            out.extend((u as u16).to_be_bytes());
        } else if u <= 0xffff_ffff {
            out.push(0xce);
            out.extend((u as u32).to_be_bytes());
        } else {
            out.push(0xcf);
            out.extend(u.to_be_bytes());
        }
    } else if v >= i8::MIN as i64 {
        out.extend([0xd0, v as i8 as u8]);
    } else if v >= i16::MIN as i64 {
        out.push(0xd1);
        out.extend((v as i16).to_be_bytes());
    } else if v >= i32::MIN as i64 {
        out.push(0xd2);
        out.extend((v as i32).to_be_bytes());
    } else {
        out.push(0xd3);
        out.extend(v.to_be_bytes());
    }
}

fn pack_str(out: &mut Vec<u8>, s: &[u8]) {
    let n = s.len();
    if n < 32 {
        out.push(0xa0 | n as u8);
    } else if n <= 0xff {
        out.extend([0xd9, n as u8]);
    } else if n <= 0xffff {
        out.push(0xda);
        out.extend((n as u16).to_be_bytes());
    } else {
        out.push(0xdb);
        out.extend((n as u32).to_be_bytes());
    }
    out.extend_from_slice(s);
}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], TimelineError> {
        let s = self.b.get(self.i..self.i + n).ok_or(TimelineError::BadCursor)?;
        self.i += n;
        Ok(s)
    }
    fn byte(&mut self) -> Result<u8, TimelineError> {
        Ok(self.take(1)?[0])
    }
    fn be<const N: usize>(&mut self) -> Result<[u8; N], TimelineError> {
        let mut a = [0u8; N];
        a.copy_from_slice(self.take(N)?);
        Ok(a)
    }
    fn int(&mut self) -> Result<i64, TimelineError> {
        let t = self.byte()?;
        Ok(match t {
            0x00..=0x7f => t as i64,
            0xe0..=0xff => t as i8 as i64,
            0xcc => self.byte()? as i64,
            0xcd => u16::from_be_bytes(self.be()?) as i64,
            0xce => u32::from_be_bytes(self.be()?) as i64,
            0xcf => i64::try_from(u64::from_be_bytes(self.be()?)).map_err(|_| TimelineError::BadCursor)?,
            0xd0 => self.byte()? as i8 as i64,
            0xd1 => i16::from_be_bytes(self.be()?) as i64,
            0xd2 => i32::from_be_bytes(self.be()?) as i64,
            0xd3 => i64::from_be_bytes(self.be()?),
            _ => return Err(TimelineError::BadCursor),
        })
    }
    fn str(&mut self) -> Result<String, TimelineError> {
        let t = self.byte()?;
        let n = match t {
            0xa0..=0xbf => (t & 0x1f) as usize,
            0xd9 => self.byte()? as usize,
            0xda => u16::from_be_bytes(self.be()?) as usize,
            0xdb => u32::from_be_bytes(self.be()?) as usize,
            _ => return Err(TimelineError::BadCursor),
        };
        String::from_utf8(self.take(n)?.to_vec()).map_err(|_| TimelineError::BadCursor)
    }
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Ruby `Base64.urlsafe_encode64` (padded).
fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for k in 0..4 {
            if k <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Ruby `Base64.urlsafe_decode64`: padding optional, strict otherwise.
fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let s = s.trim_end_matches('=');
    if s.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut acc = 0u32;
    let mut bits = 0;
    for c in s.bytes() {
        let v = ALPHABET.iter().position(|&a| a == c)? as u32;
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}
