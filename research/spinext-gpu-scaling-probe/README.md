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
- `data/flush-scenes-3/` (2026-12-21, 12:19:23 to 12:25:11 PST; **a
  preliminary run on a busy machine**, load average 6 to 19, other
  builds running): the patch's third round, for `paris-1280x800`,
  `paris-2048x2048` and `tiger-2048x2048`: `staged; gap <G> ms;
  <sleep|spin>` (findings section 6, S1), `the real flush; warm <W> ms`
  (S2), `the real flush; by stage` (S3: counter samples on the flush's
  emit and reduce encoders; `real.sort` is the interval between them),
  and in every real block `flush_gpu_if_compaction` and
  `flush_gpu_if_none`. A staged block for flat chains was not built
  (it would need the flat chains' encoding rewritten).
