//! The git smart protocol on top of `gitvault-git`'s [`GitRunner`]:
//!
//! - [`pkt`]: pkt-line framing and side-band packets.
//! - [`receive`]: the receive-pack request (commands, capabilities, pack)
//!   and the report-status reply.
//! - [`transport::GitTransport`]: ref advertisements and upload-pack
//!   (protocol v0 and v2) through `--stateless-rpc`, and object
//!   quarantines for pushes.
//! - [`quarantine::Quarantine`]: a push's objects, indexed and checked for
//!   connectivity but invisible to the repository until migrated. Refs are
//!   never moved here; callers apply each update through gitvault-core's
//!   `UpdateRefService`.
//!
//! Every git command runs through [`GitRunner`]; nothing here spawns
//! processes directly.
//!
//! [`GitRunner`]: gitvault_git::runner::GitRunner

pub mod pkt;
pub mod quarantine;
pub mod receive;
pub mod transport;

pub use quarantine::{DryRunRefs, Quarantine};
pub use receive::{Command, Report, ReceiveRequest, RefStatus, Sideband};
pub use transport::{GitTransport, Service, UploadMode};
