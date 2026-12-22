# Review of design/020 (application-shaped measurements)

Reviewed: `design/020-spinext-application-blocks.md` at `1d2fd84` (Status: Draft), against
the three studies, the GPU scaling follow-up, design/019, `spinext/reports/test-cycle.md`,
`spinext/scripts/check.sh` and the code it builds on. Read only: no cargo, no test, no GPU.
Marks: [R] read at the place cited, [I] inferred here, arithmetic given.

## Verdict

**Ready after must-fix items.** The structure holds: one count command and five opt-in
groups in `spinext-timing`, a text page in the testkit, no renderer crate touched, nothing
in a default set, in `check.sh` or in the corpus. The code it names exists and does what
the design says, with four small exceptions (S8). The nine must-fix items are in what the
rows are read against: two predictions are contradicted by data already committed (M1, M2),
one by another prediction of the same table (M6); one row loses its meaning when design/019
lands (M3); the Vello rows have no stated pairing (M4); and three of the owner's five ideas
are tested by a rule that cannot fail, on a sample too small, or on one side only (M5, M7,
M8). None changes the steps' shape; M8 adds one frame kind, M2 swaps one unit.

## Must fix

### M1. Damage: the prediction is refuted by the committed table, and the rule reads neither measured cost

Evidence.
- Prediction (line 359): "median `left2` and `left3` are 0 on every recording". The
  `highlight` recording moves a row's background each step
  (`spinext-testkit/src/multiapp.rs:1572-1583`, a `solid_rect(win.w, ROW_H)`; `ROW_H` 56
  at :268), so step f damages rows r(f-1) and r(f), and the image one frame behind still
  lacks row r(f-2). `spinext/reports/s2-data/frames.tsv` (highlight, glyph, tile 16) has
  `d_tiles` 296 on every step from 2: two rows of 37 × 4 tiles. The leftover is one row
  less the tile row it shares with its neighbour: about 110 to 150 tiles in every step
  [I], about twice that for three images. Its median is far over 7 and it is over 50 in
  every step, so both refuting conditions are met before anything is built.
- `drag` (3 and 2 px a step; `d_tiles` 1,369 = 37 × 37 every step): the strip the window
  left reaches a new tile column in 3 of 16 steps and a new tile row in 2 of 16, so about
  29% of steps leave 37 tiles or more [I]. The median is 0, yet the rule's "at most 7
  tiles in 90% of steps" (line 387) fails.
- The rule is stated in tiles against study A's break-even of 7 to 50, which is a GPU
  copy's (2.7 to 9 ns a tile and a pass of 4.9 µs, study A section 2). The design
  measures a CPU copy with no pass, so that break-even does not apply to it, and
  `copy_wall` enters no rule. `keys_left2_skip` and `keys_left3_skip` are defined (line
  110) and read by nothing.
- What the row costs: 110 to 150 tiles at 0.26 to 0.28 µs a healed tile (study A section
  1) is 30 to 40 µs on a frame whose floor is 450 µs. That is the result the count should
  be able to state, and the tile rule hides it.

Correction. (1) Predict per recording: median 0 on idle, scroll, scroll_eased and fade;
under 7 on typing, mixed and scroll_fractional; one list row (110 to 150 tiles) on
highlight; median 0 with a column or row of about 37 tiles in about 30% of steps on drag.
(2) State the rule in time: heal = `keys_left{K}_skip` × the ns a key of the `typing`
blocks' rows; copy = leftover tiles × `copy_wall` a tile (plus a pass where the copy is a
GPU one); "a copy is worth a design only where the median step's heal is over X% of that
step's `frame_wall`" (X the owner's; 10% is defensible). Both measured columns are then
used. (3) Say in the Summary that `tile-copy` is a CPU copy and that study A's missing
figure, a GPU copy a tile, stays missing.

### M2. `first-heavy`: the Paris unit's back-to-back row is already slow, and the frame OQ-45 names is not measured

Evidence.
- Prediction (line 370): paced over b2b, "`heavy_gpu` 1.4 to 2.8 on Tiger and Paris [I,
  FS4]", false "under 1.2: no slow start reaches a frame". FS4 itself has the b2b Paris
  frame slow: `research/spinext-gpu-scaling-followup.md` section 1, "Real flush in a
  frame" 13.6 / 13.6 ms against "Staged, back to back" 7.3
  (`research/spinext-gpu-scaling-probe/data/flush-scenes-4/a/summary.tsv`:
  `paris-1280x800/zoom; the real flush in its own command buffer`, `flush_gpu` 13,567;
  `...; warm 8 ms`, 7,543). The frame's own CPU work idles the GPU before its flush. The
  same table's sleep rows are 14.4 to 19.7 ms, so paced over b2b on Paris is 1.06 to 1.45
  for the flush [I] and less for the frame: the prediction is contradicted by its cited
  source, and "under 1.2" would be read as "no slow start" on the scene where the slow
  start is in both rows. Tiger at 2048 × 2048 is sound: its b2b real flush is 1,597 µs
  against 1,591 staged.
- "`warm` within 1.1 times b2b [M, FS4: 7.5 against 7.3 ms]" (line 371) sets a warmed
  real flush against the staged b2b row. Against the block's own b2b row (13.6) warm is
  about 0.55.
- The rule (line 393) asks for "`heavy_wall` 1.3 times b2b or more". On Paris that fails
  although FS4 shows a load saving about 6 ms of the frame: a false "not worth a design"
  for the case the follow-up calls a candidate.
- OQ-45 (`plan/open-questions.md` 792-801) is about "frames with no chain ahead of their
  passes (move frames at a paced cadence, any frame after a pause)", and study A's test
  names "one whole-surface move or retained frame". Tiger's and Paris's zoom frames are
  frames with chains, which design/019 changes. A Paris move frame is study A's own
  example (2.9 ms of GPU, "about 9.5 ms, past a 120 Hz period" at the low clock): the one
  frame that fits at one clock and misses at the other. No unit draws it.
- design/019's `bench-paced:paris-1280x800` already reports a Paris zoom frame from an
  idle GPU (period 100 ms), so the Paris zoom unit mostly repeats it.
- The Summary's figure ("GPU time 2 to 2.8 times the back-to-back value", line 26)
  matches neither prediction row (1.4 to 2.8; `heavy_wall` 2.5 to 3.5 on `glyph`).

Correction. Replace `first-heavy:paris-1280x800` (zoom) by `first-heavy:paris-move-1280x800`:
`bench`'s move frame (rasters kept, whole-pixel offsets, the whole surface), light frame
the same `Frame` over 64 × 64 px. Keep `tiger-2048x2048`; say that the Paris zoom's paced
figure is design/019's `bench-paced` row. Predict per unit. State the rule on the warmed
row: "worth a design if `warm` is under 0.8 of the same unit's paced `heavy_wall`, on a
unit whose paced frame misses a period its b2b frame meets", so that a b2b row that is
itself slow cannot hide it. Make the Summary's figure the predictions'.

### M3. The GPU row is not the frame's GPU time once design/019 is in, and "where design/019's rows exist" leaves what is built undefined

Evidence. design/019 section 8 (lines 344-347): after its early flushes "`gpu_cb_plain`
loses the early chains"; `gpu_frame` = `gpu_cb_plain` + `gpu_flush` is the row that stays
comparable. T2 flushes early at the end of `rasterize_all`, `rasterize_placed_all` or
`rasterize_checked_all` over 2^19 pieces of bound (lines 45-47). That covers 020's own
frames: `first-heavy:tiger-2048x2048` is `bench-second`'s zoom frame, for which 019
predicts one T2 flush of the whole frame (lines 432-435); `game`'s `remade` (about 1.15 M
pieces, line 305) is over the floor and `whole` (164 k to 180 k) is not, so `gpu_cb_plain`
would hold the flush for one policy and not the other; `text`'s Line `full` at 32k is
likely over it too [I]. 020 gives `gpu_cb_plain` as the GPU row of `text` and `game`
(lines 202, 299) and "`gpu_frame` where design/019's rows exist, else `gpu_cb_plain`" for
`heavy_gpu` (line 261). On `spinext` today none of 019 exists (`BenchPaced`,
`take_flush_times` are only on `spinext-019`, which holds f0's test step).

Correction. Say that a3, a5 and a6 are built on a `spinext` that holds 019's f0, and that
every metal block of this design reports `gpu_frame` (and `gpu_flush`), not
`gpu_cb_plain`. Say whether the units run with early flushes on (the frames an
application would get) and that the judged runs are made after 019's f3 is merged or
dropped, so that one build's rows are compared throughout.

### M4. The Vello rows: which row stands beside which, what is inside the timed span, and a check that passes a wrong page

Evidence.
- Rule (line 390): "an atlas renderer draws `full` or `scroll` at least 1.25 times faster
  than Spinext's Glyph rows there". Spinext's `full` releases every raster after the
  frame (line 193); an atlas renderer's `full` keeps its atlas between frames (entries
  age out after 64 unused frames, `glifo/src/atlas/cache.rs:64-69` at 9f56470). Read
  against Glyph `full` the atlas wins by construction; its like is Glyph `retained`. The
  rule names neither the kind nor the renderer (`metal` or `simd`, and `simd` has no
  `full`).
- The timed span is not stated for either side. `baselines`' `full` holds the scene's
  building and the render (`workloads/baselines.rs:73-77`). Whether `TextPage::runs` and
  `TextPage::scene` (layout) and Spinext's instance list are inside is not said, and the
  per-glyph comparison is that term.
- `vello`'s `scroll` "appends the encoded page under a translation" (line 217). If the
  page is the L + 64 lines, Vello draws up to (L + 64) / L times the glyphs Spinext
  places: about 5 times at 2k, where L is about 15 lines [I].
- The check (lines 238-241) compares with `cpu`'s `Line` frame, whose pens are rounded
  to 1/4 px, while Vello is given `runs`' exact pens; the frame with those pens is
  `Exact`. And `DIFF_BOUND` is 5% of all pixels with a channel over 32 apart
  (`baselines.rs:98-102`, 944): on a text page the ink is of that order (the 2k page
  fills about 40% of its surface), so a blank frame, or a page one line off, can pass
  [I]. a4's Must pass then does not test that Vello drew the page.

Correction. A pairing table in section 4: Vello and `vello_hybrid` `full` (nothing kept)
beside Glyph and Line `full` on `metal`; `*-atlas` `full` beside Glyph `retained`;
`*-atlas` and `vello_hybrid` `scroll` beside Glyph `scroll`; `vello_cpu-t8*` beside
`simd` (add `simd` `full`, or say that row has no pair). One sentence on the span:
layout outside on both sides; inside, Vello's scene building and render, and Spinext's
instance list and render, the list in a row of its own (`build_wall`) so both readings
exist. Define `vello`'s `scroll` (and keep it out of the rule) or drop it. Check against
`Exact`, with a bound on the ink: `sum_abs` over the exact frame's ink (section 2's
`rel`) at most twice Glyph { 4 }'s.

### M5. Phases per size: the reading rule cannot fail, leaves out the error the idea is about, and counts no gain

Evidence. The rule (lines 136-137): P phases suffice from the em where `rel` is at or
under P = 4's at 14 px. A pen error of at most 1/(2P) px moves edges whose length grows
with the em over ink that grows with its square, so `rel` falls as 1/(P · em): the
design's own prediction (line 362). The rule therefore returns P · em = 56 by geometry
(2 phases from 28 px, 1 from 56 px), and the refuting condition (1.5 times) can be met
only by second-order effects. The owner's note is that the error is 1/(2P) px whatever
the size: with P = 1 a stem's edge pixel moves by up to half a pixel of coverage (about
128 levels) at 56 px as at 14 px. `max_diff` and `over_32` hold exactly that and the rule
ignores them. No column says what fewer phases save: rasters and bytes held per phase
count and size. The same gap leaves idea (c) without its size range: timing is at 14 and
28 px only, and "an atlas cell's 0.15 KB" (line 369) is inferred, measured by no row.

Correction. Add to `quality.tsv`, per em and variant: `rasters`, `raster_bytes` (Σ
`RasterBytes::size`) and `cell_bytes` (Σ width × height of each glyph raster's pixel box,
what an 8-bit atlas would hold). Report two criteria side by side: relative (`rel`,
today's rule) and absolute (`over_32` per glyph instance, `max_diff`), with the bytes each
phase count saves. Make the choice between them a question for the owner (below); OQ-47
then covers only what neither can say. The bitmap prediction's refuting figure reads
`cell_bytes`, and the crossing size (study B: about 80 px) is read from the 16 rows.

### M6. The `typing` prediction contradicts the `retained` one

Evidence. Line 364: Glyph `retained` `frame_cpu` rises 20 to 35 ns a glyph. Line 366:
`typing` "within 10% between Glyph and Line, flat in density", false if "either doubles
from 2k to 32k". The CPU's frame tables follow instances and are not cut by damage (study
A section 1: "CPU frame tables | instances | no", 25 ns an instance). 30,000 more
instances at 20 to 35 ns add 0.6 to 1.05 ms to a typing step of about 0.5 ms: Glyph more
than doubles and leaves Line, whose instances are lines, by a factor of 2 to 3 [I]. Both
rows cannot hold.

Correction. Predict `typing` on Glyph as its 2k value plus the `retained` slope times the
added instances, and Line flat. The finding it then tests is study A's: the per-instance
term is what damage does not cut.

### M7. Concatenation: about 15 lines cannot show a rare inequality, and "exact" has no definition

Evidence. `concat.tsv` is counted on "the page of `text:2k-1280x800`" (line 138): the
fewest lines holding 2,000 glyphs at 14 px on 1,240 px, about 15 [I]. Study B section 4
expects inequality to be "rare, uncounted" (an f64 rounding across an R20 tie), and its
proposal 4 asks for the count over many lines. With 15 lines one unequal line is 93%,
already under the refuting 95% (line 363), and none found says little. The rule (line
391) needs "the sum exact"; the prediction says "every line" and is refuted only under
95%, so 96% to 99% is neither.

Correction. Count on every page of the `quality` run (16 sizes at 4096 × 2048, hundreds
of lines and tens of thousands of instances), a row an em: `lines`, `lines_equal`,
`instances`, `instances_differing`, `entries_differing`. Exact means `lines_equal` =
`lines` at every em; anything else is reported as a rate with the first differing glyph,
size and phase, and the design question becomes whether a composite fill is defined by
the sum. Add `instance_entries` (Σ over placed instances) so that the entries a
concatenation must merge, against those it copies, are known: the cost side of "would it
pay".

### M8. Idea (d): only the retained side of "retained rasters against cached images" is measured, and the design does not say so

Evidence. `scroll`, `scroll-kept` and `full` (lines 191-200) are three policies over
rasters. No row moves cached pixels, the rule for the hybrid (line 394) is decided by
whether rasters miss a budget, and the header claims "the measuring half" of study B's
proposal 3, whose second sentence is the layer question.

Correction. One more kind, on existing API and no renderer change: `scroll-blit`, on
`simd` and on `metal` through `render()` into the block's own `Target`. Each frame moves
the page's rows in the target by the line height (`Target::as_bytes_mut`, as
`workloads/stages.rs:706`), then renders with damage the entering line's strip and the
strip the leaving line vacated. R44 leaves every other pixel (`spinext-core/src/renderer.rs`
72-74), a whole-pixel move is exact (P2) and the page is one opaque layer, so the frame
must equal `scroll`'s byte for byte: a test. Rows `blit_wall` and `frame_wall`; items the
image's bytes beside `raster_bytes`. It prices a renderer-side pixel cache; a compositor
that moves a layer without copying stays unmeasured, and the design should say that in
one line. If the owner prefers not to add the kind, the Summary must say that the
cached-image side rests on arithmetic.

### M9. `game`: the Summary claims a verdict the scene cannot give

Evidence. The scene is built to study C's assumed counts (line 305: 910 fills, 0.98 M
pieces, 150 k candidates against the study's 600, 0.84 M, 168 k), and "Not known" (line
476) says its real counts are not known. The block therefore tests study C's cost model
at about those counts. The Summary (line 27) says it decides "whether Spinext alone
carries a side scroller". Study C's own largest uncertainties, a real backdrop's
candidates a tile and what the opaque skip saves on large opaque shapes, are not moved
by it: a Tiger's fills are small, and with a pitch of ⌊2.25 H⌋ (2,430 px at 1080p, over
the view's 1,920) a layer shows one Tiger at most half the view wide, parts of two at
times, so "one raster set a layer, shared by its copies" is never exercised and most of
the surface holds sky and playfield only [I].

Correction. Summary and rule: "whether study C's model holds on a frame of its assumed
counts; the counts of a real game stay open". Give layers a pitch of one Tiger width so
that each spans the view and its copies share rasters. Offer in Q4 a third option that
needs no asset: a second unit whose layers are a few wide opaque polygons generated in
code (hills), which is what tests the opaque skip and full-width candidates; Paris bands
(the present (b)) test depth, not opacity.

## Should fix

- **S1. Ratios between two blocks (section 7).** An A/A interval is one row against
  itself across alternated runs; a bias that is the same in every run is in neither side.
  Blocks of a unit run in a fixed order (only units rotate, `run.rs:747`), so Glyph
  against Line, or `phase` against `whole`, carries such a bias, and the thresholds are 5%
  and 10%. Compute each ratio per run from the two blocks' run medians (same run, same
  machine state; both sides are one binary, so 16 runs) and give the median and range of
  those ratios. Alternate the order of the paired blocks by run number if a 5% threshold
  is to be read.
- **S2. Slopes a glyph.** The three counts sit on three surfaces (4,000, 8,160 and 32,400
  tiles), and the 2k page has half the others' density. A slope read across units mixes
  glyphs with tiles. Either put 2k, 8k and 32k on one surface, or state slopes only for
  Glyph less Line (the surface cancels) and for `frame_cpu`.
- **S3. Scroll policy rule (line 392).** "Kept y phases if within 10% of `scroll`" turns
  both studies' default round (snap unless judder shows) and leaves out the cost it
  measures: up to four times the rasters (`raster_bytes`). State it as: snap is the
  default; kept phases are affordable where time is within 10% and bytes within a stated
  factor; whether they are wanted is OQ-47's.
- **S4. Thresholds and their sources.** Q5 lists four (1.25, 1.3, 10%, 90%). The design's
  own also include 60 ns (twice), 1.5 times, 95%, 1.2, 1.1, "half", 3 and 1.5 (Line over
  Glyph), 5% (`phase`) and 0.75 to 1.33 for the model. One table: threshold, source
  (study and section, or this design). `phase` "within 5% of `whole`" has no refuting
  figure, and the two run different camera steps (2.5 and 10 px), so different fills are
  in view.
- **S5. Steps.** (a) Run a4's `cargo build --offline --locked --features baselines`
  first of all, before a1: it is one command, and its failure is the only thing that
  sends Q1 back to the owner; `--locked` makes a changed lock an error where the design
  only says "stops". (b) a3 (five kinds, two granularities, two renderers, two raster
  lifetimes) and a6 (scene, four policies, three paces) are each two steps' work: split
  a3 into full, retained, typing and then the scroll kinds; a6 into `whole` and `remade`
  with their equalities and then `snap`, `phase` and the paced blocks. (c) Say which
  Must pass items are one-off runs and which are tests: the `--s2` check over 27
  recordings and the offline build cannot be inside a 1 s and a 0 s allotment.
- **S6. Must pass that does not test what is built.** a3: pixels equal `cpu`'s even if
  every kind rasterized everything each frame; assert `rasters_made` (0 for `retained`;
  0 for Glyph `typing` after the first use of a glyph and phase; 1 for Line `typing` and
  `scroll`). a5: assert the heavy slot's damage is the surface and its light slots' is
  the small one, `warm_wall` of at least 10 ms, and that Tiger's heavy frame made every
  raster. a4: see M4.
- **S7. `first-heavy` details.** A warm-up of N + 1 frames is two frames at N = 1; the
  GPU needs about ten frames at a cadence to settle (study A section 5), so warm up the
  smallest multiple of N + 1 at or over 30. The 10 ms of load also keeps the measuring
  thread awake: add a control that spins 10 ms with no GPU work, as FS4's spin rows, or
  `heavy_cpu` cannot be told from the load. `warm` exists only at N = 30 and 8.33 ms;
  the rule reads it for every unit, so say that this row stands for the unit. Q2's "8 s a
  run" is 8 s a unit.
- **S8. Code named loosely or wrongly.**
  - `RasterValue::add` adds one contribution (`spinext-core/src/raster.rs:34`); the sum
    of two values is `+=` (P4, same file).
  - "`glifo` ... and its dependencies are in the local registry" (line 230): `glifo`
    itself is a git package, in the cargo checkout of Vello at 9f56470; its dependencies
    are in the registry.
  - `GlyphSet` holds no font glyph id: `from_font` uses and drops it
    (`spinext-testkit/src/multiapp/text.rs:109-129`), and glyph indices are positions in
    `CHARSET`. `RunGlyph.id` needs a stated source (an id table in `GlyphSet`, or
    `textpage` reading the face itself), and `multiapp/text.rs` then changes too.
  - `frame_cpu` of the baselines is the measuring thread's (`baselines.rs:14-15`): on
    `vello_cpu-t8` it leaves out the workers, so those rows are read on `frame_wall`.
  - `unit_by_name` is in `run.rs` (:156), as the sentence can be read to say; fine.
- **S9. Test budget, said whole.** The allotments sum to exactly 10.0 s, and section 8
  adds about 3 s of library build that the Summary's "at most 10 s" does not mention:
  about 13 s on the full tier. The fallback "a crate of its own" (line 427) needs the
  owner's say and should say so. The new GPU tests live in the library's unit-test
  target, which today runs under the lock with Metal required; D-97's pending split of
  `check.sh` ("CPU-only test files outside the lock") must keep that target inside, or
  these tests skip themselves silently. One sentence.
- **S10. What approval covers** omits: `prose` made `pub(crate)` and the glyph ids
  (S8); OQ-46 and OQ-47 entered in `plan/open-questions.md`; the data directories; about
  2 hours alone on the GPU; and that study C's proposal 1 is answered less zoom, level
  crossings and new paths (the header says "proposal 1" whole).
- **S11. The design narrating its brief.** "not one of the five that must not change"
  (line 148) and "Refused by the owner's constraint" (line 420) refer to instructions the
  reader does not have. Give the reason itself: the testkit is test support, outside the
  renderer crates; a default set or the corpus would put minutes into every check
  (`spinext/reports/test-cycle.md`).
- **S12. Depth.** On the surface the outcome is bounded by a known figure: 16,971 keys
  over 4,000 tiles is 4.2 before the skip (`s4-timing.md` section 7, as study B quotes
  it). Only the per-window rows can surprise, and the scenes are generated with no nested
  views (study A, "Not determined"). "Decides whether a subtree pixel cache is worth a
  design" should read "for this desktop"; add depth to the last line of "Not known".
- **S13. Set-up time.** Each kind's first four frames are checked against `cpu` (line
  204): 40 `cpu` frames a unit at up to 3840 × 2160, in every run. The 8 minutes a run
  does not count them. Check one frame a kind against `cpu` and the rest against `simd`,
  as `frame-gpuflat-metal` does, or measure and state it.
- **S14.** The glyph raster's bytes (line 369): 0.55 to 0.66 KB is entries only;
  `RasterBytes::size`, which the count uses, adds row starts and a header, giving study
  B's 0.6 to 0.75 KB. State which. A sentence that the five groups are run by `run` (and
  `compare`), never `app`, would make "no window" explicit.

## Checked and found right

- `Unit`, the `*_UNITS` constants, `BASELINES_NEEDS_FEATURE` (`workloads/mod.rs:134`,
  304-326); the default set is stages, paced, b2b and prepare only (`run.rs:227-233`);
  the `--blocks` arms and the refusal of `baselines` without the feature (`run.rs`
  182-188, 248-276); `flat-counts` as the model of a CPU-only command (`mod.rs:716-729`).
- `Pace::B2b`, `Pace::Paced { period_ns, warmup }`, the b2b warm-up of 0.5 to 2 s, rows
  free to differ from frame to frame and grouped by name in `summarize`, the `period_ns`
  item that makes `compare` mark rows `paced` (`workloads/host.rs:38-45`, 114-125,
  537-610; `mod.rs:1320`; `compare.rs:570-573`). A probe slot takes a slot, not a frame.
- `compare` takes one binary twice and `run`'s options; it exports `compare.tsv` and
  each side's `runs.tsv` and `summary.tsv`, never samples or the names file
  (`compare.rs:15`, 52-58).
- The nine S2 recordings, 30 frames, seed 1, three windows, density 1, Noto Sans
  (`spinext-cpu/examples/measure.rs:103-107`, 183-293); `frames.tsv` has `instances`,
  `damaged_pixels` and `d_tiles` at tile 16, and `d_tiles` is the counter `tiles` (surface tiles
  that meet the damage, `spinext/COUNTERS.md:92`) under the frame's own damage, so the `--s2` check is a real check of the
  restatement. Frames 0 to 2 as start-up is right for three images.
- `place_solid`, `sort_packed`, `segment_packed`, `segment_solid` and their use in
  `spinext-metal/examples/stage_timing.rs:531-590` (`spinext-metal/src/model/packed.rs`
  365, 388; `model/solid.rs:211`, 255). The copy loop at `workloads/stages.rs:703-716`.
- `Granularity`, `GLYPH_PHASES` = 4, `layout`, `wrap`, `prose`, `TextSource`,
  `FontError`; the body style 14 px, line height 20, margin 20
  (`spinext-testkit/src/multiapp.rs:58-68`, 266-273, 411; `multiapp/text.rs:21`, 344-373).
  `MultiApp::record`, `keyed_damage`, `InstanceKey`.
- `translated`, `raster_value`, `RasterBytes::size`, `Intermediates::bytes`,
  `plain_measures`, `check_equal`, `key_log`, `keys_skipped`, `flush_log`
  (`spinext-core/src/raster.rs:85`; `spinext-core/src/renderer.rs:92-115`, 139;
  `workloads/stages.rs:119`, 307; `spinext-metal/src/frame_hooks.rs:86`, 172).
- `frame-gpuflat-metal`'s frame as section 6 describes it (`workloads/flat_metal/gpuflat.rs`
  1-45): `upload_flat`, `place_figures`, `validate_placed`, `rasterize_placed_all`,
  `render_in_place`, `wait()`. `typing_steps` and step 15 (`workloads/damage.rs:71-109`).
  `GpuProbe` on a queue of its own with `WorkFactor::Four`; FS4's warm load was the same
  kernel (`research/spinext-gpu-scaling-probe/probe.patch`).
- `pixel_diff`, `DIFF_CHANNEL` 32, `DIFF_BOUND` 0.05; the baselines are offscreen on a
  `wgpu` device made without a display handle (`workloads/baselines.rs:20-22`, 98-102,
  134, 479).
- Every Vello citation, at 9f56470: `vello/src/scene.rs:455` (`draw_glyphs`);
  `sparse_strips/vello_hybrid/src/scene.rs:753` and :765 (atlas off);
  `sparse_strips/vello_cpu/src/render.rs:445` and :457; `glifo/src/glyph.rs:943-945`
  ("highly experimental", `atlas_cache`); `glifo/src/atlas/key.rs:24` (4 buckets);
  `glifo/src/atlas/cache.rs:69` (128 px); `sparse_strips/vello_hybrid/src/render/wgpu/mod.rs`
  439-441 (`after_render`); `sparse_strips/vello_cpu/src/lib.rs:176` (`Glyph`);
  `sparse_strips/vello_cpu/Cargo.toml:48` (`text = ["dep:glifo"]`); `vello_hybrid`'s
  default holds `text`. `vello_hybrid` does not export the glyph type, so Q1 (b)'s
  direct dependency is needed as it says. glifo's builder hints by default
  (`glyph.rs:871`), so `.hint(false)` is needed as the design has it.
- Figures quoted from the studies: study C's 3.4 to 4.5, 5.7 to 7.8, 8.7 to 10.5, 13.4 to
  16.2 ms and "false over 6 ms back to back or 14 ms paced"; study B's 5%, 50 to 100 ns,
  20 to 35 ns; study A's 7 to 50 tiles, depth about 4 and 10; S4's 2.86 to 3.40 against
  0.98 to 1.12 ms; FS4's 7.3 and 14.4 to 19.7 ms (both runs read).
- design/019 sections 7 and 8: 020 adds nothing to `PACED_UNITS` or a default set and
  reports paced rows as 019 does. It contradicts 019 only in the GPU row (M3) and repeats
  it only in the Paris zoom unit (M2).
- `test-cycle.md`: 2 s a test executable, 22 to 35 s for the library's unit-test target
  of 32 k lines. A GPU unit test that runs a host block inside the library exists
  already (`workloads/bench_second.rs:420-475`), so a5's tiny paced run has a precedent.
  No existing test matches `Unit` exhaustively or lists every group, so new variants
  edit none.
- OQ-46 and OQ-47 are free numbers; the phase policy's offsets are exact quarters at a
  2.5 px step for all six factors; 4,000 tiles and 17 to 28 ns a tile follow from the
  copy back's 0.07 to 0.11 ms.

## The owner's six constraints

1. **Opt-in, at most about 10 s, no new test executable.** Met as written: no default
   set, no `check.sh` change, no corpus file, unit tests only, allotments of exactly
   10.0 s with a trim rule. Beside it: about 3 s of build the Summary does not count, and
   the pending `check.sh` split (S9).
2. **No download, no new crate.** The evidence holds, by reading only. `glifo` 0.3.0 is
   locked under both `vello_cpu` and `vello_hybrid` (`Cargo.lock` 830-842, 2880, 2906)
   and is a git package of the Vello checkout already on the machine; its seven
   dependencies are locked at versions present in the local registry (bytemuck 1.25.2,
   foldhash 0.2.0, hashbrown 0.17.1, log 0.4.33, peniko 0.6.1, skrifa 0.44.0, smallvec
   1.15.2); `vello_hybrid`'s default `text` already builds it with the `std` feature that
   `vello_cpu`'s `text` would ask for, so no package and no feature of a package is new.
   Q1 puts it to the owner. Not run; add `--locked` (S5).
3. **No change to the renderer crates, protected files or existing tests.** Met: the
   changes are in `spinext-timing` and in the testkit's `multiapp.rs`, `multiapp/text.rs`
   (once S8 is settled), `lib.rs` and a new `textpage.rs`, none protected. M8's kind uses
   existing API only.
4. **Privacy.** Met: `compare`'s export carries neither names nor samples; the count
   tables hold no machine state.
5. **No window, no foreground.** Met: `app-counts`, `run` and `compare` only; the Vello
   renderers are offscreen. Not stated in the design (S14).
6. **The owner's ideas.** (a) Fewer phases at larger sizes: tested, by a rule that
   returns P · em = 56 by geometry and leaves out the size-independent error (M5).
   (b) Concatenation: exactness tested on about 15 lines (M7); whether it pays is tested
   by Glyph against Line and the byte counts, less the merge count. (c) Bitmap cache
   against raster cache: Vello's atlas is the baseline at 14 and 28 px with no stated
   pairing (M4) and no bytes by size (M5). (d) Rasters against cached images: the raster
   side only (M8). (e) A parallax side scroller: tested at study C's assumed counts, not
   on a game-shaped scene (M9).

## Questions for the owner: as they stand, and one missing

- Q1 to Q3 and Q6 are real choices with defensible picks. On Q3, both sides are one
  binary, so 8 a side is 16 runs a row.
- Q2 should say that `warm` is the row the keep-alive rule turns on (M2), not an extra.
- Q4 lacks the option that answers "does it resemble a game" (M9).
- Q5's list is incomplete (S4).
- **Missing: the criterion for phases** (M5): (a) relative, `rel` no worse than today's
  4 phases at 14 px, which gives 2 phases from 28 px and 1 from 56 px; (b) absolute, no
  edge pixel moved more than today, which keeps 4 phases at every size; (c) both
  reported and the pool's design chooses. The count cannot pick between them.

## Second pass

Reviewed: the revision at `6f454cb` (629 lines), by its diff from `9bc8684` and whole.
Read only, as before.

### Verdict

**Ready after must-fix items: four, each one to three sentences (N1 to N4).** Every
first-pass must-fix is settled in the text. None of the revision's additions needs a
renderer change, alters an existing block's order or rows, or touches an existing test,
golden or protected file. The four new items are in how two of the new rows are read
(N1, N4), one owner decision the new table must follow (N2) and one unit without a
prediction (N3). No third pass is needed if they are taken as written.

### M1 to M9: settled or not

- **M1 settled** (section 2 "The rule is in time", Predictions rows 1 and 2, decision
  "Heal or copy"). Per-recording figures; the rule in µs from both measured columns; the
  Summary says the copy is a CPU one. Residue: L1.
- **M2 settled** (section 5; Predictions; decision "Keep-alive load"). Paris's move
  frame replaces its zoom, with the reason; figures per unit; the rule is on `warm`
  against the paced row with `spin` as control; the Summary's figure is the predictions'.
- **M3 settled** (section 1 "The base, and the GPU row"). Timed steps wait for 019's f0;
  every `metal` block reports `gpu_flush` and `gpu_frame`; one build for the committed
  runs.
- **M4 settled, less one thing** (section 4). Pairing table, timed span, `vello`'s scroll
  dropped, the check against `Exact` with a bound a blank page fails. What is left is N1:
  the pairs cannot be taken per run as section 7 runs them.
- **M5 settled** (section 2 "Two criteria", Predictions quality rows, Q2). See L5 on
  Q2's wording.
- **M6 settled** (Predictions, `typing`). Residue: L2.
- **M7 settled** (section 2 `concat.tsv`; Predictions). Every page of the quality run;
  "exact" defined; the cost columns added.
- **M8 settled** (section 3 `scroll-blit`, Q5, Non-goals). The API claim holds (below).
  Residue: N4.
- **M9 settled** (Summary, section 6, Q4). The claim is restated, layers span the view,
  the hills unit is offered. Residue: N3.

### New must-fix

**N1. Section 4's pairs cannot be paired per run, and a `text` child run may be killed.**
Section 7 runs each group by its own `compare ... --blocks <group>` and has `app-counts
ratios` take ratios per run. A Vello row is in `text-baselines` and its pair in `text`:
two invocations, so run k of one and run k of the other are different processes at
different times, and the per-run ratio the bitmap-cache rule is read on is of unpaired
runs. `--blocks` takes a list (`spinext-timing/src/run.rs:248-250`). Also a child still
running at 300 s is killed and the comparison stops (`compare.rs:80`, 24-26); `text` is
80 blocks with set-up frames at up to 3840 × 2160, about 4 minutes by the design's own
figure. Correction: run `--blocks text,text-baselines` as one comparison on the feature
build, so each pair is in one run; name `--timeout-s` (900, say) in the command.

**N2. `ratios.tsv` is a committed table computed from samples: D-47 applies.** D-47
(`plan/decisions.md:672`): the headers of committed tables computed from a samples file
record its SHA-256 and size. Section 7 commits `ratios.tsv` and does not say so.
Correction: one sentence; `ratios.tsv`'s header carries each side's samples checksum and
size as `compare.tsv`'s does, and holds statistics only.

**N3. `game:hills-1920x1080` has no prediction and no refuting figure.** It is Q4's
pick and the unit said to test study C's largest uncertainties; the Predictions table
has rows for the Tiger units only. Correction, from the unit's own geometry [I]: the sky
and the five hills cover 1 + (0.65 + 0.55 + 0.45 + 0.35 + 0.25) = 3.25 surfaces of
8,160 tiles, about 26,500 keys, of which one a tile survives the skip: `keys_skipped` at
least 15,000 (about two thirds), false under a half; `whole` b2b at most the Tiger
unit's `whole`, false over 1.25 times it. State what a false result decides: the skip
does not carry large opaque layers, and study C's backdrop figure is then too low.

**N4. On `metal`, `scroll-blit` prices a CPU move of the whole page, and the rule reads
it as the cache's cost.** The move is 4 W H bytes through `Target::as_bytes_mut`: 33 MB
at 3840 × 2160, 2 to 4 ms [I, at about 10 GB/s], against a `scroll` frame of the same
order, and the `scroll` beside it renders in place while the blit also copies back. A
cache kept by a GPU renderer would move on the GPU. The rule ("worth a design where
`scroll-blit` is under 0.75 of `scroll`") would then say no on `metal` whatever such a
cache costs. Correction: add row `strips_wall` (the render of the two strips, less the
move); read the rule on `simd` with `frame_wall`, and on `metal` report `strips_wall`
over `scroll` as the floor a GPU-side move approaches, in the ratio list; say so in Q5.
One clause on why the second strip is rendered (ink of the leaving line that reaches the
first kept slot), since "the slot at the other end" does not say.

### Lesser items

- **L1.** The heal's 62 to 67 ns a key is 0.26 to 0.28 µs a tile divided by 4.2 keys a
  tile *before* the skip, then multiplied by keys *after* it. Use `left{K}` × 0.26 to
  0.28 µs a tile (the unit study A measured) beside it; highlight at three images is the
  one case near the 45 µs line.
- **L2.** Line `typing` "flat in density, false over 1.25 times its 2k value": a line is
  1.5 and 3 times longer at 8k and 32k (1,240, 1,880 and 3,800 px of text), and the step
  re-makes one line, so the row can rise with width, not density. Read it on `frame_wall`
  less `prepare_wall`, or state the allowance.
- **L3.** Bitmap-cache rule: add the pair inside one renderer (`vello_hybrid-atlas-full`
  over `vello_hybrid-full`, and the `vello_cpu` two), which shows what a bitmap cache
  buys apart from what differs between renderers; say which of Glyph `retained` and
  `scroll` the 1.25 is read on. The concatenation rule still names no kind or renderer:
  `retained` and `scroll`, `metal in place`, `frame_wall`.
- **L4.** `rotation` is safe as designed: both existing constructions of `Params` use
  `..Params::default()` (`workloads/bench_blocks.rs:866-869`, `bench_second.rs:427-430`),
  `rotated` is unchanged (`workloads/mod.rs:909`), and only the new groups read it. Say
  that it is not written into the `params` item (`run.rs:815-834`), which `compare`
  lists per side (`compare.rs:1129`): written there, every existing table's header would
  change.
- **L5.** Q2 (below).
- **L6.** Q7 cannot be answered from a summary: about twenty figures carry °. Name in
  the question the four a design turns on: 45 µs (heal or copy), 1.25 (bitmap cache),
  0.75 (pixel cache), 0.8 (keep-alive).
- **L7.** Steps: a3 still holds three things (three kinds on two renderers; `rotation`;
  `app-counts ratios`). `ratios` is CPU only and needs nothing of 019: move it to a2 or
  give it a step. a8 holds four (snap, phase, the paced blocks, the hills unit); the
  hills scene belongs with a7's scene. a5's tests need `FEATURES=baselines` and so never
  run in the check: call them a run the step's report records.
- **L8.** The 3,000-line cap stayed while the scope grew (scroll-blit, ratios, hills,
  spin, the byte counts). In the tree one count command is 1,229 lines
  (`workloads/flat_bench/counts.rs`), one frame kind 738 (`flat_metal/gpuflat.rs`), one
  paced-plus-check group 531 to 903. Five groups, three count commands and their tests
  in 3,000 is not believable; 5,000 to 6,000 is [I], which is 4 to 6 s of build and 11
  to 13 s in all. State that figure, or what is cut to hold 3,000.
- **L9.** "About 2.7 hours" leaves out set-up frames (a `cpu` frame a kind at up to
  3840 × 2160) and the hills unit; "about 3 hours" is safer. Q8: the timed steps wait
  for 019's f0 under either option, so (b) costs little time; say so.

### The additions, checked

- **`scroll-blit` needs no renderer change, and the equality is one the API can meet.**
  `Renderer::render` writes exactly the damaged tiles' pixels and leaves the rest
  (`spinext-core/src/renderer.rs:72-76`); damage is the frame's (`frame.rs:169-170`);
  Metal copies back only the damaged tiles (`spinext-metal/src/renderer.rs:3177-3200`);
  `Target::as_bytes_mut` exists (`spinext-core/src/target.rs:62`); the damage group of
  the conformance suite covers every renderer (`spinext-testkit/src/conformance.rs:97`).
  A line moved by a whole line height is the same raster at a whole-pixel offset (P2), at
  Glyph and at Line, so the moved rows equal the redrawn ones.
- **The glyph `id` and `prose`.** `Glyph` is `pub(crate)`, built in two places, both
  non-test (`multiapp/text.rs:124`, 323); no test or golden reads it. `prose` is a
  private fn (`multiapp.rs:411`); `text` is already `pub(crate) mod` (`multiapp.rs:34`),
  so `textpage` reaches `GlyphSet`, `layout` and `wrap` with no further change. No
  existing output changes.
- **`bench-second`'s move frame** exists (the `bench` kinds under the second
  preparation, `workloads/bench_second.rs:4-16`; `bench.rs:57`, 162); study A's 4.4 and
  2.9 ms are as quoted. `vello_cpu` keeps its glyph cache in a `Resources` outside the
  context (`sparse_strips/vello_cpu/src/render.rs:86-88`, 842), so its atlas row can be
  warm as the pairing table says.
- **a0** changes only `spinext-timing`'s manifest; the lock already lists `glifo` under
  `vello_cpu`, so `--locked` passes if nothing is fetched; the default check does not
  build the feature.
- **Budget arithmetic:** 0.7 + 1.3 + 1.3 + 1.0 + 0 + 1.0 + 1.0 + 0.7 = 7.0 s. Block
  counts: 20 a `text` unit, 10 a `game` unit, 9 a `first-heavy` unit; about 10 minutes a
  run is right for the timed frames alone.
- No sentence narrates the drafting or refers to a review.

### The eight questions

- **Q1** real; pick defensible; consequences stated.
- **Q2** is a real choice between (a) and (b); (c) builds the same and defers. The pick
  is defensible, but the owner cannot yet choose from a summary, for three reasons.
  (1) Both outcomes are fixed by geometry, as the design's own predictions say: (a)
  gives 2 phases from 28 px and 1 from 56 px, (b) keeps 4 everywhere. The count confirms
  the constants and adds the bytes saved; it does not arbitrate. So the pick is the
  decision on the owner's idea, made now, and the question should say that. (2) What
  each means on screen is missing: under either, a glyph is still exactly antialiased
  where it is drawn; the error is position only. With (a), letters sit up to 1/4 px
  (28 to 55 px text) or 1/2 px (56 px up) from their exact pens, against 1/8 px today,
  and text moved slowly sideways steps by 1/2 or 1 px. (3) Criterion (b)'s baseline is
  near 0 by construction (a 1/8 px shift moves a one-edge pixel by at most 32 levels),
  so (b) is "no pixel more than 32 levels from exact": say it so. The ground for (a),
  that a displacement matters in proportion to the glyph, is the argument and is not in
  the text.
- **Q3** real, lopsided; fine. **Q4** real; say that (b) and (c) can both be taken and
  that (a) leaves the opaque skip untested. **Q5** real; add N4's caveat. **Q6** real.
- **Q7** not answerable as written (L6). **Q8** real (L9).
- No question is missing. The wait on 019's f0 is in "What approval covers".

### What approval covers

Names everything the steps touch, with these to add: `ratios.tsv` under D-47 (N2); that
`rotation` is read by the new groups only and is not in the `params` item (L4); the
comparison of `text` with `text-baselines` in one run (N1); `strips_wall` (N4). Nothing
in it needs a separate say: no existing test, block, golden or protected file is
touched. The fallback crate (section 8) is correctly left to the owner.

### Length

About 50 lines can go with no decision or prediction lost:

- Section 4, "Enabling the atlas takes no download": 12 lines of citations to 3; a0
  tests it and the citations are verified above.
- "Testing plan": 16 lines that restate the Steps table's Must pass; keep the mutation
  examples as a clause a step, or 5 lines.
- The Summary table's fourth column repeats Predictions; one figure a row is enough.
- Section 2's "The rule is in time" and the decision row "Heal or copy" say one thing
  twice; keep the row and the two constants.
- "Alternatives": the first and fourth bullets repeat sections 8 and 1.
- Context's "The tree the figures are stated against": 6 lines to 2.
