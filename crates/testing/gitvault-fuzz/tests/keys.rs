//! Target 3: SSH public keys and SSHSIG signatures.

use gitvault_fuzz::alloc::CountingAlloc;
use gitvault_fuzz::targets::keys;
use gitvault_fuzz::{run, Target};

#[global_allocator]
static A: CountingAlloc = CountingAlloc;

#[test]
fn fuzz_ssh_keys_and_signatures() {
    run(Target::new("ssh_key", 1500).max_alloc(|n| 64 * n + (16 << 20)), keys::generate_key, keys::check_key);
    run(Target::new("sshsig", 1500).max_alloc(|n| 64 * n + (16 << 20)), keys::generate_sig, keys::check_sig);
}
