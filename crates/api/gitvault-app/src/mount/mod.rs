//! One module per mounted endpoint crate: its stores (`Stores`, a field of
//! [`crate::Full`]), its backend trait implemented for `Full`, and its
//! routes (`routes()`, merged by [`crate::routes::app`]).
//!
//! Not mounted:
//! - `gitvault-api-security`: its credential mapping is looser than legacy
//!   (review-findings 1.2); `Full` can implement its backend later.
//! - `gitvault-git-http`: smart HTTP needs its own host and listener.

pub mod protection;
