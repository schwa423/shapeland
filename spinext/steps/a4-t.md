# a4-t: tests and skeletons for design/020 step a4 (`text`: `full`, `retained`, `typing`)

You are the test agent (D-19): tests and skeletons only; a different
agent builds. Branch `spinext-020`, once it holds `spinext` with
design/019's step f0 (the rows `gpu_flush` and `gpu_frame` come from
f0's `FlushTimes`): the prompt gives the commit. Design:
`design/020-spinext-application-blocks.md` (Approved, D-98): section
1's list of what is added, **section 3 in full** (the page, the units,
the block names, the kinds' table, the timed span, its rows and items,
the equality checks before timing), section 7 (the pairs of the `text`
blocks, the order of units and its reversal on odd rotations), section
8 (what is behind the feature `app-blocks` and what the default check
still compiles), the Steps table's row a4 ("frames equal `cpu`'s;
`rasters_made` is 0 for `retained`, 0 for Glyph `typing` once a glyph
and phase is held, 1 for Line `typing`, every fill for `full`").

How a1 to a3 were done is the pattern: briefs `spinext/steps/a1-t.md`,
`a2-t.md`, `a3-t.md` with their rulings; `spinext-testkit`'s
`textpage` (built in a2); `spinext-timing/src/workloads/app_counts.rs`
and `mod.rs` (`Params::rotation`, `ordered_blocks`, `ratio_pairs`,
built in a3). How a GPU timing group is built and tested is in the
existing groups: `workloads/bench_blocks.rs`, `bench_second.rs`,
`typing` and `frame-gpuflat-metal` (the last for the check of a kind's
first frames against `cpu` and `simd`), with their tests under
`spinext-timing/tests/`.

Write:
- Skeletons for what section 3 names for these three kinds: the group
  `text`, its units (`2k`, `8k`, `32k`, `8k@28`, by the design's
  names), the block names, the three kinds at both granularities on
  `metal in place` and, where the design runs them, `simd`; the rows
  and items; `todo!` bodies. `scroll`, `scroll-kept` and `scroll-blit`
  are a5's: leave them out, and say how the unit's list will take
  them.
- Tests, `#[ignore = "a4"]` where they fail today:
  - the Steps row's: each kind's frames equal `cpu`'s byte for byte
    (on a small page of your own, not a unit's 2,000 glyphs, so the
    tests stay fast: say the page), and `rasters_made` per kind and
    granularity as the row states, over enough frames to see "once a
    glyph and phase is held";
  - the block names, rows and items a run of one small unit writes
    (through the tool's `run`, as the existing groups' row tests do),
    on `metal in place` and `simd`;
  - `typing`'s damage is `keyed_damage` of the two frames and nothing
    outside it changes (R44);
  - no layout inside the timed span: say what a test can pin of that
    (a call count, or the span's structure), or that it cannot be
    pinned and is the builder's to show;
  - **the pairs**: `ratio_pairs()` holds exactly section 7's pairs for
    these blocks (a3 left the list empty; each of a4 to a9 adds its
    own);
  - **the order**: with `rotation` odd, the `text` units' blocks run
    reversed, and the existing groups' order is unchanged whatever
    `rotation` is. a3 pinned the second on the CPU side only; pin it
    here through a real run of one existing GPU group with `rotation`
    0 and 1 (the block order in `summary.tsv`).
- For each test, the wrong implementation it catches. Validate what
  you can against a reference of your own under your scratch
  directory, with mutations, then restore the skeletons (`cmp`).

Seconds matter (section 8, Q9 (c)): the new tests are behind
`app-blocks`; give the seconds they add to
`FEATURES=baselines,app-blocks` and keep GPU cases on small pages.

No existing test is edited. No renderer crate is edited (the design
changes none). Where the design leaves a name, a row, an item or a
count open that a test needs, **stop and report it with your
proposal**; pin nothing the design does not fix without saying so as
a `READING`.

## Must pass

`TIMING_DEFAULT=1 FEATURES=baselines,app-blocks
spinext/scripts/check.sh fast OUT spinext-timing spinext-testkit` with
the prompt's environment: every stage 0 with the new tests ignored;
and, run directly under the GPU lock (the script's ignored stage does
not reach feature-gated tests), `cargo test --offline -p
spinext-timing --features baselines,app-blocks -- --ignored` for the
new files: the new tests fail at a skeleton or their assertion, none
from a compile error or a timeout.

## Report

Files; skeletons with lines; each test, what it asserts and what it
catches; the check's status lines and totals; seconds added; every
`READING`; where you stopped; what the builder needs to know.
