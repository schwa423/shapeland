# t2b: the harness runs `metal`'s stage set and paced full redraw from the command line (design/009, step t2, second half)

Read `spinext/steps/README.md` first; it is binding, and where it
differs from this brief the brief wins. Then read
`design/009-spinext-timing-harness.md` in full (it is the approved
design; note its amendments D-40 and D-41), the crate
`spinext/crates/spinext-timing` as it stands (t1), the seams step
t2a added (`spinext_metal::renderer::testing`: the GPU start and end
times in `RenderTimes`, the in-place render recorded, the target
buffer and the device), and the programs this step folds in:
`spinext/crates/spinext-metal/examples/stage_timing.rs` (the stage
set) and `examples/paced_cpu.rs` (the paced loop and its probes).
Where the design leaves a detail open, choose the simplest thing
that satisfies it and say what you chose. Where you find the design
wrong or unbuildable, stop and say so.

## Build

All in `spinext/crates/spinext-timing`; no other crate's source
changes.

1. **`workloads`**: a workload is code that, given a frame-start
   callback (its host: a loop, or a sleep to a period), runs its
   blocks and returns samples. In this step:
   - the **stage set**: `stage_timing.rs`'s blocks (b2b; Glyph and
     Glyph rounded; the same rows, 121, with the same row names, so
     that its files can be compared with
     `spinext/reports/data/s4f2-reference/balanced-medians.tsv`);
   - **`metal`'s full redraw with paths retained**, Glyph, Line and
     Paragraph, rendered in place, at the paced cadence: 241 timed
     frames after the warm-up, the period a parameter (8.33 ms by
     default, 16.7 ms selectable, as "Measurement method" says),
     frames that miss their slot counted.
   Surface size and tile size are parameters of every workload
   (1280 × 800 and T16 by default).
2. **Pixels before timing**: before a block is timed, its frame is
   rendered once by `cpu` and once by the block's renderer and the
   pixels compared; a difference stops the run with the block's
   name. This is part of the harness, not a test.
3. **The thread profile per variant** (`--profile v1|v2`, design/009
   "The experiment"): V1 is user-interactive QoS only; V2 adds the
   process activity, the time-constraint policy at the block's
   period (b2b blocks: the display's period) and, on paced blocks,
   the workgroup interval started and finished around each frame
   with the frame's deadline. The policy is read back after every
   block and recorded. A thread under the time-constraint policy
   never spins without bound: every block has a fixed number of
   frames, and the thread returns to the standard policy when the
   run ends, also on an error.
4. **Per-sample items** as the design's table lists them for the
   command line: wall start and end, thread CPU time, CPU and core
   type at start and end, GPU start and end (seam H1) against wall
   time, the P-core share per block and per sample on paced blocks.
   Reads are outside the timed region.
5. **Calibration probes** (design/009 "Terms"): the fixed CPU loop
   timed by thread CPU time, and a fixed GPU kernel timed by its
   command buffer, both before and after every block, and in paced
   blocks one probe frame in every 30, in a frame slot that carries
   no timed frame. The GPU kernel is the harness's own, on the
   renderer's device (seam H2) and the harness's own command queue:
   one dispatch of known work. **It is a new GPU kernel, so the
   kernel rules apply:** its loop count is a compile-time constant,
   every index it computes is below a constant the kernel itself
   holds and below the length of a buffer the harness allocates at
   that fixed size, it reads no length or index from a buffer, and
   **you commit it by path as `wip t2b: ...` before it first runs**
   (the only commits you make; any later change to the kernel is
   another wip commit before it runs).
6. **`spinext-timing run`**: `--out DIR`, `--profile`, the block
   selection, sizes, the period, the number of samples (defaults
   from the design). One invocation is one run. It appends its row
   to `DIR/runs.tsv`, its samples to `DIR/samples.tsv`, and rewrites
   `DIR/summary.tsv` from all the runs in `DIR` (the design's
   reported figures; a single run's row is marked as such).
   **D-41:** `runs.tsv` holds the count of GPU clients and whether
   the frontmost app is the harness, and no process name but the
   harness's; the names go to `DIR/names.local.tsv` (ignored by
   git). Change `state`'s items accordingly, and make
   `RunState::items()`'s doc name every item and the form of its
   value (a finding of the t1 tests); likewise the `profile`
   subcommand's doc names its output lines.
7. Dependencies only from the design's table. A feature of a crate
   in the lock that needs a package not in the lock is a download:
   stop and name it.

## Tests

A separate test agent writes this step's tests after you (the
design's "Timing plumbing": GPU times inside each frame's wall span;
a GPU probe of N times the work seen in the GPU time's difference;
the names kept out of `runs.tsv`). Add none except doc examples that
compile. Make them possible: the probe kernel's work factor is a
parameter of the function that runs it (the kernel's loop count per
factor stays a constant; the factor selects among a fixed set, 1, 2
and 4, of dispatch sizes all within the fixed buffer), and the
functions that turn observations into TSV rows are pure.

The t1 tests in `spinext/crates/spinext-timing/tests/` must still
pass. Where D-41's change of the state's items makes a t1 test
wrong (the form of `gpu_clients` or `frontmost`), restate that
assertion to the new documented form and name each in your reply;
change no other test.

## GPU work

Only with `SPINEXT_REQUIRE_METAL=1` where a test needs it, one GPU
command at a time, under the lock directory
`/private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock`
(`until mkdir <lock> 2>/dev/null; do sleep 15; done`, and `rmdir`
after, also on failure). A run of the harness is GPU work and takes
the lock. Timing runs are not made while any other cargo command or
test runs. Long commands run in the background writing to a log
under `/private/tmp/claude-501/s/206079216828/scratchpad/t2b/`.

## May change

Files under `spinext/crates/spinext-timing/` (source, `Cargo.toml`,
the t1 tests only as "Tests" says); `Cargo.lock` (this crate's
entry only: if any other package's version changes, stop). Nothing
else: no other crate, no example deleted (that is t7), no `design/`,
`plan/`, reports.

## Must pass

From the worktree root, each read to its end:

- `cargo fmt --check -p spinext-timing`;
- `cargo clippy --offline --workspace --all-targets -- -D warnings`;
- `cargo clippy --offline --target aarch64-linux-android -p spinext-timing --all-targets -- -D warnings`;
- `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps -p spinext-timing`;
- `cargo test --offline --release -p spinext-timing`: 0 failed, 0 ignored;
- under the lock, release build, nothing else running: 8 runs with
  `--profile v1` of the stage set and the three paced blocks into
  `target/timing-data/t2b/` (not committed by you), with a 2 s gap
  between runs. Then, from `summary.tsv` against
  `spinext/reports/data/s4f2-reference/balanced-medians.tsv`: for
  how many of the 121 rows the median of the 8 run medians lies
  within the range of that file's medians for the row (state how
  you read "range" from that file's columns), and list the rows
  outside with both values. Rows outside are reported, not tuned
  away;
- in those 8 runs: every sample's GPU start and end lie within its
  wall span where the design says they must (say which blocks it
  holds for and why not the others), no frame differs from `cpu`,
  and `grep` finds no process name but the harness's in `runs.tsv`,
  `samples.tsv` or `summary.tsv`;
- the probes' cost: the time the probes before and after a block
  take, and the share of a paced block's frame slots they use;
- `git --no-pager diff --no-ext-diff --stat` shows only the files
  under "May change".

## Reply

At most 400 words: the choices you made where the design was open;
the kernel's bounds as built and its wip commits; the 8 runs' result
(rows within range, the rows outside, slow rows and slow scenes by
the design's thresholds, E-core starts and P share on the paced
blocks, missed frames, the probes' values and cost); every t1 test
assertion you restated; the Must pass results; anything in the
design you found wrong; lines starting `Friction:`.
