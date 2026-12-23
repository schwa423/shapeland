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
| `spinext-img5` | Images on the GPU renderer (design/024, step i5) | merging | Its full check is running; then into `spinext` |
| `spinext-fs` | The CPU model of one slot a frame (design/025, f1) | merging | Its full check, after images. The renderer part is not built (D-122) |
| `spinext-sl` | Straight-edged paths shared across zoom levels, sorted by the caller (design/027) | waiting | A timing run on mains power. This form is never merged: if it gains, an automatic form is designed and must be no slower (D-121) |
| `spinext-pt0` | Per-tile rendering, panning and zooming (design/023) | experiment | The measurement of its slow stage is repeated on mains power, then Josh decides (D-120) |
| `spinext-pt1` | The new coverage rule on the CPU renderers | waiting | Josh's decision on the coverage rule |
| `spinext-n4` | Skipping empty rows when drawing | parked | Two GPU failures stopped it; taken up again only if the GPU hang investigation clears it. Both patches are kept, not applied |
| `spinext-h3` | Flattening curves on extra CPU threads (design/018, h3) | parked | Dropped (D-125): zoom hitches about 10% shorter, steady zooming 3 to 5% slower. The branch stays until the timing of `spinext-sl` is in |
| `spinext-e1` | Probes for blur and soft shadows (design/022, e1 and e2) | kept as a record | Nothing; results are in the design and its notes |
| `spinext-i0` | Probe for reading images on the GPU (design/024, i0) | kept as a record | Nothing; results are in the design's notes |
| `probe-d2` | Per-tile coverage probe of 2026-12-21 | kept as a record | Holds uncommitted probe code; look before removing |
| `probe-gscale` | GPU scaling probe of 2026-12-21 | kept as a record | Holds uncommitted probe code; look before removing |
| `spinext-sort` | Its work is merged; one progress note is not | kept as a record | Can be removed |

## Merged, and still lying about

Everything on these is in `spinext`; the branch and its folder can be
removed: `spinext-019`, `spinext-020`, `spinext-fx`, `spinext-img`,
`spinext-inl`, `spinext-n1`, `spinext-n2`, `spinext-n3`, `spinext-tc`,
`spinext-trace`. Three more folders under `.claude/worktrees` hold no
branch: `inv-f0`, `inv-h3`, `probe-n2`.
