# t2at: tests of the renderers' seams for the timing harness (design/009, step t2)

You are a test agent: you write tests from the design and from the
documented contracts, not from function bodies, and you change no
production code except for mutations, which you restore. Read
`spinext/steps/README.md` first; it is binding, and where it differs
from this brief the brief wins. Then read
`design/009-spinext-timing-harness.md` ("The window": the seams H1,
H2, H4; "Testing plan": "Timing plumbing"), and the doc comments of
what step t2a added: in `spinext_metal::renderer::testing`,
`RenderTimes`' GPU start and end times, the recording of renders in
place, the target buffer of an `InPlace` and the renderer's device;
in `spinext-simd`, the constructor with a thread-start callback.

A test that fails on the code as it is, is a finding: report it
first, keep the test as written (`#[ignore]` with the reason only if
it would otherwise block "Must pass"), and do not bend the
expectation to the code. A doc that does not say enough to derive an
expectation is also a finding.

## Build

1. **H1**, a new GPU test file `spinext/crates/spinext-metal/tests/gpu_render_times.rs`
   in the GPU harness's form (`harness`, described in `gpu.rs`:
   cases in a child process, a timeout, run only with
   `SPINEXT_REQUIRE_METAL=1`, otherwise a skip line and a pass), on
   the Glyph scene as `gpu_frame_cost.rs` builds it:
   - for N steady renders through `render()`: one entry per render,
     oldest first; each entry's start is at or after the host time
     read just before the call and its end at or before the host
     time read just after the call returned (same clock as the
     entry's: say in a comment how the two clocks are compared);
     start below end; the entry's GPU seconds equal end minus start
     as the docs say (exactly, or within the rounding they state);
     each entry's start at or after the entry before's end;
   - for N renders through `render_in_place()`, each followed by
     its wait: the same properties, with the end at or before the
     time just after the wait returned, and whatever the docs say
     about when an in-place entry becomes visible to
     `take_render_times()` (a render in place not yet completed,
     taken at once: what the docs promise, tested);
   - a frame carrying a flush (a full redraw) has a longer GPU span
     than the steady frame that follows it (the flush's rasterizing
     is in the command buffer, per `RenderTimes`' doc);
   - **no added wait or read-back**: with the probe on, a steady
     render in place has the `FrameLog::waits_made` and
     `bytes_read_back` it has with the probe off, except what the
     probe's docs name;
   - whatever the docs say an entry records of its entry point.
2. **H2**, in the same file: the bytes of the borrowed target
   buffer, read after the token's wait, equal `InPlace::pixels()`
   for the surface's `4 × width × height` bytes, on a whole-surface
   frame and after a windowed-damage frame; the device handed out
   is the device of that buffer (`MTLBuffer.device`, compared by
   pointer or registry ID).
3. **H4**, in `spinext/crates/spinext-simd/tests/` (a new file): the
   callback runs exactly once per worker thread of a pool of 1, 2
   and 4 threads (distinct thread ids, counted through an atomic
   and a set behind a mutex), not on the calling thread, and before
   any render work runs on that worker (a render after construction
   sees the count already at the pool's size, or as the docs
   promise); pixels with the callback constructor equal those of
   `with_threads()` on one generated sequence; the default
   constructors run no callback (nothing to observe: state that the
   API makes it so).

## Mutations

Each run, read, restored (`cmp` against a copy under
`/private/tmp/claude-501/s/206079216828/scratchpad/t2at/`, then
`touch`) and recorded in the test's doc comment ("Mutation checked:
..."), or "Not caught" with the reason. Accounting or recording
only: **no mutation that changes what a kernel is given, the order
of commits, or adds a wait inside a render that a kernel's inputs
depend on.** Candidates: the start and end swapped in the entry; the
end taken as start plus a constant; an in-place render not recorded;
entries pushed newest first; H2 handing out a different buffer of
the renderer's (reread the consuming code first: the test only reads
it); the callback run on the calling thread as well; the callback
run in only the first worker.

## GPU tests

Only with `SPINEXT_REQUIRE_METAL=1`, one command at a time, under the
lock directory `/private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock`
(`until mkdir <lock> 2>/dev/null; do sleep 15; done`, and `rmdir`
after, also on failure). A GPU case that times out twice on the same
code stops the work. Long commands run in the background writing to
a log under the scratchpad directory above.

## May change

The two new test files (and `tests/common` or `tests/harness` of
`spinext-metal` only by adding a helper, if one is needed; name it).
Production files only for a mutation, restored. Nothing else.

## Must pass

From the worktree root, each read to its end:

- `cargo fmt --check -p spinext-metal -p spinext-simd`;
- `cargo clippy --offline --workspace --all-targets -- -D warnings`;
- `cargo clippy --offline --target aarch64-linux-android -p spinext-metal -p spinext-simd -p spinext-core --all-targets -- -D warnings`;
- `cargo test --offline --release -p spinext-simd`: 0 failed;
- `cargo test --offline --release -p spinext-metal -p spinext-core`
  (no GPU variable): 0 failed;
- under the lock: `SPINEXT_REQUIRE_METAL=1 cargo test --offline --release -p spinext-metal --test gpu_render_times`,
  three times: 0 failed each time (a timing assertion that flakes
  is a finding, not something to loosen silently);
- `git --no-pager diff --no-ext-diff --stat` shows no production
  file.

## Reply

At most 300 words: findings first; the tests by file with counts;
every mutation with caught or not caught; the three GPU runs'
results; Must pass results; lines starting `Friction:`.
