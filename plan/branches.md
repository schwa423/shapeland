# Branches that are not merged

What every branch outside `spinext` is for and what will become of it.
Updated whenever a branch is made, merged, parked or dropped. Last
updated 2026-12-24. Only `spinext` and `master` are on GitHub; every
other branch is on Josh's machine alone.

`spinext` is where checked work lands. `master` has not had it merged
(D-8: Spinext is built on a branch).

Status, one of: **merging** (done, in its last checks); **waiting** (done,
needs a result or a decision first); **experiment** (being worked on or
measured, may never merge); **parked** (stopped, may be taken up again);
**kept as a record** (a finished probe, never to be merged).

| Branch | What it is | Status | What happens next |
|---|---|---|---|
| `spinext-sl` | Straight-edged paths shared across zoom levels, found by the renderer itself (design/027, 032) | merged | Merged 2026-12-25 (D-148): timed no slower than the form as built, full check passed on the joined tree. Can be removed |
| `spinext-sl-asked` | design/027 as first built, on today's `spinext`: the yardstick for design/032 | done | `spinext-sl` is judged and merged: can be removed |
| `spinext-pt0` | Per-tile rendering, panning and zooming (design/023) | experiment | Trimmed and timed: faster on all 12 zoom rows or level (`spinext/reports/per-tile-zoom-trimmed.md`). A memory count, a repeat of one row and a pan timing come before Josh decides |
| `spinext-vk` | Whether independent GPU steps run faster side by side, on Metal (design/026, m1) | experiment | Measured and reported; the rest of the port waits for the per-tile decision (D-128) |
| `probe-pad` | What one more dispatch costs in a real frame | throwaway measurement, never merged | `spinext/steps/pad.md` |
| `spinext-i7` | Timing tools for images (design/024, i7) | merged | In `spinext` since 2026-12-23; can be cleaned up |
| `spinext-direct` | The sort's steps get their size from the CPU (dispatch-cost report; D-83 item 1) | dropped | Tiger 2 to 3% faster, but Paris's deep zoom 2% slower in both runs (`spinext/reports/direct-sorts.md`) |
| `probe-paced` | Two ways to keep steady-rate frames off the slow cores (`steps/paced2.md`) | active experiment, never merged | One short timing run |
| `probe-backdrop` | What the second render of a blur-behind (backdrop) costs (`steps/e8m.md`) | active experiment, never merged | Compiling, then a short timing run |
| `probe-ahead` | How short a level change gets when the next level is ready beforehand (`steps/ahead0.md`) | active experiment, never merged | Compiling, then a short timing run |
| `spinext-cpu1` | Three small CPU savings that change no behaviour (`steps/cpu1.md`) | merged | In `spinext` since 2026-12-24; can be cleaned up |
| `spinext-int` | cpu1 and tr5 joined on `spinext` for one full check | merged | In `spinext` since 2026-12-24; can be cleaned up |
| `spinext-tr5` | Tracer slices for the fast CPU renderer (`steps/tr5.md`) | merged | In `spinext` since 2026-12-24; can be cleaned up |
| `spinext-e6` | Blur in the demo, and shadows made on the GPU (design/022, step e6) | merged | In `spinext` since 2026-12-23; can be cleaned up |
| `spinext-dmg` | Counts damaged tiles whose pixels do not change (OQ-69) | experiment | Counted; its findings are on `spinext`, the program stays here |
| `spinext-rule` | The new coverage rule in the product (design/034, r0 to r5) | merged | In `spinext` since 2026-12-25 (dc516f48); can be cleaned up |
| `spinext-rule-fast` | From `spinext-rule`: win back the 6 to 10% that the new coverage rule costs the sort-based path's GPU flush (brief `r4b.md`) | merged | In `spinext` since 2026-12-25 (dc516f48); can be cleaned up |
| `spinext-r5` | The new coverage rule, its faster form, the clock rollback and the shorter check, joined for one full check (design/034, r5) | merged | In `spinext` since 2026-12-25 (dc516f48); can be cleaned up |
| `spinext-rule-metal` | The sort-based GPU path on the new rule (design/034, r4) | active | merges back into `spinext-rule` |
| `spinext-pt-model` | Per-tile's CPU model (design/034, t1) | active | merges after the rule has merged |
| `spinext-chunks` | Per-tile's coverage memory in chunks, CPU model only (design/037, approved, D-174) | done, waits | Merges after the new coverage rule (step r5) |
| `spinext-pt2` | Per-tile's first GPU step (design/034 t2): equal to the CPU model everywhere tried | done | Contained in `spinext-pt3` |
| `spinext-pt3` | Per-tile draws whole frames (design/034 t3), and timings of what chunks cost | active | Merges after the new coverage rule (step r5) |
| `spinext-pt4` | Per-tile's memory: chunks freed, pool grown, early commits (design/034 t4), on `spinext-pt3` | active | Merges with t3 |
| `spinext-pt5` | Per-tile draws shapes given as an outline and a placement (design/034 t5), on `spinext-pt4`; tests first | active | Merges with t3 and t4 |
| `spinext-pt6` | Per-tile with very many shapes on one tile (design/034 t6), on `spinext-pt5`; tests first | active | Merges with the later steps |
| `spinext-pt7` | Per-tile with images and effects (design/034 t7), on `spinext-pt5`; tests first | active | Merges with the later steps |
| `spinext-pt8` | Per-tile with two frames on the GPU at once (design/034 t8), on `spinext-pt5`; tests first | active | Merges with the later steps |
| `spinext-pt9` | Per-tile in the demo, the retention layer and the timing harness, markers, less work for pans past the guard (design/034 t9), on `spinext-pt7`; tests first | active | Merges with the later steps |
| `spinext-pt9b` | Fixes of the timing tool that the review of `spinext-pt9` asked for | active | Joins `spinext-pt9` |
| `spinext-tst` | The cards' picture check bounds each pixel; report on what `cpu` costs the GPU tests | merged | In `spinext` since 2026-12-25 (dc516f48); can be cleaned up |
| `spinext-pt8t` | The test author's tree beside `spinext-pt8` | active | Merged into `spinext-pt8` as it goes |
| `spinext-unclk` | Takes the paired clock reading out of the tracer (D-180) | merged | In `spinext` since 2026-12-25 (dc516f48); can be cleaned up |
| `spinext-sx1` | Shapeland draws with Spinext, step s1 (design/038, D-176), from `spinext-paint-core`; tests first | done, waiting | Merges after the gradients |
| `spinext-stroke` | Stroke outlines without overlaps at inner corners (design/036) | active | merges after the new coverage rule |
| `probe-stroke` | Lines made directly from strokes, against kurbo (stroking study, P1 and P4) | probe | never merged |
| `probe-levels` | How far pixels differ, and what a device's record would cost to store (D-158) | probe | never merged |
| `spinext-dg1` | The comparison tool judges by parts when only the GPU's probe moved (D-166) | merged 2026-12-24 | Remove with its worktree |
| `spinext-int3` | Loop skipping, the first frosted glass cost step and GPU failure recovery together, for one full check | merged 2026-12-24 | Remove with its worktree |
| `spinext-cost` | Effects report their cost (design/035, D-155) | merged 2026-12-24 | Remove with its worktree |
| `spinext-cost2` | Reports of what effects cost (design/035, c2) | merged 2026-12-24 | Remove with its worktree |
| `spinext-pt1` | The new coverage rule on the CPU renderers | waiting | decided (D-151, D-156): the source for `spinext-rule`, not merged itself |
| `spinext-n4` | Skipping empty rows when drawing | parked | Two GPU failures stopped it; taken up again only if the GPU hang investigation clears it. Both patches are kept, not applied |
| `spinext-h3` | Flattening curves on extra CPU threads (design/018, h3) | parked | Dropped (D-125): zoom hitches about 10% shorter, steady zooming 3 to 5% slower. The timing it was kept for is in: can be removed |
| `spinext-e1` | Probes for blur and soft shadows (design/022, e1 and e2) | kept as a record | Nothing; results are in the design and its notes |
| `spinext-i0` | Probe for reading images on the GPU (design/024, i0) | kept as a record | Nothing; results are in the design's notes |
| `probe-d2` | Per-tile coverage probe of 2026-12-21 | kept as a record | Holds uncommitted probe code; look before removing |
| `probe-gscale` | GPU scaling probe of 2026-12-21 | kept as a record | Holds uncommitted probe code; look before removing |
| `spinext-sort` | Its work is merged; one progress note is not | kept as a record | Can be removed |
| `spinext-cpu2` | More small CPU savings (D-83 item 1, `steps/cpu2.md`) | waiting | Built; each part timed alone in the next quiet run |
| `spinext-fc` | design/033's first item: shapes reach the GPU while the frame is still being laid out (`steps/fc.md`) | kept as a record | Replaced by `spinext-stream` |
| `spinext-stream` | design/033's first item on the checked commits (`spinext`, cpu1, tr5, cpu2) | kept as a record | Dropped by its own rule (D-167) |
| `probe-run` | Whether a whole moving scene handed over as one list would halve a zooming frame (`steps/run0.md`) | experiment | Never merged |
| `probe-cover` | How cheap a tile covered by one opaque shape can be (`steps/cov0.md`) | experiment | Never merged |
| `spinext-fr0` | Timing groups for application windows and cards | merged 2026-12-24 | Can be removed |
| `spinext-gf` | Recovering when the GPU fails (design/030, steps g1 to g4) | merged 2026-12-24 | Remove with its worktree |
| `spinext-im` | Images from outside: the bookkeeping (design/028, steps o1 and o2) | merged 2026-12-24 | Can be removed |
| `spinext-loops` | Skip closed loops that are off screen when a very large shape is clipped (D-150) | merged 2026-12-24 | Remove with its worktree |
| `probe-paint` | Speed probe for gradients and placed images (design/029, step p0) | active experiment | Never: a probe |
| `spinext-paint` | Gradients and placed images (design/029, from step p1) | active | When its checks pass and Josh has seen the new rule text (D-144) |
| `probe-chunks` | Count: working on only the part of a large outline in view (OQ-89) | active experiment | Never: a probe |
| `spinext-e8` | Frosted glass and the cards' animations (design/022, step e8) | merged 2026-12-24 | Can be removed |
| `probe-clk` | Whether the time of a frame's first commit sets the GPU's clock (`steps/clk.md`) | parked | Never merged |
| `probe-no-c` | Today's Spinext without the saving `cpu1-C`, for one comparison (D-170) | experiment | Never merges; remove after the run |
| `probe-chunk-size` | Counting what chunks of each size waste (design/037; `reports/chunk-sizes.md`) | done, record | Never merges; remove with per-tile's merge |

## Folders without a branch

`inv-f0`, `inv-h3` and `probe-n2` under `.claude/worktrees` hold no
branch; they served investigations that are over. The ten branches that
were fully merged were removed with their folders on 2026-12-23.
