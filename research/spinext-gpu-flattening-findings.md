# Findings: flattening on the GPU

Status: Findings (2026-12-22)
Charter: [spinext-gpu-flattening.md](spinext-gpu-flattening.md) · Basis:
design/012 topic 2 (B), design/017, design/018, design/019, design/023,
`SPEC.md` R19 and R19b, D-103 · Reading and arithmetic only; nothing was
built or timed.

## Summary

**What it could save on a whole frame.** Only the frames that flatten:
the first frame, and a zoom frame that enters a detail level not held
(a *cold crossing*, once per doubling of the zoom inward and once per
factor of four outward). On Paris at 1280 × 800 the dearer cold
crossing takes 73 ms and the same view with its level held takes 22 ms.
Of the 51 ms between them, flattening is about 20 ms, and passing the
flattened points through the CPU (the upload and its check) about 14 ms
more. If the GPU made the points, that frame could fall to about 39 to
46 ms, and the cheaper crossing from 42 ms to about 23 to 27 ms. It
would still be a long frame. A steady zoom, a rotation, a pan, and a
zoom that returns to a level it left gain nothing: they flatten nothing
today. On Tiger the gain is at most 1 to 2 ms on frames of 3 to 8 ms.

**Whether pixels can stay identical across backends.** Yes, but not
with today's rule. Today's flattening is written in 64-bit floats with
correctly rounded square roots and divisions; Metal's shaders have no
64-bit float, and Vulkan's are optional and rare on phones. The way
that keeps every backend equal is a new flattening rule in whole
numbers, which `cpu`, `simd` and every GPU compute alike. A sketch of
it was checked here by a short program: a curve point moves by at most
3 units of the stored grid (a 2^−29 part of the path's size), and the
segment count needs no float. It is a change to `SPEC.md` (R19b's F2),
it changes the stored points of curves once (line ends stay bit for bit
as they are), and it changes some golden images by a rounding step.
A tolerance gives up the exact check the kernels are tested by; a
shared float rule keeps it only where every driver rounds as its
standard says.

**Probe it now, later or not: later.** Three reasons. (1) The threads
for flattening are being timed now (h3c) and decide how much is left.
(2) On Paris 75% of the stored points are the end points of
commands (lines, or curves flat enough for one segment), so the GPU
must also take over the counting and the bookkeeping per command, not
only the curve arithmetic, for the saving to appear; that is the large form
of the change and touches design/017's sizes, its CPU fallback and its
arena. (3) Even the best case leaves a 40 ms frame, so the hitch of a
crossing is not cured by it. **The smallest step that would say more is
not a GPU probe**: one timing block of a cold crossing whose points are
already staged, which measures the frame GPU flattening could at best
reach. If that frame is less than 15 ms shorter than the threaded one
on Paris, the idea ends there. On a phone the balance is expected to
tilt toward the GPU (a weaker CPU, fewer large cores); that is the case
to come back for.

**What depends on h3c** (section 8): the size of the saving beyond
threads, the stop figure above, and how much frame restructuring a
build would need. The exactness, the dispatch counts, what others do,
and the zero gain on steady frames do not depend on it.

## Conventions

[M] measured, with its committed table · [R] read from a source, named ·
[C] computed here from figures so marked (scripts in the session's
scratch folder, not kept) · [I] inferred, with its basis. Tables are
under `spinext/reports/data/`. **019** is `019-bench`, side B (the tree
after design/019, without lent threads), `bench-second` blocks,
`metal`, back to back, no markers, medians of 16 run medians; some of
its rows carry the tool's verdict `drift` (the Paris `crossing-out`
row at 1280 × 800 among them), so differences of a few ms between rows
are not judged. **PF3** is `spinext/reports/second-loop-profile-2.md`,
a one-run sampling profile whose millisecond rows are shares times a
frame time; design/018 notes that two such estimates were wrong when
measured. SKIA, FLUTTER and VELLO are local checkouts of Skia, of
Flutter (Impeller) and of Vello at `9f56470`. Pairs of figures are
1280 × 800 then 2048 × 2048. Machine: M1 Max.

Terms are design/017's and design/018's (level, stored point, arena,
cold and returning crossing). A *command* is a path command.

## 1. What it could save (question 1)

**Which frames flatten at all** [M, 019 `runs.tsv` items, unless
marked]:

| Frame kind | Paths flattened and uploaded | Note |
|---|---|---|
| zoom, rotate, fractional pan (level held) | 0 of 50,620 | `paths_uploaded` 0 in the timed frames |
| pan by whole pixels | 0 | no raster is made |
| returning crossing | 0 | the kept level (design/018, h1) |
| cold crossing | every path in view: 50,620 (out) or 20,592 (in) on Paris; 182 or 161 on Tiger | |
| first frame | every path in view | the same work as a cold crossing [I] |
| typing, scrolling text | the new paths only | a Line typing step flattens in 61 µs [M, `flattener-profile.md`, R19] |
| clipped fills | by R19 on the CPU (3 on Paris `crossing-out` at 2048 × 2048) | the clipper is CPU work; not this study's |

**The frames, ms** [M, 019]:

| Block | `frame_wall` | `frame_cpu` | cold less returning, wall and CPU |
|---|---|---|---|
| Paris zoom | 25.95, 31.66 | 20.66, 21.29 | |
| Paris `crossing-out` | 73.16, 77.37 | 67.73, 69.12 | 51.0 and 48.9; 47.4 and 49.4 |
| Paris `crossing-back-out` | 22.17, 29.99 | 18.85, 19.76 | |
| Paris `crossing-in` | 41.68, 38.14 | 37.95, 31.27 | 21.9 and 26.6; 14.6 and 20.2 |
| Paris `crossing-back-in` | 19.78, 23.50 | 11.38, 11.08 | |
| Tiger `crossing-in` | 4.03, 7.77 | 1.78, 2.24 | 1.66 and 1.67; 2.47 and 2.08 |
| Tiger `crossing-back-in` | 2.37, 5.30 | 0.11, 0.16 | |
| Tiger `crossing-out` | 2.82, 4.48 | 1.21, 1.51 | 1.27 and 1.10; 1.34 and 1.34 |
| Tiger `crossing-back-out` | 1.55, 3.14 | 0.11, 0.17 | |

- The last column is everything a miss costs [C]. The cold frames are
  bound by the CPU (67.7 of 73.2 ms), so CPU time taken out reaches
  `frame_wall` nearly one for one until about 20 ms of CPU is left,
  where the flush would show again [I, design/019's window].
- **What the miss is made of**, Paris `crossing-out`, 1280 × 800, a
  frame of 68.6 ms of CPU [M shares, I ms, PF3]: `flatten` 20.5;
  `upload_flat` 10.8 (a word vector a path, the copy, the record);
  `validate_flat` 3.2 (the pass h2 left); the layer's inserts 9.7.
- **Per unit** [C]: Paris holds 1,060,964 commands in 50,620 paths [R,
  `vello-scenes.md`] and 1,277,120 stored segments at level 2 [M, 019]:
  1.20 segments a command, 25 a path. 75% of its stored points are
  ends of lines or of curves and 25% are interior points of curves
  [C, from the command counts of section 9]. `flatten` is 16 ns a segment, 19 ns a command, 405 ns a path.
  It already counts, reserves, then writes, in four passes over the
  commands [R, `spinext-core/src/flat.rs` 238-400]. Tiger: 8,180
  commands, 69,751 and 127,930 segments at levels 8 and 32: 8.5 and
  about 16 a command, so curves dominate there.
- **What retained levels already hide**: the whole miss on a returning
  crossing (73.2 to 22.2 ms, 41.7 to 19.8) [M]. **What early starts
  hide**: none of it; they hide GPU raster work under CPU work, which
  is why the cold frames are now CPU-bound [M, `flush-overlap.md`].
- **What threads took** (h3, two lent threads and the render thread)
  [M, `h3-bench`]: Paris `crossing-out` 83.28 to 78.60 and 97.14 to
  91.45 ms; `crossing-in` 54.50 to 52.17 and 56.48 to 54.63;
  `frame_cpu` of the measuring thread −9.5 and −12.0 ms. Tiger: no
  verdict. h3c is the same with a code-generation fault removed.

**Best case for the frame** [I, from the rows above]. GPU flattening
can remove `flatten`, the copy in `upload_flat` and `validate_flat`'s
pass over points: at most 34.5 ms of the dearer Paris crossing. It
adds per-path work on the CPU (a bound, a reservation, a row; of the
order of placing, 2.5 ms for 50,620 fills [M share, PF3]) and keeps the
record a path. So:

| Block, 1280 × 800 | Today | At the very best | Likely | Floor (level held) |
|---|---|---|---|---|
| Paris `crossing-out` | 73.2 | 38.7 | 39 to 46 | 22.2 |
| Paris `crossing-in` | 41.7 | about 23 | 23 to 27 | 19.8 |
| Tiger `crossing-in` | 4.03 | 2.8 | | 2.37 |
| Paris or Tiger zoom, rotate, pan | 26.0; 1.54 | unchanged | | |

- At 2048 × 2048: Paris 77.4 to about 43 to 48 and 38.1 to about 24.
- **The first frame on Paris gains little** [I]: its points are mostly
  line ends, which the CPU must still round to the grid once (R19b F6
  is 64-bit float work), whichever side evaluates curves.
- The GPU's own cost is small [I]: the integer transform kernel takes
  32.5 ps a point [M, `xform-kernel.md`]; at three to six times its
  arithmetic, 1.3 million points cost of the order of 0.2 ms.
- **Flattening every frame with no levels** (design/012's option (B)
  as first stated) is not worth it [I]: the level holds at most 16%
  more segments than the first preparation at the same view (1,277,120
  against 1,096,914, which also drops zero-length segments [M, 019
  zoom blocks]), against a count, a scan and a rewrite of the arena on
  every zoom frame; and rotation would no longer be free.

## 2. Exactness (question 2)

**What R19b's flattening (F2 to F6) needs** [R, `SPEC.md` section 3,
R19, R19b]: binary64 add, subtract, multiply, divide and square root,
each correctly rounded, in the written order, no fused multiply-add;
`ceil`; exact rounding to an integer. Per curve: two or three square
roots for m, one for r = sqrt((m·s)·K), a `ceil`. Per interior point:
one division (t = i / n) and about 20 multiplies and adds. Per stored
point: one subtract, a scaling by 2^−e, a rounding, a clamp.

**What has no exact equal in a shader:**

| Operation | Metal | Vulkan |
|---|---|---|
| binary64 at all | no 64-bit float type in the shading language [from memory of its specification; not re-read here] | `shaderFloat64` is optional; the repo's Vulkan notes do not count it; absent on mobile GPUs as far as known [I] |
| 32-bit add, subtract, multiply | exact only with fast math off, per operation [R, Vulkan findings 5.3: D5, MK3] | correctly rounded, if decorated `NoContraction` [R, same: V3] |
| division, square root | not promised correctly rounded [R, same, "memory"] | looser bounds [R, same] |
| 64-bit integers | yes (`long`, used by `flat_transform` today) | `shaderInt64` in 53% of device entries; required by the Android 17 profile [R, Vulkan findings 3 and 3.1] |
| 32-bit integers, wide product in two words | yes | yes [I, core operations] |

So today's rule cannot run natively on any GPU of interest. It could
be *emulated* bit for bit in integers (a software binary64, as the
crate's software square root [R, `spinext-core/src/float.rs`]): every
golden kept, at about 20 emulated operations a curve point, each tens
of integer operations [I]; not costed further.

**The three ways:**

| | (1) Integers every backend shares | (2) A GPU float rule the CPU copies | (3) A tolerance |
|---|---|---|---|
| The rule | Control points rounded to the path's grid once, on the CPU, by F6 as written; count and curve points in integer arithmetic | 32-bit float adds and multiplies only, contraction off; `cpu` and `simd` do the same in f32 | GPU floats as they come; CPU as today |
| Equal across backends | by arithmetic, as `flat_transform` is today | only if each driver honours the float rules; "matching floats is possible for a kernel of adds and multiplies ... and is not promised beyond that" [R, Vulkan findings 5.3] | no |
| Precision | 3 grid units of 2^−29 of the path's size [C] | 24 bits: about 2^−23 of the size, 64 times coarser; G7's budget then refuses paths over about 2^14 px on screen [C, I] | as (2) |
| Goldens | change once, at curves, by at most a rounding step of a vertex; lines unchanged [I] | change once, more widely | one set per backend, or compared within a tolerance |
| Retained levels | format and placing unchanged; R46 holds | unchanged; R46 holds if drivers conform | the level kept on the GPU differs from the CPU's: `cpu`, `simd` and a reference that replays the levels no longer match `metal` byte for byte (R46, R47 item 1) |
| Counts, sizes | exact and shared | the count must still be integer or CPU-made: a `ceil` of a float that differs by one changes every size | the same |
| A wrong byte on a new driver | a fault with an owner | a fault, if the driver is trusted | not told from rounding [R, Vulkan findings 5.1] |
| Decision needed | amend R19b (F2, G7's constant R) | amend R19b and G7 | a fast variant (D-55) |

**Pick: (1).** (2) is (1) with fewer bits and a dependence on drivers;
(3) removes the oracle (the scaling study filed it under D-55).

**A sketch of (1), checked** [C, a 60-line program, 20,339 points and
20,000 counts]:

- *Once a path, CPU, as today's F3 to F6:* box, origin, exponent; every
  control and end point q = rnd((v − o)·2^−e), clamped. These do not
  depend on the level, so they are made once, not once a level, and
  line ends and curve ends keep today's bits [R, F6: the stored point
  of a `MoveTo`, `LineTo` or curve end is the command's own point].
- *Count*, for a level that is a power of two (the layer uses no other
  [R, design/017 "Levels in the layer"]): U = q0 − 2·q1 + q2 an axis
  (below 2^32), M = ⌈√(U_x² + U_y²)⌉ as an integer (any float square
  root as a first guess, corrected by integer comparisons, so its
  rounding cannot matter), n the least integer with 15·n² ≥ 64·M·2^j,
  j from the level and the exponent. In 20,000 random cases it
  equalled R19's count in real numbers for the rounded control
  points; today's count, from the unrounded ones, can differ by one
  where r is near an integer [I].
- *Points*: T = ⌊i·2^31 / n⌋, then de Casteljau as six rounded
  interpolations an axis, a + ((b − a)·T + 2^30 >> 31), every product below
  2^63. Worst error against the exact point of the rounded control
  points: 2.56 grid units (bound 3: 1.5 from T, 0.5 a level).
- *Budget.* G7's constant R (√2·2^−29) grows about sevenfold. For a
  similarity at G3's range limit the term is 2^−10.2 against the
  budget 2^−8, so no fill the demo places is newly refused; a path
  over about 2^17.7 px of ‖M‖_F·h would be [C].
- *Not shown*: the proof of the distance bound in `SPEC.md`'s terms;
  a level that is not a power of two (wider products, or the CPU).

## 3. Output of unknown length (question 3)

**Conclusion: with an integer count the length is not unknown. The
choice is who counts.** Every form below is a fixed number of
dispatches a flush.

| Form | Dispatches | CPU work a level | Memory | When a bound is passed |
|---|---|---|---|---|
| (a) CPU counts, GPU writes (Rive's split) | 1 | a count and an offset a command: O(commands), 4 bytes a command uploaded | exact | cannot happen |
| (b) GPU counts, scans, writes; the CPU holds a bound a path | 1 + the scan's + 1, about 5 | O(paths): a bound from stored per-path sums | the arena reserved by the bound | a kernel clamp and an error bit, as design/017's chains; cannot happen if the bound is proved |
| (c) No stored output: the transform kernel evaluates curve points each frame | 0 more | counts and offsets a level, as (a) or (b) | the level's arena goes; control points only | cannot happen |
| (d) One dispatch with an atomic counter (VELLO) | 1 | none | a buffer sized by guess or by a bound | lines are dropped and a flag is set; the frame is wrong |
| (e) Fixed subdivision, instanced (SKIA, Rive's draw) | none: nothing is stored | counts, or a maximum | none | curves over the maximum are chopped on the CPU |

- **(a)** is the smallest and exact, but on Paris it leaves a pass over
  1.06 million commands on the CPU at every crossing, against 1.28
  million points today: most of the saving would not appear [I,
  section 1's 19 ns a command over four passes]. It fits curve-heavy
  content (Tiger: 8,180 commands for up to 127,930 points).
- **(b)** is the form that pays on Paris. A bound a path in O(1): lines
  + curves + ⌈√s·Σ√(m·K)⌉, the sum kept from the first flattening
  [C: each curve's count is at most its r plus one]. It can be twice
  the true count where curves are many and short, which would double
  design/017's 3n term and add chains (about 0.3 ms each [M,
  design/017 Summary]); a small table of curve counts by size a path
  tightens it. The exact count is then GPU-written, in a header a path
  that `flat_transform` reads, and the CPU can learn it after the
  frame as the pool learns raster sizes (`learn_complete`).
- **(c)** removes the level's arena and all GPU work at a crossing,
  and pays six interpolations a curve point in the per-frame transform
  dispatch; untimed, and a larger change to a kernel on every frame.
- **(d)** fails two rules: slots follow scheduling, so the arena's
  bytes do not repeat [R, scaling findings section 4]; and R19b places
  segments in stored order with closing segments found by position [R,
  `SPEC.md` "Placing"; design/017 "Layout"]. It needs a bound anyway.
- **(e)** does not apply: Spinext's rasterizer reads stored segments.
  Its power-of-two counts would avoid way (1)'s division at about 1.4
  times the segments of every curve on every frame [C].
- **Wang's formula as a bound in practice**: VELLO's authors size the
  line buffer from it and use 2.76 of 8.35 MB estimated, 10.89 of
  80.69, 36.10 of 103.06 and 60.01 of 177.33 on four scenes [R, HPG
  2024, arXiv 2405.00127v2, table 4]. Their count is an Euler-spiral
  one with strokes; under R19b the count *is* Wang's, so a per-curve
  bound is exact and only (b)'s per-path sum is loose.

## 4. How it meets the rest (question 4)

- **Items a segment** are found by the transform dispatch on the GPU
  already (design/017); nothing changes. **Bounds and tile counts**
  come from per-path figures: n, L_x, L_y (the sums of |Δq|), Q, box.
  Without points on the CPU: n is exact under (a) and a bound under
  (b); L_x and L_y are replaced by the control polygon's sums, which
  are at least the polyline's [I, the usual variation-diminishing
  property; not proved here] plus one grid unit a segment; Q and the
  box come from control points as now. For lines nothing loosens. The
  piece bound's 3n term already dominates (Σ P is 1.9 and 1.5 times
  the pieces on Paris [M, design/017]).
- **What breaks in design/017** [R, its "What lives on the GPU"]: the
  arena is "a buffer the CPU appends to and the GPU only reads", with a
  CPU-side copy used by the over-capacity fallback (`transform_flat`
  on the CPU) and by compaction. With GPU-written points the fallback
  must flatten again on the CPU by the shared rule (one more reason
  for way (1)), compaction becomes a GPU copy or a re-flatten, the
  write joins the timeline (design/014) ahead of the first chain that
  reads it, and `validate_flat`'s guarantees (|q| ≤ Q, ends in order)
  rest on the kernel and its stage tests, as `flat_transform`'s do.
- **Early chains (design/019).** A frame's misses must be known and
  their flatten dispatch committed before its first early flush. h3's
  two loops (misses collected first, on a fresh level) are that
  structure; the dispatch count stays fixed a flush, at most one more
  per early flush (four).
- **The per-tile path (design/023).** Its count stage takes "the
  segments already staged for each new fill" and its record bound is
  design/017's piece bound, "GPU-prepared ones included" [R, section
  3], so it is indifferent. One conflict: pt0d's tighter memory bound
  walks each outline on the CPU [R, `PROGRESS.md` 2026-12-22 17:32];
  it would have to walk control polygons, more loosely.
- **Strokes.** `SPEC.md` has none; benchmark scenes carry them as
  filled outlines [R, `SPEC.md` 706]. Stroke expansion is where VELLO
  and Rive spend their GPU flattening effort; a separate question.
- **Flattening ahead of a crossing** (design/018 (c), not built) is
  what removes the hitch from the crossing frame. With GPU flattening
  it costs O(paths) of CPU a frame ahead; without it, a thread.

## 5. How others do it (question 5)

| | Where curves become lines | Length of the output | Arithmetic | Note |
|---|---|---|---|---|
| Compute Vello | GPU, every frame: a thread a path segment, transform applied there, strokes expanded in the same kernel [R, VELLO `vello_shaders/shader/flatten.wgsl` 328-470, 832-923] | an atomic add on a shared counter for each line; a write past the buffer is skipped [R, same 769-790] | f32; Euler spirals; tolerance 0.25 px (376); n clamped to 100 a piece, which its comment accepts as possibly wrong at huge scales (441-444) | order and bytes not repeatable |
| Vello's sparse strips (`vello_cpu`, `vello_hybrid`) | CPU, SIMD, f32 quads then lines [R, VELLO `sparse_strips/vello_common/src/flatten.rs`, `flatten_simd.rs`] | a `Vec` | tolerance 0.25 | stated aims: GPUs without compute shaders, fewer performance cliffs, less memory [R, VELLO `sparse_strips/README.md` 5-7] |
| Rive | CPU counts by Wang's formula per curve and draw; a GPU pass writes one vertex a texel of a 2048-wide texture [R, `research/rive-renderer.md` 2.2] | exact; a batch over the texture's limit starts a new flush | float | every frame |
| Skia Graphite | Wang's formula in the vertex shader; a fixed instanced strip of at most 32 segments, counts snapped to powers of two; the CPU chops curves that need more, and pre-chops paths with a curve over 1,024 [R, SKIA `src/gpu/tessellate/Tessellation.h` 28-51, `src/sksl/sksl_graphite_vert.sksl` 152-207] | none stored | float; 1/4 px | SKIA also carries Vello's compute steps (`src/gpu/graphite/compute/`) |
| Impeller | CPU: Wang's formula, a count pass (`CountFillStorage`) then writes [R, FLUTTER `impeller/geometry/wangs_formula.cc` 14-44, `impeller/tessellator/path_tessellator.h` 194] | counted first | f32; 1/4 px | no compute flattening found in its renderer by name; a subgroup capability flag remains [R] |

- **Why the newer Vello flattens on the CPU**, as far as its own text
  says [R]: reach (no compute shaders needed), performance cliffs and
  memory. The compute pipeline's fixed 2^21-entry buffers with no rerun
  on overflow [R, scaling findings section 4] are a cliff of that kind
  [I]. Nothing read says GPU flattening was slow.
- **Published** [R, arXiv 2405.00127v2]: one thread a path segment,
  workgroup 256, 32-bit floats throughout, tolerance 0.25 px; a Mali-G78
  flattens and strokes the 13,308-segment `waves` scene in 3.48 ms and
  is said to be an order of magnitude behind desktop GPUs and an M1
  Max. Output memory is not known before the shader runs; the CPU
  estimate that sizes it roughly doubles CPU encoding time (table 3).
- **Nobody found keeps GPU-flattened lines across frames, and nobody
  claims equal bytes between a CPU and a GPU flattener** [I, from the
  rows above and Vulkan findings 5.1]. Spinext would be doing both.
  Spinel flattened on the GPU when it built a raster [R, design/012
  topic 2]; its source was not read, by rule.

## 6. Mobile and Vulkan (question 6)

- **No 64-bit floats** rules out today's rule and leaves ways (1) to
  (3) as on Metal. Way (1) needs 31 × 31-bit products: `shaderInt64`
  where present, two 32-bit words elsewhere [I]; the same split the
  Vulkan findings already require of `flat_transform` (3.1). The
  division for T is of a 51-bit by a 20-bit number: three 32-bit
  divisions without 64-bit integers [I].
- **Subgroups of 16 or 128.** Form (a) uses none; whether the scan
  kernels form (b) would reuse assume a width was not read.
- **A weaker CPU beside the GPU** is the argument *for* GPU flattening
  on a phone [I]: the CPU share of a cold crossing grows, lent threads
  compete for two or three large cores, and the upload is a real copy
  where memory is not shared. No figure exists; the published Mali
  number above is for a different algorithm.
- **Memory**: a control-point arena adds about 8 to 10 MB on Paris
  [I, 1.06 million commands at 8 bytes a point], far from the 128 MiB
  a binding may be limited to [R, Vulkan findings 3.8].
- **Float behaviour of Android drivers was not established** [R,
  Vulkan findings 5.3]: a further reason against (2) and (3).

## 7. Verdict (question 7)

**Later; no GPU probe now.**

1. The prize is confined to cold crossings and first frames, and its
   best case (73 to about 40 ms on Paris) is not a smooth frame.
2. A third of the prize is the flattening the threads are being timed
   on; the rest is point traffic through the CPU, which only form (b)
   removes, with the most change to approved designs (017's sizes,
   fallback, arena and timeline).
3. Exactness is available (way (1)) but is an amendment of R19b and a
   change of goldens: a decision of the owner's and a design doc, not a
   probe.
4. Three probes already run in the same code (per-tile, image item,
   frame slots).

**The smallest probe, when wanted (a ceiling, no kernel, no SPEC
change):** a `bench-second` block per cold crossing kind in which the
level's points are already staged in a second arena and each miss
only records, bounds and reserves. Its `frame_wall` is what GPU
flattening could reach before its own costs. One judged run with the
h3c build beside it.

**Figures that end it:**

- the ceiling frame less than 15 ms below the threaded frame on Paris
  `crossing-out` at 1280 × 800 (about a fifth of the frame): stop;
- or, after a CPU study of way (1) in the manner of pt1: the integer
  rule more than 1.05 times R19b's stored segments on Paris or Tiger,
  or a count of changed goldens the owner will not take.

**What would bring it forward:** a phone on which a cold crossing is
measured; a decision to flatten ahead of crossings (the O(paths) form
makes that cheap); strokes in `SPEC.md`.

**Worth doing regardless, on the CPU, with no rule change** [I]: on
Paris 75% of a new level's stored points equal the old level's (same
box, origin and exponent; only curve interiors move), and 71% of its
paths have no curve at all. Costed in section 9.

## 8. What depends on h3c

| Conclusion | Depends on h3c? |
|---|---|
| Steady frames gain nothing | no |
| Way (1) keeps pixels equal; (2) and (3) do not, or not surely | no |
| Dispatch counts; form (b) for line-heavy scenes | no |
| What others do | no |
| "At the very best" and "likely" frames of section 1 | no: they are against today's frame without threads |
| **The saving beyond threads** | **yes.** If h3c repeats h3 (−4.7 and −5.7 ms on `crossing-out`), about 25 to 30 ms is left for the GPU on that frame. If it nears the ideal for three threads (−13.7 ms of the 20.5), about 15 to 20 ms is left, most of it upload and validation [I] |
| **The stop figure of section 7** | **yes**: it is stated against the threaded frame |
| **"Later" against "not"** | **partly.** If h3c is established faster with no steady frame slower and is merged, the two-loop frame exists and a later probe is smaller. If h3c fails its steady-frame condition again, threads are spent as a route and the ceiling block becomes the next thing to measure for crossings |

## Not known

- Which of Paris's paths are in view B, and the command mix of
  Tiger's scene after its strokes are outlined (section 9).
- How much of `upload_flat`'s 10.8 ms is the copy: q5's direct write
  gained nothing on that row [M, `second-loop-speedups.md`]. The
  ceiling block would tell.
- GPU time of an integer flatten kernel (inferred from the transform
  kernel); form (c)'s cost on a zoom frame.
- Goldens and fixtures changed by way (1), and its proof.
- Metal's and Vulkan's float guarantees: taken from the Vulkan
  findings and from memory, not re-read in the specifications.
- Whether any renderer flattens on the GPU in integers: none found;
  the search was not exhaustive. Spinel's source was not read, by rule.

## 9. A CPU-only alternative: reuse a held level's end points

Added 2026-12-22 at the coordinator's request. No rule changes.
*Corrected the same day (review of design/027): the `crossing-out`
block clears the layer before its frames, so its gain is 11 to 14 ms,
not 26 to 31; the larger figure holds only where the view's paths
were shown before.*

**Conclusion: the form worth weighing is the third: a path with no
curve is flattened once and shared by every level, with no copy. On
Paris 71% of the paths are such. It takes about 11 to 14 ms off each
cold crossing block (73.2 to about 59 to 62 ms; 41.7 to about 25 to
31 ms), and about 24 to 31 ms off a crossing outward to a view shown
before, if shared paths are kept that long. No change to `SPEC.md`,
to any kernel or to any pixel. Copying end points or patching the
arena gain 1 to 2 ms and are not worth their change.**

**Counts** [M here: the Paris scene file's path data, counted by a
script; its total equals the committed 1,060,964 commands]:

| | Paths | Commands | Points at level 2 |
|---|---|---|---|
| No curve | 35,876 (70.9%) | 779,570 (73.5%) | 700,462 (54.8%) |
| With curves | 14,744 | 281,394 | 576,658 [C] |
| All | 50,620 | 1,060,964 | 1,277,120 [M, 019] |

- Commands: 812,159 move and line points, 146,725 cubics, 102,080
  closes, no quadratic, no arc. A curve averages 3.2 segments at level
  2, so interior points are 318,236, 24.9% of the stored points [C].
  (Sections 1 and 7 said 17% to 21% before this count; corrected.)
- Of the 14,744 paths with curves, 14,437 have five or more.
- Tiger's source file has no path without a curve (138 paths, 1,879
  curves in 2,506 commands) [M here]. Its scene has 182 fills, strokes
  outlined by the loader; that mix was not counted.

**Why a path without a curve is the same at every level** [R,
`SPEC.md` R19b]: F2's count and points involve the level only through
a curve's r; F3 to F6 (box, origin, exponent, stored points) do not
involve it; placing uses it only in G2 (‖M‖_F ≤ s). So `flatten(path,
rule, s)` gives the same points for every s, and the prepared fill is
the same wherever G2 passes.

**What such a path costs today at a new level** [R,
`spinext-retain/src/layer.rs` 47-120, 223-232, 428-460;
`spinext-core/src/flat.rs` 238-440]: the layer keys flats by (path,
level's bits) and `request_flat_checked` refuses a witness whose level
is not the frame's, so the path misses: `flatten` (four passes, two
allocations), `validate_flat`, `upload_flat` (a word vector, the copy,
a record), the layer's inserts, and later the release of the old
level's copy. About 0.9 µs a path on average [C: 44.2 ms of PF3's
miss rows over 50,620 paths]; all of it reproduces bytes already held.

**The three forms:**

| Form | Removes, Paris 1280 × 800 `crossing-out` [I] | Touches |
|---|---|---|
| (1) Copy end points from the held level; recompute interiors (all of them: a level change of 2 or 4 changes most counts) | the float rounding of 258,422 end points in curve paths: under 1 to 2 ms (rounding and range check are 4% of `prepare` [M, `flattener-profile.md`]) | `flatten`'s interface (a held `FlatPath` as input); the layer or the renderer must keep the old points for the CPU: design/017 "The API" |
| (2) Patch the old arena range on the GPU; upload only new points | part of `upload_flat`'s copy, at most 75% of 10.2 MB; q5's direct arena write gained nothing on that row [M, `second-loop-speedups.md`], so little | design/017 (the arena is "a buffer the GPU only reads"), design/014's timeline, a new kernel and its tests |
| (3) Share paths without curves across levels, no copy (pick) | their whole miss: `flatten` 11.2 to 15.1 (by points, by commands); `upload_flat` 5.9 to 7.7; `validate_flat` 1.8; inserts 4.7 to 6.9 of 9.7: **23.6 to 31.5 ms of 48.9 for all 35,876; 11 to 14 ms for the 14,752 that view B shows**, which is all either cold block can find held | the layer only: design/017 "Levels in the layer", design/018 section 2 (a) and section 3's witness check |

- **Frames, form (3)** [I, PF3's shares split by the counts above;
  the split of each row between per-path and per-point cost is not
  measured]. The blocks: `crossing-out` is clear, B, then A timed
  [R, `spinext-timing/src/workloads/crossing.rs` 18-26, 55-75], so A
  finds only B's 14,752 curve-free paths (71.7% of B's 20,588 [C,
  `spinext/reports/review-027.md`]): 73.2 to about 59 to 62 ms.
  `crossing-in` (clear, A, B timed) finds the same 14,752: 41.7 to
  about 25 to 31 ms. A crossing outward to a view whose paths were
  shown since the last clear, which no block times: about 42 to 50 ms.
  At 2048 × 2048 about the same milliseconds. Tiger: nothing expected. Steady, returning and
  pan frames: unchanged. The first frame: unchanged.
- **Memory** [C, the review's count]: all of Paris's curve-free paths
  take 5.92 MB of arena; with the bench's two views held, 2.95 MB is
  held once in place of twice.
- **How (3) is done** [I]: the layer flattens a path without a curve at
  one fixed large level (any finite s passes F1, and G2 then never
  refuses), holds it in a map of its own that no level change retires,
  and accepts its witness in any frame. The raster key keeps the
  frame's level, so rasters are as today. `cpu`, `simd` and `metal`
  receive the same `FlatPath` they would have, but for its `level`
  field, which no kernel reads [I; `place` reads it for G2 only, R,
  `flat.rs` 476, 773].
- **Designs and tests.** design/012: nothing (which levels exist is
  the layer's, topic 2). design/015: nothing (flats and levels are its
  non-goals). design/017 and design/018 (both Approved): an
  amendment each, the owner's. Tests that pin today's counts
  (`gpu_crossing_kinds.rs`, and any demo test whose scene has a
  rectangle) change only where sharing is switched on; design/027
  makes it a setting, so the layer's own tests stand.
- **With lent threads (h3c).** They add: threads then flatten the
  14,744 paths with curves where the view was shown before (about
  35,860 on `crossing-out`), still far over h3b's floor of 256. Their
  gain shrinks with the work left, to roughly half of h3's 4.7 ms on
  a view shown before [I]. One conflict: h3b's estimate assumes that on a fresh level
  every requested path misses [R, `spinext/steps/h3b.md`]; with (3)
  the collection must ask the shared map first. If h3c is not merged,
  (3) stands alone and needs no second loop.
- **Against GPU flattening.** On the cold blocks (3) removes 9 to
  12 ms of the 34.5 ms of `flatten`, upload and check, so 23 to 25 ms
  is left for the GPU there; on a view shown before, 10 to 16 ms [C
  from I]; each less what threads take. Section 7's "later" stands,
  for its other reasons.

**The smallest step worth building: form (3) in `spinext-retain`
only**, after a design/018 amendment is approved (D-1).

- *Must pass:* every frame hash and pixel test unchanged, `metal`
  equal to `simd` on the crossing blocks' check frames; on Paris at
  1280 × 800 `paths_uploaded_T` is about 35,860 on `crossing-out` and
  about 5,840 on `crossing-in` [C, the review]; no kernel and no
  `spinext-core` rule edited.
- *Predicted:* Paris `crossing-out` and `crossing-in` established
  faster by 11 to 14 and 11 to 17 ms at 1280 × 800.
- *False if:* either cold block gains under half its low figure; or
  any steady, returning or pan block is established slower; or any
  hash changes. design/027 sets the figures that stand.
