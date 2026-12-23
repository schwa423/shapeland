# 027 — Spinext: paths without curves shared across detail levels
Status: Draft
Answers: none; amends design/017 ("Levels in the layer") and design/018
(section 2 (a) and (b), D-96) where "Amendments" says; no `SPEC.md` rule.

## Summary

**A path with no curve command has the same stored points at every
detail level, yet the retention layer flattens, checks and uploads it
again whenever the level changes. This design lets the layer hold such
a path once, at one fixed level that serves every frame, in a map no
level owns. No kernel, no `SPEC.md` rule, no renderer and no pixel
changes; it is a setting, off by default, so no existing layer or demo
test changes.**

- **The gain** [I, from `research/spinext-gpu-flattening-findings.md`
  section 9]: on Paris 70.9% of the paths have no curve. A cold
  crossing at 1280 × 800 goes from 73.2 to about 42 to 47 ms (out) and
  from 41.7 to about 25 to 28 ms (in). Tiger gains nothing. Steady,
  returning and first frames do not change. With two levels held, 5.6
  MB less arena on Paris.
- **The cost.** About 150 lines in `spinext-retain`, a setting on the
  demo's `Stage`, one new item in `runs.tsv`. Shared paths may be held
  one level change longer than today (Q2), at most 5.6 MB on Paris.
- **Why it is exact.** R19b reads the level in two places: a curve's
  segment count (F2) and the refusal G2. A path without a curve has no
  count to take, and the fixed level is one G2 never refuses. Section 1.
- **What ends it:** a judged gain under 15 ms on Paris `crossing-out`,
  any steady block established slower, or any frame's bytes changed.

| Question | Pick |
|---|---|
| Q1. What counts as without curves | no `QuadTo` and no `CubicTo` command; a curve that is straight does not count |
| Q2. When a shared path is retired | at a level change that retires flats, if it was not requested since the retirement before; so it outlives one level change |
| Q3. On by default | no: a setting, on in the window and in the `bench-second` blocks; the default is a later decision |
| Q4. Paths with some curves | out of scope: 1 to 2 ms on Paris for a change to `flatten`'s interface |
| Q5. The fixed level | `f64::MAX`, a constant of `spinext-retain`; nothing in `SPEC.md` |
| Q6. Order with lent threads (h3c) | built after h3c's verdict; if h3c is merged, its first loop asks the shared map |

## Terms

design/017's and design/018's terms are used as defined there. Added:
**curve-free path**, one with no `QuadTo` or `CubicTo` command;
**shared level** S, the f64 `f64::MAX`; **shared flat**, a curve-free
path flattened at S and held in the **shared map**, keyed by the path
alone; **retiring commit**, a successful commit that retires a level's
flats (every level change at levels kept 1, a change to a third level
at levels kept 2). Marks: [M] measured, with its table; [R] read, with
file and lines in `spinext/crates/` or a section; [C] computed; [I]
inferred. "Findings 9" is section 9 of
`research/spinext-gpu-flattening-findings.md`; PF3 is
`spinext/reports/second-loop-profile-2.md` (one-run profile shares).

## Context

- The layer keys flats by (path, level's bits) and refuses a witness
  whose level is not the frame's [R, `spinext-retain/src/layer.rs`
  47-48, 100-121]. At a cold crossing every path in view misses:
  `flatten`, `validate_flat`, `upload_flat` and the layer's inserts,
  44.2 ms of rows on the dearer Paris frame [M shares, I ms, PF3].
- Paris: 35,876 of 50,620 paths are curve-free, with 73.5% of the
  commands and 54.8% of the stored points at level 2 [M, Findings 9].
- Lent threads (h3c) are being timed; flattening on the GPU was
  studied and put off (the findings, section 7).

## Goals / Non-goals

Goals: cold crossings shorter on line-heavy scenes; every frame's
bytes unchanged for a given level sequence (R46); no existing test
edited while the setting is off; memory bounded and stated.
Non-goals: paths with some curves (Q4); flattening ahead of a
crossing; budgets for flats; the first preparation; any kernel or any
rule of `spinext-core`.

## Design

### 1. Why it is exact

**Conclusion: for a curve-free path, `flatten(path, rule, s)` returns
the same points, ends, box, origin, exponent and Q for every finite
s > 0, and `place` gives the same answer under S as under any frame's
level. Only the `level` field differs, and nothing but G2 reads it.**

Against R19b, rule by rule [R, `SPEC.md` 241-349;
`spinext-core/src/flat.rs` 238-440, 476, 678, 773]:

| Rule | Reads the level | For a curve-free path |
|---|---|---|
| F1 | s finite and positive | S passes, as every frame level does |
| F2 | only in r = sqrt((m·s)·K), per curve | no curve, so no r, no count, no "too many segments" from a curve; stored vertices are the `MoveTo` and `LineTo` points; the 2^20 limit on stored segments is the same number |
| F3 to F5 | no | box, origin, half-extent, exponent from the commands' points |
| F6 | no | each stored point is rnd((v − o)·2^−e), clamped |
| G1, G3 to G7 | no | the same checks on the same figures |
| G2 | ‖M‖_F ≤ s | never refuses under S; the caller keeps today's refusal (below) |
| The vertex rule | no | integers from A, C and the stored points |

At the extremes:

- **G2 under S.** A request whose ‖M‖_F exceeds the frame's level is
  refused by G2 today and takes R19 [R, design/017 "Levels in the
  layer"]; under S it would be placed. So the caller refuses a shared
  fill whose norm exceeds the frame's level, as G2 would (section 5).
- **Scales, translations, the grid.** Placing reads the level in G2
  alone; origin and exponent are F4 and F5, from the box. A fill
  refused by G3 to G7 is refused alike and takes R19 alike.
- **Caps on levels.** Every frame level is a finite power of two [R,
  `layer.rs` 517-535, 946], below S. A curved path at a very high
  level fails F2; a curve-free path cannot, at any level.
- **Degenerate paths.** An empty path has no stored vertices at any
  level; single-vertex subpaths are dropped and zero-length segments
  kept by rules that do not read the level (R22, "Placing").
- **Strokes.** `SPEC.md` has none; a loader's outline is a path and
  qualifies when it has no curve. **Clipped fills** take R19 on the
  CPU and never reach the flat map.
- **A curve flat enough for one segment does not count** (Q1). Its n
  is max(1, ⌈sqrt((m·s)·K)⌉): 1 at this level, more at a higher one
  unless m is exactly 0. Curves with m = 0 are left out: finding them
  needs F2's arithmetic, and Paris's number of them is not counted.
- **A wrong claim cannot break conformance.** The layer knows a shared
  flat by its witness's level, S. Any path flattened at S is an R19b
  flattening at a level G2 accepts: a curved one fails F2 or is
  conformant with more segments. Equality with today's frames is the
  caller's side: it asks for S only for curve-free paths.

### 2. The key and the life of a shared flat

**Conclusion: the shared map is keyed by the path alone and belongs to
no level. A shared flat is uploaded once, counted where flats are
counted, and retired at a retiring commit if no frame requested it
since the retiring commit before.**

- **The setting.** `Layer::set_shared_levels(&mut self, on: bool)`,
  between frames, default off; `shared_levels(&self) -> bool`. Off, the
  layer is today's in every count and byte. Going off retires every
  shared flat with the issued value, as `set_levels_kept(1)` does for
  a kept level. A setting, not held state: `forget_all` and
  `take_all_flats` leave it.
- **The request.** `Flats::request_flat_shared(path, make: impl
  FnOnce() -> Result<CheckedFlat, E>)`: a hit in the shared map, else
  in the frame's uploads, else `make()`; a witness whose level is not
  S, bit for bit, is refused with `Error::InvalidFlatPath`, the mirror
  of `request_flat_checked`'s check [R, `layer.rs` 100-114], which
  stays as it is. With the setting off it panics. The caller chooses
  the entry by the path's commands; one path always takes one entry.
- **The map.** `BTreeMap<u64, (FlatId, FlatFigures, u64)>`: the flat,
  its figures and the serial of the last retiring commit before its
  last request. A tree, as the level maps are: hash maps there made the
  zoom frame 14% slower [M, `second-loop-speedups.md` q4]. A hit
  writes the serial: one store a request.
- **Retirement** (Q2). At a retiring commit with serial k, a shared
  flat whose stored serial is below k − 1 is retired with the issued
  value and released by `release_due_flat`; the frame's own shared
  requests carry k (known from `begin_frame`; after an abandoned frame
  a flat may carry a serial one too high, and lives one change longer).
  A swap to the kept level retires nothing.
  - *Why one change of grace:* at levels kept 1 the cold blocks draw
    A, B, A. Retiring at once would drop at B every shared path B does
    not show (30,028 of A's paths are culled there [M, `019-bench`
    `runs.tsv`]) and the frame back at A would gain only on B's
    20,592.
  - *What is held* [I, the rule]: the level maps as today, without the
    curve-free paths, plus one copy of each curve-free path requested
    since the retiring commit before last. On Paris at most 5.6 MB of
    shared points [C, 700,462 points at 8 bytes]. At levels kept 2
    that is less than today (two copies become one); at levels kept 1
    it can be up to 5.6 MB more than today at view B.
- **Budgets and eviction.** Flats have none today [R, design/017,
  "Paths stay while current"]; none is added.
- **Counters.** `paths_uploaded` counts every upload of the frame,
  shared ones included, so it stays the number of `upload_flat` calls.
  `flats_held`, `flat_bytes_held` and `flats_released` include shared
  flats; `take_all_flats` returns current, kept, shared, then retirees.
  New: `Layer::flats_shared(&self) -> usize`, and the item
  `flats_shared_{v}` beside `flats_held_{v}` in `bench-second`.
- **Kept and fresh** mean what they did for the level maps. At a
  fresh level the misses are now the paths with a curve and the
  curve-free ones not yet shared, not every path.
- **Lent threads (D-96, h3b, h3c).** D-96 takes the threaded path when
  the level is fresh or the previous frame flattened 256 paths or
  more, and h3b lets a fresh frame skip its lookups [R,
  `spinext/steps/h3b.md`]. With sharing on, the first loop asks the
  shared map for curve-free paths and collects only misses; the
  threshold of 256 on the collected count stands. h3c is timed without
  sharing and its table is not touched by this design. If both are
  built, threads flatten 29% of Paris's paths, and their gain is
  judged again in step s3.

### 3. What the crossing frame still pays

**Conclusion: of the dearer Paris crossing's 48.9 ms of miss, 25.8 to
31.5 ms goes and 17 to 23 ms stays, on top of the 22.2 ms a frame at
that view costs with its level held.**

Paris 1280 × 800 `crossing-out`: 73.16 ms, `frame_cpu` 67.73;
`crossing-back-out` 22.17 and 18.85 [M, `019-bench`, side B]. Rows of
the miss [M shares, I ms, PF3], split by the curve-free share (by
points 54.8%, by commands 73.5%, by paths 70.9%) [I, Findings 9]:

| Row | Today | Goes | Stays, and why |
|---|---|---|---|
| `flatten` | 20.5 | 11.2 to 15.1 | 5.4 to 9.3: the 14,744 curved paths |
| `upload_flat` | 10.8 | 5.9 to 7.7 | 3.1 to 4.9: their words, copies and records |
| `validate_flat` | 3.2 | 1.8 | 1.4 |
| the layer's inserts | 9.7 | 6.9 | 2.8 |
| not in a row | 4.7 | not claimed | 4.7 |
| a frame at that view, level held | 22.2 | 0 | rasters, placing, tables, the flush: every raster misses at a crossing |

- `crossing-in` (41.68 ms; miss 26.6 ms of CPU): 14 to 17 ms goes if
  view B's 20,592 paths have the scene's mix, which no table says.
- How each row divides between per-path and per-point cost is not
  measured; the ranges are that doubt, and PF3's shares carry their
  own.
- At 2048 × 2048 the paths are the same and the milliseconds about the
  same [I].

### 4. Paths with some curves

**Out of scope.** Paris's 14,744 curved paths hold 258,422 command end
points equal at every level [C, Findings 9]. Reusing them saves their
rounding, under 1 to 2 ms [I, 4% of `prepare`, `flattener-profile.md`],
and needs a held `FlatPath` as an input of `flatten`.

### 5. First frames, steady frames, memory, the demo

- **First frame:** unchanged. Every path is flattened once.
- **Steady, returning and pan frames:** no flattening today or after.
  A zoom frame requests every flat once (all rasters miss): a search
  of a tree keyed by one word in place of two, and one store.
  Expected no measurable change; "Predictions" holds it to that.
- **Memory:** section 2. The peak at a crossing falls: the new level
  uploads only curved paths before the old is retired.
- **The demo.** `Stage::set_shared_levels(on)`, set on the layer of
  every renderer the stage switches to, as `set_levels_kept` is. With
  it on, `build_frame_second` requests a curve-free fill by
  `request_flat_shared` with `CheckedFlat::new(flatten(path, rule,
  S))`, any other by today's call [R, `demo/frame.rs` 1067-1069]; a
  shared fill whose norm exceeds the frame's level is refused there;
  which fills are curve-free is found once, at load. The raster key
  keeps the frame's level, so rasters and keys are today's. The
  window and every `bench-second` block turn it on, in both stages of
  a block's check; every other stage keeps it off.

### Amendments

- design/017 "Levels in the layer", "Paths stay while current": add
  "or, shared (design/027), while requested within one level change".
- design/018 section 2 (a), "The layer": the shared map beside the two
  level maps; "When released": the retirement rule above.
- design/018 section 2 (b) and D-96: "every requested path misses"
  becomes "every requested path with a curve misses".
- design/012 and design/015: nothing. Which levels exist is the
  layer's (design/012 topic 2); flats are a non-goal of design/015.

## Steps

Each: tests first (their own agent), then the build; `check.sh fast`
every stage 0; one mutation of the builder's own caught and restored.

| Step | Does | Must pass |
|---|---|---|
| s0 | `spinext-retain`: the setting, the shared map, `request_flat_shared`, retirement, `flats_shared`, `take_all_flats` | new tests of `flat_layer_shared.rs`; every existing test of the crate unedited |
| s1 | The demo: `Stage::set_shared_levels`, the request by command kind | on the snippet and on Tiger and Paris where present: frames, raster hashes and `SecondBuilt` less the flat counts equal with the setting on and off, on `cpu`, `simd` and `metal`; every existing test unedited |
| s2 | The blocks and the window turn it on; `flats_shared_{v}` | `bench-second` checks pass; Paris `crossing-out` at 1280 × 800 has `paths_uploaded_T` 14,744 [C] |
| s3 | Judged run `compare` before and after, `bench-second`, 16 a side; with h3c too if it is merged; report | "Predictions" |

## Predictions

| Row, Paris 1280 × 800, `frame_wall` | Predicted | False if |
|---|---|---|
| `crossing-out` | 26 to 31 ms less | under 15 ms less, or not established |
| `crossing-in` | 14 to 17 ms less | under 7 ms less, or not established |
| zoom, rotate, fracpan, both back kinds | no verdict | any established slower |
| Tiger, every block | no verdict | any established slower |
| Bytes of every check frame | equal | any difference |
| `flat_bytes_held` with two levels held, Paris | about 5.6 MB less | more than today |

A failed first row ends the design: the setting is removed. A failed
third row stops for the owner.

## Testing plan

- **New, s0:** a shared flat hit at three levels with one upload; a
  witness not at S refused; retirement at the second retiring commit
  and not the first, at levels kept 1 and 2; a swap retires nothing;
  going off retires all; `take_all_flats` order; with the setting off,
  the crate's existing tests are the proof that nothing moved.
- **New, s1:** equality of frames across the setting (above); a model
  of `paths_uploaded`, `flats_held` and `flats_released` on the
  snippet's level sequence with sharing on.
- **Existing tests that must change: one place, and only if Tiger's
  scene has a curve-free fill in view**, which s2's test step counts
  first: `spinext-timing/tests/gpu_crossing_kinds.rs` 398-410, which
  holds `paths_uploaded_T` of a `bench-second` Tiger run to "the fills
  in view". It would become "the fills in view with a curve, plus the
  curve-free ones not yet shared", computed from the same loaded
  scene: still an equality with an independent count, so nothing is
  loosened. Its doc lines 27-34 follow.
- **Existing tests that do not change, and why:** `flat_layer.rs`,
  `flat_layer_checked.rs`, `flat_layer_kept.rs` (the setting is off;
  `request_flat_checked` is untouched); `crossing_kinds.rs` 199-200,
  291-310, 374-388, `demo_second.rs` 249-274, `demo_second_kept.rs`
  226-265, 363-367, 435, 457, and the two `gpu_demo_second_*` files
  (each builds its own `Stage`, whose default is off; their snippet
  has a rectangle, so with the default on all of them would change).
  `bench_second.rs` 385 (the timed frame uploads something) holds
  wherever a view has a curved path.
- **Protected files:** none touched. No kernel, model or `SPEC.md`
  line; `spinext-core` is not edited.

## Portability notes

Section 1 is R19b's and holds on any backend. The shared map is layer
policy (`spinext-retain`), as levels are; a Vulkan renderer sees fewer
uploads and nothing else. Forma is untouched: no renderer changes.

## Alternatives considered

- **Copy end points from the held level** (section 4), or **patch the
  old arena range on the GPU**: 1 to 2 ms; the copy is not the cost
  [M, `second-loop-speedups.md` q5].
- **Key shared paths by level and alias one `FlatId`:** the inserts a
  level stay; the map alone removes them.
- **Trust a flag from the caller** in place of the witness's level: a
  wrong flag would give bytes no rule describes.
- **Retire at once**, **never retire**, **on by default**: Q2 and Q3.

## Open questions introduced

None. The setting's default (Q3) returns as a decision after s3.

## Questions for the owner

The table of the Summary, with what each pick gives up:

- **Q1.** Curves with m = 0 would also be the same at every level;
  finding them needs F2's arithmetic a curve and a count nobody has.
- **Q2.** (a) Retire at once: never above today's memory, about 10 to
  13 ms on `crossing-out`. (b) One level change of grace (pick): the
  full gain, up to 5.6 MB more on Paris at levels kept 1. (c) Never,
  with a budget: its own design.
- **Q3.** On everywhere would edit the tests "Testing plan" lists.
- **Q5.** R19b already allows any finite level, so `SPEC.md` need not
  name S.
- **Q6.** Building now is safe for bytes; the judged gain of either
  change would then be measured beside the other.

## What approval covers

Steps s0 to s3 as written; the amendments' wording; the predictions
and what ends the design. Not: the setting's default, any change to
`SPEC.md`, any budget for flats.

## Not known

- The split of each miss row between per-path and per-point cost; the
  mix of view B; whether Tiger's scene has a curve-free fill; how many
  of Paris's curves have m = 0.
- What one store a request costs on a zoom frame (expected nothing).
- h3c's verdict, and so what threads add once 71% of Paris's paths no
  longer miss.
