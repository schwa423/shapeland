# 027 — Spinext: paths without curves shared across detail levels
Status: Draft
Answers: none; amends design/017 ("Levels in the layer", "The API") and
design/018 (section 2 (a), section 3) where "Amendments" says; no
`SPEC.md` rule.

## Summary

**A path with no curve command has the same stored points at every
detail level, yet the retention layer flattens, checks and uploads it
again whenever the level changes. This design lets the layer hold such
a path once, at one fixed level that serves every frame, until the
layer is cleared. It is a setting, off by default; no kernel, no
`SPEC.md` rule, no renderer and no pixel changes, and no existing test
or `bench-second` table changes.**

- **The gain is modest and depends on history** [I, from one-run
  profile shares; section 3]. Paris, 1280 × 800, 71% of paths without
  a curve:

  | Cold crossing | Today | With sharing | Shown by |
  |---|---|---|---|
  | inward | 41.7 ms | about 25 to 31 | the existing kind of block |
  | outward, to paths not shown before | 73.2 | about 59 to 62 | the existing kind of block |
  | outward, to a view shown before | 73.2 | about 42 to 49 | a new block |

  Tiger gains nothing. Steady, returning and first frames do not
  change. A crossing stays a long frame in every row.
- **Why "until cleared".** Retiring shared paths with their level
  would leave only the first two rows. Keeping them is what serves a
  user who zooms in and comes back out: at most 5.92 MB on Paris.
- **How sure.** That a path shown before is found is certain; the
  milliseconds are not, and how often a real session zooms out to
  what it has shown is a judgement (the common case for a map opened
  at its home view), not a measurement.
- **The cost.** About 150 lines in `spinext-retain`, a setting on the
  demo's `Stage`, a small opt-in timing group, their tests.
- **What ends it:** under 12 ms gained on the third row; any steady
  block slower on a repeated run; any frame's bytes changed.

| Question | Pick |
|---|---|
| Q1. What counts as without curves | no `QuadTo` and no `CubicTo` command |
| Q2. When a shared path is released | at `clear`, or when the setting goes off; no cap now (OQ below) |
| Q3. Where it is on | the new group, for the judged run; then the window; `bench-second` stays off |
| Q4. Paths with some curves | out of scope: 1 to 2 ms |
| Q5. The fixed level | `f64::MAX`, a constant of `spinext-retain` |
| Q6. Order with lent threads (h3c) | after h3c's verdict |
| Q7. The stop | 12 ms on the outward crossing to a view shown before |

## Terms

design/017's and design/018's terms are used as defined there. Added:
**curve-free path**, one with no `QuadTo` or `CubicTo` command;
**shared level** S, the f64 `f64::MAX`; **shared flat**, a curve-free
path flattened at S and held in the **shared map**, keyed by the path
alone. Marks: [M] measured, with its table; [R] read, with file and
lines in `spinext/crates/` or a section; [C] computed or counted; [I]
inferred. "Findings 9" is section 9 of
`research/spinext-gpu-flattening-findings.md`; "the review" is
`spinext/reports/review-027.md`, whose counts of Paris's views are
used; PF3 is `spinext/reports/second-loop-profile-2.md` (one-run
profile shares).

## Context

- The layer keys flats by (path, level's bits) and refuses a witness
  whose level is not the frame's [R, `spinext-retain/src/layer.rs`
  47-48, 100-121]. At a cold crossing every path in view misses:
  `flatten`, `validate_flat`, `upload_flat` and the layer's inserts.
- Paris: 35,876 of 50,620 paths are curve-free (view A); in view B,
  14,752 of 20,588 [C, Findings 9; the review].
- The cold blocks of `bench-second` clear the layer first: `crossing-in`
  is clear, A, timed B; `crossing-out` is clear, B, timed A [R,
  `spinext-timing/src/workloads/crossing.rs` 18-26, 55-75;
  `demo/frame.rs` 1447-1465]. Either can find held only what view B
  shows.
- Lent threads (h3c) are being timed; flattening on the GPU was
  studied and put off (the findings, section 7).

## Goals / Non-goals

Goals: cold crossings shorter on line-heavy scenes, most where a
session returns to what it has shown; every frame's bytes unchanged
for a given level sequence (R46); no existing test edited; memory
stated. Non-goals: paths with some curves (Q4); flattening ahead of a
crossing; budgets for flats; the first preparation; any kernel or any
rule of `spinext-core`.

## Design

### 1. Why it is exact

**Conclusion: for a curve-free path, `flatten(path, rule, s)` returns
the same points, ends, box, origin, exponent and Q for every finite
s > 0, and `place` gives the same answer under S as under a frame's
level once the caller keeps G2's refusal. Only the `level` field
differs.**

Against R19b [R, `SPEC.md` 241-349; `spinext-core/src/flat.rs`
238-442, 476, 678, 756-775]:

| Rule | Reads the level | For a curve-free path |
|---|---|---|
| F1 | s finite and positive | S passes |
| F2 | only in r = sqrt((m·s)·K), per curve | no curve, so no r and no count; stored vertices are the `MoveTo` and `LineTo` points; the 2^20 limit on stored segments is the same number |
| F3 to F6 | no | box, origin, half-extent, exponent, stored points from the commands' points |
| G1, G3 to G7, the vertex rule | no | the same checks and integers on the same figures; G5 and G6 are checked by themselves, so no sum relies on G2 |
| G2 | ‖M‖_F ≤ s | under S it refuses only a norm that is not finite; the caller keeps today's refusal (below) |

- **G2 under S.** A request whose ‖M‖_F exceeds the frame's level is
  refused today and takes R19 [R, design/017 "Levels in the layer"].
  So, after `place_figures` succeeds, the caller refuses a shared fill
  that is not empty and whose ‖M‖_F exceeds the frame's level. (An
  empty path passes after G1 alone, today and here.)
- **Scales, translations, the grid, caps on levels.** Placing reads
  the level in G2 alone. Every frame level is a finite power of two
  [R, `layer.rs` 517-535, 946], so none equals S. A curve-free path
  cannot fail F2 at any level.
- **Degenerate paths** (empty, one `MoveTo`, h = 0, single-vertex
  subpaths, zero-length segments) are settled by rules that do not
  read the level. **Strokes:** `SPEC.md` has none; a loader's outline
  is a path and qualifies when it has no curve. **Clipped fills** take
  R19 and never reach the flat map.
- **A curve flat enough for one segment does not count** (Q1): its n
  is 1 at this level and more at a higher one unless m is exactly 0.
  Paris has 60 such curves in 146,725 [C, the review], so leaving
  them out costs nothing.
- **A wrong claim cannot break conformance.** The layer knows a shared
  flat by its witness's level, S. Any path flattened at S is an R19b
  flattening at a level G2 accepts; a curved one fails F2 or is
  conformant with more segments. Equality with today's frames is the
  caller's side: it asks for S only for curve-free paths.

### 2. The shared map

**Conclusion: keyed by the path alone, owned by no level, filled at
commit, emptied only by `take_all_flats`, `forget_all` or switching
the setting off.**

- **The setting.** `Layer::set_shared_levels(&mut self, on: bool)`,
  between frames, default off; `shared_levels(&self) -> bool`. Off,
  the layer is today's in every count and byte. Going off retires
  every shared flat with the issued value. Going on leaves curve-free
  flats already in a level's map there until that level goes, so such
  a path may be held twice for a while. A setting, not held state.
- **The request.** `Flats::request_flat_shared(path, make: impl
  FnOnce() -> Result<CheckedFlat, E>)`: a hit in the shared map, else
  in the frame's uploads, else `make()`; a witness whose level is not
  S, bit for bit, is refused with `Error::InvalidFlatPath`.
  `request_flat_checked` stays as it is. With the setting off the new
  entry panics. A pending upload is a hit only for the entry that made
  it; asked through the other entry in the same frame, it panics.
- **The map.** `BTreeMap<u64, (FlatId, FlatFigures)>`; a tree, as the
  level maps are (hash maps there made the zoom frame 14% slower [M,
  `second-loop-speedups.md` q4]). The layer keeps a third sum of
  `flat_bytes` over it, each term the renderer's value at upload [R,
  `layer.rs` 265-270, 793-800]. Shared flats' counts live in
  `flat_segments` with the others; a level change at levels kept 1
  removes only the retired level's entries, where today it clears the
  map [R, 449].
- **Release.** `take_all_flats` returns current, kept, shared, then
  retirees; `Stage::clear` calls it, and the window clears on a scene
  reload [R, `demo/frame.rs` 1447-1465; the review].
- **What is held** [C, the review's counts]: each curve-free path a
  layer has been asked for since its last clear, once. Paris: at most
  5.92 MB. With the bench's two views at levels kept 2, 16.65 MB
  becomes 13.69 (B's 2.95 MB held once, not twice). At levels kept 1
  after A then B: 6.01 MB today, 8.98 with sharing. A client that
  mints new curve-free paths without end grows without bound; today
  that holds within one level and a level change drops them (Q2).
- **Counters.** `paths_uploaded` stays the number of `upload_flat`
  calls; `flats_held` and `flat_bytes_held` include shared flats. New:
  `Layer::flats_shared(&self) -> usize`. No new field of `SecondBuilt`
  and no new item of `bench-second`.
- **Kept and fresh** mean what they did. At a fresh level the misses
  are the paths with a curve and the curve-free ones not yet shared.
- **Lent threads.** h3c is timed without sharing and nothing here
  touches its table. If both are built, a decision amending D-96
  makes the estimate for a fresh level the number of curved fills
  (counted at load), and the first loop asks a new
  `Layer::shared_held(path)`. Threads then have 29% of Paris's paths
  to flatten where a view was shown before, 71% where it was not.

### 3. What the crossing frame still pays

**Conclusion: where every curve-free path in view is held, 24 to 31 ms
of the dearer Paris crossing's 48.9 ms of miss goes. Where only view
B's are held, 11 to 14 ms goes.**

Paris 1280 × 800: `crossing-out` 73.16 ms, `frame_cpu` 67.73;
`crossing-back-out` 22.17 and 18.85; `crossing-in` 41.68 [M,
`019-bench`, side B]. Rows of the miss [M shares, I ms, PF3], split by
the curve-free share by points and by commands:

| Row | Today | Goes, all 35,876 held | Goes, B's 14,752 held |
|---|---|---|---|
| `flatten` | 20.5 | 11.2 to 15.1 | 5.6 to 7.6 |
| `upload_flat` | 10.8 | 5.9 to 7.7 | 2.9 to 3.1 |
| `validate_flat` | 3.2 | 1.8 | 0.9 |
| the layer's inserts | 9.7 | 4.7 to 6.9 | 1.9 to 2.8 |
| not in a row | 4.7 | not claimed | not claimed |
| **Sum** | 48.9 | **23.6 to 31.5** | **11.3 to 14.4** |

- The inserts' low end counts only `flat_segments`' 6.6 ms; the rest
  of that row is partly rasters' and stays. `flatten` split by points
  charges a line's point what a curve's costs, so its figures may be
  high. PF3's shares are one run's.
- `crossing-in` avoids the same 14,752 paths: 11 to 14 ms by these
  rows, up to 17 by its own miss of 26.6 ms.
- What stays in every case: the curved paths' miss, and the 22 ms of a
  frame at that view (rasters, placing, tables, the flush), since
  every raster misses at a crossing.

### 4. Paths with some curves, first frames, steady frames

- **Paths with some curves: out of scope.** Paris's 14,744 hold
  258,422 end points equal at every level [C, Findings 9]; reusing
  them saves under 1 to 2 ms and needs a held `FlatPath` as an input
  of `flatten`.
- **First frame:** unchanged; every path is flattened once.
- **Steady, returning and pan frames:** no flattening today or after.
  A zoom frame requests every flat once: a search of a smaller tree,
  nothing written. Expected no measurable change.

### 5. The demo and the timing group

- `Stage::set_shared_levels(on)`, set on the layer of every renderer
  the stage switches to, as `set_levels_kept` is. With it on,
  `build_frame_second` requests a curve-free fill by
  `request_flat_shared` with `CheckedFlat::new(flatten(path, rule,
  S))` and applies section 1's refusal; any other fill takes today's
  call [R, `demo/frame.rs` 1067-1069]. Which fills are curve-free is
  found once, at load. The raster key keeps the frame's level.
- **Group `shared-levels`**, opt-in, Paris and Tiger at 1280 × 800,
  levels kept 1, its own module and kinds (no new `SecondKind`):
  `in-cold` (clear, A; timed B), `out-cold` (clear, B; timed A),
  `out-seen` (clear, A, B; timed A) and `zoom`. Its stages take the
  setting from one constant of the module: false in step s2, true in
  step s3, so `compare` judges the two builds on the same blocks.
  Each block's check compares `metal` with `simd` under the same
  setting, as `bench-second` does.
- `bench-second` and every other stage keep the setting off. The
  window turns it on after s3 passes.

### Amendments

- design/017 "Levels in the layer", "Paths stay while current": add
  "a shared path (design/027) stays until the layer is cleared".
  "The API": the flat map's key and `take_all_flats`' order.
- design/018 section 2 (a), "The layer": the shared map beside the two
  level maps. Section 3: a witness at S has its own entry.
- design/012 and design/015: nothing.

## Steps

Each: tests first (their own agent), then the build; `check.sh fast`
every stage 0; one mutation of the builder's own caught and restored.

| Step | Does | Must pass |
|---|---|---|
| s0 | `spinext-retain`: the setting, the map, `request_flat_shared`, the third sum, `flats_shared` | new `flat_layer_shared.rs`; every existing test of the crate unedited |
| s1 | The demo: the setting, the request by command kind, the refusal | frames, raster hashes and `SecondBuilt` less the flat counts equal with the setting on and off, on `cpu`, `simd` and `metal`, on the snippet and on Tiger and Paris where present; every existing test unedited |
| s2 | Group `shared-levels`, constant false | its checks pass; its items equal `bench-second`'s for the kinds they share |
| s3 | Constant true; `compare s2 s3 --blocks shared-levels,bench-second`, 16 a side; the window; report | "Predictions"; `paths_uploaded` of the timed frames equal to counts from the loaded scene (Paris: `out-seen` 14,744, `in-cold` about 5,840, `out-cold` about 35,860 [C]) |

## Predictions

| Row, Paris 1280 × 800, `frame_wall` | Predicted | False if |
|---|---|---|
| `out-seen` | 24 to 31 ms less | under 12 ms less, or not established |
| `in-cold` | 11 to 17 ms less | under 5 ms less, or not established |
| `out-cold` | 11 to 14 ms less | under 5 ms less, or not established |
| `zoom`; every `bench-second` block; Tiger | no verdict | slower, established and repeated (D-66) |
| Bytes of every check frame | equal | any difference |
| `flat_bytes_held` after `out-seen`'s B frame | 8.98 MB | off by more than 1% |

A failed first row ends the design: the setting is removed. A failed
second or third row with the first held stops for the owner.

## Testing plan

- **New, s0:** one upload serves three levels; a witness not at S
  refused; a level change at levels kept 1 and 2 leaves shared flats,
  their counts and their bytes (`flat_bytes_held` against the
  renderer's own sum); a closure that requests two shared paths, held
  over a level change, and places the first; the two entries in one
  frame; going off retires all; `take_all_flats`' order; a scene of
  lines only.
- **New, s1:** equality across the setting (above); the refusal, by a
  unit test of the closure's helper (in the demo M = L, so the branch
  is never taken there); a model of the flat counts on the snippet's
  level sequence with sharing on.
- **Existing tests that must change: none.** The setting is off in
  every layer and stage they build and in `bench-second`;
  `SecondBuilt` and the items of `bench-second` gain nothing;
  `request_flat_checked` is untouched. The one changed line of old
  behaviour (`flat_segments` at a level change) removes the same
  entries while the shared map is empty, and `flat_layer.rs` and
  `flat_layer_kept.rs` hold it.
- **Protected files:** none touched. No kernel, model or `SPEC.md`
  line; `spinext-core` is not edited.

## Portability notes

Section 1 is R19b's and holds on any backend. The shared map is layer
policy (`spinext-retain`), as levels are; a Vulkan renderer sees fewer
uploads and nothing else. Forma is untouched.

## Alternatives considered

- **Not building it.** The cold blocks alone (11 to 14 ms) would not
  earn the change; the case for it is the session that returns, which
  no committed table shows. Close: Q7's stop is the guard.
- **Retire shared paths with their level, or one change later:** only
  the cold rows' gain; nothing for a zoom out after a zoom in of more
  than two levels.
- **Sharing on in `bench-second`:** its tables would stop being
  comparable with those before, and four test sites would change.
- **Copy end points from the held level, or patch the arena on the
  GPU:** 1 to 2 ms (Findings 9).
- **Trust a flag from the caller** in place of the witness's level: a
  wrong flag would give bytes no rule describes.

## Open questions introduced

- **A bound on shared flats for clients that mint paths.** The demo's
  scenes are fixed, so the bound is the scene. A real client needs a
  cap or a rule of use before the setting is on for it.

## Questions for the owner

The table of the Summary, with what each pick gives up:

- **Q2.** Never released but by `clear`: up to 5.92 MB on Paris held
  for good, and no bound for a client that mints paths (the OQ). A cap
  now would be a policy flats do not have.
- **Q3.** With `bench-second` off, the gain is seen only in the new
  group; the window gets it after the judged run, not before.
- **Q6.** Building before h3c's verdict is safe for bytes; the judged
  gain of either would then be measured beside the other.
- **Q7.** 12 ms is half the low figure of the row the design is built
  for. A stop on the cold rows alone would be 5 ms.

## What approval covers

Steps s0 to s3 as written; the amendments' wording; the predictions
and what ends the design. Not: the setting's default elsewhere, any
change to `SPEC.md`, any cap on flats.

## Not known

- How each miss row splits between per-path and per-point cost, and so
  where in its range each gain falls.
- How often a session crosses outward to what it has shown.
- Whether Tiger's scene, strokes outlined, has a curve-free fill (its
  file has none).
- What the arena's compaction does with 5.9 MB always live: it runs
  when holes exceed live words [R, `spinext-metal/src/flat.rs`
  374-378], so less often, moving more each time.
- h3c's verdict.
