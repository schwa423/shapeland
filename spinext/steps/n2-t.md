# n2-t: audit and tests for moving 64-bit paths out of the raster kernels' hot loops (D-83 item 1, D-100)

You are the test agent (D-19): an audit, tests and (where needed)
skeletons; a different agent builds. Branch `spinext-n2` (off
`spinext`).

## Why

The per-tile probe found that a 64-bit fallback sitting inside an
integer kernel's hot loop slowed it by 17 to 20%, though no record
took the fallback; moving it to a second loop that runs only for
records that need it recovered that
(`research/spinext-gpu-scaling-followup.md` section 7). Today's
`walk` in `spinext/crates/spinext-metal/src/rasterize.metal` (line
316; used by `raster_count`, `raster_emit`, `batch_emit` and the
count before it) steps in 64-bit integers for every segment. On Paris
the emit stage is 2.8 and 3.9 ms of a 7.4 and 15.5 ms flush, the
count 1.2. Step n2 gives segments that fit a 32-bit form a 32-bit
walk and leaves the present walk, unchanged, for the rest. **No
behaviour changes: every piece, key, count and pixel stays what it
is** (SPEC R23 to R30 untouched).

## Part 1: audit (in your report, not in a tracked file)

- What in `walk`, `item_start`, `anchored_cut`, `grid_lines`,
  `piece_key` and `pack_piece` is 64-bit, and for each quantity the
  range it can take given the spec's coordinate bounds (find them:
  SPEC's limits on vertices and surface, the renderer's own clamps),
  so that a condition "this segment's walk fits 32 bits" can be
  stated exactly from a segment's end points and its item. State the
  condition you would accept and its proof sketch; the builder may
  choose a narrower one.
- The same question, briefly, for the other kernel files' hot loops
  (`composite.metal`, `place.metal`, `flat.metal`, `xform.metal`):
  which loops carry 64-bit operations per element. Candidates only;
  this step builds `walk`.
- Which existing tests already pin `walk`'s output against the CPU
  backends, and on what coordinate ranges.

## Part 2: tests

Tests that the builder's split cannot pass while changing behaviour,
marked `#[ignore = "n2"]` only where they fail today (most should
pass today, since behaviour does not change: say which do):
- Equality with `cpu` (rasters' values and pixels, and the counts the
  renderer logs: pieces, entries) for segments on both sides of your
  condition and at its boundary, within one fill and across fills of
  one chain: short and long, steep, shallow, horizontal and vertical,
  at the smallest and largest coordinates the spec allows, crossing
  the surface's edges, through each entry point that reaches `walk`
  (single fill, batch, flat where it applies).
- If a segment that needs the 64-bit walk cannot be reached through
  the public interface at any allowed coordinate, say so with the
  bound that shows it: the builder then needs the 64-bit walk only as
  the stated fallback, and a test must still reach it (through the
  renderer's testing hooks if one exists, or name the hook the
  builder must add as a skeleton here).
- The condition itself as a pure function on the CPU side (a skeleton
  in the crate's Rust mirror if the kernel's constants are mirrored
  there; otherwise say where it should live), with tests at its
  boundary, so that the builder's mutations of the condition run
  against CPU-side tests and no kernel ever runs a segment through a
  walk that cannot hold it.
- `spinext-metal/tests/gpu_bounded_loops.rs` is protected and not
  edited; say whether its cases cover a second walk or what new file
  must.

No kernel file is edited in this step. No existing test is edited.

## Must pass

`spinext/scripts/check.sh fast OUT spinext-metal` with the prompt's
environment: every stage 0; any ignored case fails at a skeleton or
its assertion, not from a compile error or a timeout.

## Report

The audit; files; each test, what it asserts, the wrong kernel it
catches, and whether it passes today; the check's status lines and
totals; seconds added; every reading; what the builder needs to know
(the condition, the hook, the kernels to split, the safety argument
for the 32-bit walk's loop bound).
