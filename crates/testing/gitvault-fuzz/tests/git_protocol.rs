//! Target 5a: pkt-line, receive-pack requests and reports, smart-HTTP
//! headers.

use gitvault_fuzz::alloc::CountingAlloc;
use gitvault_fuzz::targets::git;
use gitvault_fuzz::{run, Target};

#[global_allocator]
static A: CountingAlloc = CountingAlloc;

#[test]
fn fuzz_git_protocol() {
    run(Target::new("receive_pack", 1500).max_alloc(|n| 64 * n + (16 << 20)), git::generate_receive, git::check_receive);
    run(Target::new("git_headers", 5000).max_alloc(|n| 64 * n + (1 << 20)), git::generate_headers, git::check_headers);
}
