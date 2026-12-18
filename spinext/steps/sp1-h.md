# sp1-h: harness blocks for sort step 1, and sp1's functions with today's behaviour

Design: `design/010-spinext-sort-passes.md`, approved for step sp1
(D-49, D-50). Read its "Step sp1", "Measurement plan" (the sp1
bullet and the sp1 row), "Steps" and "What approval covers" first,
then `design/009-spinext-timing-harness.md` ("Measurement method"),
then the code you change. You build two parts; neither changes what
any frame's bytes are, how many sort passes run, or any `.metal`
file. You do not commit.

## Part A: harness blocks (`spinext/crates/spinext-timing`)

New back-to-back blocks, so that sp1's A/B can see the frames the
step is expected to move:

- Render blocks at damage 640 × 400 (the rectangle the timing
  programs use; see `spinext/reports/s4-timing.md` item 1 and the
  code it names), for Glyph, Line and Paragraph, plain and rounded,
  T16.
- Render blocks at the S2 recordings' typing steps 1, 15 and 29, as
  s4-timing item 1 times them, for the same scenes, plain and
  rounded, T16.
- Each block: sampled (stage rows through the sample buffer, as the
  existing render blocks have them: `place`, `sort`, `segment`,
  `composite`, `span`, `gpu_cb`) and without markers (`gpu_cb_plain`),
  plus `frame_wall` and `frame_cpu`; rows named as the existing
  blocks name theirs. Probes before and after, as every block.
- Each block is checked equal to `cpu` before it is timed, as every
  harness block is. A typing block that cannot be reproduced from
  the recordings as item 1 did is reported, not approximated.
- New unit names for `--blocks` (suggested: `damage` and `typing`);
  they are not in the default set unless a full default run stays
  under 20 minutes at 16 runs a side; say which you chose and the
  time one run of the new units takes.
- Unit tests for what you add (D-19: with a mutation each, shown
  failing, restored with `cmp` and `touch`).

## Part B: sp1's functions, behaving as today (`spinext/crates/spinext-metal`)

So that sp1's tests can be written against real names before the
change, add the functions design/010 "What changes, by file" names,
with **today's behaviour**:

- `model/place.rs`: `item_order`, returning today's order (every clip
  item first, in group order, then instances), used by `place_items`
  and by `model/packed.rs` `place_items_from_bounds` (and by bands, if
  they build items), so that one function decides the order.
- `model/packed.rs`: `sort_frame(keys, key)`, today equal to
  `sort_reference(keys, key.lo())`. `sort_packed` stays.
- `renderer.rs`: `frame_sort_lo(key)`, today returning `key.lo()`,
  used by both `s.encode(...)` call sites of the pass encoder and by
  a new test hook `renderer::testing::run_sort_frame(keys, key)` that
  runs the GPU sort exactly as a frame's pass does;
  `KeyPass::sort_passes` computed from `frame_sort_lo` as
  `(64 - lo).div_ceil(8)`; `sorted_bits` unchanged.
- Doc comments say that sp1 changes the order and the `lo` (one
  line each, no history). No test file under
  `spinext-metal/tests/` changes; every existing test passes
  unchanged, which is this part's proof that nothing moved.

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`;
  start every command with `cd` to it. No commit, push, stash, branch
  switch or `git add`. `--no-pager --no-ext-diff` on every
  `git diff`. `--offline` with cargo. `python3 -I`. Never `cargo fmt`
  without `--check`; format your own files with `rustfmt --edition
  2024 --config skip_children=true`. No em-dash or Unicode ellipsis in
  code comments.
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`. No
  downloads. Do not change `design/`, `plan/`, `SPEC.md`,
  `COUNTERS.md`, any existing test, fixture or golden, or any file
  outside the two crates (`Cargo.lock` only if unavoidable; say why).
- GPU and timing commands one at a time, only with
  `SPINEXT_REQUIRE_METAL=1`, under the lock:
  `until mkdir /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock 2>/dev/null; do sleep 15; done`
  before, `rmdir` after, also when the command fails. No kernel
  changes here; a GPU case that times out twice stops the work.
- macOS has no `timeout`; a foreground command is cut off after
  about 3 minutes: run long commands in the background writing to a
  log under the scratchpad
  (`/private/tmp/claude-501/s/206079216828/scratchpad/sp1h/`), and
  wait for them. Finish every check before replying; leave no lock
  directory and no harness process.
- Privacy (D-41): no process name but the harness's in any output,
  file or reply.

## Must pass (run all, report counts)

- `cargo fmt --check`; `cargo clippy --offline --workspace
  --all-targets -- -D warnings`; `cargo clippy --offline --target
  aarch64-linux-android -p spinext-timing -p spinext-metal
  --all-targets -- -D warnings`; `cargo doc --offline --no-deps -p
  spinext-timing -p spinext-metal` without warnings.
- `cargo test --offline --release -p spinext-timing -p spinext-metal`
  (no GPU).
- Under the lock: `SPINEXT_REQUIRE_METAL=1 SPINEXT_REQUIRE_CORPUS=1
  cargo test --offline --release -p spinext-metal` (about 7 minutes;
  every test passes unchanged), and the harness's GPU tests
  (`-p spinext-timing`), and one `spinext-timing run` of the new
  units into a scratch directory.
- `git --no-pager diff --no-ext-diff --stat`: only files of the two
  crates.

## Reply (at most 300 words)

The unit and block names; how the typing steps are reproduced; one
run's time; Part B's functions and call sites; Must pass with counts;
your mutations; anything in design/010 the code contradicts.
