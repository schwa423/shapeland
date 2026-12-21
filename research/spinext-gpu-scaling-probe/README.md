# Probe and gathering notes of the GPU scaling research

Charter: [../spinext-gpu-scaling.md](../spinext-gpu-scaling.md).

- `notes/`: the three gathering notes, written by agents on cheaper
  models on 2026-12-21. They are working material: each claim carries
  its source, but the notes were not checked line by line. The findings
  document checks what it uses.
  - `spinext-pipeline.md`: Spinext's `metal` frame as dispatches,
    marks, elements and counts.
  - `vello-pipeline.md`: the compute Vello's stages at revision
    `9f56470`.
  - `spinel-subgroups-web.md`: this repository's notes on Spinel and
    subgroup operations, and web sources.
- `probe.patch`: the probe, against `spinext` at `2ff4742`. It adds the
  block group `flush-scenes` to `spinext-timing` (and testing hooks to
  `spinext-metal`); it changes no kernel and is never merged. Per unit
  (`tiger-1280x800`, `tiger-2048x2048`, `paris-1280x800`,
  `paris-2048x2048`) two blocks:
  - `zoom; each stage its own command buffer`: the fills of the
    `bench` zoom frame's view A, first preparation, cut into chains by
    the renderer's `plan_flush`; rows are GPU microseconds summed over
    chains (`init`, `count`, `scan`, `emit`, `sort`, `reduce`, `sum`,
    and reduce's seven parts); items are the counts. The staged output
    equals the normal path's before and after timing.
  - `zoom; the real flush in its own command buffer`: steady `bench`
    zoom frames with the queued flush run and waited for before the
    render; rows `flush_gpu`, `frame_gpu`, the walls, and per-frame
    counts (`compactions`, `growths`, chains, dispatches, sort passes).
  Run from the patched tree's `spinext` directory:
  `spinext-timing run --out DIR --blocks flush-scenes[:UNIT]`, with
  `SPINEXT_REQUIRE_METAL=1` and `SPINEXT_BENCH_SCENES` set.
- `data/flush-scenes/` (2026-12-21, 11:16:07 to 11:16:24 PST; the
  staged block only) and `data/flush-scenes-2/` (11:20:46 to 11:21:34
  PST; both blocks): `runs.tsv` and `summary.tsv` of two runs each (`a`,
  `b`), 31 samples a block; `samples.sha256` records the samples files,
  which are not kept.
