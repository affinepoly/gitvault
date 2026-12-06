//! Fixtures shared by the integration tests. The code lives in
//! `src/test_support.rs` so inline tests use the same helpers.
#![allow(dead_code)]

#[path = "../../src/test_support.rs"]
mod test_support;

#[allow(unused_imports)]
pub use test_support::{git_in, TestRepo};
