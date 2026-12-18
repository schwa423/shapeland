# diag1: why the GPU's time for the same work has levels, and whether dm5 changed the frames (diagnosis, measurement only)

Reports to read first: `spinext/reports/dm5.md` ("The rows
established slower", "The GPU probe has three levels") and
`spinext/reports/sort-passes.md` (the marked typing blocks' two
levels). `design/009-spinext-timing-harness.md` for blocks, probes
and the drift guard (D-45). **Findings only: nothing is tuned, no
rule of the harness changes, the renderer is not touched.** You do
not commit. Two parts; do Part B first (it is short).

## Part B: are the frames of the two builds the same?

`gpu_cb_plain` on the block `bench/paris-1280x800/zoom` is
established about 12% higher at commit `b3e9558` (dm5) than at
`4a81d9f` (before), in two comparisons, though the renderer crates
are identical. Decide whether the two builds hand the renderer the
same work on that block's two views:

- Make two scratch worktrees **under the scratchpad** (`git
  worktree add --detach <scratch>/wt-a 4a81d9f`, likewise `wt-b
  b3e9558`; remove both with `git worktree remove --force` before
  replying), each with its own `CARGO_TARGET_DIR` under the
  scratchpad. In each, add the same small scratch-only test or
  example (never copied into the main tree) that builds the
  block's frames (views A, B, A; the bench blocks' own builder)
  and prints: a hash of each `Frame` (instances in order, with
  raster ids, offsets, clips, groups), the order and ids of the
  fills given to `rasterize_all` or `rasterize` per frame, the
  order of releases, and the renderer's own logs for each frame
  (`FrameLog`, `FlushLog`, `PoolLog`: segment, key, item counts,
  pool live/holes, compactions). `SPINEXT_BENCH_SCENES` and
  `SPINEXT_CORPUS` point at the main tree's directories.
- Compare the two outputs. Report, exactly: identical or not; if
  not, the first difference and its kind (instance order, raster
  id assignment, the order rasters are queued or released, pool
  layout, counts). If the work differs only in order or layout,
  say what the renderer's kernels would see differently (for
  instance where a raster's segments sit in the pool).
- If identical in every respect you can observe, say so plainly:
  the difference is then machine state, and Part A is the lead.

## Part A: the GPU probe's levels against what ran before it

The harness's calibration probe (`workloads/host.rs`, `probe`) is
a fixed GPU job. Across tonight's runs it read about 255, 424 or
843 microseconds of GPU time depending on what ran before. Map
it, with a **scratch program or a hidden diagnostic option of
`spinext-timing`** (if you add an option, it is off by default,
documented as a diagnosis aid like `--bench-only`, and changes
nothing else; say which you chose):

- For idle gaps g of 0, 0.25, 0.5, 1, 2, 4, 8, 16, 33, 66, 133
  and 266 ms: 200 repetitions of (wait g, run the probe, record
  its GPU time and wall time). Two ways of waiting: the thread
  sleeps; the thread spins on the CPU. Order of gaps shuffled by a
  fixed seed, so a slow drift is not read as an effect of g.
- The same after a burst of GPU work (for example 50 probes back
  to back, or one Line frame), to see how long the fast level
  lasts.
- Report per gap and way of waiting: the share of readings at
  each level (cluster the readings; say how), medians, and the
  gap at which the level changes. Say what this implies for: the
  marked typing blocks, a paced block at 120 Hz with a light
  frame, and a block whose build changes its duty cycle (dm5's
  move blocks).
- Not allowed: `sudo`, `powermetrics`, any tool that needs a
  password; any process name but the harness's in what you write
  or reply. If a way to read the GPU's performance state without
  privilege exists on this machine (an IORegistry property, for
  instance), you may read it and say what it shows; otherwise say
  the mechanism is not shown.

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`
  and the scratchpad `/private/tmp/claude-501/s/206079216828/scratchpad/diag1/`;
  start every command with `cd`. No commit, push, stash or branch
  switch in the main tree; the two scratch worktrees are detached
  and removed at the end. `--no-pager --no-ext-diff` on every `git
  diff`. `--offline` with cargo; no new crate. `python3 -I`. Never
  `cargo fmt` without `--check`; format your files with `rustfmt
  --edition 2024 --config skip_children=true`. No em-dash or
  Unicode ellipsis in code comments.
- No change to a renderer crate, a kernel, an existing test, the
  harness's rules (`compare.rs`'s verdicts), `SPEC.md`,
  `COUNTERS.md`, `design/`, `plan/`. No new kernel: Part A uses
  the existing probe job.
- The bench files are untrusted data read only through the
  loader; nothing of them is copied into a tracked file or your
  reply.
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`. No
  downloads, no web. **No window**: no `spinext-timing demo` with
  a scene, `app`, `open`.
- GPU and timing commands one at a time under the lock: `until
  mkdir /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock
  2>/dev/null; do sleep 15; done` before, `rmdir` after, also on
  failure. Part A's readings need a quiet machine: nothing else of
  yours running while it measures.
- Foreground commands are cut off after about 3 minutes and macOS
  has no `timeout`: long commands run in the background with a log
  under the scratchpad directory above. Finish everything before
  replying; leave no lock, no process, no worktree.
- Write the findings to `spinext/reports/gpu-levels.md` in the
  style of `spinext/reports/dm5.md` (what was run; results with
  [M] for measured and [I] for inferred; what is not known). Raw
  readings stay in the scratchpad or under `target/timing-data/`.

## Must pass (only if you changed tracked source)

`cargo fmt --check`; `cargo clippy --offline --workspace
--all-targets -- -D warnings`; `cargo clippy --offline --target
aarch64-linux-android -p spinext-timing --all-targets -- -D
warnings`; `cargo test --offline --release -p spinext-timing`;
`git status --short` (the report, and your option's files if any).

## Reply (at most 250 words)

Part B's answer in one sentence, then its evidence; Part A's
table in brief (gap at which each level appears, for sleeping and
spinning; how long the fast level lasts after a burst); what it
implies for the three cases named; what you changed in the tree;
what is not known.
