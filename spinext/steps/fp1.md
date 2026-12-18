# fp1: profile of the flattener (`spinext_core::prepare`), OQ-31

You measure and report. You change no file in the repository except
to create `spinext/reports/flattener-profile.md` and small data
files under `spinext/reports/data/flattener-profile/`. You commit
nothing. No GPU work at all.

## The question

`spinext_core::prepare` (path and transform to a `PreparedFill`:
segments on the 1/32 pixel grid and a rule) costs about 32 ns per
segment, 2.37 ms for Line's 73,709 segments (OQ-31): more CPU time
than the GPU spends on the whole frame. Where does that time go,
and what would make it faster, by how much, at what cost to the
spec's bit-for-bit flattening (R19, R47 item 1)?

## Read first

`plan/open-questions.md` OQ-31 and OQ-32; decisions D-26, D-31 to
D-33; `spinext/SPEC.md` rules R17 to R21, R46, R47;
`spinext/crates/spinext-core/src/prepare.rs`, `prepared.rs` and
what they call; how `cpu`, `simd` and `metal` call `prepare` and
what they do to its output on the CPU before the GPU or the
rasterizer sees it (`metal`'s `prepare` stage: boxes, piece bounds,
uploads); `research/mindbrix-rasterizer.md` (the doc only; do not
fetch, build or measure Rasterizer or any other project: that
needs the owner); earlier timing of `prepare` in
`spinext/reports/` (grep for it).

## Measure

In a scratch cargo project under
`/private/tmp/claude-501/s/206079216828/scratchpad/fp1/` that
depends on the workspace's crates by path (its own target
directory there; `--offline`; release, with debug symbols for the
sampler). The scenes are the testkit's Glyph, Line and Paragraph at
1280 × 800 as the timing programs build them (find how the harness
or the old examples build them and do the same), plus the multi-app
scene and one typing step if they are as easy.

1. **Totals:** per scene, fills, input segments and curves by
   kind, output segments, `prepare` wall time per frame (median of
   at least 31 after warm-up, on a P core at user-interactive QoS
   as `spinext_timing::profile` sets it), ns per output segment,
   allocations per frame (a counting allocator in the scratch
   program) and bytes.
2. **By phase**, two independent ways that must roughly agree, or
   the disagreement is reported: (a) `/usr/bin/sample` on the
   running loop (call tree by self time; inlining makes this
   coarse: say what it can and cannot separate); (b) copies of the
   phases timed apart in the scratch program by calling the
   crate's public pieces where they exist, or, where they do not,
   a copy of `prepare.rs` in the scratch project with timers
   between phases (transform, curve subdivision count, curve
   evaluation, snapping to the grid, clipping to the surface,
   degenerate removal, closing, sorting or other passes, output
   building), checked to produce the same `PreparedFill` as the
   crate's.
3. **By input kind:** ns per output segment for lines, quadratics,
   cubics, and for fills that are mostly clipped away.
4. **Experiments in the scratch copy only** (never in the crate),
   each checked for whether its output is bit-identical to the
   crate's, and if not, how far it is (maximum distance in 1/32
   pixels, segment count difference): the cheap candidates the
   profile suggests (for instance: output capacity reserved from
   the count; forward differencing in place of per-point
   evaluation; `f32` in place of `f64`; evaluating four points at a
   time with `std::arch` NEON or autovectorized loops; skipping
   work for fills outside the surface; reusing buffers across
   frames). Time each; no more than about six.
5. **Threads** (OQ-31 (b), D-26): `prepare` over the fills of a
   scene on 1, 2 and 3 threads (scoped threads over contiguous
   ranges of fills, output concatenated in order, bit-identical):
   wall time and total CPU time. One or two extra threads is the
   owner's stated interest, not all cores.
6. **What comes after `prepare` on the CPU in `metal`** for a full
   redraw without retained paths: time of each CPU step per scene
   (from the harness's or the renderer's existing counters and
   timers if they exist; else say it is not measured), so that the
   flattener's share of the frame's CPU time is known.

Hold the lock directory
`/private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock` while
timing (`until mkdir <lock> 2>/dev/null; do sleep 15; done`;
`rmdir` after, also on failure) so that no GPU timing run overlaps
yours; build outside the lock.

## The report

`spinext/reports/flattener-profile.md`, written for the owner, who
reads summaries: the result first (where the time goes, in one
table; the three or four changes worth making, each with measured
speed-up in the scratch copy, whether the output stays
bit-identical, and what it would need: nothing, a design, or a
change to the meaning of R19 or R47, which only the owner can
allow); then method, machine and state (`spinext-timing state`'s
committed items; no process names, D-41), tables, and "Not known".
Every figure marked measured or inferred with its source. Terms
defined at first use. No em-dash in code blocks. Data files small
(TSV, under 200 KB in all).

## Rules

`cargo --offline`; `python3 -I`; `--no-pager --no-ext-diff` on any
`git diff`; do not touch `/Users/josh/fuchsia`, nor read
`spinext/spec-check/`; no downloads; no `sudo`; nothing running
when you reply; `git status --short` at the end shows only the
report and its data directory.

## Reply

At most 300 words: the phase table in brief; the changes worth
making with their measured factors and what each needs; the
threads result; the flattener's share of a full redraw's CPU time;
what could not be measured.
