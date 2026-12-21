# h3-t: tests and skeletons for flattening on lent threads (design/018 step h3; D-93)

You are the test agent (D-19). You work **only in the worktree
`/Users/josh/code/shapeland/.claude/worktrees/spinext-h3`** (branch
`spinext-h3`); start every command with `cd` to it. You do not commit.

Read `design/018-spinext-level-crossing.md` (Approved): section 2 (b)
"Flatten on lent threads" in full, Q2's option (a), the steps table's
row h3, "Expected per block" rows h3, the testing plan; and the code:
`spinext/crates/spinext-timing/src/demo/frame.rs` (the full pass, the
request loop, where `make` is called, `SecondBuilt`),
`spinext/crates/spinext-retain/src/layer.rs` (`request_flat`,
`request_flat_checked`, the pending uploads, `begin_frame`, the
commit), `spinext/crates/spinext-core/src/flat.rs` (`flatten`,
`CheckedFlat`), and the tests of h1 and h2
(`spinext-timing/tests/demo_second_kept.rs`, `demo_second_checked.rs`,
`gpu_demo_second_checked.rs`, `spinext-retain/tests/flat_layer_kept.rs`,
`flat_layer_checked.rs`) for how the earlier steps are tested. **The
"Rules (also for steps o2 and o3)" section of `spinext/steps/o1.md`
binds you**, with this worktree's path, logs under
`/private/tmp/claude-501/s/206079216828/scratchpad/h3-t/`, and
`SPINEXT_CORPUS` and `SPINEXT_BENCH_SCENES` set as your prompt says.

## What you write

1. **Skeletons** with the design's names and signatures and `todo!()`
   bodies, enough for the tests to compile: `Layer::flat_held(&self,
   path) -> bool` in `spinext-retain`, and in the demo whatever
   setting the design gives for the number of threads (the design
   says at most two scoped threads plus the render thread and a
   threshold of 256 distinct missing paths; if the design does not
   name the setting the tests need to run at 1, 2 and 3 threads, stop
   and report the gap, with the signature you would propose).
2. **Tests**, each `#[ignore = "h3"]` when it cannot pass before the
   builder's work, and unignored when it pins what must not change:
   - `spinext-retain/tests/flat_layer_held.rs`: `flat_held` false
     outside a frame; true for a path the frame's level holds; true
     for a path with a pending upload in this frame; false for a path
     held only at the other kept level; false after the path is
     retired.
   - `spinext-timing/tests/demo_second_threads.rs` (`cpu` and `simd`):
     frames, `FlatId` sequences and `SecondBuilt` equal at 1, 2 and 3
     threads, for a cold crossing frame of at least 256 missing paths
     and for one below the threshold; an instance repeating a path
     whose flattening fails (the later instance flattens on the render
     thread, as today); a frame with no miss starts no thread (by
     whatever the design lets a test observe; if nothing, say so).
   - `spinext-timing/tests/gpu_demo_second_threads.rs`
     (`SPINEXT_REQUIRE_METAL=1`): the same equality on `metal`.
3. No existing test, fixture or golden is edited.

## Settled after the first pass (main session, 2026-12-21; told to the owner)

The design names no way to choose the number of threads. The demo's
`Stage` gains: `set_flatten_threads(&mut self, n: u8)` (`n` counts the
render thread, 1 to 3, default 3; panics on another value and inside
a frame), `flatten_threads(&self) -> u8`, and `#[doc(hidden)]
threads_started(&self) -> usize` (the scoped threads the last full
pass started). `SecondBuilt` gains no field. Tests: the default; the
panics; `threads_started` 0 with no miss and below the threshold, and
`n - 1` on a cold crossing of at least 256 distinct missing paths.

## Must pass (you run it; the main session reruns it)

`GPU_LOCK=/private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock
IGNORED="-p spinext-retain -p spinext-timing" spinext/scripts/check.sh
fast /private/tmp/claude-501/s/206079216828/scratchpad/h3-t/check
spinext-retain spinext-timing`: every stage 0 except `ignored`, in
which every h3 test fails (at a `todo!()` or an assertion) and none
passes.

## Report

Under 250 words: files, tests by name, the check's status and totals,
gaps or contradictions found in the design.
