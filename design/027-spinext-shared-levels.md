# 027 — Spinext: paths without curves shared across detail levels
Status: In review
Answers: none; amends design/017 ("Levels in the layer", "The API") and
design/018 (section 2 (a), section 3) where "Amendments" says; no
`SPEC.md` rule.

## Summary

**A path with no curve command has the same stored points at every
detail level, yet the retention layer flattens, checks and uploads it
again whenever the level changes. This design lets the layer hold such
a path once, at one fixed level that serves every frame, until the
layer is cleared or a cap in bytes is passed. It is a setting, off by
default; no kernel, no
`SPEC.md` rule, no renderer and no pixel changes, and no existing test
or `bench-second` table changes.**

- **The gain is modest and depends on history** [I, from one-run
  profile shares; section 3]. Paris, 1280 × 800, 71% of paths without
  a curve:

  | Cold crossing | Today | With sharing | Shown by |
  |---|---|---|---|
  | inward | 41.7 ms | about 25 to 31 | the existing kind of block |
  | outward, to paths not shown before | 73.2 | about 59 to 62 | the existing kind of block |
  | outward, to a view shown before, after a zoom in past about 7.5 times home | 73.2 | about 42 to 50 | a new block |

  Tiger gains nothing. Steady, returning and first frames do not
  change. A crossing stays a long frame in every row.
- **Why they are kept.** Retiring shared paths with their level
  would leave only the first two rows. Kept, they serve a zoom out to
  what was shown: at most 5.92 MB on Paris, under a cap of 16 MB (an
  assumption, to be measured) that bounds a client which mints paths.
- **When the third row applies.** It needs a zoom in past about 7.5
  times home (norm 8 from Paris's 1.065); a shallower return is
  already served by the kept level [C, section 3]. That a path shown
  before is found is certain; the milliseconds are not; how often a
  session zooms that deep and comes back is not measured.
- **The cost.** About 150 lines in `spinext-retain`, a setting on the
  demo's `Stage`, a small opt-in timing group, their tests.
- **What ends it:** under 12 ms gained on the third row; any steady
  block slower on a repeated run; any frame's bytes changed.

| Question | Pick |
|---|---|
| Q1. What counts as without curves | no `QuadTo` and no `CubicTo` command |
| Q2. When a shared path is released | at `clear`, when the setting goes off, or out of view over a cap of 16 MB (the figure is assumed) |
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
alone. Marks: [M] measured; [R] read, with file and lines in
`spinext/crates/`; [C] computed or counted; [I] inferred. "Findings
9" is section 9 of `research/spinext-gpu-flattening-findings.md`;
"the review" is `spinext/reports/review-027.md`, whose counts are
used; PF3 is `spinext/reports/second-loop-profile-2.md` (one run).

## Context

- The layer keys flats by (path, level's bits) and refuses a witness
  whose level is not the frame's [R, `spinext-retain/src/layer.rs`
  47-48, 100-121]. At a cold crossing every path in view misses:
  `flatten`, `validate_flat`, `upload_flat` and the layer's inserts.
- Paris: 35,876 of 50,620 paths are curve-free (view A); in view B,
  14,752 of 20,588 [C, Findings 9; the review].
- The cold blocks of `bench-second` clear the layer first: `crossing-in`
  is clear, A, timed B; `crossing-out` is clear, B, timed A [R,
  `spinext-timing/src/workloads/crossing.rs` 18-26, 55-75]. Either
  can find held only what view B shows.
- Lent threads (h3c) are being timed; flattening on the GPU was
  put off (the findings, section 7).

## Goals / Non-goals

Goals: cold crossings shorter on line-heavy scenes, most where a
session returns to what it has shown; every frame's bytes unchanged
for a given level sequence (R46); no existing test edited; memory
bounded. Non-goals: paths with some curves (Q4); flattening ahead of
a crossing; the first preparation; any rule of `spinext-core`.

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
- **Scales, translations, the grid.** Placing reads the level in G2
  alone. Every frame level is a finite power of two [R, `layer.rs`
  517-535, 946], so none equals S.
- **Degenerate paths** are settled by rules that do not read the
  level. **Strokes:** `SPEC.md` has none; a loader's outline is a
  path like any other. **Clipped fills** take R19, not the flat map.
- **A curve flat enough for one segment does not count** (Q1): its n
  grows with the level unless m is exactly 0, which 60 of Paris's
  146,725 curves have [C, the review].
- **A wrong claim cannot break conformance.** Any path flattened at S
  is an R19b flattening at a level G2 accepts; a curved one fails F2.
  Equality with today's frames is the caller's side: it asks for S
  only for curve-free paths.

### 2. The shared map

**Conclusion: keyed by the path alone, owned by no level, filled at
commit, emptied by `take_all_flats`, `forget_all` or switching the
setting off, and thinned to what is in view when over its cap.**

- **The setting.** `Layer::set_shared_levels(&mut self, cap:
  Option<u64>)`, between frames, default `None` (off); `Some` is on,
  with a cap in bytes; `shared_levels(&self) -> Option<u64>`. Off,
  the layer is today's in every count and byte. Going off retires
  every shared flat with the issued value. Going on leaves curve-free
  flats already in a level's map there until that level goes, so such
  a path may be held twice for a while.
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
  `layer.rs` 265-270, 793-800]. Shared flats' counts live in a map of
  their own, `shared_segments`; `flat_segments` and its clear at a
  level change [R, 449] stay as they are. A held ref not last given
  is looked up in both.
- **Release.** `take_all_flats` returns current, kept, shared, then
  retirees; `Stage::clear` calls it, and the window clears on a scene
  reload [R, `demo/frame.rs` 1447-1465; the review].
- **The cap.** At a commit that changes the level, a swap included,
  if the shared sum exceeds the cap, the shared flats that no placed
  miss of that commit names are retired. Every raster misses at such
  a commit, so its placed misses name every path in view: no stamp
  per request. A client that mints paths is bounded as today, within
  one level, plus the cap (or one view, if that is more). A commit under the cap pays one
  comparison; one over it a set of the named flats and a removal per
  flat retired, a few ms at Paris's counts [I, PF3's 6.6 ms for
  50,620 inserts], and those paths are flattened again when next
  shown. **16 MB is an assumption**: it leaves Paris (5.92 MB) whole;
  s3 reports the largest shared sum, and the figure is settled before
  any client but the demo has the setting. **A path's id must name
  one content until `clear`**: today a level change hides a stale one.
- **What is held** [C, the review's counts]: each curve-free path a
  layer has been asked for since its last clear, once. Paris: at most
  5.92 MB. With the bench's two views at levels kept 2, 16.65 MB
  becomes 13.69 (B's 2.95 MB held once, not twice). At levels kept 1
  after A then B: 6.01 MB today, 8.98 with sharing.
- **Counters.** `paths_uploaded` stays the number of `upload_flat`
  calls; `flats_held` and `flat_bytes_held` include shared flats. New:
  `Layer::flats_shared(&self) -> usize`. No new field of `SecondBuilt`
  and no new item of `bench-second`.
- **Lent threads.** h3c is timed without sharing. If both are built,
  a decision amending D-96 makes the estimate for a fresh level the
  number of curved fills (counted at load), and the first loop asks a
  new `Layer::shared_held(path)`.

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

- The inserts' low end counts only the segment counts' 6.6 ms; the
  rest is partly rasters' and stays. `flatten` split by points may
  be high (a line's point costs less than a curve's). One run's shares.
- `crossing-in` avoids the same 14,752 paths: 11 to 14 ms by these
  rows, up to 17 by its own miss of 26.6 ms. Today its timed frame
  also compacts the arena (10.6 MB of holes over 6.0 live); with
  sharing it does not (4.7 over 9.0) [C, the review], so the gain may
  pass 17 ms; s3 reports `arena_log`.
- **When the middle column applies.** The window keeps two levels. By
  `begin_frame`'s rule [R, `layer.rs` 511-535] a zoom in from Paris's
  home (norm 1.065, level 2) and back meets no cold crossing until
  the norm passes 8: from level 8 the kept level 4 serves home [C].
  Past that, a jump home and a smooth zoom out can both cross cold;
  how many paths are then in view depends on the levels passed.
- What stays in every case: the curved paths' miss, and the 22 ms of a
  frame at that view, since every raster misses at a crossing.

### 4. Paths with some curves, first frames, steady frames

- **Paths with some curves: out of scope.** Reusing their end points
  saves 1 to 2 ms [C, Findings 9] and needs a held `FlatPath` as an
  input of `flatten`.
- **First, steady, returning and pan frames:** no change; a zoom frame
  requests every flat once, a search and nothing written.

### 5. The demo and the timing group

- `Stage::set_shared_levels(cap)`, set on the layer of every renderer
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
  setting from one constant of the module: `None` in step s2,
  `Some(16 MB)` in s3, so `compare` judges the two builds on the same
  blocks. Checks compare `metal` with `simd`, as in `bench-second`.
- `bench-second` and every other stage keep the setting off. The
  window turns it on after s3 passes.

### Amendments

- design/017 "Levels in the layer", "Paths stay while current": add
  "a shared path (design/027) stays until the layer is cleared or
  its cap retires it". "The API": `take_all_flats`' order.
- design/018 section 2 (a), "The layer": the shared map beside the two
  level maps. Section 3: a witness at S has its own entry.
- design/012 and design/015: nothing.

## Steps

Each: tests first (their own agent), then the build; `check.sh fast`
every stage 0; one mutation of the builder's own caught and restored.

| Step | Does | Must pass |
|---|---|---|
| s0 | `spinext-retain`: the setting, the two maps, `request_flat_shared`, the third sum, the cap, `flats_shared` | new `flat_layer_shared.rs`, with: under a small cap, a client that mints new curve-free paths at each of many level changes never holds, after a commit, more shared bytes than the cap or one level's minting, whichever is more; every existing test of the crate unedited |
| s1 | The demo: the setting, the request by command kind, the refusal | frames, raster hashes and `SecondBuilt` less the flat counts equal with the setting on and off, on `cpu`, `simd` and `metal`, on the snippet and on Tiger and Paris where present; every existing test unedited |
| s2 | Group `shared-levels`, constant `None` | its checks pass; its items equal `bench-second`'s for the kinds they share |
| s3 | Constant `Some(16 MB)`; `compare s2 s3 --blocks shared-levels,bench-second`, 16 a side; the window; report | "Predictions"; `paths_uploaded` of the timed frames equal to counts from the loaded scene (Paris: `out-seen` 14,744, `in-cold` about 5,840, `out-cold` about 35,860 [C]) |

## Predictions

| Row, Paris 1280 × 800, `frame_wall` | Predicted | False if |
|---|---|---|
| `out-seen` | 24 to 31 ms less | under 12 ms less, or not established |
| `in-cold` | 11 to 17 ms less | under 5 ms less, or not established |
| `out-cold` | 11 to 14 ms less | under 5 ms less, or not established |
| `zoom`; every `bench-second` block; Tiger | no verdict | slower, established and repeated (D-66) |
| Bytes of every check frame | equal | any difference |
| `flat_bytes_held` after `out-seen`'s B frame | 8.98 MB | off by more than 1% |
| Flats retired by the cap in the group | none | any |

A failed first row ends the design: the setting is removed. A failed
second or third row with the first held stops for the owner.

## Testing plan

- **New, s0:** one upload serves three levels; a witness not at S
  refused; a level change at levels kept 1 and 2 leaves shared flats,
  their counts and their bytes (`flat_bytes_held` against the
  renderer's own sum); a closure that requests two shared paths, held
  over a level change, and places the first; the two entries in one
  frame; going off retires all; `take_all_flats`' order; a scene of
  lines only; the cap (over it at a level change and at a swap, only
  the flats placed in that commit stay; under it, or with no level
  change, none goes; the minting client of s0's row).
- **New, s1:** equality across the setting (above); the refusal, by a
  unit test of the closure's helper (in the demo M = L, so the branch
  is never taken there); a model of the flat counts on the snippet's
  level sequence with sharing on.
- **Existing tests that must change: none.** The setting is off in
  every layer and stage they build and in `bench-second`;
  `SecondBuilt` and the items of `bench-second` gain nothing;
  `request_flat_checked` is untouched. No line of old behaviour
  changes: shared counts and bytes live beside the old ones.
- **Protected files:** none touched; `spinext-core` is not edited.

## Portability notes

Section 1 is R19b's and holds on any backend. The shared map is layer
policy (`spinext-retain`), as levels are; a Vulkan renderer sees fewer
uploads and nothing else. Forma is untouched.

## Alternatives considered

- **Not building it.** The cold blocks alone (11 to 14 ms) would not
  earn it; the case is the deep zoom that returns. Q7 is the guard.
- **Retire shared paths with their level, or one change later:** only
  the cold rows' gain; nothing for a zoom out from deep.
- **No cap:** right for the demo only (fixed scenes, a clear on a
  scene change); edited text and animated outlines mint paths.
- **Sharing on in `bench-second`:** its tables would stop being
  comparable with those before, and four test sites would change.
- **Copy end points from the held level:** 1 to 2 ms (Findings 9).

## Open questions introduced

None. (The cap answers the bound for clients that mint paths.)

## Questions for the owner

The table of the Summary, with what each pick gives up:

- **Q2.** Up to 5.92 MB on Paris held until `clear`. The cap's 16 MB
  is assumed, not measured; a scene with more than that in curve-free
  paths pays the cap's commit at deep crossings.
- **Q3.** The gain is seen only in the new group; the window gets it
  after the judged run, not before.
- **Q6.** Building before h3c's verdict is safe for bytes, but each
  gain would then be measured beside the other.
- **Q7.** 12 ms is half the low figure of the row it is built for.

## What approval covers

Steps s0 to s3 as written; the amendments' wording; the predictions
and what ends the design; the cap's rule, with its figure open. Not:
the setting's default elsewhere, any change to `SPEC.md`, any cap on
flats that are not shared.

## Not known

- How each miss row splits between per-path and per-point cost, and so
  where in its range each gain falls.
- How often a session zooms in past 7.5 times home and comes back.
- What cap suits a scene larger than Paris.
- Whether Tiger, strokes outlined, has a curve-free fill.
- What the arena's compaction does with 5.9 MB always live [R,
  `spinext-metal/src/flat.rs` 374-378]: less often, more moved.
- h3c's verdict.
