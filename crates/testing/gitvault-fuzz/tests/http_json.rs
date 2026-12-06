//! Targets 5b and 6: LFS batch JSON and the main write endpoints, through
//! the routers in process. Never a 5xx, never a panic.

use gitvault_fuzz::targets::http;
use gitvault_fuzz::{run, Target};

#[test]
fn fuzz_lfs_batch() {
    run(Target::new("lfs_batch", 600), http::generate_lfs, http::check_lfs);
}

#[test]
fn fuzz_write_endpoints() {
    run(Target::new("write_endpoints", 100), http::generate_write, http::check_write);
}
