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

## The per-tile redesign's two measurements (findings section 7.3, D2)

- `d2.patch`: a second throwaway probe, against `e2eb854` (it contains
  `probe.patch`'s first two rounds). It adds the command
  `spinext-timing d2-counts --out DIR` (measurement A: counts of cell
  runs per (fill, tile) at tiles of 8, 16 and 32 pixels, CPU only) and
  the block group `d2` (measurement B: throwaway kernels in
  `workloads/d2.metal` that make a tile's pieces from its keys' cell
  runs and accumulate cover and area; variants: `accumulate` in the
  tile's threadgroup with four barriers a key; `P`, one pixel a thread,
  no shared memory; `G4` and `G8`, four or eight keys a round of
  barriers; and attribution variants that leave work out). Each variant
  that computes sums is checked against the CPU before and after
  timing. `d2-kernel-audit.md` is the loop and bounds audit of those
  kernels. Never merged.
- `data/d2-counts/d2-counts.tsv`: measurement A for the four bench
  units; piece totals equal `pieces_true` of `flush-scenes`.
- `data/flush-scenes-4/` (2026-12-21, 13:55:23 to 14:00:40 PST, a quiet
  machine: nothing building, no other GPU job): the same third-round
  blocks as `flush-scenes-3`, and the run to cite for S1 to S3.
- `data/d2-variants/` (2026-12-21, ended 15:53:02 PST, the same quiet
  gate): measurement B, `run --blocks d2`, one run; `runs.tsv`,
  `summary.tsv`, `samples.sha256`. Read with
  `../spinext-gpu-scaling-followup.md` section 3.
- `data/d2-float/` (2026-12-21, 17:08 to 17:13 PST, preliminary: other
  agents were building): `run --blocks d2` with the relaxed variants
  `pixel_float_vello`, `pixel_float`, `pixel_float4_vello`,
  `pixel_float4`, `pixel_fixed`, `pixel_fixed4`; accuracy against the
  exact walk and against an f64 closed form is in `runs.tsv` (items
  `accuracy.*`, `against_cpu_f64.*`, `relaxed.*`). `d2.patch` holds
  these variants. Read with `../spinext-gpu-scaling-followup.md`
  section 4.
- `data/d2-direct/` (2026-12-21, 17:33 to 17:38 PST, preliminary): the
  `d2` group again with `pixel_exact_direct` and `pixel_exact_direct4`
  (R24's cuts for the pixel's own grid lines; equal to the walk at
  every pixel).
- `data/d2-relaxed/` (2026-12-21, 18:37 PST, preliminary):
  `run --blocks d2-relaxed`, the whole per-tile path on the GPU with
  exact and float coverage; items `accuracy.*`, `repeatable.*`,
  `counts`, `buffers` in `runs.tsv`. Read with
  `../spinext-gpu-scaling-followup.md` section 5.
- `data/d2-relaxed2/` (2026-12-21, about 19:15 PST, preliminary):
  `run --blocks d2-relaxed` again with the cuts-once-a-tile kernels
  (`stage2.cov_exact_tile*`, `cov_exact_acc`), the blit clear, the
  slot list and the `whole2.*` rows; `attr.*` splits the tile kernel
  into its fill and its pixel loop. Follow-up section 6.
- `data/d2-relaxed3/` (2026-12-21, about 20:10 PST, preliminary):
  `run --blocks d2-relaxed3,flush-scenes,bench` in one command: the
  path to pixels (z list, blend; `pixels.*`), the split exact kernel,
  integer rule I, the CPU's frame tables (`cpu.*`), with today's
  staged flush and move frames from the same run. Follow-up section 7.
- `data/d2-on-n2-1/`, `data/d2-on-n2-2/` (2026-12-21, 22:10:36 to
  22:14:54 PST; AC power and the high power mode at each run's start
  and end): the same command from the probe rebuilt on step n2's commit
  (`8e71d33`, with n1), so the per-tile rows and the present pipeline
  with both kernel steps come from one run. Follow-up section 9.
- `data/d2-on-n2-3/` (2026-12-22, 06:35:57 to 06:38:04 PST; AC power
  and the high power mode at its start and end): the same command a
  third time, after five hours of comparisons with nothing else
  running. The staged flush sums on Paris are 4.31 and 8.65 ms, against
  4.33 and 8.73 in the first run.
- `data/d2-solid/d2-solid.tsv` (2026-12-22; CPU counts, `d2-counts
  --solid`): the per-tile path's slots by kind (edge, interior solid,
  untouched, and slots with no record whose cover changes by row), the
  bytes a "solid" marker would leave, and what an opaque solid entry
  hides beneath it in each surface tile's list. Follow-up section 10.
  `d2.patch` holds this round's code (against `8e71d33`).
- `data/d2-solid/d2-solid-text.tsv` (2026-12-22; CPU counts): the
  same counts with density columns (records and fills per surface
  tile, list depth, edge slots per megapixel) on pages of body text, a
  fill per glyph and a fill per line, beside Tiger and Paris.
  Follow-up section 11.
