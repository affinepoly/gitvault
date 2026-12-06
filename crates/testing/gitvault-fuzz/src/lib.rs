//! Fuzz and property harnesses for the code that parses untrusted input.
//!
//! Each target in [`targets`] has a `check(&[u8])` harness (it panics when
//! a property fails) and a `generate(&mut Rng)` input generator. The tests
//! in `tests/` feed generated inputs to the harness through [`run`]: a
//! bounded number of cases by default, `GITVAULT_FUZZ_ITERS` for long runs.
//! The harnesses take raw bytes so that a libFuzzer target can call them
//! unchanged. See `docs/testing/fuzzing.md`.

pub mod alloc;
pub mod gen;
pub mod targets;

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub use gen::Rng;

/// One fuzz target's settings.
#[derive(Clone, Copy, Debug)]
pub struct Target {
    pub name: &'static str,
    /// Cases per `cargo test` run when `GITVAULT_FUZZ_ITERS` is unset.
    pub default_iters: usize,
    /// A case that takes longer fails (unbounded time). Generous: tests run
    /// unoptimized.
    pub max_case: Duration,
    /// Most bytes a case may have allocated at once, given the input
    /// length; checked only when the test binary installs
    /// [`alloc::CountingAlloc`].
    pub max_alloc: Option<fn(usize) -> usize>,
}

impl Target {
    pub const fn new(name: &'static str, default_iters: usize) -> Self {
        Self { name, default_iters, max_case: Duration::from_secs(5), max_alloc: None }
    }

    pub const fn max_case(mut self, d: Duration) -> Self {
        self.max_case = d;
        self
    }

    pub const fn max_alloc(mut self, f: fn(usize) -> usize) -> Self {
        self.max_alloc = Some(f);
        self
    }
}

fn env_u64(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|v| v.trim().parse().ok())
}

/// Where failing inputs are written: `target/fuzz-artifacts/<target>/`.
pub fn artifacts_dir(target: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target/fuzz-artifacts").join(target)
}

/// Stable per-target base seed (FNV-1a of the name), so targets do not
/// share inputs.
fn name_seed(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

fn save(target: &str, kind: &str, seed: u64, input: &[u8]) -> PathBuf {
    let dir = artifacts_dir(target);
    let path = dir.join(format!("{kind}-{seed}.bin"));
    if std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, input)).is_err() {
        return PathBuf::from("<not saved>");
    }
    path
}

fn panic_message(e: &(dyn std::any::Any + Send)) -> String {
    e.downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| e.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "non-string panic".into())
}

/// Runs one input through `check`, enforcing the time and allocation
/// bounds. `Err` carries the failure kind and message.
fn one(t: &Target, input: &[u8], check: &dyn Fn(&[u8])) -> Result<(), (&'static str, String)> {
    let base = alloc::reset_peak();
    let start = Instant::now();
    let outcome = catch_unwind(AssertUnwindSafe(|| check(input)));
    let elapsed = start.elapsed();
    let peak = alloc::peak().saturating_sub(base);
    if let Err(e) = outcome {
        return Err(("crash", panic_message(&*e)));
    }
    if elapsed > t.max_case {
        return Err(("slow", format!("took {elapsed:?} (limit {:?}) on {} bytes", t.max_case, input.len())));
    }
    if let (Some(f), true) = (t.max_alloc, alloc::installed()) {
        let limit = f(input.len());
        if peak > limit {
            return Err(("oom", format!("allocated {peak} bytes at once (limit {limit}) on {} bytes", input.len())));
        }
    }
    Ok(())
}

/// Checks that `f` runs in roughly linear time on `unit` repeated: the
/// repeat count doubles until one call takes at least 10 ms (or the input
/// reaches 1 MiB, which then passes), then 8 times that input must take
/// less than 24 times as long (a quadratic algorithm takes about 64
/// times). Returns the two timings.
pub fn assert_linearish(what: &str, unit: &str, f: impl Fn(&str)) -> (Duration, Duration) {
    let time = |n: usize| {
        let input = unit.repeat(n);
        let start = Instant::now();
        f(&input);
        start.elapsed()
    };
    let mut n = 16;
    let mut small = time(n);
    let cap = (1 << 20) / unit.len().max(1);
    while small < Duration::from_millis(10) && n < cap {
        n *= 2;
        small = time(n);
    }
    if small < Duration::from_millis(10) {
        // A megabyte of input in under 10 ms: nothing quadratic is
        // hiding there, and bigger inputs only measure the memory system.
        return (small, small);
    }
    // Retime both to smooth out noise.
    let small = small.min(time(n));
    let large = time(8 * n).min(time(8 * n));
    let ratio = large.as_secs_f64() / small.as_secs_f64().max(1e-6);
    assert!(
        ratio < 24.0,
        "{what}: {unit:?} x{n} took {small:?}, x{} took {large:?} ({ratio:.1}x for 8x the input)",
        8 * n
    );
    (small, large)
}

/// Feeds generated inputs to `check`.
///
/// - `GITVAULT_FUZZ_ITERS`: number of cases (default `t.default_iters`).
/// - `GITVAULT_FUZZ_SEED`: base seed; case `i` uses `seed + i`, so a
///   failure is reproduced with its printed seed and `GITVAULT_FUZZ_ITERS=1`.
/// - `GITVAULT_FUZZ_INPUT`: a file or directory of inputs to replay instead
///   (a saved artifact).
///
/// A failing input is saved under [`artifacts_dir`] and the test panics
/// with its seed.
pub fn run(t: Target, generate: impl Fn(&mut Rng) -> Vec<u8>, check: impl Fn(&[u8])) {
    if let Ok(path) = std::env::var("GITVAULT_FUZZ_INPUT") {
        let path = PathBuf::from(path);
        let files: Vec<PathBuf> = if path.is_dir() {
            let mut v: Vec<PathBuf> = std::fs::read_dir(&path).expect("input dir").flatten().map(|e| e.path()).collect();
            v.sort();
            v
        } else {
            vec![path]
        };
        for f in files {
            let input = std::fs::read(&f).expect("input file");
            if let Err((kind, msg)) = one(&t, &input, &check) {
                panic!("{}: {kind} on {}: {msg}", t.name, f.display());
            }
        }
        return;
    }
    let iters = env_u64("GITVAULT_FUZZ_ITERS").map_or(t.default_iters, |n| n as usize);
    let base = env_u64("GITVAULT_FUZZ_SEED").unwrap_or_else(|| name_seed(t.name));
    let start = Instant::now();
    let mut bytes = 0usize;
    let mut slowest = Duration::ZERO;
    for i in 0..iters {
        let seed = base.wrapping_add(i as u64);
        let input = generate(&mut Rng::new(seed));
        bytes += input.len();
        let case = Instant::now();
        if let Err((kind, msg)) = one(&t, &input, &check) {
            let path = save(t.name, kind, seed, &input);
            panic!(
                "{}: {kind} at case {i}: {msg}\n  input ({} bytes) saved to {}\n  reproduce: GITVAULT_FUZZ_SEED={seed} GITVAULT_FUZZ_ITERS=1",
                t.name,
                input.len(),
                path.display()
            );
        }
        slowest = slowest.max(case.elapsed());
    }
    println!(
        "fuzz {}: {iters} cases, {bytes} input bytes, {:?} total, slowest case {:?}",
        t.name,
        start.elapsed(),
        slowest
    );
}
