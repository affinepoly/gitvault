//! The receive-pack request and its status report
//! (`Documentation/gitprotocol-pack.txt`, "Reference Update Request and
//! Packfile Transfer" and "Report Status").
//!
//! Request:
//!
//! ```text
//! *shallow-line
//! command-list        first command carries "\0<capabilities>"
//! flush
//! [push-options flush]  only with the push-options capability
//! [packfile]          absent when every command is a delete
//! ```
//!
//! This module parses the request without running git, so that the commands
//! can go through the ref write path one by one instead of letting
//! `git receive-pack` move refs.

use std::fmt;

use gitvault_core::refs::Oid;

use crate::pkt::{self, Pkt, PktReader};

/// One `<old> <new> <ref>` command. The ref name is kept raw: validating it
/// is policy (legacy answers "funny refname"), not framing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub old: Oid,
    pub new: Oid,
    pub name: String,
}

impl Command {
    pub fn is_delete(&self) -> bool {
        self.new.is_zero()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceiveRequest {
    pub commands: Vec<Command>,
    /// Capabilities the client selected, such as `report-status`, `atomic`,
    /// `side-band-64k`, `agent=git/2.39.5`.
    pub capabilities: Vec<String>,
    /// `shallow <oid>` lines (a push from a shallow clone).
    pub shallow: Vec<Oid>,
    pub push_options: Vec<String>,
    /// The packfile, possibly empty.
    pub pack: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProtocolError {
    Pkt(pkt::PktError),
    /// A command line that is not `<old> <new> <ref>`.
    BadCommand(String),
    /// `push-cert` was sent; it is never advertised.
    PushCertNotSupported,
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProtocolError::Pkt(e) => write!(f, "{e}"),
            ProtocolError::BadCommand(line) => write!(f, "protocol error: expected old/new/ref, got '{line}'"),
            ProtocolError::PushCertNotSupported => f.write_str("push certificates are not supported"),
        }
    }
}

impl std::error::Error for ProtocolError {}

impl From<pkt::PktError> for ProtocolError {
    fn from(e: pkt::PktError) -> Self {
        ProtocolError::Pkt(e)
    }
}

/// Which side-band the client asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sideband {
    None,
    /// `side-band`: packets of at most 1000 bytes.
    Small,
    /// `side-band-64k`.
    Large,
}

/// Where [`HeadParser`] is in the request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    Commands,
    PushOptions,
    Done,
}

/// The request up to the packfile, fed one packet at a time, so the same
/// rules apply to a buffered body ([`ReceiveRequest::parse`]) and a
/// streamed one ([`ReceiveRequest::read_head`]).
struct HeadParser {
    req: ReceiveRequest,
    first: bool,
    section: Section,
}

impl HeadParser {
    fn new() -> Self {
        let req = ReceiveRequest {
            commands: Vec::new(),
            capabilities: Vec::new(),
            shallow: Vec::new(),
            push_options: Vec::new(),
            pack: Vec::new(),
        };
        Self { req, first: true, section: Section::Commands }
    }

    /// Feeds one packet; `None` is the end of the input.
    fn feed(&mut self, pkt: Option<Pkt<'_>>) -> Result<(), ProtocolError> {
        match self.section {
            Section::Done => Ok(()),
            Section::Commands => {
                let line = match pkt {
                    None | Some(Pkt::Flush) => {
                        self.section = if self.req.has_capability("push-options") && pkt.is_some() {
                            Section::PushOptions
                        } else {
                            Section::Done
                        };
                        return Ok(());
                    }
                    Some(Pkt::Delim | Pkt::ResponseEnd) => return Ok(()),
                    Some(Pkt::Data(d)) => pkt::trim_lf(d),
                };
                self.command_line(&String::from_utf8_lossy(line))
            }
            Section::PushOptions => {
                match pkt {
                    None | Some(Pkt::Flush) => self.section = Section::Done,
                    Some(Pkt::Data(d)) => {
                        self.req.push_options.push(String::from_utf8_lossy(pkt::trim_lf(d)).into_owned())
                    }
                    Some(_) => {}
                }
                Ok(())
            }
        }
    }

    fn command_line(&mut self, line: &str) -> Result<(), ProtocolError> {
        if let Some(oid) = line.strip_prefix("shallow ") {
            self.req.shallow.push(Oid::new(oid).ok_or_else(|| ProtocolError::BadCommand(line.to_string()))?);
            return Ok(());
        }
        if line.starts_with("push-cert") {
            return Err(ProtocolError::PushCertNotSupported);
        }
        let (cmd, caps) = match line.split_once('\0') {
            Some((c, caps)) => (c, Some(caps)),
            None => (line, None),
        };
        if self.first {
            if let Some(caps) = caps {
                self.req.capabilities = caps.split(' ').filter(|c| !c.is_empty()).map(str::to_owned).collect();
            }
            self.first = false;
        }
        self.req.commands.push(parse_command(cmd)?);
        Ok(())
    }

    fn done(&self) -> bool {
        self.section == Section::Done
    }
}

impl ReceiveRequest {
    /// Parses a whole buffered request; the rest after the commands (and
    /// push options) is the pack.
    ///
    /// # Parameters:
    /// - `body`: the request body.
    ///
    /// # Returns
    /// Ok() and the request, with `pack` holding the remaining bytes.
    ///
    /// # Errors
    /// A [`ProtocolError`] for bad framing or command lines.
    pub fn parse(mut body: Vec<u8>) -> Result<Self, ProtocolError> {
        let mut r = PktReader::new(&body);
        let mut p = HeadParser::new();
        while !p.done() {
            p.feed(r.next_pkt()?)?;
        }
        let pos = r.position();
        let mut req = p.req;
        req.pack = body.split_off(pos);
        Ok(req)
    }

    /// Reads the request up to the packfile from a stream and leaves the
    /// packfile in it, for streaming into a quarantine.
    ///
    /// # Parameters:
    /// - `body`: the request stream, at its first packet.
    /// - `limit`: the most bytes the commands and push options may take.
    ///
    /// # Returns
    /// Ok() and the request (with an empty `pack`) and the stream positioned
    /// at the packfile.
    ///
    /// # Errors
    /// A [`ProtocolError`] for bad framing, bad command lines, or a command
    /// section over `limit`.
    pub async fn read_head<R: tokio::io::AsyncRead + Unpin>(body: R, limit: usize) -> Result<(Self, R), ProtocolError> {
        let mut r = pkt::AsyncPktReader::new(body, limit);
        let mut p = HeadParser::new();
        while !p.done() {
            p.feed(r.next_pkt().await?)?;
        }
        Ok((p.req, r.into_inner()))
    }

    pub fn has_capability(&self, name: &str) -> bool {
        self.capabilities.iter().any(|c| c == name)
    }

    pub fn atomic(&self) -> bool {
        self.has_capability("atomic")
    }

    /// The client wants a status report (`report-status` or `report-status-v2`).
    pub fn report_status(&self) -> bool {
        self.has_capability("report-status") || self.has_capability("report-status-v2")
    }

    pub fn sideband(&self) -> Sideband {
        if self.has_capability("side-band-64k") {
            Sideband::Large
        } else if self.has_capability("side-band") {
            Sideband::Small
        } else {
            Sideband::None
        }
    }
}

fn parse_command(line: &str) -> Result<Command, ProtocolError> {
    let bad = || ProtocolError::BadCommand(line.to_owned());
    let mut parts = line.splitn(3, ' ');
    let (Some(old), Some(new), Some(name)) = (parts.next(), parts.next(), parts.next()) else {
        return Err(bad());
    };
    let (old, new) = (Oid::new(old).ok_or_else(bad)?, Oid::new(new).ok_or_else(bad)?);
    if name.is_empty() {
        return Err(bad());
    }
    Ok(Command { old, new, name: name.to_owned() })
}

/// The outcome of one command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefStatus {
    Ok,
    /// `ng <ref> <reason>`.
    Rejected(String),
}

/// The report-status reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// `Ok` for `unpack ok`, otherwise the text after `unpack `.
    pub unpack: Result<(), String>,
    pub refs: Vec<(String, RefStatus)>,
    /// Text shown to the user as `remote: ...` lines (side-band channel 2).
    /// Dropped when the client did not ask for a side-band.
    pub messages: String,
}

impl Report {
    /// The response body. Without `report-status` git expects no report;
    /// messages still go out on the side-band if there is one.
    pub fn encode(&self, report_status: bool, sideband: Sideband) -> Vec<u8> {
        let mut status = Vec::new();
        if report_status {
            match &self.unpack {
                Ok(()) => pkt::write(&mut status, b"unpack ok\n"),
                Err(e) => pkt::write(&mut status, &status_line(format!("unpack {}", one_line(e)))),
            }
            for (name, st) in &self.refs {
                let line = match st {
                    RefStatus::Ok => format!("ok {name}"),
                    RefStatus::Rejected(reason) => format!("ng {name} {}", one_line(reason)),
                };
                pkt::write(&mut status, &status_line(line));
            }
            pkt::flush(&mut status);
        }
        let max = match sideband {
            Sideband::None => return status,
            Sideband::Small => 1000,
            Sideband::Large => pkt::MAX_PACKET,
        };
        let mut out = Vec::new();
        if !self.messages.is_empty() {
            let mut msg = self.messages.clone();
            if !msg.ends_with('\n') {
                msg.push('\n');
            }
            pkt::write_sideband(&mut out, 2, msg.as_bytes(), max);
        }
        if !status.is_empty() {
            pkt::write_sideband(&mut out, 1, &status, max);
        }
        pkt::flush(&mut out);
        out
    }
}

/// One report line with its `\n`, cut (at a character boundary) so that it
/// fits one packet: a long reason or git error must not make
/// [`pkt::write`] panic. The ref name comes first and is bounded by the
/// request's own packet size, so only the reason is lost.
fn status_line(mut line: String) -> Vec<u8> {
    if line.len() > pkt::MAX_PAYLOAD - 1 {
        let mut end = pkt::MAX_PAYLOAD - 1;
        while !line.is_char_boundary(end) {
            end -= 1;
        }
        line.truncate(end);
    }
    line.push('\n');
    line.into_bytes()
}

/// A status reason must stay on one line.
fn one_line(s: &str) -> String {
    s.replace(['\n', '\r'], " ").trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "1111111111111111111111111111111111111111";
    const B: &str = "2222222222222222222222222222222222222222";
    const Z: &str = "0000000000000000000000000000000000000000";

    fn request(lines: &[&str], tail: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for l in lines {
            pkt::write(&mut out, l.as_bytes());
        }
        pkt::flush(&mut out);
        out.extend_from_slice(tail);
        out
    }

    #[test]
    fn parses_commands_capabilities_and_pack() {
        let first = format!("{A} {B} refs/heads/main\0 report-status side-band-64k atomic agent=git/2.39");
        let second = format!("{B} {Z} refs/heads/old");
        let req = ReceiveRequest::parse(request(&[&first, &second], b"PACK....")).unwrap();
        assert_eq!(req.commands.len(), 2);
        assert_eq!(req.commands[0].name, "refs/heads/main");
        assert!(req.commands[1].is_delete());
        assert!(req.atomic() && req.report_status());
        assert_eq!(req.sideband(), Sideband::Large);
        assert_eq!(req.pack, b"PACK....");
    }

    #[test]
    fn parses_shallow_and_push_options() {
        let first = format!("{A} {B} refs/heads/x\0report-status push-options");
        let mut body = request(&[&format!("shallow {A}"), &first], b"");
        pkt::write(&mut body, b"ci.skip\n");
        pkt::flush(&mut body);
        body.extend_from_slice(b"PACK");
        let req = ReceiveRequest::parse(body).unwrap();
        assert_eq!(req.shallow.len(), 1);
        assert_eq!(req.push_options, vec!["ci.skip".to_string()]);
        assert_eq!(req.pack, b"PACK");
    }

    #[tokio::test]
    async fn streamed_head_leaves_the_pack() {
        let first = format!("{A} {B} refs/heads/x\0report-status push-options");
        let mut body = request(&[&format!("shallow {A}"), &first], b"");
        pkt::write(&mut body, b"ci.skip\n");
        pkt::flush(&mut body);
        body.extend_from_slice(b"PACK");
        let (req, rest) = ReceiveRequest::read_head(&body[..], 4096).await.unwrap();
        assert_eq!(req, ReceiveRequest { pack: Vec::new(), ..ReceiveRequest::parse(body.clone()).unwrap() });
        assert_eq!(rest, b"PACK");
        assert!(matches!(ReceiveRequest::read_head(&body[..], 10).await, Err(ProtocolError::Pkt(pkt::PktError::TooLong))));
        let (empty, rest) = ReceiveRequest::read_head(&b"0000"[..], 10).await.unwrap();
        assert!(empty.commands.is_empty() && rest.is_empty());
    }

    #[test]
    fn rejects_malformed_commands() {
        assert!(matches!(ReceiveRequest::parse(request(&["nonsense"], b"")), Err(ProtocolError::BadCommand(_))));
        let cert = request(&["push-cert\0report-status"], b"");
        assert_eq!(ReceiveRequest::parse(cert), Err(ProtocolError::PushCertNotSupported));
    }

    /// Found by the gitvault-fuzz `receive_pack` target: a long ref name
    /// with a rejection reason (or a long unpack error) made a report line
    /// longer than one packet, and `pkt::write` panicked.
    #[test]
    fn long_report_lines_are_cut_to_one_packet() {
        // The longest name a command packet can carry.
        let name = format!("refs/heads/{}", "n".repeat(pkt::MAX_PAYLOAD - 82 - 11));
        let line = format!("{A} {B} {name}");
        assert_eq!(line.len(), pkt::MAX_PAYLOAD);
        let req = ReceiveRequest::parse(request(&[&line], b"")).unwrap();
        let report = Report {
            unpack: Err(format!("index-pack failed: {}", "e".repeat(70_000))),
            refs: vec![(req.commands[0].name.clone(), RefStatus::Rejected("protected branch hook declined".into()))],
            messages: String::new(),
        };
        for sideband in [Sideband::None, Sideband::Small, Sideband::Large] {
            let out = report.encode(true, sideband);
            assert!(!out.is_empty());
        }
        let plain = report.encode(true, Sideband::None);
        let mut r = PktReader::new(&plain);
        let Some(Pkt::Data(unpack)) = r.next_pkt().unwrap() else { panic!() };
        assert_eq!(unpack.len(), pkt::MAX_PAYLOAD);
        assert!(unpack.starts_with(b"unpack index-pack failed: ") && unpack.ends_with(b"e\n"));
        let Some(Pkt::Data(ng)) = r.next_pkt().unwrap() else { panic!() };
        assert!(ng.starts_with(format!("ng {name} protected").as_bytes()) && ng.ends_with(b"\n"));
        assert!(ng.len() <= pkt::MAX_PAYLOAD);
    }

    #[test]
    fn report_encoding() {
        let report = Report {
            unpack: Ok(()),
            refs: vec![
                ("refs/heads/a".into(), RefStatus::Ok),
                ("refs/heads/b".into(), RefStatus::Rejected("protected branch hook declined".into())),
            ],
            messages: "error: GH006".into(),
        };
        let plain = report.encode(true, Sideband::None);
        assert_eq!(
            String::from_utf8(plain).unwrap(),
            "000eunpack ok\n0014ok refs/heads/a\n0033ng refs/heads/b protected branch hook declined\n0000"
        );
        let banded = report.encode(true, Sideband::Large);
        let mut r = PktReader::new(&banded);
        assert_eq!(r.next_pkt().unwrap(), Some(Pkt::Data(b"\x02error: GH006\n")));
        let Some(Pkt::Data(d)) = r.next_pkt().unwrap() else { panic!() };
        assert_eq!(d[0], 1);
        assert!(d.ends_with(b"0000"));
        assert_eq!(r.next_pkt().unwrap(), Some(Pkt::Flush));
        assert_eq!(r.next_pkt().unwrap(), None);
        assert!(report.encode(false, Sideband::None).is_empty());
    }
}
