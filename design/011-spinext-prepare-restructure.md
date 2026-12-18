# 011 — Spinext's `prepare` restructured: counts in their own pass, reused scratch
Status: Draft; held until design/012 is reviewed (2026-12-17, D-52)
Answers: the second change of
[spinext/reports/flattener-profile.md](../spinext/reports/flattener-profile.md)
(D-48 left it to a design; D-51 narrowed this design to it). Threads
for flattening, and everything retained across frames, are design/012's
(D-51).

## Summary

One step, **rs1**, landing on its own after an A/B comparison in the
timing harness:

- `spinext_core::prepare` becomes three passes over a fill's commands
  (transform and check; segment counts; flatten and build) instead of
  one fused loop, with its working memory held in a reusable
  **`Preparer`** and its output reserved from the counts. The closing
  loop loses its `%`.
- The new public API is `Preparer::new()`, `Preparer::prepare(&mut
  self, &Fill)` and `Preparer::release_scratch(&mut self)`. The one-shot
  `prepare(fill)` stays, as `Preparer::new().prepare(fill)`, so **none of
  the 67 existing call sites changes** and the testkit's `PrepareFn`
  (a plain `fn` pointer, the conformance suite's entry) is untouched.
- **The output is bit-identical**: every f64 expression of R17 to R20 is
  evaluated on the same inputs in the same order; only where results
  are stored and when each loop runs changes. Errors are the same
  values in the same order.
- Expected gain, measured on a scratch copy with the hardware square
  root (D-48) and scratch reused across frames: Glyph 2.32 to 2.36
  times, Line 1.43 to 1.60, Paragraph 1.48 to 1.49, the Line typing
  step 1.46 [M, profile "Experiments"]. That is Line's `prepare` from
  about 850 to 590 µs per frame. Which part of the change gives it was
  not separated ("Not known").
- Nothing in `SPEC.md`, `COUNTERS.md`, the conformance checks, the
  fixtures, the goldens or `spinext-cpu/tests/counters.rs` changes.
  This design adds no threads.

## Context

- The profile is linked, not restated. It found two thirds of
  `prepare`'s time in the software square root (fixed by step sq1,
  D-48, which this step follows), and after that root most of what
  remains in allocation and the build of the output: on Glyph 28.1% of
  the sampled thread is allocator, `memmove` and `Vec` growth [M,
  `sample-by-category.tsv`].
- How a change is measured is design/009 as amended by D-44 to D-47:
  `spinext-timing compare`, back-to-back rows judged, the drift and
  near-zero guards. The `prepare` blocks exist (step fph,
  `spinext-timing/src/workloads/prepare.rs`): every fill of a scene
  through the one-shot `prepare`, in fill order, rows `prepare_wall`
  and `prepare_cpu`, item `outputs_sha256` that `compare` reports as
  `outputs equal` or `outputs differ`. Their A/A: interval hi/lo 1.013
  to 1.027, nothing established, outputs equal [M, PROGRESS.md
  2026-12-17 19:50].

## Conventions and terms

[M] marks a figure measured, with its file and place; [I] one
inferred, with its basis. Profile data files are in
`spinext/reports/data/flattener-profile/`.

- **Fill**: a path, a fill rule and a 2×2 transform (`spinext_core::Fill`).
  **Prepared fill**: its directed segments on the 1/32 pixel grid and
  its rule (`PreparedFill`, R21).
- **Command**: one path command (move, line, quadratic, cubic, close).
- **Count** (Wang count): R19's n for one curve, the number of line
  segments it becomes; n ≤ 1492 within R17's limits (SPEC R19).
- **Scratch**: memory `prepare` uses only while it runs: today the
  transformed command list and the current subpath's rounded vertices.
- **Bound**: an upper bound on a fill's segment count from its counts
  alone, before any vertex is rounded (below).
- **Bit-identical**: for every fill, the same `Result<PreparedFill,
  Error>`: equal segments in equal order and the same rule, or the
  same error value.
- **Scratch copy, variant**: the profile's terms: a copy of the crate's
  `prepare` in a scratch program, and a modified copy.

## Goals / Non-goals

Goals:

1. `prepare`'s time per frame reduced by the profile's change 2, with
   the output bit-identical, checked on more than the existing tests
   pin.
2. An API that lets a caller keep scratch across fills and frames,
   without changing any existing caller.

Non-goals (design/012's, D-51): threads for flattening; the relaxed
flattening rule; paths retained or transformed on the GPU; flattening
on the GPU; the persistent key index; the timeline of stage outputs.
Also not here: the profile's rejected variants (NEON lanes, forward
differencing, `f32`; "Alternatives considered").

## Design

### Who calls `prepare` today, and how long they keep the result

**Conclusion: no renderer calls `prepare` outside its test modules; it
is called by whoever builds a renderer's input (the testkit, the
harness, tests and examples), and only the harness keeps a prepared
fill beyond rasterizing it. So the API can be added beside the
one-shot function, and no caller has to move.**

67 lines call `spinext_core::prepare` at this design's base [I, `git
grep` of `prepare(` outside `prepare.rs`]: `spinext-metal` tests 21,
examples 7, `src` 1 (inside `#[cfg(test)]`); `spinext-testkit/src` 12;
`spinext-simd` tests 6, examples 2, `src` 2 (test modules);
`spinext-cpu` tests 5, examples 5, `src` 2 (test module);
`spinext-timing/src` 3; `spinext-testkit/tests` 1. The renderers
(`cpu`, `simd`, `metal`) take `&PreparedFill` through the `Renderer`
trait and copy what they need into their own storage.

What the callers do with the result (R46's "retained or rebuilt" is
about rasters, which renderers hold; prepared fills are held by none):

| Caller | Calls | Keeps the `PreparedFill` |
|---|---|---|
| `spinext-testkit` `play.rs` (`Held::make`) | per fill, on first use and when its content changes, through `PrepareFn` | no: rasterized at once, the raster and `Arc<Fill>` kept |
| `spinext-testkit` `workload.rs` | per fill, once, through `PrepareFn` | no: only its segment count |
| `spinext-testkit` `goldens.rs`, `conformance/*` | per fill, through `PrepareFn` | no: rasterized or compared at once |
| `spinext-timing` `stages.rs` `prepared()` | every fill of a scene, at block setup | yes, for the block: `b2b-full` re-rasterizes this list every frame (`paced.rs`, `FullRedraw`) |
| `spinext-timing` `prepare.rs` | every fill, every timed frame | until the next frame's setup |
| tests and examples | per fill | for the test's or example's duration |

### Step rs1: what changes

**Conclusion: all in `spinext-core/src/prepare.rs` (and `lib.rs`'s
re-export). Three passes, scratch in a `Preparer`, the output reserved
from the bound, the closing loop without `%`.**

Today (`prepare.rs`, `prepare`): pass 1 validates the grammar (R9),
checks the transform (R17) and transforms and checks every point
(R18, R17) into a new `Vec<Cmd>` reserved at the command count; one
fused loop then computes each curve's count, evaluates its points
(R19), rounds and deduplicates each vertex and checks R20 and R21
(`Builder::vertex`), and closes each subpath (`Builder::finish`, pairs
`(i, (i + 1) % k)`). The vertex list and the segment list grow by
doubling from empty for every fill.

After:

1. **Pass 1, unchanged:** grammar, transform, every point transformed
   and checked, in command order, into the `Preparer`'s command
   scratch (cleared first).
2. **Pass 2, counts:** for each curve, `quad_count` or `cubic_count`
   (the existing functions) into a count scratch (`Vec<u16>`; n ≤ 1492
   fits), and the bound B = Σ over commands of 1 for a move or line,
   n for a curve, 0 for a close. A subpath of k stored vertices gives
   at most k segments, closing segment included, and it has at most
   1 + its lines + Σ n vertices, so B bounds the segments [I, from
   R20]. No error can arise here: the points are finite and in range.
3. **Reserve:** the output `Vec<Segment>` is created with capacity
   min(B, 2^20 + 1). The cap is R21's: `Builder` never holds more than
   2^20 + 1 segments before it returns `TooManySegments`
   (`Builder::finish`'s comment), so a fill whose bound is larger
   (`r21_stops_at_the_limit` has about 3·10^6) reserves 16 MiB, not
   its bound.
4. **Pass 3, flatten and build:** as today, with each curve's n read
   from the count scratch instead of computed again, and the
   `Builder`'s vertex list lent from the `Preparer` (taken and given
   back, so it keeps its capacity). `vertex()` is unchanged.
   `finish()` pushes the pairs (0, 1) ... (k − 2, k − 1), then
   (k − 1, 0): the order `% k` gave.
5. **On success,** if the output's length is under half its capacity
   it is shrunk to fit (one reallocation, only when the bound was far
   off; Q3). The `PreparedFill` is returned; the scratch stays in the
   `Preparer`.

Private names the unit tests use stay with their signatures:
`quad_count`, `cubic_count`, `flatten_quad`, `flatten_cubic` (which
compute their own n and call a new form taking n), `round_subpixel`,
`Builder::{default, vertex, finish, segments}`. So the existing unit
tests compile and run unchanged.

### The API before and after

Before:

```rust
pub fn prepare(fill: &Fill) -> Result<PreparedFill, Error>;
```

After:

```rust
/// Scratch for preparing fills, reused across calls. `Send`; one per
/// thread. Holds nothing that affects the output: every buffer is
/// cleared at the start of each fill.
pub struct Preparer { /* commands, counts, vertices */ }

impl Preparer {
    pub fn new() -> Self;                       // allocates nothing
    pub fn prepare(&mut self, fill: &Fill) -> Result<PreparedFill, Error>;
    /// Frees the scratch; the next fill allocates it again.
    pub fn release_scratch(&mut self);
}
impl Default for Preparer { /* new() */ }

/// Unchanged signature and doc: `Preparer::new().prepare(fill)`.
pub fn prepare(fill: &Fill) -> Result<PreparedFill, Error>;
```

Call sites: none change (Q5). The harness gains one block that keeps
a `Preparer` across frames (Measurement plan); `PrepareFn` and every
testkit function taking it are as today. A caller that wants the
cross-frame gain holds a `Preparer`; the one-shot function keeps the
reserved output and the counts pass but allocates scratch per fill.

Scratch size. It grows to the largest fill prepared: about 56 bytes
per command for the transformed commands (the largest `Cmd`, three f64
pairs plus a tag) [I, from the type], 2 bytes per curve for counts, 8
bytes per vertex of the longest subpath, at most about 8 MiB under
R21 [I]. Whether to drop it is the owner's policy, not the
`Preparer`'s (D-32's principle): `release_scratch` (Q2).

Several threads. `Preparer` is `Send` and holds no shared state; two
threads, each with its own `Preparer`, can prepare disjoint fills, and
the one-shot `prepare` is reentrant. That keeps design/012 free to
choose threads or not. This design adds none.

### Why the output is bit-identical

**Conclusion: the restructure changes when and where values are
computed and stored, never which f64 operations run on which inputs;
the vertex sequence, the segment order and the error order are
today's.**

1. Every value is computed by today's functions (`transform`,
   `in_range`, `quad_count`, `cubic_count`, `parameter`, the evaluation
   of R19, `round_subpixel`) from the same f64 inputs: the stored
   transformed points are exact copies, and on aarch64 and x86_64 (SSE2)
   an f64 is stored and reloaded unchanged; Rust never contracts
   to a fused multiply-add (the module doc says so).
2. The count read in pass 3 is the value pass 2 computed with the same
   function on the same points, so each curve emits the same n − 1
   evaluated points and its end point, in the same order.
3. `Builder::vertex` is unchanged, so rounding, deduplication and
   R20's and R21's checks happen at the same vertex. `finish` pushes
   the same pairs in the same order.
4. Errors: pass 1 is today's first loop, so grammar, transform and
   R17 errors are the same and name the same command; pass 2 raises
   none; pass 3 raises R20 or R21 at the same vertex with the same
   value (R21's count is 2^20 + 1 where it stops, as today).
5. Capacity is not content: `PreparedFill`'s `PartialEq` and every
   consumer read `segments` by length.
6. Reuse: every scratch buffer is cleared at the start of a fill and
   written before it is read, so a fill's result does not depend on
   the fills before it, including one that failed midway (R21 returns
   with vertices still held) or a panic caught by the caller.

Tests that already pin it (they pin the one-shot path, which after rs1
runs the same code):

- `spinext-core/src/prepare.rs` unit tests:
  `r19_evaluation_order_bit_for_bit`, `r19_quadratic_example`,
  `r19_cubic_example`, `r19_counts`, `r19_cubic_weights`,
  `r20_rounding`, `r20_vertex_limit`,
  `r20_closed_polygon_and_dropped_segments`,
  `r21_all_subpaths_and_the_rule`, `r21_segment_limit`,
  `r21_stops_at_the_limit`, `r21_counts_earlier_subpaths`,
  `r21_repeated_vertices_do_not_count`, `r22_degenerate_input`,
  `worked_examples_9_1_and_9_2`, and the R9 and R17 tests.
- `spinext-core/tests/prepare.rs` `conforms_to_check_1_preparation`:
  check 1, the 164 prepare fixtures of `testkit/fixtures/prepare.json`
  bit for bit [M, counted], the examples, every error, R21 on both
  sides.
- The conformance suites through `run_all` in `spinext-cpu` and
  `spinext-simd` and the goldens check, which compare frames' bytes
  built from prepared fills.

What nothing pins today: a `Preparer` reused across fills (scratch
leaking from one fill to the next), large random curves beyond the
fixtures, and the capacity rule. New tests are in "Testing plan".

### What the profile measured, and what it did not

**Conclusion: on top of the hardware root, the change measured 1.43 to
2.36 times on the three scenes, bit-identical; it was measured as one
change on a scratch copy with scratch reused across frames.**

| Scene | Hardware sqrt (µs, run 1 / run 2) | + this change | Factor | Allocations per frame, crate → variant |
|---|---|---|---|---|
| Glyph (385 fills) | 222.2 / 222.2 | 94.0 / 95.6 | 2.36 / 2.32 | 1,156 + 1,698 reallocations → 386, none |
| Line (122 fills) | 899.2 / 848.1 | 561.5 / 591.1 | 1.60 / 1.43 | 367 + 1,057 → 123, none |
| Paragraph (107) | 887.4 / 888.7 | 596.2 / 598.9 | 1.49 / 1.48 | 322 + 883 → 108, none |
| Line typing step (1 fill) | 20.6 | 14.1 | 1.46 | 4 + 12 → 2 |

Sources: times [M, `time-run1.tsv`, `time-run2-variants.tsv`, profile
"Experiments" rows "hardware sqrt" and "hardware sqrt + buffers"];
factors [I, their ratios]; allocations [M,
`scenes-and-allocations.tsv`]. Without the hardware root the same
change is 1.14 to 1.45 times [I, "copy of the crate" over "buffers"],
so if sq1 does not land first, those are the factors to expect. The
counts pass alone, on the hardware root, is 1.13 (Glyph), 1.23 (Line),
1.25 (Paragraph) [I, "hardware sqrt" over "hardware sqrt +
restructured", run 2]. The reserved output requests 1,233,984 bytes a
frame on Line against 1,179,344 bytes of segments, the list included
[M, `scenes-and-allocations.tsv`], so the bound overshoots by about 4%
[I].

Left unmeasured:

- **Which part gives the gain**: scratch reuse, the reserved output,
  the closing loop without `%`, or the counts pass; only the counts
  pass was timed apart, and why it helps was not analysed.
- **The one-shot path**, with scratch allocated per fill: every
  existing caller's path, never timed in this form.
- **Glyph outlines from a real font** (mostly quadratics): only the
  synthetic glyphs were timed. Allocation counts per fill do not
  depend on curve kind, so Glyph's allocator share should carry [I].
- **x86_64**: nothing here was built or timed off aarch64.

What could make it not pay: if most of the gain is cross-frame reuse,
the one-shot rows gain little and only a caller holding a `Preparer`
sees it; the crate's inlining may differ from the scratch copy's (the
copy timed within 1% of the crate, 2,375 against 2,390 µs on Line [M,
profile "Method"]); the counts pass walks the commands twice; the
bound can overshoot on fills whose vertices collapse when rounded,
which the shrink rule caps at one reallocation.

## Measurement plan

**Conclusion: an A/B of two binaries built by
`spinext/scripts/build-rev.sh`, rs1-h (the API, behaviour unchanged)
against rs1 (the restructure), by `spinext-timing compare`, 16 runs a
side, judged on back-to-back rows (D-44) under the guards (D-45);
outputs must be equal on every `prepare` block.**

rs1-h adds, in one commit before rs1 so both binaries have them:

- `Preparer` as a thin wrapper (its `prepare` calls today's code;
  `release_scratch` does nothing), so the harness can call it on A.
- Blocks `prepare-reused/{glyph,line,paragraph}`: as fph's `prepare`
  blocks, with one `Preparer` held for the block and used for every
  fill of every frame; rows `prepare_wall`, `prepare_cpu`; items as
  fph's, `outputs_sha256` included. In the default set; at most the 2.8 s a run that fph's three
  blocks add [M, PROGRESS.md 2026-12-17 19:50], since their frames are
  no slower [I].

| Rows | Expected | Source |
|---|---|---|
| `prepare-reused/*` `prepare_wall`, `prepare_cpu` | faster: Glyph about 2.3, Line 1.4 to 1.6, Paragraph 1.5 | [M, table above] |
| `prepare/*` (one-shot) | faster, by less | unmeasured |
| `b2b-full/*` | unchanged: their fills are prepared at block setup, outside the timed region (`paced.rs`, `FullRedraw`) | [I, code] |
| every GPU stage row | unchanged | no GPU code touched |

Keep: outputs equal on all six `prepare` blocks, `prepare-reused`
established faster on all three scenes, and no judged row established
slower. Revert: any judged row established slower. Outputs that
differ are a defect, not a verdict: the run stops and the builder's
tests are re-examined. Nothing established either way: Q4. Tables
under `spinext/reports/data/rs1/` with their checksums (D-46, D-47);
findings in `spinext/reports/prepare-restructure.md`.

## Steps

As design/010's: a test agent's tests first (design/003; committed
ignored), then a builder, checked and committed by the main session;
the builder may add unit tests of its own with a mutation each
(D-19). rs1 starts after sq1 is committed.

| Step | Builds | Must pass | Measured | Needs |
|---|---|---|---|---|
| rs1-h | `Preparer` as a wrapper; `prepare-reused` blocks | harness tests; an A/A of the new blocks, outputs equal | nothing | GPU lock (timing runs hold it) |
| rs1-t | the tests below, ignored | they pass against rs1-h's wrapper (today's code) | nothing | none |
| rs1 | the restructure | the tests below un-ignored; the suites below | A/B rs1-h against rs1 | GPU lock |

Suites (D-38; `spinext-core` reaches every crate, so the reach is
sq1's): `cargo fmt --check`; workspace clippy, and clippy for
`aarch64-linux-android` on the `no_std` and CPU crates; `cargo doc`
of `spinext-core` with warnings denied; `SPINEXT_REQUIRE_CORPUS=1
cargo test --release --workspace` (conformance, goldens, corpus not
changed by a byte); `spinext-core`'s tests in debug too; the
`spinext-metal` GPU suite under the lock; `spinext-timing`'s tests for
rs1-h.

## Relation to design/012

The restructure holds under each of design/012's outcomes; it designs
none of them.

- **Relaxed flattening rule:** a renderer's own flattener would be
  checked against a bound; the bit-exact `prepare` stays the reference
  and the default.
- **Paths retained, transformed on the GPU:** the CPU still prepares
  each retained level, less often; each such call gains as here.
- **The persistent key index:** independent of `prepare`; untouched.
- **Flattening on the GPU on the per-frame path:** the one case in
  which the gain shrinks: `metal`'s frames would no longer call
  `prepare`, and the gain stays with `cpu`, `simd`, the testkit, the
  harness and the reference path.

## Portability notes

`spinext-core` stays `no_std` with `alloc` only; the change is
arch-neutral Rust with no `unsafe`. The shared preparation function is
the core-portable part of Spinext's preparation; nothing touches the
renderer boundary or Forma.

## Testing plan

**Conclusion: a frozen copy of today's `prepare` becomes a test oracle,
and the new code is compared with it bit for bit on the profile's
inputs and more, one-shot and through one `Preparer` reused in several
orders, errors included. Written by a test agent before the builder
(design/003).**

- **Oracle:** `spinext_testkit::prepare_reference`, today's
  `prepare.rs` copied (with `f64::sqrt`, `floor` and `ceil` from `std`,
  which sq1's tests show equal to the crate's), with a test that it
  equals `spinext_core::prepare` at rs1-h on every input below.
- **Inputs:** the multi-app scene at Glyph, Line and Paragraph, plain
  and rounded, transforms scaled by 1, 4 and 16; 200 seeded fills of 20
  random cubics and 20 random quadratics each, control points anywhere
  in ±30,000 px (the profile's set, about 5.3 million segments); the
  generated scenes of `testkit::generate` at several seeds; every fill
  of the corpus (`SPINEXT_REQUIRE_CORPUS`); every error case of check 1
  and fills that fail R21 midway through a subpath.
- **Paths compared with the oracle:** the one-shot `prepare`; one
  `Preparer` over all inputs in order, reversed, and shuffled (seeded);
  the same with a failing fill before each good one; after
  `release_scratch`.
- **Capacity:** on success, capacity ≥ length and < 2 × length unless
  length is 0; never above 2^20 + 1 (by a private unit test of the
  bound, D-19).
- **Mutations, each shown failing:** the closing pair (k − 1, 0)
  dropped; scratch not cleared after an error; pass 3 reading the
  count of the next curve; the reserve not capped; the shrink rule
  inverted; one point stored as `f32` and back (shows the oracle sees
  one-subpixel differences).

## Alternatives considered

- **Replace `prepare(fill)` by the `Preparer` everywhere** (and
  `PrepareFn` by a trait object): edits the protected conformance API
  and 67 call sites for a gain the tests do not need (Q5).
- **A thread-local scratch inside `prepare(fill)`:** cross-frame reuse
  with no API change, but needs `std`; `spinext-core` is `no_std`.
- **A caller-supplied output buffer** (`prepare_into(&mut Vec<Segment>)`):
  lets a caller pool outputs, but no caller retains prepared fills
  today; it can be added when design/012 needs it.
- **Reserve from the command count, not the counts:** no counts pass,
  but a poor bound on curves (one command is up to 1,492 segments).
- **Two points per step in NEON lanes, forward differencing, `f32`
  evaluation** (the profile's rejected variants): 0.5% faster to 9%
  slower than this change alone [M, profile "Not worth making"]; the
  last two are not R19's arithmetic and would need the relaxed rule.

## Questions for the owner

| # | Question | Options | Pick |
|---|---|---|---|
| Q1 | The one-shot `prepare(fill)` | (a) stays, as `Preparer::new().prepare(fill)`; (b) removed, every caller moves to `Preparer` | (a): the conformance entry and 67 call sites stay as they are |
| Q2 | Scratch after a large fill | (a) kept until the owner calls `release_scratch` or drops the `Preparer`; (b) freed automatically above a size (a constant with no measurement); (c) never freed | (a): the policy stays with the caller (D-32's principle) |
| Q3 | An output far smaller than its reservation | (a) shrunk when under half its capacity; (b) never shrunk | (a): at most one reallocation, only when the bound was far off; the halving threshold is not measured |
| Q4 | The A/B establishes nothing either way | (a) kept if outputs are equal and no judged row is slower (as D-50 for sp1); (b) reverted | (a): the step replaces code rather than adding a path, and removes allocations by construction |
| Q5 | Existing callers | (a) none moves; the harness's new block alone holds a `Preparer`; (b) the testkit's `play` and the harness's `prepared()` move too | (a): keeps the one-shot path exercised by the full suite; a caller moves when it needs the gain |
| Q6 | Where the oracle lives | (a) `spinext-testkit` (`prepare_reference`), usable by later designs' tests; (b) a test file of `spinext-core` | (a) |

## What approval covers

Approving this document authorizes rs1-h, rs1-t and rs1 as the Steps
table lists, under the picks or the owner's answers: the `Preparer`
API in `spinext-core`; the restructure in `prepare.rs`; the new test
oracle and tests in `spinext-testkit` and `spinext-core`; the
`prepare-reused` blocks in `spinext-timing` (a block added for a
diagnosis, as design/009 allows); the report and its data.

It does not cover, and no step needs: any change to `SPEC.md`,
`COUNTERS.md`, the conformance checks, the fixtures, the goldens,
`spinext-cpu/tests/counters.rs` or any corpus exception; any edit to
an existing test (the unit tests of `prepare.rs` compile unchanged);
threads; anything of design/012. A step that finds it needs one of
these stops and asks. It depends on sq1 being committed first.

## Open questions introduced

None.

## Not known

- **Which part of the change gives the gain** (profile "Not known"),
  and so how much the one-shot path gains: the A/B's `prepare` rows
  answer the second.
- **Real-font glyphs and x86_64:** not measured.
- **The bound's overshoot on real content:** about 4% on Line [I];
  elsewhere not measured.
- **The profile against the code, one sentence:** the profile says
  every `Vec` of `prepare`, the command list included, grows by
  doubling; the code reserves the command list at the command count
  (`prepare.rs`, `Vec::with_capacity(fill.path.commands.len())`). Only
  the vertex and segment lists grow. No measured figure depends on the
  sentence.
- **Full redraw with every path new:** the harness's `b2b-full` blocks
  prepare at setup, so no harness row shows this step in a whole frame;
  the profile's shares of a full redraw (52% on Glyph, 72% on Line and
  Paragraph [M, s4]; about 18% and 38% after sq1 and this change [I])
  come from S4's programs.
