# Spinext Metal renderer: structural cost audit

Date: 2026-12-16. Commit: `79462e9` (branch `spinext`).

This audit was made after the first timing trial of design/006's Metal
renderer (`spinext/crates/spinext-metal`). The trial showed rasterize and
render far slower than expected, and decision D-28 in `plan/decisions.md`
set the bar at the state of the art among GPU renderers. Before the design
is reworked for performance, this audit records where the cost is
structural: what scales with what, and what is fixed per call. It contains
facts and a cost model, not tuning proposals.

The measuring programs (a separate cargo package with path dependencies on
the workspace crates, a runner script, and raw outputs) were kept in the
session scratchpad and are not kept in the repository.

## Summary

The machine was not quiet: 1-minute load average 4.8 to 9.5, with
WindowServer at about 70% of a core and Chrome at 50 to 60%. GPU times of
the same input varied 2 to 3 times between runs.

1. **Rasterize, per fill:** 18 compute passes, 48 dispatches (20 indirect),
   24 buffers, 7 uploads and 4 read-backs. `dispatch()` opens one encoder
   per dispatch. A batch adds 1 command buffer and 1 wait per group of
   fills up to 2²⁰ pieces; the 385 Glyph fills are one group. Each piece
   sort is 1 encoder with 1 + 6P dispatches, P = 5.
2. **Render, per pass:** 9 passes, 45 dispatches (24 indirect), 14 new
   buffers (about 220 KB uploaded), 1 command buffer and 1 wait. Growth or
   banding adds a full pass each. Instance, item and tile tables are
   re-uploaded every frame. The pool is fully re-uploaded after any raster
   change. `read_shared` copies the whole 4 MB target every render,
   whatever the damage.
3. **Measured fixed costs:**
   - a waited command buffer: about 200 µs warm, about 740 µs after 20 ms idle
   - GPU time per dependent pass: 3.4 µs
   - per dispatch inside one pass: 1.5 µs; an indirect dispatch costs 3 µs more
   - per small buffer: 2.2 to 7.8 µs of CPU
   - 4 MB read-back: 161 µs
4. **Cost model:**
   - Rasterize: 147 ms measured (trial 161). The model has about 120 ms
     fixed (82%), under 1 ms proportional to pieces, and a 25 ms per-fill
     gap it does not explain.
   - Render: about 1.0 ms is fixed, which is 21% of the trial's 4.8 ms and
     33% of its 3.0 ms. The rest of the gap (1.0 and 1.4 ms) is attributed
     to GPU wake and clock ramp, which is inferred: back to back the
     whole-surface render takes 2.0 ms.
5. **Sort:** sorting one key takes 190 µs of GPU, against 274 to 321 µs for
   6k to 17k random keys. Keys in place order measured 271 to 831 µs. Only
   25 of the 43 sorted bits vary, but 5 of 6 digits vary. Skipping the
   constant digit saves about 44 to 131 µs. 358 of the 385 glyph piece
   sorts need 2 of their 5 passes, which would save about 92 µs per fill
   (about 35 ms per batch).
6. **Top five places where counts grow:**
   - the per-fill chain, `raster.rs:537-557`
   - the per-fill piece sort, `raster.rs:553`
   - one command buffer and wait per `rasterize()` call, `renderer.rs:643-653`
   - per-fill buffer allocation, `raster.rs:542-547` and more
   - 17 raster passes per fill, `raster.rs:322-386`

## Method

Paths are under `spinext/crates/` and line numbers are at `79462e9`.

Each measuring subcommand ran in a child process with a timeout and all
`MTL_*` variables removed (validation off), alone under the GPU lock,
built release and offline. Figures are medians of 41 timed runs after 5
warm-up runs, except 21 runs for the 100- and 385-fill rasterize rows and
the idle-gap rows. The `metal-timing` rows are 21 runs after 3.

Machine: Apple M1 Max, macOS 26.6.2, **not quiet**. The 1-minute load
average was 4.8 to 9.5 (5-minute 5.7 to 6.5), with WindowServer at about
70% of a core and a Chrome renderer at 50 to 60%; both use the GPU. GPU
figures of the same input differ 2 to 3 times between runs. That is
attributed to GPU clock state (inferred, not controlled).

## 1. Rasterize

### 1a. One fill inside `rasterize_all`

The function is `raster::rasterize_group`, at raster.rs:530-564.
`dispatch()` (metal.rs:172-193) opens a new compute encoder for every
dispatch, so outside the sorter every dispatch is its own pass.

| Step | Source | Passes | Dispatches | Buffers | Uploads |
|---|---|---|---|---|---|
| `PieceKeys::new` + `reserve` | raster.rs:542-543, 164-181 | | | 4 shared (2 of 8 B dropped at once) | |
| `rc` | raster.rs:544, 201-208 | | | 1 | 1 |
| segments | raster.rs:545 | | | 1 | 1 |
| `RasterOut::new` | raster.rs:546, 401-408 | | | 4 | |
| params | raster.rs:547 | | | 1 | 1 |
| count, scan ×3, emit | raster.rs:318-325, 285-314 | 5 | 5 | 3 private + 1 shared | 1 |
| piece sort, lo 30 | raster.rs:553, 619-634 | 1 | 31 (20 indirect) | 0 | 0 |
| reduce (heads, scan ×3, run_starts, run_sums, scan ×3, compact, rows, header) | raster.rs:329-388 | 12 | 12 | 9 | 3 |
| **per fill** | | **18** | **48** | **24** (13 private, 11 shared) | **7** |

After the wait, each fill has 4 read-backs into fresh `Vec`s
(raster.rs:560-563, 425-446). Then `retain` (renderer.rs:311-321) appends
the raster to the pool by copy (pool.rs:74-79) and sets
`pool_buffers = None`. The next render therefore re-uploads the whole pool
(renderer.rs:336-347).

### 1b. Scaling with the number of fills

- Per fill: everything above.
- Per group: 1 command buffer and 1 wait (raster.rs:536, 559). A group is
  consecutive fills whose piece bounds add to at most 2²⁰
  (renderer.rs:683-703).
- Glyph scene: 385 fills and 41,609 pieces form one group. That is 6,930
  passes, 18,480 dispatches, 9,240 buffers, 2,695 uploads and 1,540
  read-backs.
- The sorter's private table and control buffers are shared by every
  fill's sort, so the sorts are serialized.
- `Renderer::rasterize` (renderer.rs:643-653 → raster.rs:568-615) does the
  same work per fill but with 22 buffers, plus 1 command buffer and 1 wait
  per fill.
- Chunked fills (raster.rs:639-774), which neither the Glyph nor the Line
  scene reaches, take per chunk: 2 command buffers, 2 waits, a piece sort,
  a merge sort of all keys merged so far (raster.rs:725) and 2 reduces.

### 1c. What the sorter adds per sort

Source: `spinext-sort/src/metal.rs`.

- **Encoder:** one serial encoder per sort (1024-1065, 1552-1574).
- **Setup:** one direct 1-thread dispatch (1357-1394).
- **Digit passes:** P = ⌈(64 − lo)/8⌉, so 5 for pieces and 6 for render keys.
- **Dispatches per pass: 6.** Count, scan_reduce, scan_down and scatter are
  indirect; scan_chunks (256 threads) and scan_digits (1 thread) are direct
  (1396-1466).
- **Totals:** 31 dispatches (20 indirect) for a piece sort, 37 (24
  indirect) for a render sort.
- **Pipelines:** 7.
- **Buffers:** 4 private ones (table, chunk_totals, digit_totals, control),
  made once and sized for 2²¹ keys (916-919, renderer.rs:101). Nothing is
  allocated per sort.
- **Indirect form:** the setup kernel writes the threadgroup counts into
  `control` (1487-1538).

## 2. Render (`Stages::All`)

### 2a. Per `render()`

The entry point is renderer.rs:761 → `render_stages` at 387-454.

- `validate_render` (762): CPU work, O(instances + groups); not timed
  separately.
- `Damage::of` (389 → model/place.rs:48-101): CPU work, O(box tiles). It
  takes 37 µs for the whole surface at T16, 11 µs for the window at T16,
  and 158 µs for the whole surface at T8. The inferred cause is that TILE
  fields are looked up by name for every tile (place.rs:93-95).
- `frame_tables` (394): 6 µs.
- **Kept between renders:** the target (re-made on a size change), sort
  buffers A and B, and the records (re-made on growth).
- **Pool buffers (336-347):** fully re-made after any raster or release
  (319, 714). On Glyph that is 26,887 entries × 16 B = 430 KB, 7,639 row
  starts and 385 headers.
- **Copy-back:**
  - `read_shared` copies the **whole** 4,096,000-byte target into a fresh
    `Vec`, whatever the damage (439).
  - The damaged tiles are then copied row by row (443-452).

### 2b. Per pass

The pass function is at renderer.rs:466-615.

- **Uploads:**
  - instances: 2223 × 48 B = 107 KB (485)
  - groups (486)
  - params, items (71 KB) and bitmask (492-494)
  - counts (496)
  - segment and composite params (526-530)
  - `given` (kernels.rs:431)
  - ranges: zeros built on the CPU, 32 KB (570)
  - damaged tiles (571)
- **Private scratch:** 3 buffers (495).
- **CPU work:** `place_items` (490), 43 to 47 µs.
- **Passes:**
  - place: 5 (kernels.rs:368-418)
  - given: 1
  - sort: 1 encoder with 37 dispatches
  - segment: 1
  - composite: 1
- **Per pass totals:**
  - 9 passes and 45 dispatches, 24 of them indirect
  - 14 buffers, 11 of them shared uploads, about 220 KB in all
  - 1 command buffer, 1 wait and a counts read-back (601-605)
- **When the pass count grows:**
  - A growth (403-420) re-allocates A, B and the records, then runs a
    second full pass.
  - Each band runs its own full pass (421-430).
  - On Glyph, T16 whole has 16,971 keys and T8 whole has 53,691, so both
    fit the 2¹⁶ start capacity.
- **Rebuilt every frame even when unchanged:** instances, groups, items,
  bitmask, ranges and damaged tiles.

## 3. Measured fixed costs

The kernel is one threadgroup of 32 threads doing one atomic add on a
shared 4 KB buffer that every pass binds. Values in parentheses are a
second run.

| Measurement | Wall (µs) | GPU (µs) | Encode (µs) |
|---|---|---|---|
| empty command buffer | 18.8 (22.7) | 0.04 | |
| 1 pass | 205 (238) | 8.3 | 4.3 |
| 10 passes | 270 | 38.8 | 8.4 |
| 100 passes | 623 (746) | 344 (376) | 44 |
| 1000 passes | 3066 (3376) | 2377 (2287) | 394 |
| 1 pass, 1 dispatch | 218 | 3.8 | 4.8 |
| 1 pass, 10 dispatches | 237 | 17.3 | |
| 1 pass, 100 dispatches | 393 | 152.9 | 14.8 |
| 1 pass, 1000 dispatches | 1902 | 1502 | 115 |
| 100 passes, independent buffers | 441 | 150.1 | |
| 100 indirect passes | 794 | 459 | 59 |
| 1000 indirect passes | 5383 | 4523 | 531 |
| 1 pass, 100 indirect dispatches | 727 | 451 | 30 |
| 1 pass, 1000 indirect dispatches | 5043 | 4470 | 243 |
| 1 dispatch after 20 ms idle | 746 | | |
| 100 command buffers, each waited | 18,591 (20,263) | | |

| Buffers and copy-back | µs |
|---|---|
| create + drop, 16 B or 4 KB, shared or private, one at a time | 7.6 to 7.9 |
| 14 × 4 KB as a batch | 31.3 (2.2 each) |
| create + drop, 1 MB / 16 MB, shared | 5.5 / 14.2 |
| create + drop, 1 MB / 16 MB, private | 3.0 / 3.5 |
| upload, 16 B / 4 KB | 10.7 / 10.8 |
| upload, 1 MB / 16 MB (first touch of new pages) | 91 / 1476 |
| fresh buffer bound and run: added CPU / added GPU per buffer | 2.9 / ≈ 0 |
| 4 MB read-back into a fresh `Vec` / into an existing one | 161 / 127 |
| tile copy-back, whole surface / window | 113 / 27 |
| blit private → shared 4 MB: GPU / command buffer wall | 38 / 272 |
| managed buffer sync + memcpy | 188 |

**Derived overheads:**
- a waited command buffer with work: about 190 to 200 µs warm, about 740 µs
  after 20 ms idle
- an empty command buffer: 19 to 23 µs
- GPU time per dependent pass: 3.4 µs (2.3 µs at 1000)
- per dispatch in one pass, or per independent pass: 1.5 µs
- indirect dispatch: +3.0 µs
- CPU encode per pass: 0.40 to 0.44 µs
- CPU encode per dispatch: 0.12 to 0.15 µs direct, 0.24 to 0.30 µs indirect
- CPU per small buffer: 2.2 to 7.8 µs
- CPU per upload: about 10.7 µs

## 4. Cost model

Glyph scene: 385 fills, 11,693 segments, 41,609 pieces, median fill 56
pieces.

| Measurement | Wall | Thread CPU | Blocked (wall − CPU) |
|---|---|---|---|
| `rasterize_all`, 1 fill | 972 µs | 152 µs | 820 µs |
| 10 fills | 5.05 ms | 0.94 ms | 4.11 ms |
| 100 fills | 41.6 ms | 9.1 ms | 32.5 ms |
| 385 fills (trial: 161 ms) | 146.9 ms | 36.7 ms | 110.3 ms |

- Linear fits: wall ≈ 0.6 ms + 0.38 ms per fill; CPU ≈ 95 µs per fill;
  blocked ≈ 0.54 ms + 0.285 ms per fill.
- One `rasterize` call on the median fill: 628 to 652 µs.
- Piece sort alone: median fill 161 µs (equal to a 1-key 5-pass sort),
  largest fill (3,286 pieces) 217 µs.

**Rasterize, 385 fills batched:**

| Component | Estimate |
|---|---|
| CPU: buffers | 24 × 2.9 µs × 385 = 27 ms |
| CPU: encoding | ≈ 15 µs × 385 = 6 ms |
| CPU: rest | 3 to 4 ms |
| **CPU, measured** | **36.7 ms** |
| GPU: 17 raster passes | 17 × 3.4 µs × 385 = 22 ms |
| GPU: piece sorts | 161 µs × 385 = 62 ms |
| GPU: work proportional to pieces | ≈ 17 ns/piece × 41,609 = 0.7 ms |
| one wait | 0.2 ms |
| **Blocked, modelled / measured** | **≈ 85 ms / 110 ms** |

- **Gap:** about 25 ms (about 65 µs per fill), not explained. It scales
  with the number of fills.
- **Fixed share:** about 82% by the model, about 99% if the gap is
  per-fill overhead.
- **One call per fill:** each call adds a command buffer and a wait (about
  200 µs). The model gives 571 µs per call against 628 to 652 measured.

**Render, Glyph whole surface at T16 (trial: 4.8 ms wall, 2.8 ms GPU):**

| Component | Estimate |
|---|---|
| CPU tables | 0.09 ms |
| buffers and uploads | 0.05 to 0.15 ms |
| encoding | 0.01 ms |
| copy-back (0.16 fixed + 0.11 per damaged pixel) | 0.27 ms |
| **CPU, modelled / measured** | **0.42 to 0.52 ms / 0.81 ms** (gap about 0.3 ms; `validate_render` not timed) |
| wait | 0.2 ms |
| GPU fixed (sort at 1 key + 8 passes) | 0.22 ms |

- GPU work in the interleaved `metal-timing` run: 2.53 ms median (minimum
  0.89). Sampled stages: place 0.43, sort 0.85, segment 0.05, composite
  1.34 ms.
- Model with the trial's GPU time: 0.81 + 0.2 + 2.8 = 3.8 ms against 4.8 ms
  measured, a gap of 1.0 ms.
- The gap is attributed to GPU wake and clock ramp (inferred). Back to back
  the render takes 2.03 to 2.09 ms with 0.81 ms CPU; after 20 ms idle it
  takes 7.3 ms.
- **Fixed share:** about 1.0 ms, or 21%; up to 42% if the gap is counted.
  Back to back it is about 50% of 2.0 ms.

**Render, 640 × 400 window at T16 (trial: 3.0 ms wall, 0.7 ms GPU):**
- Components: tables 0.06 ms, buffers and encoding 0.06 to 0.16 ms,
  copy-back 0.19 ms (0.16 of it is the full-surface read), unexplained CPU
  0.3 ms, wait 0.2 ms, GPU fixed 0.22 ms, GPU work 0.48 ms.
- The model sums to about 1.6 ms against 3.0 ms measured, a gap of 1.4 ms
  (wake or clock, inferred).
- **Fixed share:** about 33%, up to 80% with the gap.
- 31% of the GPU time is fixed: 0.22 of 0.7 ms.
- Back to back the window render took 1.42 ms in one run and 3.92 ms in
  another, after the idle loop.

## 5. The sort at 5k to 17k keys

**Structure:**
- 6 digit passes over bits 21 to 63.
- 37 dispatches, 24 of them indirect.
- Blocks of 1024 keys, so 6 blocks at 5,986 keys and 17 at 16,971.
- The count and scatter dispatches therefore run only 6 to 17 threadgroups
  on 32 cores; each pass is inferred to be latency-bound.

| Keys | Input | 1 pass | 6 passes |
|---|---|---|---|
| 1 | one key | 38 µs | 190 µs |
| 1,000 | random | 48 µs | 244 µs |
| 5,986 | random | 53 µs | 274 µs |
| 5,986 | all equal | 52 µs | 272 µs |
| 5,986 | window keys, place order | 52 µs | 698 µs (2 runs), 271 µs (1 run) |
| 16,971 | random | 60 µs | 321 µs |
| 16,971 | whole-surface keys, place order | 150 µs | 803 to 831 µs |
| 16,971 | the same keys presorted | | 372 to 731 µs |

- **Why it costs what it does:** 59 to 69% of a random-key sort's time is
  already present at one key.
- **Key order:** keys in place order cost up to 2.5 times as much as random
  keys, but the same input measured 271 µs in one run and 698 µs in
  another. The audit could not separate the key distribution from GPU
  clock state.
- **Earlier report:** `spinext/reports/sort.md` (table D2) gives 0.386 ms
  at 2¹⁶ keys, lo 0 (8 passes), and 0.238 ms at lo 28 (5 passes). Below
  about 2¹⁶ keys the time is set by passes, not keys.

**Bits actually used** (KEY layout, `spinext-core/src/layout.rs:429-459`):

| Field | Bits | Width | Values (Glyph, T16) | Bits used |
|---|---|---|---|---|
| ty | 53..63 | 11 | < 50 | 6 |
| tx | 42..52 | 11 | < 80 | 7 |
| k | 22..41 | 20 | < 2,223 | 12 |
| slot | 21 | 1 | constant without clips | 0 |

- **Measured:** 25 of the 43 sorted bits vary (27 at T8, 21 to 23 on Line).
- **Digits:** d0 to d4 all vary and only d5 (bits 61-63) is constant, in
  every frame measured. The fields straddle digit boundaries.
- **Piece keys (lo 30, 5 digits):** 358 of the 385 Glyph fills vary in only
  2 digits. On Line, 72 of 122 vary in 2 and 29 in all 5.

**What skipping constant-digit passes would save (by the model):**
- **Render keys, 6 → 5 passes:** about 44 to 131 µs per sort. The constant
  pass alone measured 52 to 150 µs.
- **If the 25 used bits were contiguous, 4 passes:** about 88 to 262 µs.
  This is a fact about the bits, not a proposal.
- **Piece sort, 5 → 2 passes:** 161 → about 69 µs, saving about 92 µs per
  fill, about 35 ms of the 147 ms batch.

## 6. Places where operation counts grow, ordered by estimated cost on Glyph

1. `raster.rs:537-557`, the per-fill chain. Grows with fills; about 380 µs
   per fill, 147 to 161 ms per batch.
2. `raster.rs:553` and `619-634` → `spinext-sort/src/metal.rs:1024-1065,
   1339-1354`, the per-fill piece sort. 31 dispatches, 161 µs of GPU per
   fill, about 62 ms in all.
3. `renderer.rs:643-653` → `raster.rs:568-615`, one command buffer and wait
   per `rasterize()` call. About 200 to 750 µs per call; 297 ms for 385
   calls in the trial.
4. `raster.rs:542-547, 296-297, 320-321, 342-345, 357, 403-406`, 24 buffer
   allocations per fill. About 70 µs of CPU per fill, about 27 ms in all.
5. `raster.rs:322-386`, 17 dependent passes per fill. About 58 µs of GPU
   per fill, about 22 ms in all.
6. `raster.rs:560-563, 425-446`; `renderer.rs:311-321, 704-707`;
   `pool.rs:74-79`, read-backs and pool append per fill. A few µs per fill.
7. `renderer.rs:336-347`, full pool re-upload after any raster change.
   About 45 µs per render after a change (inferred); O(pool), 430 KB on
   Glyph.
8. `renderer.rs:543, 149-168`, the render sort per pass or band. 37
   dispatches; 190 µs fixed plus 0.08 to 0.64 ms that depends on the keys.
9. `renderer.rs:485-571`, 14 buffers (about 220 KB) per pass, frame or
   band. About 0.05 to 0.15 ms.
10. `renderer.rs:439`, the full 4 MB `read_shared` per render. 161 µs.
11. `renderer.rs:443-452`, the tile copy-back. 113 µs whole, 27 µs window.
12. `renderer.rs:601-605`, one wait per pass or band. About 200 µs.
13. `renderer.rs:490` → `place.rs:245-310`, `place_items`, O(instances) per
    pass. 43 to 47 µs.
14. `renderer.rs:389` → `place.rs:48-101`, `Damage::of`, O(tiles) per
    frame. 37 µs at T16, 158 µs at T8.
15. `kernels.rs:368-493`, 8 non-sort passes per pass. About 27 µs fixed.
    Place work grows with candidates × T (place.metal:117); composite with
    damaged tiles × keys per tile.
16. `renderer.rs:394` → `place.rs:148-206`, `frame_tables`. 6 µs.
17. `renderer.rs:570`, the ranges zeros, O(box tiles). 32 KB.
18. `renderer.rs:403-431`, growth and bands: a full extra pass each. None
    on Glyph.
19. `renderer.rs:365-376, 113-119`, re-allocations on growth. None on
    Glyph.
20. `renderer.rs:689-703`, one wait per group of 2²⁰ pieces' bound. One
    group on Glyph.
21. `raster.rs:665-773`, chunked rasterize: 2 command buffers and 2 waits
    per chunk, and a merge sort of all keys merged so far. None on Glyph or
    Line.
22. `spinext-sort/src/metal.rs:1339-1354`, digit passes. 6 dispatches and
    about 30 µs fixed per pass.

## Confidence

- The 25 ms rasterize gap and the 0.3 ms render CPU gap are not explained.
- The micro-benchmark uses one threadgroup per pass, so it measures pure
  overhead.
- The trial and `metal-timing` run CPU renderers between Metal renders,
  which leaves the GPU idle. The back-to-back render is less than half the
  trial's wall time.

## Not measured

- The cause of the 25 ms (about 65 µs per fill) gap between the rasterize
  model and the measured blocked time.
- The cause of the 0.3 ms gap between the modelled and measured CPU time of
  `render()`.
- `validate_render`'s time on its own.
- GPU clock state (DVFS): it was not controlled or recorded, and the
  attribution of the render wall-time gaps to GPU wake and clock ramp is
  inferred.
- Whether place-order keys are inherently slower to sort than random keys,
  or only appeared so under a lower GPU clock.
- The GPU time of the rasterize command buffer itself (the renderer does
  not expose it; it was inferred as wall minus thread CPU).
- Whether passes of different fills overlap on the GPU within one batched
  command buffer, beyond the sorts serialized by the shared sorter buffers.
- The per-pass GPU cost of passes with many threadgroups (the
  micro-benchmark used one).
- Any measurement on a quiet machine: load averages were 4.8 to 9.5
  throughout.
