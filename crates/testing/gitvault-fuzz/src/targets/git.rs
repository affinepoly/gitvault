//! Target 5a: git smart-protocol framing (`gitvault-git-transport`) and the
//! smart-HTTP request headers (`gitvault-git-http`).
//!
//! The upload-pack request body is not parsed in Rust: it is piped to
//! `git upload-pack` unchanged, so only its headers are covered here.
//!
//! Properties:
//! - `PktReader` never panics, always advances, never reads past the
//!   buffer and never yields a packet longer than git's `LARGE_PACKET_MAX`;
//! - `ReceiveRequest::parse` never panics; the pack is exactly the bytes
//!   after the parsed commands; every command has a ref name;
//! - the report for any parsed request (each ref accepted or rejected with
//!   any reason, any side-band mode) encodes without panicking into
//!   well-formed packets of at most `LARGE_PACKET_MAX` bytes;
//! - `parse_credentials`, `valid_protocol_header` and `wants_v2` never
//!   panic, and a header that `valid_protocol_header` accepts is short and
//!   in git's alphabet.

use axum::http::{header, HeaderMap, HeaderValue};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use gitvault_git_http::access::parse_credentials;
use gitvault_git_transport::pkt::{self, Pkt, PktReader, MAX_PACKET};
use gitvault_git_transport::transport::{valid_protocol_header, wants_v2};
use gitvault_git_transport::{ReceiveRequest, RefStatus, Report, Sideband};

use crate::Rng;

/// Reasons a push can report, from short to longer than a packet.
fn reasons(name: &str) -> Vec<String> {
    vec![
        "funny refname".into(),
        "deny updating a hidden ref".into(),
        format!("refusing to delete the current branch: {name}"),
        "protected branch hook declined\nsecond line\r".into(),
        "x".repeat(70_000),
    ]
}

/// Every packet of `buf` is well formed and within `MAX_PACKET`; returns
/// the data packets.
fn packets(buf: &[u8]) -> Vec<Vec<u8>> {
    let mut r = PktReader::new(buf);
    let mut out = Vec::new();
    loop {
        let before = r.position();
        match r.next_pkt() {
            Ok(None) => break,
            Ok(Some(Pkt::Data(d))) => {
                assert!(d.len() + 4 <= MAX_PACKET, "packet of {} bytes", d.len() + 4);
                out.push(d.to_vec());
            }
            Ok(Some(_)) => {}
            Err(e) => panic!("encoded report is not pkt-lines: {e}"),
        }
        assert!(r.position() > before, "reader did not advance");
    }
    out
}

pub fn check_pkt(input: &[u8]) {
    let mut r = PktReader::new(input);
    loop {
        let before = r.position();
        match r.next_pkt() {
            Ok(None) | Err(_) => break,
            Ok(Some(p)) => {
                if let Pkt::Data(d) = p {
                    assert!(d.len() + 4 <= MAX_PACKET, "accepted a {}-byte packet", d.len() + 4);
                }
                assert!(r.position() > before && r.position() <= input.len());
            }
        }
    }
}

pub fn check_receive(input: &[u8]) {
    check_pkt(input);
    let Ok(req) = ReceiveRequest::parse(input.to_vec()) else { return };
    assert!(input.ends_with(&req.pack), "pack is not the tail of the body");
    for c in &req.commands {
        assert!(!c.name.is_empty());
    }
    let _ = (req.atomic(), req.report_status(), req.sideband());
    for pick in 0..reasons("").len() + 1 {
        let refs = req
            .commands
            .iter()
            .map(|c| {
                let status = match reasons(&c.name).into_iter().nth(pick) {
                    Some(r) => RefStatus::Rejected(r),
                    None => RefStatus::Ok,
                };
                (c.name.clone(), status)
            })
            .collect();
        let unpack = if pick % 2 == 0 { Ok(()) } else { Err(reasons("").swap_remove(pick.min(4))) };
        let report = Report { unpack, refs, messages: format!("error: GH006 {}", "m".repeat(pick * 300)) };
        for sideband in [Sideband::None, Sideband::Small, Sideband::Large] {
            let out = report.encode(true, sideband);
            let data = packets(&out);
            if sideband != Sideband::None {
                // The status report rides on band 1 and must itself be
                // pkt-lines.
                let band1: Vec<u8> = data.iter().filter(|d| d.first() == Some(&1)).flat_map(|d| d[1..].to_vec()).collect();
                packets(&band1);
            }
            let _ = report.encode(false, sideband);
        }
    }
}

pub fn check_headers(input: &[u8]) {
    let text = String::from_utf8_lossy(input);
    let ok = valid_protocol_header(&text);
    if ok {
        assert!(text.len() <= 256);
        assert!(text.bytes().all(|b| b.is_ascii_alphanumeric() || b"=:.-_".contains(&b)));
    }
    let _ = wants_v2(Some(&text));
    let mut headers = HeaderMap::new();
    if let Ok(v) = HeaderValue::from_bytes(input) {
        headers.insert(header::AUTHORIZATION, v);
    }
    let _ = parse_credentials(&headers);
    let mut headers = HeaderMap::new();
    if let Ok(v) = HeaderValue::from_str(&format!("Basic {}", STANDARD.encode(input))) {
        headers.insert(header::AUTHORIZATION, v);
    }
    let _ = parse_credentials(&headers);
}

// ---- generators ----

const OIDS: &[&str] = &[
    "1111111111111111111111111111111111111111",
    "0000000000000000000000000000000000000000",
    "2222222222222222222222222222222222222222222222222222222222222222",
    "111111111111111111111111111111111111111",
    "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz",
    "",
];
const NAMES: &[&str] = &["refs/heads/main", "refs/heads/x", "refs/tags/v1", "HEAD", "refs/pull/1/head", "refs/heads/a..b", "", " ", "refs/heads/\u{0}"];
const CAPS: &[&str] = &["report-status", "report-status-v2", "side-band-64k", "side-band", "atomic", "push-options", "agent=git/2.47", "ofs-delta", "quiet", ""];

fn header(rng: &mut Rng, len: usize) -> Vec<u8> {
    match rng.below(12) {
        0 => b"0000".to_vec(),
        1 => b"0001".to_vec(),
        2 => b"0002".to_vec(),
        3 => b"0003".to_vec(),
        4 => b"ffff".to_vec(),
        5 => b"fff0".to_vec(),
        6 => b"zzzz".to_vec(),
        7 => b"00 4".to_vec(),
        _ => format!("{:04x}", (len + 4).min(0xffff)).into_bytes(),
    }
}

pub fn generate_receive(rng: &mut Rng) -> Vec<u8> {
    let mut out = Vec::new();
    let mut first = true;
    for _ in 0..rng.len(12) {
        let line = match rng.below(10) {
            0 => format!("shallow {}", rng.pick(OIDS)),
            1 => "push-cert\0report-status".to_string(),
            _ => {
                let name = if rng.one_in(12) {
                    format!("refs/heads/{}", "n".repeat(rng.pick(&[100usize, 4096, 65_400, 65_440, 65_500]).to_owned()))
                } else {
                    rng.pick(NAMES).to_string()
                };
                let mut l = format!("{} {} {}", rng.pick(OIDS), rng.pick(OIDS), name);
                if first || rng.one_in(8) {
                    let caps: Vec<&str> = (0..rng.len(6)).map(|_| *rng.pick(CAPS)).collect();
                    l.push('\0');
                    l.push_str(&caps.join(" "));
                }
                first = false;
                l
            }
        };
        let mut payload = line.into_bytes();
        if rng.one_in(2) {
            payload.push(b'\n');
        }
        out.extend_from_slice(&header(rng, payload.len()));
        out.extend_from_slice(&payload);
    }
    if !rng.one_in(6) {
        pkt::flush(&mut out);
    }
    if rng.one_in(3) {
        for _ in 0..rng.len(3) {
            let o = rng.pick(&["ci.skip", "", "x=y"]).as_bytes().to_vec();
            out.extend_from_slice(&header(rng, o.len()));
            out.extend_from_slice(&o);
        }
        pkt::flush(&mut out);
    }
    if rng.one_in(2) {
        out.extend_from_slice(b"PACK\0\0\0\x02");
        out.extend_from_slice(&rng.bytes(64));
    }
    if rng.one_in(6) {
        rng.mutate(&mut out, 1 << 18);
    }
    out
}

pub fn generate_headers(rng: &mut Rng) -> Vec<u8> {
    let mut out = match rng.below(4) {
        0 => format!("Basic {}", STANDARD.encode(format!("{}:{}", rng.pick(&["ghp_", "x", "", "ghp_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"]), rng.pick(&["", "x-oauth-basic", "ghp_bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "pw"])))).into_bytes(),
        1 => rng.pick(&["version=2", "version=2:object-format=sha256", "version=1", "", "a:b:c", "version=2\0"]).as_bytes().to_vec(),
        2 => rng.pick(&["Basic", "Basic ", "basic !!!", "Bearer x", "Basic Og==", "Basic ===="]).as_bytes().to_vec(),
        _ => rng.bytes(300),
    };
    if rng.one_in(4) {
        rng.mutate(&mut out, 1024);
    }
    out
}
