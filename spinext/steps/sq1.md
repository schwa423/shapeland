# sq1: `spinext_core::float::sqrt` uses the CPU's instruction (D-48)

Read `spinext/steps/README.md` first; it is binding, and where it
differs from this brief the brief wins. Then D-48 in
`plan/decisions.md`, `spinext/reports/flattener-profile.md` (Result;
the hardware-sqrt variant and its bit-identity checks),
`spinext/SPEC.md` section 3 on the permitted operations (square
root "correctly rounded"), and
`spinext/crates/spinext-core/src/float.rs` with its tests. A step
that only optimizes: you may add unit tests of your own, each with
a mutation (D-19). You commit nothing.

## Build

In `spinext/crates/spinext-core/src/float.rs` only:

1. The integer routine stays, renamed (`sqrt_exact` or as you
   find clearest), with its doc comment and its existing tests
   pointed at it: it remains the definition and the path of every
   target without a known instruction.
2. `sqrt(x)` calls the instruction where the target guarantees
   one: `aarch64` (NEON is baseline: `core::arch::aarch64`,
   `vsqrt_f64` or the scalar form that compiles to `fsqrt`) and
   `x86_64` (SSE2 is baseline: `_mm_sqrt_sd`). Elsewhere it calls
   the integer routine. Selected by `cfg(target_arch)`, no runtime
   detection, no `std`, no new dependency, no build script. Every
   `unsafe` block has a SAFETY comment saying why the instruction
   is always present on that target. The debug assertion on the
   input stays.
3. The module doc and `sqrt`'s doc say: the instruction is IEEE
   754 `squareRoot`, correctly rounded, so the two agree bit for
   bit on every finite x ≥ 0; the integer routine is the
   definition; the test that pins the agreement.
4. Tests (yours, each with a mutation run, read, restored with
   `cmp` and `touch`): `sqrt` against the integer routine, bit for
   bit, on: zero, the smallest subnormal, subnormals, the largest
   finite value, exact squares and their neighbours on both sides
   (one ulp), values whose root lies just under and just over a
   rounding boundary (constructed: (q + 1/2)² rounded down and up
   for 53-bit q), powers of two with odd and even exponents, and
   at least 2 million seeded pseudo-random bit patterns spread
   over the whole finite non-negative range plus 1 million in the
   range R19 produces (m·4 and m·12 for m up to 185,365, and the
   sums of squares before the inner root). The existing test
   against `std`'s `sqrt` keeps its meaning for the integer
   routine. A mutation for the instruction path (for instance
   adding one ulp to its result for one input class) must fail a
   test; a mutation of the integer routine's rounding must fail
   the existing one.

No other file changes. If anything else in the workspace calls a
square root of its own on the flattening path, report it; do not
change it.

## Must pass

From the worktree root, each read to its end; run long ones in the
background with a log under
`/private/tmp/claude-501/s/206079216828/scratchpad/sq1/`:

- `cargo fmt --check`;
- `cargo clippy --offline --workspace --all-targets -- -D warnings`;
- `cargo clippy --offline --target aarch64-linux-android -p spinext-core -p spinext-cpu -p spinext-simd -p spinext-testkit --all-targets -- -D warnings`;
- `cargo build --offline --release -p spinext-core --target x86_64-apple-darwin` if that target is installed (`rustup target list --installed`); if it is not, say so: do not install it;
- `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps -p spinext-core`;
- `SPINEXT_REQUIRE_CORPUS=1 cargo test --offline --release --workspace` without the GPU variable: 0 failed (state the counts; this includes the conformance suites, the goldens and the corpus, which must not change by a byte);
- `cargo test --offline -p spinext-core` in the debug profile too
  (the debug assertions on): 0 failed;
- under the GPU lock
  (`/private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock`,
  `until mkdir <lock> 2>/dev/null; do sleep 15; done`, `rmdir`
  after, also on failure):
  `SPINEXT_REQUIRE_METAL=1 SPINEXT_REQUIRE_CORPUS=1 cargo test --offline --release -p spinext-metal`
  (about 7 minutes): 0 failed, 0 ignored;
- `git --no-pager diff --no-ext-diff --stat` shows `float.rs` only.

Do not run the timing A/B; the main session does.

## Reply

At most 200 words: what `sqrt` compiles to on this machine (check
the release build's disassembly of a caller or of a small
`#[inline(never)]` test function: `fsqrt` present, no call to the
integer routine on the hot path); tests and mutations; Must pass
with counts; anything else calling a square root; `Friction:`.
