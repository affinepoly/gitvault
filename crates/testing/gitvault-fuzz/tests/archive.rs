//! Target 2: migration archive reader.

use gitvault_fuzz::alloc::CountingAlloc;
use gitvault_fuzz::targets::archive;
use gitvault_fuzz::{run, Target};

#[global_allocator]
static A: CountingAlloc = CountingAlloc;

#[test]
fn fuzz_archive() {
    run(Target::new("archive", 300).max_alloc(archive::max_alloc), archive::generate, archive::check);
}
