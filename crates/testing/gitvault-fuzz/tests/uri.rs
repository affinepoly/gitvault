//! Target 4: the OAuth redirect URI parser and matching.

use gitvault_fuzz::alloc::CountingAlloc;
use gitvault_fuzz::targets::uri;
use gitvault_fuzz::{run, Target};

#[global_allocator]
static A: CountingAlloc = CountingAlloc;

#[test]
fn fuzz_redirect_uri() {
    run(Target::new("uri", 20_000).max_alloc(|n| 64 * n + (1 << 20)), uri::generate, uri::check);
}
