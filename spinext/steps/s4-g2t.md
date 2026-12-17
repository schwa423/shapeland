# s4-g2t: the frame-cost tests restated and completed (D-37 item 6)

You are a test agent: you write tests from the design and the
documented contracts, not from the implementation, and you change no
production code except for mutations, which you restore. Read
`spinext/steps/README.md` first; it is binding, and where it differs
from this brief the brief wins.

The source for this step is a test review,
`/Users/josh/code/shapeland/private/reviews/spinext-s4/e2-gpu-frame-cost.md`
(private: read all of it; quote nothing from it into tracked files).
Its "Proposals" 1 to 12 and "Secondary notes" say what to build:
each gives the requirement, the inputs, the expected values with
their derivation, and a mutation. Build them as written, with the
changes below. Read `design/007-spinext-metal-performance.md`
("Testing plan", "The frame", "Rules", "Goals") and the doc comments
of `render_in_place()` and `InPlace` for the requirements themselves.

## Changes to the proposals

- **5** (a flush's compute passes): step s4-g2 added
  `FlushLog::compute_passes` and left `FrameLog::compute_passes` as
  the frame's own passes. Assert on `flush_log().compute_passes`
  after the frame that carried the flush: equal for 1, 40 and all
  fills; 3 when the flush's sort has sorted bits and 2 when it has
  none (design/007's table), and the frame's own passes 4. Mutation:
  in the flush's emit encoding, one extra compute encoder opened and
  ended with no dispatch per 32 fills of the chain (counted). Do not
  split a real dispatch.
- **9** (reads nothing back) and **11** (waits counted whether or
  not they blocked): the expectations come from the docs of
  `FrameLog::bytes_read_back`, `FrameLog::waits_made` and
  `FrameLog::waits` (added by s4-g2), which state what a call reads
  and waits for; read those docs, not the code. As they stand: a
  steady `render()` has `waits_made == 1` and reads back its copied
  pixels plus 4 bytes per pass of error words; an in-place render on
  a fresh renderer, also when it carries the 385-fill flush, has
  `bytes_read_back == 0` and `waits_made == 0`; a steady in-place
  render that reuses a frame slot whose last render was in place and
  has not been reclaimed has `waits_made == 1` and
  `bytes_read_back == 4`, and `waits == 0` when every earlier token
  was waited for before the render was issued. Assert the pixel
  count from the damage (4 bytes per pixel of D_T), not from a
  printed value. If a run disagrees with the docs, that is a finding.
  `FlushLog::bytes_read_back` is an older field that nothing writes:
  do not use it, and name it in your reply as a finding.
- **2** (the added raster): its first mutation as proposed writes
  into a staging buffer a kernel reads. Do not do that. Use instead:
  the queued fill's row count times 4 added to the flush's uploaded
  byte count with no write (accounting only), which makes the
  residual differ between the small and the large fill. The second
  mutation (the queue's segments not cleared after a flush) is run
  only if, on rereading `flush_queue()`, the stale segments are
  re-encoded as fills that are already rasterized with every index
  in bounds; if you cannot convince yourself, skip it and say so.
- **8** (the frame's own damage is validated): write it to the
  documented behaviour (`Err(DamageOutOfRange)` for the frame's own
  rectangle).
- **12**: keep the `earlier` field. In `gpu_frame_cost.rs`'s header,
  replace the mutation line for `in_place/generated` with one the
  test fails under (run it), and list "an `InPlace` with `earlier`
  empty" under what is not caught, with the reason (one queue
  completes its command buffers in commit order).
- **Secondary notes**: record `model_anchor.rs`'s mutation line
  after running it; add the CPU unit test of p12's no-allocation
  claim if it can be stated without reading private state.
- **One more, from the main session's check of s4-g1**: the getters
  of `FrameKey` and `BatchPieceKey` (`spinext-core/src/layout.rs`)
  have no test in their crate. Add one unit test per type in
  `layout.rs`'s tests module: built by `new()` with pairwise distinct
  widths, every getter returns the width given. Mutation:
  `BatchPieceKey::fill_bits()` returning `row_bits`.

## Protecting the machine

GPU cases run through the crate's child-process harness with its
timeouts, as every case of `tests/gpu_*.rs` does (D-21); a case that
times out twice stops the work. No `.metal` file changes, mutations
included: `git --no-pager diff --no-ext-diff -- '*.metal'` stays
empty throughout. A mutation in Rust that changes what a kernel is
given (proposal 10's shift, proposal 6's buffer, proposal 4's spare
buffer) runs only after you reread the kernels that consume it and
are satisfied that every index stays inside its buffer and every
loop is bounded by a CPU-written value; write one line per such
mutation in your reply saying what you checked. If you are not
satisfied, do not run it; propose another mutation or record the
test as checked by reading. A mutation that adds an upload writes
only to a buffer no kernel binds, or only adds to a counter.

## May change

`spinext/crates/spinext-metal/tests/gpu_frame_cost.rs` (new cases;
`added_raster` restated as proposal 2 says, which D-37 item 6
approves; the header's mutation lines), new files under
`spinext/crates/spinext-metal/tests/` where a proposal fits no
existing file (proposal 10 beside `gpu_packed.rs`'s harness: add to
that file only by new cases, changing none), `tests/model_anchor.rs`
(the mutation line only), `tests/stage_check/mod.rs` and
`tests/common`/`tests/harness` only by additions,
`spinext/crates/spinext-core/src/layout.rs` (the two unit tests).
Production files (`src/**`) only for mutations, each restored
(`cp` before, `cmp` after, then `touch`). Not: any `.metal` file,
any other existing test's assertions, `design/`, `plan/`,
`CLAUDE.md`, `spinext/SPEC.md`, `spinext/COUNTERS.md`,
`spinext/reports/`, the test kit, the protected files named in
`spinext/steps/README.md`.

A test that fails on the code as it is, without a mutation, is a
finding: leave it failing, mark nothing `#[ignore]`, and describe it
(the requirement, what the code did) at the top of your reply. Do
not change production code or the expectation to make it pass.

## Must pass

From the worktree root, each read to its end:

- `cargo fmt --check -p spinext-metal -p spinext-core`;
- `cargo clippy --offline --workspace --all-targets -- -D warnings`;
- `cargo clippy --offline --target aarch64-linux-android -p spinext-metal -p spinext-core --all-targets -- -D warnings`;
- `cargo test --offline --release -p spinext-metal -p spinext-core --no-fail-fast`;
- under the GPU lock, the full suite
  (`SPINEXT_REQUIRE_METAL=1 SPINEXT_REQUIRE_CORPUS=1 cargo test --offline -p spinext-metal --release --no-fail-fast`),
  finished before you reply; every earlier test passing, plus yours
  (or your findings failing, named);
- `git --no-pager diff --no-ext-diff -- spinext/crates/*/src` shows
  only `layout.rs`'s added tests when you are done.

Each test you add has a "Mutation checked: ..." line naming the code
as it is and what the test did under it; each mutation is made, run,
read and restored one at a time.

## Reply

At most 400 words: findings first (tests failing on the code as it
is); then per proposal: the test's name and file, its mutation and
what it failed with, or why it was not built or not run; the one-line
rereads for the mutations that change a kernel's input; the Must pass
results with counts and the GPU suite's duration; lines starting
`Friction:`.
