# Review of design/027 (paths without curves shared across detail levels)

Reviewed: `design/027-spinext-shared-levels.md` at `7dc287a` (Status: Draft, 360 lines), against
`spinext/steps/d027.md`, `SPEC.md` R19b, design/012, 015, 017, 018, section 9 of
`research/spinext-gpu-flattening-findings.md`, and the code of `spinext-core`, `spinext-retain`,
`spinext-metal` and the demo. Reading only; nothing built, tested or timed. Marks: [R] read, with
file and lines under `spinext/crates/`; [M] measured, committed; [C] counted or computed here;
[I] inferred here. A bare line number is the design's.

**The count behind [C].** A script read Paris's path data (under 2 s). It reproduces the committed
figures: 50,620 paths, 35,876 without curves, 1,277,081 stored points at level 2 (1,277,120
committed). For view B it culls by the guard rectangle and finds 20,588 fills (20,592 committed)
with 725,251 points at level 8 (725,289 committed). So its split of view B can be trusted to a few
paths:

| | Paths | Without curves | Their points | Their arena bytes |
|---|---|---|---|---|
| View A | 50,620 | 35,876 | 700,462 | 5,920,128 |
| View B | 20,588 | 14,752 (71.7%) | 347,619 | 2,953,816 |

## (a) Verdict

**Not ready: 3 must-fix, 7 should-fix.** The exactness claim holds; I could not break it. The gain
does not hold as stated: the block that decides the design empties the layer before each timed
frame, so about 11 to 14 ms goes from `crossing-out`, not 26 to 31. That is under the design's own
stop of 15 ms, so building it as written would most likely end with its removal. The owner should
see the corrected gain and set the stop again before approving.

## (b) Must fix

### M1. `crossing-out` clears the layer first, so A finds only what B showed (18-19, 28, 156-160, 190-206, 263, 270, 337-339)

Evidence.
- Every timed frame of `crossing-out` follows `Stage::clear`, then B, then the timed A [R,
  `spinext-timing/src/workloads/crossing.rs` 18-26, 48-75; design/018 437-438]. `clear` calls
  `take_all_flats` and releases all of it [R, `demo/frame.rs` 1447-1465]; by line 171 that includes
  the shared flats.
- So the timed A holds only the shared paths B requested: 14,752 of 35,876 [C]. Lines 156-160 ("at
  levels kept 1 the cold blocks draw A, B, A") describe the check's frames and the `crossing`
  block, not the cold blocks.
- `paths_uploaded_T` will be about 35,860, not 14,744 (263). Step s2 cannot pass.
- The gain, by the design's own rows and method, with view B's shares (27.2% of A's points, 36.8% of
  its commands, 29.1% of its paths [C]): `flatten` 5.6 to 7.6, `upload_flat` 2.9 to 3.1,
  `validate_flat` 0.9, inserts 1.9 to 2.8. **Sum 11 to 14 ms; 73.2 becomes about 59 to 62** [I].
- `crossing-in` (clear, A, timed B) does find all of B's shared paths. The work avoided is the same
  14,752 paths, so by the same rows 11 to 14 ms; scaling its own 26.6 ms gives the design's 14 to 17.
- Grace changes no cold block: B's shared paths are all in view at A, and the layer was empty before.
  Q2's options (a), (b) and (c) give the same `crossing-out`. Line 337's "10 to 13 ms" is what every
  option gives.
- The window keeps 2 levels, so there A, B, A is a return, already free of flattening. Its cold
  crossing outward brings in paths not seen lately, which is what the block with `clear` models.
  Grace pays only when a view is reached again after exactly one retiring commit.

Text.
- Summary: "`crossing-out` goes from 73.2 to about 59 to 62 ms and `crossing-in` from 41.7 to about 25
  to 31 ms. Outward, only the paths the last views showed are held; the rest are flattened once."
- 156-160: "*Why one change of grace:* at levels kept 2, a view returned to after a third level finds
  its shared paths. No cold block shows it, since each clears the layer first; the `crossing` block
  (A, B, A, B) does."
- 263: "`paths_uploaded_T` is 5,840 ± 10 on `crossing-in` and 35,860 ± 10 on `crossing-out` [C]; the
  test step replaces both by counts from the loaded scene."
- 270-271: `crossing-out` 11 to 14 ms less, `crossing-in` 11 to 17 ms less, each false under half its
  low end. The 15 ms stop at 28 and 270 came from the wrong figure: put it to the owner again.
- 185: at `crossing-out` threads would still flatten about 71% of the paths, not 29%.
- Section 9 of the findings carries the same error (its table, its "Frames" item and its must-pass);
  correct it in the same commit.

An alternative for the owner, if the outward gain matters in the window: **never retire a shared flat
except by `clear` or by switching the setting off.** A zoom out after a long zoom in then finds every
path it has shown before, and Paris holds at most 5.9 MB for good. It changes no cold block, since
those clear, so it needs a block of its own to show it. Line 340 calls this "its own design" for want
of a budget, but paths at a current level have no budget today either.

### M2. "One place, and only if Tiger has a curve-free fill" is not so (290-306)

These tests fail whatever Tiger holds, because of the new item and count:
- `spinext-timing/tests/gpu_crossing_kinds.rs` 85-94 and 347-354: the block's item names must equal
  the `crossing` block's plus eight `_T` names. `flats_shared_T` is a ninth. Its `values` (276-287)
  and doc line 23 ("the eight `_T` items") follow.
- `spinext-timing/src/workloads/bench_second.rs` 493-521: builds `SecondBuilt` by a full literal and
  pins the eight names and values. A new field stops it compiling.

These also fail if Tiger has a curve-free fill in view, beside 398-410:
- 368-382: the `_T` items against a `cpu` stage whose setting is off.
- 414-446: two levels held equal the sum of each level's flats and bytes.

Tiger most likely has none: every path of its file has a curve, and an outline of a curved stroke
keeps curves [I].

Text: list the four places, say that the first two change in s2 in any case, and that the comparison
stage of 368-377 gets `set_shared_levels(true)`. Or drop `flats_shared_{v}` from the items and
`SecondBuilt` and keep only `Layer::flats_shared`: then the claim at 290 becomes true but for the
conditional lines. That is the smaller change.

### M3. The layer's running totals cannot be kept with the map as given (145-149, 169-172)

Evidence.
- `flat_bytes_held` is a sum kept by the layer, which asks the renderer once per upload [R,
  `spinext-retain/src/layer.rs` 265-270, 712-718, 793-800]. A level's sum is dropped whole. Shared
  flats retire one at a time in `finish`, which has no renderer, and `commit` takes a `Renderer`
  that has no `flat_bytes` [R, 368, 403]. The map's value (id, figures, serial) lacks the bytes to
  subtract.
- At levels kept 1 a level change runs `self.flat_segments.clear()` [R, 449]. That drops the shared
  flats' counts too. A closure that returns a held shared ref other than the last one given then
  panics at 590-593. The demo always returns the last one given, so its tests would not show it.

Text, after 149: "The value also holds the flat's bytes, the renderer's value at upload, and the
layer keeps a third sum over the shared map; a retirement subtracts its term. At a level change only
the retired level's entries leave `flat_segments`." Add to s0's tests: `flat_bytes_held` against the
renderer's own sum after a partial retirement; a closure that requests two shared paths, held over a
level change, and places the first.

## (c) Should fix

- **S1. Memory (20-24, 163, 166, 275).** 5.6 MB counts points only. With the subpath ends the arena
  holds, all of Paris's curve-free paths take 5.92 MB [C]. That is the bound, not the saving: with
  A and B held, only B's share is held twice today. Say "2.95 MB less with the bench's two views held
  (16.65 to 13.69 MB); at most 5.92 MB if both levels hold every path", "at view B at levels kept 1,
  2.97 MB more than today", and make 275 "16.65 to about 13.69 MB; false if off by more than 1%".
- **S2. The rows' low ends are not low ends (201, 204).** The inserts' 9.7 is 6.6 of `flat_segments`
  plus 3.1 of "held map, flat map inserts, retirees" [M, `second-loop-profile-2.md`]; the held map
  and the retirees are rasters' and stay. By points, `flatten` charges a line's point what a curve's
  costs; `flattener-profile.md`'s table by input kind has a cubic's vertex near ten times a line's
  (before the hardware square root). Write "inserts: 4.7 to 6.9 for all 35,876" and "`flatten`'s
  share by points may be too high".
- **S3. Define a retiring commit by the levels, not by the flats (47-48, 150-155).** In a scene with
  no curves the level maps are empty, so a build that counts commits that retired something would
  never retire a shared flat. Text: "a successful commit after which the layer no longer holds a
  level it held before, whether or not that level had flats. The first commit to a level is not one;
  nor is the first change of level at levels kept 2, nor a swap." Add a test on a scene of lines only.
- **S4. The caller's G2 (99-102, 235-237).** `place_figures` lets an empty path through after G1
  alone, before G2 [R, `flat.rs` 756-775]. A check placed before it would refuse an empty path that
  today is placed. Text: "after `place_figures` succeeds, a shared fill that is not `empty` and whose
  ‖M‖_F exceeds `flats.level()` is refused." In the demo every fill has M = L and the level is at
  least ‖L‖_F, so the branch is never taken there: test it at the layer's tests or by a unit test of
  the closure's helper. Line 94: G2 still refuses an infinite ‖M‖_F under S, as under any level.
- **S5. Lent threads (178-186, 249).** D-96 takes the two-loop path only where much flattening is
  expected, and "a fresh level" was its sign because every path then missed. With sharing, a fresh
  frame of a line-heavy scene may flatten under 256 paths and still pay the second loop and a lookup
  per instance, 3.3 ms on Paris's steady frames [M, D-96]. Say who decides: "with sharing on, the
  estimate for a fresh level is the number of curved fills, counted at load; at least 256 takes the
  threaded path." Name the accessor the first loop needs (`flat_held` looks only at a level's map).
  D-96 is a log entry: record a new decision that amends it, do not reword it.
- **S6. One frame, two entries (138-144, 119-123).** A frame's pending uploads are found by path alone
  [R, `layer.rs` 123]. If a path is requested as shared and then by `request_flat_checked`, the second
  gets figures at S, and G2 passes at any norm; the other way round, the shared request returns a flat
  that leaves with its level. "One path always takes one entry" is only the caller's promise. Text:
  "a pending upload is a hit only for the entry that made it; the other entry panics." Say also that
  turning the setting on leaves curve-free flats in the level maps until their level goes, so such a
  path is held twice for a while.
- **S7. What grace costs (150-166, 353-360).** Two costs are missing. Each retiring commit walks the
  whole shared map (35,876 entries) to find the stale ones. And the arena compacts only when holes
  exceed live words [R, `spinext-metal/src/flat.rs` 374-378]: with 5.9 MB of shared flats always live
  it compacts less often but moves them each time. In the alternating `crossing` block, today every B
  frame compacts (10.6 MB of holes against 6.0 live); with sharing about one frame in three does,
  sometimes B with 9.0 MB, sometimes A with 10.6 [C]. That block's samples will fall into groups;
  s3's report should give `arena_log`'s compactions beside its medians.

## (d) Notes

- Q1 costs nothing on Paris: 60 of its 146,725 curves have m = 0 [C]. This closes that part of "Not
  known" (356-357), as the table above does for the mix of view B (208-209).
- `commit_flat` promises, on an error, "every state as before the frame's first request" [R,
  `layer.rs` 623-629]. Serials written at requests break that wording (harmlessly, as 153-154 says).
  Amend the sentence, or write serials at commit.
- 272: "any established slower" should read "repeated (D-66)", as design/018's table does.
- 245-252: design/017 "The API" also says how the flat map is keyed and the order of
  `take_all_flats`; design/018 section 3 says a witness at another level is refused. Add both.
- 164-166 needs one more line: at one steady level, shared flats grow with panning as today's do, up
  to each path once; new path ids at a steady level grow without bound, also as today.

## (e) Checked and found right

- **Exactness.** `flatten` reads the level in F1, in `curve_r` for the two curve commands, and in
  the stored field, nowhere else [R, `flat.rs` 238-442]. Box, origin, half-extent, exponent, grid,
  clamp, Q, segment order, closing segments and the 2^20 limit do not read it. Tried and not broken:
  the empty path, one `MoveTo`, h = 0, coordinates near the exponent's limits, subpaths of one point,
  more than 2^20 lines (the same error at every level), a control point on the chord (counted as a
  curve). There are no strokes in the core; outlines change only on a scene reload, which clears the
  layer [R, `demo/window.rs` 554-578].
- **`f64::MAX` as a level.** It reaches F1's and `validate_flat`'s finite checks (passes), G2 in
  `place` and `place_figures`, the layer's check of the witness, and the arena record's figures,
  read back only by test surfaces. No kernel, row, `FigureKey` or item of `runs.tsv` sees it
  (`level_{v}` is the layer's level). It cannot equal a frame's level: those are powers of two, at
  most 2^1023. For a curved path passed by mistake, (m·s)·K is 0, finite or infinite, never NaN; an
  infinite r is F2's error.
- **Placing.** G5 and G6 are checked by themselves, so losing G2's bound under S lets no sum overflow.
- **Retirement.** Followed by hand: a path at two levels, out and back in; swaps; an abandoned frame;
  a failed commit; a kept level retired while shared flats stay. No flat in use is retired: a level
  change makes every raster miss (keys carry the level), so every path in view is requested in that
  very commit. Growth is bounded by each path once.
- **Figures quoted.** 73.16, 67.73, 41.68, 22.17 and 18.85 ms, and the misses of 48.9 and 26.6 ms,
  are the committed ones (`019-bench`, side B). 30,028 culled is right.
- **Frames that gain nothing.** One search of a smaller tree and one store; curved paths search a map
  of 14,744 in place of 50,620. The prediction of no verdict is fair.
- **Tests said to need no edit while the setting is off:** `flat_layer.rs`, `flat_layer_checked.rs`,
  `flat_layer_kept.rs`, `crossing_kinds.rs`, `demo_second.rs`, `demo_second_kept.rs`,
  `demo_second_checked.rs`, and the two `gpu_demo_second_*` files make their own layers or stages at
  the default. True, if `SecondBuilt` gains no field they build; none builds one.
- Q3, Q4, Q5 and Q6 stand. A setting that is off by default is right.

## Second pass (the rewrite at `249c767`)

Line numbers are the rewrite's. **M1 to M3 and S1 to S7 are answered. Two things are wrong, both small
to fix, one claim needs its condition, and the cap is cheap enough to include.**

**P1 (must). A level change would get slower with the setting off (158-161, 297-300).** Today
`flat_segments.clear()` drops the whole map at once [R, `layer.rs` 449]. Removing "only the retired
level's entries" is up to 50,620 removals from a tree, on the cold frames of `bench-second`, which run
with the setting off and must not get slower (274). Inserting the same entries is 6.6 ms [M, PF3].
Text: "Shared flats' counts live in a map of their own, `shared_segments`; `flat_segments` and its
clear at a level change stay as they are. A held ref not last given is looked up in both." Then no old
line changes, and 297-300 can say so.

**P2 (should). Include a cap; it needs no stamp per request (44, 169-171, 327-329, 335-337).** Every
raster misses at a level change, so that commit's placed misses already name every path in view. Text:
"`set_shared_levels(Option<u64>)` takes a cap in bytes. At a commit that changes the level, a swap
included, if the shared sum exceeds the cap, the shared flats that no placed miss of that commit names
are retired." A client that mints paths is then bounded as today, within one level, plus the cap.
16 MB leaves Paris (5.92) whole. s0 tests it with a small cap. Without it the opt-in is defensible for
the demo only: its bench scenes are fixed, `multiapp` interns fills by content, and `clear` runs on a
scene change; but edited text, animated outlines and pages of an application mint paths. The open
question then closes. Say also: "a path's id must name one content until `clear`"; today a level change
hides a stale one.

**P3 (should). When the third row happens (25, 29-35).** The window keeps two levels, so by
`begin_frame`'s rule a zoom in from Paris's home (norm 1.065, level 2) and back meets no cold crossing
until it passes norm 8, 7.5 times home: from level 8 the kept level 4 serves home [C]. Past that, both
`0` (or a double tap) and a smooth zoom out can cross cold; how many paths are then in view depends on
the levels passed. Text for 33-34: "it needs a zoom in past about 7.5 times home; a shallower return is
already served by the kept level." Drop "the common case".

**Notes.**
- 25: 73.2 less 23.6 is 49.6, so "42 to 50".
- `in-cold`: today's timed B frame also compacts the arena (10.6 MB of holes, 6.0 live); with sharing
  it does not (4.7 against 9.0) [C]. The gain may pass 17 ms for that reason; report `arena_log`.
- Findings 9, "With lent threads", still says threads flatten 14,744 paths: only where the view was
  shown before; about 35,860 on `crossing-out`.

**Checked and right.** `out-seen` is honest: after clear and A, B at levels kept 1 retires all of level
2's flats, so with the setting off the timed A uploads all 50,620, as `crossing-out` does; A's rasters
went at B; the arena compacts in neither side's timed frame [C]. All sums of section 3, 13.69 MB, 8.98 MB
and the three `paths_uploaded` figures. No existing test changes: the new group is opt-in like
`flush-apart`, and `SecondBuilt`, `SecondKind` and the items of `bench-second` stay as they are.

**Would I build it?** Yes, with P1 and P2, after h3c's verdict: it is small and exact, though no
crossing becomes a short frame.
