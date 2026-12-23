# Branches that are not merged

What every branch outside `spinext` is for and what will become of it.
Updated whenever a branch is made, merged, parked or dropped. Last
updated 2026-12-23. Only `spinext` and `master` are on GitHub; every
other branch is on Josh's machine alone.

`spinext` is where checked work lands. `master` has not had it merged
(D-8: Spinext is built on a branch).

Status, one of: **merging** (done, in its last checks); **waiting** (done,
needs a result or a decision first); **experiment** (being worked on or
measured, may never merge); **parked** (stopped, may be taken up again);
**kept as a record** (a finished probe, never to be merged).

| Branch | What it is | Status | What happens next |
|---|---|---|---|
| `spinext-sl` | Straight-edged paths shared across zoom levels, sorted by the caller (design/027) | waiting | A timing run on mains power. This form is never merged: if it gains, an automatic form is designed and must be no slower (D-121) |
| `spinext-pt0` | Per-tile rendering, panning and zooming (design/023) | experiment | Trimmed and timed: faster on all 12 zoom rows or level (`spinext/reports/per-tile-zoom-trimmed.md`). A memory count, a repeat of one row and a pan timing come before Josh decides |
| `spinext-vk` | Whether independent GPU steps run faster side by side, on Metal (design/026, m1) | experiment | Measured and reported; the rest of the port waits for the per-tile decision (D-128) |
| `spinext-demo` | The demo's window up to 4096 pixels a side | merging | One constant and its test; goes in with the next full check |
| `probe-pad` | What one more dispatch costs in a real frame | throwaway measurement, never merged | `spinext/steps/pad.md` |
| `spinext-e5` | Soft shadows of known shapes in the demo (design/022, step e5) | being built | Tests, then the builder, then a full check |
| `spinext-i7` | Timing tools for images (design/024, i7) | merging | Built and reviewed; its timings run from its own build; goes in with the full check after `spinext-next`'s |
| `spinext-direct` | The sort's steps get their size from the CPU (dispatch-cost report; D-83 item 1) | waiting | Built and reviewed; the judged timing, then a full check |
| `spinext-next` | The candidate: `spinext-i6`, `spinext-demo` and `spinext-e5` merged on `spinext` | merging | Full check running since 14:18 on 2026-12-23 |
| `spinext-e6` | Blur in the demo, and shadows made on the GPU (design/022, step e6) | being built | Tests, then the builder, then a full check |
| `spinext-i6` | Images in Shapeland's own renderer interface (design/024, i6) | merging | Built, 42 tests pass; under review, then the next full check |
| `spinext-dmg` | Counts damaged tiles whose pixels do not change (OQ-69) | experiment | Counted; its findings are on `spinext`, the program stays here |
| `spinext-pt1` | The new coverage rule on the CPU renderers | waiting | Josh's decision on the coverage rule |
| `spinext-n4` | Skipping empty rows when drawing | parked | Two GPU failures stopped it; taken up again only if the GPU hang investigation clears it. Both patches are kept, not applied |
| `spinext-h3` | Flattening curves on extra CPU threads (design/018, h3) | parked | Dropped (D-125): zoom hitches about 10% shorter, steady zooming 3 to 5% slower. The branch stays until the timing of `spinext-sl` is in |
| `spinext-e1` | Probes for blur and soft shadows (design/022, e1 and e2) | kept as a record | Nothing; results are in the design and its notes |
| `spinext-i0` | Probe for reading images on the GPU (design/024, i0) | kept as a record | Nothing; results are in the design's notes |
| `probe-d2` | Per-tile coverage probe of 2026-12-21 | kept as a record | Holds uncommitted probe code; look before removing |
| `probe-gscale` | GPU scaling probe of 2026-12-21 | kept as a record | Holds uncommitted probe code; look before removing |
| `spinext-sort` | Its work is merged; one progress note is not | kept as a record | Can be removed |

## Folders without a branch

`inv-f0`, `inv-h3` and `probe-n2` under `.claude/worktrees` hold no
branch; they served investigations that are over. The ten branches that
were fully merged were removed with their folders on 2026-12-23.
