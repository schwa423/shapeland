# n3-t: audit and tests for 64-bit values in composite's per-pixel loop (D-83 item 1, D-100)

You are the test agent (D-19): an audit, tests and (where needed)
skeletons; a different agent builds. Branch `spinext-n3` (off
`spinext`, which holds n1 and n2).

## Why

Step n2 gave the raster kernels' segment walk a 32-bit form beside
the 64-bit one and cut the emit stage on Paris from 2.06 to 0.45 ms
and from 3.87 to 0.81 ms, with every pixel unchanged
(`research/spinext-gpu-scaling-followup.md` section 9;
`spinext/reports/data/n2-bench`). What is left of today's pipeline on
Paris is the piece sort and the composite stage: composite is 2.02 and
4.50 ms of a move frame's 3.05 and 6.72 ms of GPU time, and a move
frame is the frame retained rasters exist for. In
`spinext/crates/spinext-metal/src/composite.metal`, `record_coverage`
(line 269) and `coverage` (line 127) run for every instance on every
pixel of a tile and carry `long` and `ulong` values (`left`, `v`,
`i`); `composite`'s own loop reads 64-bit keys. Step n3 gives values
that fit 32 bits a 32-bit form and leaves the present form,
unchanged, for the rest. **No behaviour changes: every pixel stays
what it is** (SPEC's coverage, fill-rule and blend rules untouched).

## Part 1: audit (in your report, not in a tracked file)

- What in `record_coverage`, `coverage`, the clip path (lines 410 to
  420) and `composite`'s per-pixel loop is 64-bit, and for each
  quantity the range it can take given the spec's bounds and the
  renderer's clamps (entry counts per row, the cover a row can
  accumulate, `dx` and `clip_dx`, the surface's width), so that a
  condition "this value fits 32 bits" can be stated exactly, and from
  what: the kernel's constants alone (then the 64-bit form is dead
  code and the report says so, with the bound that shows it), a
  header or record field (a per-raster or per-row condition), or the
  pixel itself. State the condition you would accept and its proof
  sketch; the builder may choose a narrower one.
- Whether the 64-bit keys in `composite`'s loop and in `segment`
  (`key_instance`, `key_tile`, `lower_bound`) are per pixel or per
  tile, and whether they are worth a later step. Candidates only.
- Which existing tests already pin composite's pixels against the CPU
  backends, with which fill rules, opacities, clips and offsets.
- The mirror in `spinext/crates/spinext-metal/src/model/composite.rs`:
  what it mirrors and whether the condition belongs there.

## Part 2: tests

Tests that the builder's split cannot pass while changing behaviour,
marked `#[ignore = "n3"]` only where they fail today (most should
pass today, since behaviour does not change: say which do):
- Equality with `cpu` of the frame's pixels for rasters on both sides
  of your condition and at its boundary: rows with one entry and with
  the most entries the renderer allows, covers at the largest and the
  most negative values a row can reach (many overlapping contours of
  one winding, under both fill rules), offsets `dx` at the smallest
  and largest the interface allows and off both edges of the surface,
  with and without a clip, at opacity 255 and below, through each
  entry point that reaches composite (in-place render, a damage
  render if it has its own path, flat rasters where they differ).
- If a value that needs the 64-bit form cannot be reached through the
  public interface, say so with the bound that shows it: a test must
  still reach the 64-bit form if it stays (through the renderer's
  testing hooks if one exists, or name the hook the builder must add
  as a skeleton here).
- The condition itself as a pure function on the CPU side (a skeleton
  in the model if that is where it belongs), with tests at its
  boundary, so that the builder's mutations of the condition run
  against CPU-side tests and no kernel ever runs a value through a
  form that cannot hold it.
- `spinext-metal/tests/gpu_bounded_loops.rs` is protected and not
  edited; say whether its cases cover a second form or what new file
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
(the condition, the hook, the functions to split, the safety argument
for the 32-bit form). If the audit shows nothing to gain (the 64-bit
operations are not per pixel, or the compiler already narrows them),
say so and stop before Part 2: that is a result.
