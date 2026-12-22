# a7-t: tests and skeletons for design/020 step a7 (`first-heavy`)

You are the test agent (D-19); a different agent builds. Branch
`spinext-020`, which holds a0 to a6. Design:
`design/020-spinext-application-blocks.md` (Approved, D-98):
**section 5 in full**, section 7 (pairs, order, "a probe slot takes a
slot, not a frame of the cycle"), section 8 (1.0 s; **the one step
that runs a host block in a test**: period 1 ms, N = 1, two cycles),
the Steps table's row a7: "one heavy slot a cycle, its damage the
surface, the light slots' the small one; `heavy_*` rows only on it;
`warm_wall` at least 10 ms; Tiger's heavy frame makes every raster;
paced rows marked `paced`".

The pattern is `spinext/steps/a6-t.md`, `a6.md` and `a5.md` with their
rulings. What exists to build on: `Pace` and the paced loop in
`workloads/host.rs`, `workloads/paced.rs`, `workloads/flush_overlap.rs`
(design/019's `bench-paced`), `bench-second` in
`workloads/bench_blocks.rs`, the `typing` group and S2's recording,
`GpuProbe::run(WorkFactor::Four)`.

## Audit first

Before any test, write down for each of the three units, from the code
as it stands: where its heavy and its light frame come from (function
and line), what each damages, what is rasterized, and how the harness
warms up and places probe slots. The `spinext` this branch holds has
design/019 merged, so Tiger's zoom frame starts chains early: say what
that does to `heavy_gpu`, `heavy_prepare` and the rows a paced block
can give. If section 5 cannot be followed as the code stands, stop
there and report it with a proposal, before writing tests.

## Write

- Skeletons: the group, its three units and every block of section 5
  in its order, in the lists and in `--blocks` (refused without the
  feature as its neighbours are); the cycle; the `warm` and `spin`
  slots; rows, items, pairs (paced `heavy_*` over b2b; `warm` and
  `spin` over paced). `todo!` bodies. No existing block, row or item
  changes.
- Tests, `#[ignore = "a7"]` where they fail today:
  - the cycle: exactly one heavy slot in N + 1, at the same place in
    every cycle, with a probe slot that takes a slot and does not
    shift the cycle; the warmup's length; the count of timed frames;
  - each unit's heavy and light damage, and that a light frame makes
    no raster; Tiger's heavy frame makes every raster; `glyph` and
    `paris-move` heavy frames make none;
  - pixels after a light and after a heavy frame equal a full redraw;
  - rows by slot: `heavy_*` on heavy slots only, `light_*` on light
    ones only, `warm_wall` in `warm` alone, at least 10 ms;
  - `spin` submits nothing to the GPU, `warm` does, on its own queue;
  - the host block at 1 ms, N = 1, two cycles: rows, items,
    `period_ns`, `paced` in a comparison;
  - names in order for the three units; pairs.
  A test that depends on how fast the machine is must not: say how
  each avoids it.
- For each test, the wrong implementation it catches, validated
  against a reference of your own in your scratch directory with
  mutations; then restore the skeletons (`cmp`).

No existing test is edited: if one must change, stop and report it.
No renderer crate is edited. No new dependency, no download. Where the
design leaves something open that a test needs, stop and report it
with your proposal, or mark a `READING` where the text supports one
reading.

## Must pass

As a6-t: `TIMING_DEFAULT=1 FEATURES=baselines,app-blocks
spinext/scripts/check.sh fast OUT spinext-timing spinext-testkit`,
every stage 0 with the new tests ignored; and the ignored `a7` tests
run directly under the GPU lock: each fails at a skeleton or its
assertion, none from a compile error or a timeout.

## Report

As a6-t, with the audit's table.
