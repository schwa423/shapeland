# Findings: what bounds the frames that applications draw

Status: Findings (2026-12-24)
Charter: [spinext-app-frames.md](spinext-app-frames.md) · Reading and
arithmetic only; nothing was built, run or timed.

## Summary

**Shown at a steady rate, every one of these frames is bound first by the
machine's power management, not by the renderer: the frame's thread wakes
on a slow core and the GPU runs at a low clock, so the frame takes 2 to 3
times its back-to-back length. Back to back, the frames are the GPU's, and
there the largest stage is the last one (composite), which pays about 0.1 µs
for every 16 × 16 tile whatever the tile holds.** The CPU is 2 to 10% of
these frames back to back (19% where every raster is made again) and 15 to
25% paced.

Three things follow.

- **No renderer change in sight is worth as much as the paced penalty.**
  With the thread kept awake up to its slot the meadow at 1920 × 1080 takes
  3.1 ms at 120 Hz in place of 6.8, and 4.3 ms at 60 Hz in place of 6.2
  [M]. Staying awake all the time costs a core; whether waking a little
  early is enough is one probe that is written and not run (`paced3`).
- **In the renderer, the one change that reaches all four frames is to
  settle opaque cover per tile before any per-key or per-pixel work.** A
  tile whose visible content is one opaque shape costs composite 0.09 to
  0.11 µs, as much as a tile of the Tiger with edges in it, and 16 to 19
  times what a flat fill of the same pixels costs on this GPU [I from two
  M]. And in layered scenes two thirds of the keys that place writes (204
  bytes each) are hidden under such a cover and never read. Expected: 0.5
  to 0.9 ms of the meadow's 6.2 ms of GPU at 3840 × 2160 for the hidden
  keys [I], more for the covered tiles by a share that is not counted yet.
- **Half of the charter's frames have never been timed.** The page of text
  scrolled by whole and by fractional pixels at 1920 × 1080 and 3840 × 2160,
  windows at 3840 × 2160 and the cards exist as blocks or scenes with no
  committed run. The meadow has no split of its GPU time by stage.

| Frame | Length back to back, ms | Length paced, ms | What bounds it | Best change | Expected gain |
|---|---|---|---|---|---|
| Text page, 3 windows, 1280 × 800, glyph by glyph, scrolled by whole pixels | 1.0 to 1.1 [M, older build]; GPU 0.62 [M] | 3.4 at 60 Hz [M, older build] | fixed costs: place, sort and segment 0.34 ms at any key count; composite 0.1 µs a tile; 0.25 ms of waking | stay awake to the slot | paced: 1 to 2 ms [G]; in the renderer under 0.15 ms |
| The same, scrolled by fractions | 1.7 [M, every raster made again] | 5.2 at 120 Hz [M] | every glyph raster made again each frame | keep up to four vertical phases (`scroll-kept`, built, not timed) | 0.6 to 0.7 ms back to back [I] |
| Dense page, 32,000 glyphs, 3840 × 2160 | not timed; about 5 [I] | not timed | pixels (composite about 3 ms) and CPU work per glyph (0.6 to 1.1 ms, 4 to 8 on a slow core) [I] | stay awake; then opaque cover per tile | not known |
| Windows over windows, 1280 × 800 | 0.8 to 1.2 [I from M, older build] | not timed | as the text page; 44 to 69% of keys hidden | as the text page | hidden keys: at most 5% of GPU [I] |
| Meadow, 1920 × 1080 | 2.58; GPU 2.11, CPU 0.21 [M] | 6.6 to 6.7; GPU 4.3, CPU 1.3 to 1.4 [M] | paced: clocks and core. Back to back: tiles and layers over them (19 candidates a tile) | stay awake; then opaque cover per tile | 1.9 to 3.7 ms paced [M, full spin]; in the renderer under 0.5 ms of GPU [I, G] |
| Meadow, 3840 × 2160 | 6.84; GPU 6.21, CPU 0.31 [M] | 12.5 to 12.9; GPU 9.7 to 9.9, CPU 2.0 [M] | pixels: composite about 3.5 ms, place about 1.7 [I] | opaque cover per tile | 0.5 to 0.9 ms [I]; more with the covered tiles, whose share is not counted |
| Cards with shadows and a blur | no frame timed | no frame timed | a frosted panel: a second render of what lies beneath, 0.64 to 0.81 ms a megapixel [M]; shadows and the blur's passes are small [M] | limit by area (design/022, the owner's question) | none in time; it bounds the cost |

**Against the state of the art.** We are ahead of compute Vello on the one
application frame both have drawn (the 1280 × 800 text desktop: 1.07 against
7.76 ms back to back, 3.40 against 8.81 paced [M, older builds]). We are
behind where content is flat and opaque: a covered tile costs us many times
a fill, and the meadow at 3840 × 2160 misses 120 Hz paced and has 1.5 ms to
spare back to back, which a renderer of textured quads would not [G]. For
the meadow, the cards, the windows and dense text in any other renderer we
have no measurement and do not know.

**Least sure of:** the split of the meadow's GPU time by stage, which is
fitted from other scenes; and whether a fast path for covered tiles is
cheap, since the cost may sit in launching 256 threads a tile and not in
what they do.

## Conventions

[M] measured, table or report named · [R] read, file and lines, branch
`spinext` on 2026-12-24 · [I] inferred, arithmetic given · [G] guessed.
One M1 Max; `metal` in place, offscreen. **Back to back**: frames one after
another. **Paced**: one frame a display period, the thread asleep between.
The two are never mixed in one figure. Reports are under `spinext/reports/`,
tables under `spinext/reports/data/`. "Older build": `s4-timing.md` and
`s4-metal-performance.md` (2026-12-17), whose step walls are 1.60 to 2.27
times the present harness's back-to-back walls [R, design/012 "Terms"].
A **candidate** is an (instance, tile of its box) pair; a **key** a candidate
with something in the tile; a tile is 16 × 16 pixels.

## 1. Each frame: length, CPU, GPU by stage, waiting

### Text and windows at 1280 × 800 (three windows, 2,223 glyph instances, 385 fills)

| | Wall | CPU | GPU | Source |
|---|---|---|---|---|
| Whole surface from kept rasters, back to back | 1.07 | about 0.1 | 0.62 | [M, `s4-metal-performance.md` "Goals table"; GPU `data/i5-plain`, `gpu_cb_plain`; CPU `research/app-ui-framework-text.md` 225] |
| The same at 60 Hz | 3.40 | | | [M, the same table] |
| Every raster made again, paths kept, back to back | 1.72 | 0.32 | 1.14 | [M, `data/rs1`, `b2b-full/glyph`] |
| The same at 120 Hz | 5.20 | 1.27 | 3.15 | [M, `data/rs1`, `paced-full/glyph`] |
| Scroll step of 5 px, older harness | 1.47 to 1.67 | | 0.57 to 0.80 | [M, `s4-timing.md` "Scroll"] |
| Drag step of a window, older harness | 1.73 to 1.88 | | 0.69 to 0.95 | [M, `s4-timing.md` "Drag"] |

- **GPU by stage**, whole surface from kept rasters, µs, with markers (the
  plain frame is 0.81 of the marked one): place 154, sort 150, segment 37,
  composite 414 [M, `data/i5-plain`, `render/glyph/retained whole surface`].
- **Place, sort and segment are a fixed 0.3 to 0.35 ms.** At 17,000 keys
  they take 341 µs; on a typing step of 20 to 74 keys the older build shows
  place 117 to 292 and sort 139 to 321 µs [M, `s4-timing.md` "Typing"]; on
  Paris's deep view with 55,000 candidates 236 and 152 [M, `data/i5-plain`].
- **Waiting.** Wall less CPU less GPU is 0.24 to 0.26 ms on every light
  frame back to back (Tiger's pan 816 − 41 − 531; Paris's deep pan 985 − 50
  − 690; the meadow 2,583 − 210 − 2,108) [I from M, `data/i5-plain`,
  `data/app-game`]: a quarter of a 1 ms frame.
- **Missing.** The page scrolled a line a frame (`scroll`) and by a line
  and a quarter pixel (`scroll-kept`), at 2,000, 8,000 and 32,000 glyphs up
  to 3840 × 2160, are built [R, `workloads/app_text.rs` 10-19;
  `workloads/mod.rs` 435] and have no committed run: `plan/roadmap.md` 80-82
  lists the runs as owed. No block draws windows at 3840 × 2160; only their
  keys are counted (203,914 keys, 71% hidden, with eight windows) [M,
  `research/spinext-hidden-keys.md`]. The dense page's "about 5 ms" is
  32,400 tiles at 0.1 µs, 98,000 candidates at 2.8 ns, the fixed 0.3 ms,
  0.6 to 1.1 ms of CPU and 0.25 of waking [I].

### The meadow (950 instances; 392 rasters kept, 289 made each frame)

| ms, medians of 8 runs | Wall | CPU | GPU | Rest |
|---|---|---|---|---|
| 1920 × 1080, back to back | 2.58 | 0.21 | 2.11 | 0.26 |
| 1920 × 1080 at 60 Hz | 6.57 | 1.40 | 4.35 | 0.82 |
| 1920 × 1080 at 120 Hz | 6.72 | 1.32 | 4.32 | 1.08 |
| 3840 × 2160, back to back | 6.84 | 0.31 | 6.21 | 0.32 |
| 3840 × 2160 at 60 Hz | 12.47 | 1.99 | 9.73 | 0.75 |

[M, `data/app-game`, side A. The 3840 × 2160 block named 8.33 ms ran at a
period of 17.0 ms and is a second 60 Hz row: 12.94, 1.97, 9.89
(`research/spinext-paced-frames.md` section 1).]

- **Counts** [M, `data/app-game/a/runs.tsv`]: candidates 157,700 and
  602,700 (19.3 and 18.6 a tile); keys that segment skips under an opaque
  cover 99,200 and 400,400; piece bound of the rasters made 92,000 and
  153,600. The frame's flush is in the frame's command buffer (`gpu_flush`
  is 0), so no GPU work starts before the CPU has finished.
- **GPU by stage: not measured.** The meadow's block records whole times
  only [R, `workloads/game/meadow.rs` 128-143]. Fitted [I]: place at 2.8 ns
  a candidate (Tiger 2048 × 2048: 389 µs for 140,400; Paris 2048 × 2048:
  1,814 for 637,300; `data/i5-plain`) is 0.44 and 1.69 ms; sort and segment
  0.22 and 0.32; the flush 0.5 to 0.7 (`research/app-side-scroller.md`
  section 2); composite, the remainder, about 0.9 and 3.5 ms, which is 0.11
  µs a tile at both sizes and agrees with the rate of other scenes (section
  2). The two sizes alone give GPU = 0.74 ms + 0.66 ns a pixel [I].
- **Paced** [M, `research/spinext-paced-frames.md`]: frame start to GPU
  start 1.89 ms against 0.34; GPU 4.37 against 2.10; 92 to 96% of frames
  start on an efficiency core; CPU time is 5.8 to 7.1 times.

### Cards with shadows and a blur

No frame of the scene is timed. What is known [M]:

- A soft shadow of a known shape costs what a flat rectangle of its size
  costs: 10 to 12.5 µs at 400 × 300, 39.5 against 28.3 at 1200 × 800
  (`effects-probe.md`).
- A blur of a drawn subtree (512 × 384): its passes 30 to 45 µs; drawing
  the input again 346 µs; nothing when only opacity changes
  (`effects-probe.md`; `spinext/steps/e7.md`).
- A frosted panel over moving content draws what lies beneath a second
  time: a quarter of the surface costs 0.41 ms on the text page, 0.83 on
  the meadow at 1920 × 1080 and 1.79 at 3840 × 2160, without the blur; over
  content that stands still, nothing (`research/spinext-backdrop-limit.md`
  section 7, `data/backdrop-image-split`). All back to back.

### What is missing, and the smallest runs

| Missing | Smallest run |
|---|---|
| The meadow's GPU time by stage, back to back, both sizes | one run of its two back-to-back blocks with stage markers or a trace at level `stage`; the block must first hand its stage times to the host (it passes none today) |
| Text scrolled by whole and fractional pixels, three sizes, beside Vello | the groups `text` and `text-baselines` in one comparison, 8 runs a side: the run design/020's last step still owes |
| How long a thread must be awake to start on a fast core | `spinext/steps/paced3.md` as written: four tails, 4 runs a side |
| The share of tiles whose visible content is one opaque key, on the meadow, the pages and eight windows | a count on the CPU with the model, as `research/spinext-hidden-keys.md` was made; no GPU |
| Whether a covered tile can be written cheaply | a probe kernel that writes the cover's colour and returns, on Paris's deep pan, 16 runs a side |
| Any frame of the cards; windows at 3840 × 2160 | new blocks; not small |

## 2. What bounds each

| Candidate bound | Verdict | Basis |
|---|---|---|
| The clock and the core, paced | **first, on every frame** | wall 1.6 to 2.9 times, GPU 1.35 to 2.7, CPU 5.8 to 7.1 over 22 blocks [M, `research/spinext-paced-frames.md`] |
| Pixels (tiles composited) | **first back to back from about 1920 × 1080 up** | composite is 47 to 68% of a pan's GPU time and 54% of the text page's [M, `data/i5-plain`] |
| Layers over one pixel | second: sets place's time and Paris's composite | place 2.8 ns a candidate; composite 0.45 µs a tile on Paris against 0.08 on the Tiger [I from M] |
| A fixed cost a frame | **first on light frames** | 0.3 ms of place, sort and segment and 0.25 ms of waking in a 1 ms frame |
| Dispatches | no | a pan has 21; one costs 1.65 µs in a frame: 35 µs [M, `dispatch-cost.md`] |
| The time between dispatches | no | interleaved padding costs no more than appended, within 0.3 µs; an encoder boundary nothing [M, the same] |
| Items; CPU work per item | not at these counts back to back; **yes for dense text paced** | 20 to 35 ns an instance [M, `research/app-ui-framework-text.md` 225-230]: 0.6 to 1.1 ms for 32,000 glyphs, times 6 on a slow core [I] |
| Rasters made in the frame | the fractional scroll; a quarter of the meadow at 1920 × 1080 | 1.72 against 1.07 ms on the page [M]; the flush's 0.5 to 0.7 of 2.11 ms [I] |

**Composite's cost a tile does not follow what the tile holds** [I from M,
`data/i5-plain`, composite with markers over the tiles of the surface]:

| Frame | µs a tile | Content |
|---|---|---|
| Tiger pan, 1280 × 800 and 2048 × 2048 | 0.078 and 0.079 | 2 to 3 keys a tile, edges |
| Text page | 0.10 | 1,300 of 4,000 tiles hold a solid key only or nothing |
| Paris deep pan, both sizes | 0.107 and 0.093 | **one opaque key a tile**, no edge at 2048 × 2048 [M, `research/spinext-hidden-keys.md`] |
| Paris pan, both sizes | 0.45 and 0.25 | 39 to 46 candidates a tile, translucent groups |

The kernel runs one thread a pixel; each reads the tile's range, walks its
keys, reads each key's record, instance and group rows and walks the row's
entries for coverage, with no shorter way for a tile that one opaque shape
covers [R, `spinext-metal/src/composite.metal` 343-496]. So a covered tile
costs 0.36 to 0.42 ns a pixel. A flat rectangle costs 0.022 ns a pixel beyond
its fixed part on the same GPU (28.3 against 9.8 µs for 960,000 against
120,000 pixels) [I from M, `effects-probe.md`; how the probe draws it was not
read]. Wider levels do not change composite's time (0.92 to 1.13, median
0.98) [M, `s4-timing.md` section 9], so the stack is not the cost on this GPU.

## 3. The changes, ranked

| # | Change | Expected, ms | Covered by |
|---|---|---|---|
| 1 | **The frame's thread is awake before its slot** (frame loop, not the renderer) | meadow 1920 × 1080: 6.8 to 3.1 at 120 Hz, 6.2 to 4.3 at 60 Hz with a full spin [M, `data/paced2-spin`, 4 runs a side]. A short tail: the CPU's part only, 1.3 to 1.6 ms there and about 2.2 at 3840 × 2160 [G, from start-to-GPU-start 1.89 and 2.65 against 0.34 and 0.45] | none of the designs; `research/spinext-paced-frames.md`, probe `paced3` |
| 2 | **Opaque cover per tile, settled first**: one pass finds each tile's front-most opaque cover; place writes no key under it; composite writes a tile that holds nothing else as one colour | hidden keys: 0.5 to 0.9 of 6.21 ms (meadow, 3840 × 2160) and 0 to 0.15 of 2.11 [I: hidden keys are two thirds of the candidates, taken as half to 0.6 of place's fitted 1.69 and 0.44 ms, less 0.1 to 0.2 for the pass; the part of place that is writing is a guess]. Covered tiles: their share of composite's 0.9 and 3.5 ms; the share is not counted (text desktop: 1,300 of 4,000 tiles, 0.12 ms). Paris deep pan: 1.0 to 1.3 of 2.13 ms [I] | in part: the hidden-keys study (not built, judged about nothing on timed scenes, "time the side-scroller and windows at 4K first"); design/023's keys stage has an opaque start but its blend keeps a thread a pixel |
| 3 | **Kept phases for fractional scroll** (a keep rule in the retention layer) | 0.6 to 0.7 of 1.7 ms a frame at 1280 × 800 back to back [I: every raster made again against none]; up to 4 times the glyph rasters held | none of the five; design/015's keep rule; the block `scroll-kept` exists |
| 4 | **The per-tile path** (waits for the owner) | pans gain 0.80 to 0.91 of the frame [M, `per-tile-pan-trimmed.md`]; by the Tiger's rows the meadow would gain 0.2 to 0.5 of 2.58 ms and 0.6 to 0.8 of 6.84, the text page 0.1 to 0.2 of 1.0 [I]. Text and games were never timed on it | design/023 |
| 5 | Start the frame's raster work before the CPU ends (lower threshold for an early flush) | meadow paced: up to 0.5 to 0.75 of 6.6 ms [I: the placing ends 0.64 ms into a 1.4 ms CPU span, the flush is 0.5 to 0.7 ms back to back]; back to back under 0.1 | design/019's thresholds; design/033's S is the same idea for Paris |

What the named designs give these frames otherwise:

- **design/031** (levels ahead): nothing; no frame here crosses a level [R,
  design/031 Summary].
- **design/033** (S and M): nothing that shows; their CPU is 0.04 to 0.3
  ms back to back and the items are sized on Paris (1.1 to 6.3 ms on
  frames of 19 to 42) [R, design/033 Summary].
- **The retained list**: under 0.5 ms on the meadow, little on a scrolled
  page, and slower than today where glyph rasters are shared [R,
  `research/spinext-gpu-placing-findings.md` "Which scenes gain"].
- **Fewer dispatches**: 35 µs is the most a pan could give back; the
  cheaper scan is not worth a kernel and direct sort sizes were dropped by
  their rule [M, `dispatch-cost.md`, `direct-sorts.md`].
- **Redrawing part of the surface** would cut composite and place by the
  share left out; it is parked and not counted here.

**Change 2 in more detail, since it is the renderer's.** Today place counts
every candidate, writes a key and a 196-byte record for each one that holds
something, the sort orders them, and only then does segment, one thread a
tile, move each tile's start to its last solid key [R,
`research/spinext-hidden-keys.md` section 1; `spinext-core/src/layout.rs`
1361]. Hidden keys are 63 to 66% of the meadow's candidates, 70 and 76% of
the earlier side scroller's keys and 44 to 71% with three to eight windows
[M, `data/app-game`; `research/spinext-hidden-keys.md`]. The pass that
finds the cover is a fixed number of dispatches whatever the scene. No pixel
changes: a tile's value under an opaque cover with full coverage is the
cover's colour (R39, R41). The study of hidden keys found the first half
alone not worth building on Paris and the Tiger; the meadow and windows at
3840 × 2160 are the scenes it named as able to change that, and composite's
half was not in it.

## 4. The same frames in other renderers

| Frame | Compute Vello | `vello_hybrid` | Spinext `metal` | Source |
|---|---|---|---|---|
| Text desktop 1280 × 800, glyphs, back to back | 7.76 | 4.61 | 1.07 kept; 2.36 every raster new | [M, `s4-metal-performance.md` "Goals table", older builds] |
| The same at 60 Hz | 8.81 | 7.29 | 3.40 kept; 6.38 new | [M, the same] |
| Tiger 1280 × 800 under a changed view, back to back | 1.6 to 3.7 (two-valued; zoom views, the scene appended under the transform) | 3.79 full | 0.82 a whole-pixel pan; 1.93 a zoom with paths kept | [M, `vello-scenes.md`; `data/i5-plain`] |

- Vello is given every glyph as a plain path there, with no glyph run and
  no glyph cache, so the text row flatters us [R,
  `research/app-ui-framework-text.md` 104-106]. The fair row is the group
  `text-baselines`, built and never run.
- **Not known:** the meadow, the cards, windows at 3840 × 2160 and dense
  text in any Vello renderer; any of these frames in a renderer of textured
  quads or in a compositor that moves cached images; a GPU copy's time a
  tile (`research/app-damage-swapchain.md` "Not determined").

## 5. On a phone

Bytes a frame, from the layouts [I]: the target is 4 bytes a pixel, 8.3 MB
at 1920 × 1080 and 33 MB at 3840 × 2160
[R, `research/spinext-vulkan-feasibility-findings.md` 475]. Place writes
204 bytes a key.

| Frame | Target written | Keys and records written by place | Of which under an opaque cover, never read |
|---|---|---|---|
| Text desktop 1280 × 800 | 4.1 MB | 3.5 MB (17,000 keys) | 1.5 MB |
| Meadow 1920 × 1080 | 8.3 MB | over 20 MB | 20 MB (99,200 keys) |
| Meadow 3840 × 2160 | 33 MB | over 82 MB | 82 MB (400,400 keys) |

- **Layered scenes bind first, through place's records**: the meadow moves
  2.5 times its target's bytes in records that nothing reads, 4.9 GB a
  second at 60 Hz at the large size. Change 2 removes them. [I]
- **Then the target and the second render of a frosted panel**, which
  follow pixels. The effects probe says of its own figures that a phone's
  tiler will differ "above all in the passes" [R, `effects-probe.md`].
- **Text frames bind last**: few keys, and the target at 120 Hz is 4 GB a
  second at 3840 × 2160. Their risk on a phone is the CPU's work per glyph
  on a small core [I].
- Contended atomics and threadgroup memory kept as system memory on Mali
  are unmeasured on any phone
  [R, `research/spinext-vulkan-feasibility-findings.md` section 1, 315-347].
  No bandwidth figure for a phone is in this repository; the ratio to this
  machine is a guess and none is used above.
- The paced penalty has an answer on Android that macOS lacks: a hint
  session for CPU and GPU [R, `research/spinext-paced-frames.md` section 5].
  It is to be measured there, not assumed.

## Not known

- The meadow's stages, measured; every text frame above 1280 × 800; windows
  at 3840 × 2160; any frame of the cards.
- Whether a short wake before the slot keeps the thread on a fast core, and
  what the GPU's clock does then at 60 Hz (a full spin left it 1.6 times).
- The share of covered tiles outside the text desktop, and the cost of a
  covered tile written the short way.
- How any saving in GPU work reads when paced: a lighter frame is clocked
  lower [M, `research/spinext-paced-frames.md` section 4].
- The per-tile path on text, windows or the meadow.
- All of it on another GPU.
