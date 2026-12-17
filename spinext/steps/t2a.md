# t2a: the renderers' seams for the timing harness (design/009, step t2, first half)

Read `spinext/steps/README.md` first; it is binding, and where it
differs from this brief the brief wins. Then read
`design/009-spinext-timing-harness.md` in full; this step builds the
seams H1, H2 and H4 of its section "The window" and nothing of the
harness itself (the workloads, probes and `run` subcommand are step
t2b). Where the design leaves a detail open, choose the simplest
thing that satisfies it and say what you chose. Where you find the
design wrong or unbuildable, stop and say so.

No kernel (`.metal`) is added or changed in this step. You commit
nothing.

## Build

1. **H1, in `spinext_metal::renderer::testing`** (`RenderTimes`, the
   `Probe`, `take_render_times()`): each entry gains the command
   buffer's `GPUStartTime` and `GPUEndTime` as the driver reports
   them (host seconds, the clock of `CACurrentMediaTime`), beside
   the difference it has today; and a render issued by
   `render_in_place()` is recorded too. An in-place render is not
   waited for when it is issued, so its entry is completed when its
   command buffer has completed: decide where (when its frame slot
   is reclaimed, when its `InPlace` is waited for, or at
   `take_render_times()`, which may then say that it returns only
   completed renders), keep the order "oldest first", and state the
   rule in the docs so that a test can be written from them. **The
   probe must add no wait and no read-back to a render in place**:
   `FrameLog::waits_made` and `bytes_read_back` of a render in place
   with the probe on are what they are with it off, except for what
   the probe's own docs already name. Say in the docs whether an
   entry says which entry point made it.
2. **H2, on the same extension trait `testing::Hooks`:** the target
   buffer an `InPlace` refers to, borrowed (a reference to the Metal
   buffer, valid as the token's docs say its pixels are), and the
   renderer's device. Nothing is added to the production API
   (D-37 item 2): `InPlace`'s public methods stay as they are.
3. **H4, in `spinext-simd`:** a constructor that takes a
   thread-start callback, run once in each worker thread of the
   renderer's pool as it starts (and documented as not run on the
   calling thread), so that an embedder or the harness can apply a
   thread profile there. The default constructor and
   `with_threads()` behave as before. No dependency is added.

## Tests

A separate test agent writes the tests of this step after you (H1's
times within the frame's wall span and in order; in-place entries;
H2's buffer equal to `pixels()`; H4's callback run once per worker).
Add none, except doc examples that compile and, in `spinext-simd`,
nothing. Do not edit an existing test, with one exception: where an
existing test constructs `RenderTimes` by literal or matches on its
fields exhaustively and no longer compiles, add the new fields
there and name each such place in your reply.

## GPU tests

Only with `SPINEXT_REQUIRE_METAL=1`, one command at a time, under the
lock directory `/private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock`
(`until mkdir <lock> 2>/dev/null; do sleep 15; done`, and `rmdir`
after, also on failure). Long commands run in the background writing
to a log under `/private/tmp/claude-501/s/206079216828/scratchpad/t2a/`.
No mutation of a kernel, and no Rust mutation that changes what a
kernel is given.

## May change

`spinext/crates/spinext-metal/src/renderer.rs` (and `metal.rs` if a
helper belongs there), `spinext/crates/spinext-simd/src/lib.rs` (and
the file that builds its pool, if another), existing tests only as
"Tests" says. Nothing else: no `.metal`, no example, no other crate,
no `design/`, `plan/`, reports.

## Must pass

From the worktree root, each read to its end:

- `cargo fmt --check -p spinext-metal -p spinext-simd`;
- `cargo clippy --offline --workspace --all-targets -- -D warnings`;
- `cargo clippy --offline --target aarch64-linux-android -p spinext-metal -p spinext-simd -p spinext-core --all-targets -- -D warnings`;
- `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps -p spinext-metal -p spinext-simd`;
- `cargo test --offline --release -p spinext-metal -p spinext-core -p spinext-simd`
  (no GPU variable): 0 failed;
- under the lock: `SPINEXT_REQUIRE_METAL=1 SPINEXT_REQUIRE_CORPUS=1 cargo test --offline --release -p spinext-metal`:
  0 failed, 0 ignored. Finish it before you reply;
- the examples still build: `cargo build --offline --release -p spinext-metal -p spinext-simd --examples`;
- evidence, under the lock, from a few lines of your own in a scratch
  example or test that you delete afterwards (not committed): for 20
  steady renders of the Glyph scene through `render()` and 20
  through `render_in_place()` each followed by its wait, every
  entry's start is at or after the wall time just before the call
  (`CACurrentMediaTime` or Mach time converted), its end at or
  before the wall time just after the wait returned, start before
  end, and each entry's start at or after the entry before's end;
  paste the counts and one line of each kind;
- `git --no-pager diff --no-ext-diff --stat` shows only the files
  under "May change".

## Reply

At most 300 words: where an in-place entry is completed and what
`take_render_times()` now promises; what H2 hands out and for how
long it is valid; H4's signature; every existing test you touched;
the evidence lines; the Must pass results with totals; anything in
the design you found wrong; lines starting `Friction:`.
