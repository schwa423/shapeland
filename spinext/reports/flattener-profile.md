# Profile of the flattener, `spinext_core::prepare` (step fp1, OQ-31)

Data: `spinext/reports/data/flattener-profile/`. Every figure is marked
**[M]** (measured in this step, with the data file it comes from),
**[M, s4]** (measured earlier, in
[s4-metal-performance.md](s4-metal-performance.md)'s s4f run) or
**[I]** (inferred: arithmetic on measured figures, or read from the code).

Terms. *prepare*: `spinext_core::prepare`, a fill (path, rule, 2×2
transform) to a `PreparedFill` (segments on the 1/32 pixel grid, R20).
*Wang count*: R19's segment count n of a curve, which takes two square
roots for a quadratic and three for a cubic. *Software sqrt*: the crate's
`float::sqrt`, a correctly rounded square root computed with a 128-bit
integer square root (`u128::isqrt`, which divides 128-bit integers in
software). *Hardware sqrt*: the CPU's `fsqrt` instruction (Rust's
`f64::sqrt`), also correctly rounded. *Staged copy*: a copy of prepare cut
into passes over the whole scene, each pass timed alone. *Variant*: a
modified copy of prepare in the scratch program; the crate is unchanged.
*Bit-identical*: every fill's `PreparedFill` equal (same segments, same
order, same rule) to the crate's.

## Result

**Where the time goes** (Line scene, 73,709 output segments; crate prepare
2.38 to 2.48 ms per frame, 32 to 34 ns per segment [M, time-run1,
time-run2-totals]). Three attributions; they agree to within about six
points of the total:

| Part | Staged copy, run 2 [M, time-run2-staged] | Sample of crate prepare, share of the measuring thread [M, sample-by-category] | Subtraction: copy minus variant [M, time-run2-variants] |
|---|---|---|---|
| Square roots of the Wang counts | 1,541 µs, 68% | 62.2% | copy 2,375 − hardware sqrt 848 = 1,527 µs, 64% |
| Grammar check (`validate_path`) | 37 µs, 2% | inlined into prepare's body: together 26.9% (not separable) | |
| Transform and R17 check | 119 µs, 5% | (in the 26.9%) | |
| Curve evaluation (R19 points) | 138 µs, 6% | (in the 26.9%) | |
| Rounding and R20 range check | 100 µs, 4% | (in the 26.9%) | |
| Deduplication and running R21 check | 113 µs, 5% | (in the 26.9%) | |
| Closing and output building | 192 µs, 8% | `Builder::finish` 7.4%, allocator and memmove 3.3% | |
| Total | 2,266 µs (0.95 of the fused copy) | 3,330 samples | |

On Glyph (11,693 segments in 385 fills) the allocator weighs more: 28.1%
of the sampled thread is allocator, memmove and `Vec` growth, 46.8% the
square root [M, sample-by-category]; the subtraction gives the square root
50% (441.6 − 222.2 µs) [M, time-run2-variants] and the staged copy 56%
[M, time-run2-staged]. The staged copy allocates less than the crate
(one buffer per pass), so its 18% for closing and output understates the
allocator against the sample's 28% + 5%: the two disagree here, and the
sample is of the crate's own code.

prepare has no surface input and does no clipping and no sorting; those
phases do not exist [I, code]. Evaluation, which the step guessed might
matter, is 6% [M].

**Changes worth making** (factors are the copy's time over the variant's,
same run, two runs [M, time-run1, time-run2-variants]):

| Change | Glyph | Line | Paragraph | Output | Needs |
|---|---|---|---|---|---|
| 1. Hardware sqrt in place of the software routine | 1.99, 1.99 | 2.74, 2.80 | 2.94, 2.80 | bit-identical on every scene and stress set [M, bit-identity]; identical by IEEE 754, which makes both correctly rounded [I] | nothing from the SPEC; a code change in `spinext-core`, which is `no_std`: `f64::sqrt` is not in `core` (checked: does not compile [M]), `core::arch::aarch64::vsqrt_f64` does [M], with the software routine kept for other targets |
| 2. Then: Wang counts in their own pass, scratch reused across fills and frames, output reserved from the counts, the closing loop without `%` | 2.36, 2.32 over 1 | 1.60, 1.43 over 1 | 1.49, 1.48 over 1 | bit-identical [M] | a design: reuse across calls changes prepare's signature (a preparer holding scratch), shared by every renderer |
| 1 and 2 together | 4.70, 4.62 | 4.39, 4.02 | 4.37, 4.15 | bit-identical [M] | as 1 and 2 |
| 3. Threads: 1 and 2 on 2 or 3 threads (scoped, contiguous ranges of fills) | 0.99, 0.95 | 1.67, 2.16 over 1 and 2 | 1.60, 1.85 | bit-identical [M] | a design (OQ-31 (b): a thread pool provided by the layer above, D-26, D-32) |

With all three, Line's prepare is 271 µs wall on three threads against
2,384 µs for the crate on one (8.8 times) [M, threads-run2-fast-variant,
threads-run2-crate], and 583 µs on one thread (4.1 times).

**Not worth making:** two points at a time in NEON f64 lanes (bit-identical),
forward differencing and `f32` evaluation, each on top of 1 and 2, are 0.5%
faster to 9% slower than 1 and 2 alone [M, time-run1, time-run2-variants]:
after the square root is fixed, evaluation is too small a share to win
anything. Forward differencing gave identical output on every input tried
(5.9 million vertices) but is not R19's arithmetic, so identity is not
guaranteed; `f32` moved vertices by at most 1 subpixel (1 of 76,880 on
Line, 5.2% of 5.3 million on the random large-curve set) with equal segment
counts [M, bit-identity]. Both would need R19 relaxed (OQ-31's proposal),
which only the owner can allow, for no measured gain.

**The flattener's share of a full redraw's CPU time** (`metal`, every path
new, back to back): 52% on Glyph, 72% on Line and Paragraph [M, s4]. With
changes 1 and 2 on one thread it would be about 18%, 38% and 38% [I:
this step's variant times against the s4f run's rest of the CPU].

## Method

- Scratch program (not kept in the repository):
  `/private/tmp/claude-501/s/206079216828/scratchpad/fp1/`, depending on
  `spinext-core`, `spinext-testkit`, `spinext-timing` and `spinext-metal` by
  path at commit `0437796` (prepare unchanged since `078cd25`), the
  workspace's `Cargo.lock`, `--offline`; release (opt-level 3) with debug
  info; rustc 1.100.1.
- Scenes: the multi-app scene at 1280 × 800 at the three granularities,
  built as `spinext-timing`'s stage set builds them (`Config` default:
  three windows, synthetic glyphs, seed 1; `MultiApp::scene()`), every
  fill of `SceneDesc::fills` prepared in fill order. One typing step: one
  character typed into the document window (`Interaction::Type`), the
  fills of the next frame that are new or changed: one fill (1,972
  segments) at Line granularity; none at Glyph granularity, whose glyph
  fills already exist, so the Glyph typing step costs prepare nothing.
- Timing: on a spawned thread set to `QOS_CLASS_USER_INTERACTIVE` (read
  back), inside a user-interactive process activity, as
  `spinext_timing::profile` sets them; 5 warm-up frames, then 41; median,
  minimum and maximum of wall time (`Instant`) and of thread CPU time.
  The core number was read before and after each frame: every timed frame
  started and ended on a P core (41 of 41 in every row). The frame's
  `Vec<PreparedFill>` is dropped outside the timed region.
- Allocations: a counting global allocator, enabled only around one
  frame.
- Staged copy and variants: `copy.rs` in the scratch program is the
  crate's `prepare.rs` and `float.rs` (point evaluation factored into an
  `#[inline(always)]` function); it times within 1% of the crate (Line
  2,375 against 2,390 µs [M, time-run2-variants]). Every variant's and the
  staged copy's output was compared with the crate's on the five scenes,
  on Line and Glyph with their transforms scaled by 4 and 16, and on 200
  fills of 20 random cubics and 20 random quadratics each with control
  points anywhere in ±30,000 px (5.3 million segments) [M, bit-identity].
  For forward differencing and `f32` the comparison is also per vertex
  before deduplication (the Wang counts are the same, so the vertices
  pair up).
- Sampler: `/usr/bin/sample` at 1 ms for 4 s on the scratch program
  running prepare in a bounded loop (Line 3,000 frames, Glyph 15,000),
  self time by symbol ("top of stack"), the idle threads' samples
  removed [M, sample-top-of-stack, sample-by-category]. Inlining puts
  grammar, transform, evaluation, rounding and `Builder::vertex` into one
  symbol, `prepare`; it separates only the square root (`float::sqrt`
  and the compiler's 128-bit division it calls), `Builder::finish`, and
  the allocator.
- Threads: `std::thread::scope` per frame; fills cut into contiguous
  ranges of about equal command count; the calling thread does the first
  range; each worker sets user-interactive QoS; outputs concatenated in
  order, compared with the crate's. CPU time is the sum of each thread's
  CPU during its range only, so thread creation and joining are in the
  wall time but not in the CPU time.
- Lock: every timing and sampling run held `gpu.lock`; no GPU work, no
  Metal device. `spinext-metal` is used only for
  `Hooks::time_queue_parts`, CPU work that creates no device.
- Machine and state (`spinext-timing state`, built in the scratch target
  [M, machine-state.txt]): MacBookPro18,2, Apple M1 Max, 8 P and 2 E cores,
  64 GiB, macOS 26.6.2; AC power, power mode high, low-power mode off,
  thermal state nominal, no thermal warnings; load average 2.47 1.98 1.81;
  display 120 Hz; game mode off; harness not frontmost; commit `0437796`,
  tree clean. Runs at 19:31 and 19:32 local time, 2026-12-17.

## Tables

### Totals per scene [M, scenes-and-allocations, time-run1, time-run2-totals]

| Scene | Fills | Commands (move, line, quad, cubic, close) | Points evaluated | Output segments | prepare, run 1 / run 2, µs | ns per segment | Allocations, reallocations per frame | Bytes requested (output) |
|---|---|---|---|---|---|---|---|---|
| Glyph | 385 | 5,406 (864, 1,491, 439, 1,748, 864) | 7,593 | 11,693 | 450 / 493 (again: 448, 447) | 38.5 / 42.2 | 1,156, 1,698 | 645,008 (187,088) |
| Line | 122 | 34,831 (5,578, 8,488, 2,523, 12,664, 5,578) | 47,627 | 73,709 | 2,475 / 2,381 (again: 2,388, 2,390) | 33.6 / 32.3 | 367, 1,057 | 3,687,816 (1,179,344) |
| Paragraph | 107 | 36,976 (5,927, 8,995, 2,655, 13,472, 5,927) | 50,489 | 78,165 | 2,616 / 2,524 (again: 2,513, 2,522) | 33.5 / 32.3 | 322, 883 | 3,983,840 (1,250,640) |
| Typing step, Line | 1 | 894 | 1,306 | 1,972 | 61.0 | 30.9 | 4, 12 | 83,120 (31,552) |

"Points evaluated" is the sum of n − 1 over curves. Earlier runs had
prepare at 447 µs, 2.36 ms and 2.50 ms (S3) and 0.46, 2.39 and 2.52 ms
(s4f) [M, s3-timing.md, s4]. The first run-2 Glyph row (493 µs) is the
first timing of its process; the later rows of the same process are 447
µs. Requested bytes are about three times the output: every `Vec` (the
command list, the subpath's vertices, the segments) grows by doubling.
With variant 2 a frame makes one allocation per fill plus the list, no
reallocation, and requests 1.23 MB on Line [M, scenes-and-allocations].

### Phases, staged copy, µs (run 1 / run 2) [M, time-run1, time-run2-staged]

| Phase | Glyph | Line | Paragraph |
|---|---|---|---|
| grammar | 6.3 / 6.4 | 37.7 / 36.9 | 37.1 / 37.3 |
| transform + R17 | 32.2 / 32.3 | 120.1 / 119.2 | 123.7 / 124.3 |
| Wang counts (sqrt) | 215.0 / 215.7 | 1,537.1 / 1,541.2 | 1,637.8 / 1,635.9 |
| evaluation | 22.8 / 22.9 | 137.8 / 137.8 | 145.8 / 146.0 |
| rounding + R20 | 16.4 / 15.7 | 142.9 / 100.4 | 110.2 / 151.6 |
| dedupe + R21 | 18.3 / 18.7 | 110.8 / 112.7 | 118.3 / 119.4 |
| closing + output | 72.2 / 71.1 | 195.2 / 192.3 | 185.4 / 186.2 |
| total | 388.3 / 387.0 | 2,268.0 / 2,265.9 | 2,387.2 / 2,400.0 |

The Wang counts take about 36 ns per software square root on Line
(1,541 µs over 12,664 × 3 + 2,523 × 2 = 43,038 roots, counts' other
arithmetic included) [I].

### By input kind, ns per vertex produced [M, time-run1]

Each kind's commands from the scene, already transformed, run through
count, evaluation, rounding and `Builder::vertex` (lines: rounding and
`vertex` only); no transform, no closing.

| Kind | Glyph | Line | Paragraph |
|---|---|---|---|
| line | 2.5 | 3.3 | 3.4 |
| quadratic | 17.0 | 21.1 | 20.8 |
| cubic | 31.1 | 32.8 | 32.1 |

Curves cost per vertex what their square roots cost: a cubic has three
roots for about 4.0 vertices, a quadratic two for about 4.7 [I, from the
kind counts]. **Fills mostly clipped away:** none in these scenes; no
fill's best instance shows less than a quarter of its bounds (3 or 4 per
scene show less than half) [M, scratch program's classification]. prepare
cannot know: it has no translation and no surface, so a fill mostly
outside costs per segment what any fill costs [I, code]. Skipping fills
whose every instance is outside the surface is a caller's choice and was
not tried.

### Experiments, µs (run 1 / run 2) [M, time-run1, time-run2-variants, bit-identity]

| Variant | Glyph | Line | Paragraph | Typing (run 1) | Bit-identical |
|---|---|---|---|---|---|
| copy of the crate | 441.5 / 441.6 | 2,466.3 / 2,374.8 | 2,607.5 / 2,486.3 | 62.4 | yes |
| hardware sqrt | 222.2 / 222.2 | 899.2 / 848.1 | 887.4 / 888.7 | 20.6 | yes |
| restructured (counts pass) | 408.2 / 406.1 | 2,264.6 / 2,162.3 | 2,281.5 / 2,292.0 | 57.0 | yes |
| buffers (restructured, scratch reused, output reserved, no `%`) | 308.7 / 303.9 | 2,094.9 / 2,044.2 | 2,183.6 / 2,177.0 | 53.9 | yes |
| hardware sqrt + restructured | - / 196.6 | - / 689.8 | - / 710.0 | - | yes |
| hardware sqrt + buffers | 94.0 / 95.6 | 561.5 / 591.1 | 596.2 / 598.9 | 14.1 | yes |
| + NEON, two points per step | 101.3 / 104.3 | 592.6 / 628.7 | 630.8 / 631.8 | 14.5 | yes |
| + forward differencing | 97.9 / 100.7 | 582.0 / 596.8 | 618.7 / 634.9 | 14.2 | yes on every input tried; not guaranteed |
| + `f32` evaluation | 97.5 / 98.3 | 583.0 / 588.0 | 623.2 / 624.1 | 14.3 | no: at most 1 subpixel |

The fast variant sampled (Line): 83.5% in prepare's inlined body, 15.9%
in the closing loop, 0.3% allocator [M, sample-by-category]; its
`validate_path` alone is 5.7% (192 of 3,348 samples) [M,
sample-top-of-stack].

### Threads, µs [M, threads-run1-crate, threads-run2-crate, threads-run2-fast-variant]

| Scene | Threads | Crate wall (run 1 / run 2) | Speed-up | CPU, sum of threads | Fast variant wall | Speed-up | CPU |
|---|---|---|---|---|---|---|---|
| Glyph | 1 | 445.5 / 446.4 | 1 | 445 | 94.7 | 1 | 94.5 |
| Glyph | 2 | 331.0 / 329.7 | 1.35 | 1.19 to 1.20 × | 95.6 | 0.99 | 1.17 × |
| Glyph | 3 | 270.1 / 280.8 | 1.59 to 1.65 | 1.37 to 1.38 × | 100.0 | 0.95 | 1.23 × |
| Line | 1 | 2,405.3 / 2,384.4 | 1 | 2,401 | 583.2 | 1 | 582.9 |
| Line | 2 | 1,273.5 / 1,278.5 | 1.86 to 1.89 | 1.03 to 1.04 × | 348.8 | 1.67 | 1.02 × |
| Line | 3 | 941.7 / 941.5 | 2.53 to 2.55 | 1.07 × | 270.6 | 2.16 | 1.05 × |
| Paragraph | 1 | 2,525.4 / 2,522.8 | 1 | 2,524 | 610.6 | 1 | 610.2 |
| Paragraph | 2 | 1,515.3 / 1,514.7 | 1.67 | 1.03 × | 381.7 | 1.60 | 1.04 × |
| Paragraph | 3 | 1,274.4 / 1,273.2 | 1.98 | 1.05 × | 330.4 | 1.85 | 1.05 × |

All outputs bit-identical. Paragraph's ranges are uneven (commands 21,474
and 15,502 on two threads; 17,574, 7,960 and 11,442 on three): its 107
fills are coarse and the command count is a poor weight [M]. On Glyph,
creating threads each frame costs about what the work saves once the
work is under 0.1 ms [I].

### What `metal` does on the CPU after prepare, full redraw [M, time-run1; M, s4]

| Step | Glyph | Line | Paragraph | Source |
|---|---|---|---|---|
| prepare (crate, one thread), ms | 0.45 | 2.38 to 2.48 | 2.52 to 2.62 | [M] |
| `queue_fill`: segments converted and copied, µs | 18.1 | 52.3 | 56.2 | [M] `Hooks::time_queue_parts` |
| `queue_fill`: bounds (`walk_box`), µs | 22.7 | 141.6 | 150.5 | [M] same |
| `queue_fill`: items (`walk_open_and_items`), µs | 78.6 | 412.0 | 435.2 | [M] same |
| `to_frame` (harness), µs | 68.5 | 2.7 | 2.5 | [M] |
| rest of the frame's CPU after prepare (`rasterize_all`, `to_frame`, `render()`), ms | 0.42 | 0.93 | 0.98 | [M, s4] |
| remainder: validation in `rasterize_all`, `render()`'s own CPU (place items from bounds, encoding, flush, wait), ms | about 0.23 | about 0.32 | about 0.34 | [I] difference of the two rows above, different runs |
| prepare's share of the full-new frame's CPU | 52% | 72% | 72% | [M, s4] |
| same with changes 1 and 2, one thread | about 18% | about 38% | about 38% | [I] |

`render()`'s CPU parts were not timed in this step (they need the
renderer on the GPU).

## Not known

- Which part of variant 2 gives its gain: scratch reuse, the reserved
  output, the closing loop without `%`, or the separate counts pass; they
  were measured together, apart from the counts pass with hardware sqrt
  (1.13 to 1.25 times) [M]. Why a separate counts pass is faster was not
  analysed.
- How the crate's fused loop divides among transform, evaluation,
  rounding and deduplication: the sampler cannot see inside the inlined
  body, and the staged copy's passes have different memory traffic (its
  total is 0.95 of the fused copy's).
- Hardware sqrt on targets other than aarch64 (x86_64 SSE2 has a
  correctly rounded `sqrtsd`); not built or measured here.
- Forward differencing's identity in general: none of 5.9 million vertices
  differed, but a point within about 10⁻⁷ subpixel of a rounding boundary
  can round the other way [I].
- Threads: a persistent pool's cost against scoped threads made per frame;
  the workers' core types (only the calling thread's was read; all P);
  balance by a better weight than command count.
- Glyph outlines from a real font (Noto Sans, mostly quadratics) instead
  of the synthetic glyphs the timing programs use: not measured; with two
  roots per curve instead of three, the square root's share would be
  lower [I].
- Rive's and mindbrix's Rasterizer's flatteners: not measured (outside
  projects). The research doc says Rasterizer flattens on every core each
  frame, turns cubics into quadratics and keeps large curvature as
  quadratics for the GPU ([research/mindbrix-rasterizer.md](../../research/mindbrix-rasterizer.md));
  none of that was compared.
