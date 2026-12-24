# tr5: slices for `spinext-simd` (design/021, step t5)

design/021's step t5, on the tracer as merged. The part about design/018's
h3 falls away: flattening on lent threads is dropped (D-125). What is left:
`spinext-simd`'s stage slices, and a batch slice a range on each of its
workers' tracks. Rules: "Rules (also for steps o2 and o3)" of `o1.md`; the
sites as `tr2-sites.md` lists them for the other crates.

## Must pass

- A batch slice a range on each worker's track, within the stage that
  handed the ranges out; ranges disjoint and together all of the work; at 1,
  2 and 3 threads.
- Equal pixels at 1, 2 and 3 threads, recording or not.
- Slices a frame within design/021's bound of 300, on Paris too.
- With recording off nothing is recorded; `symbol-diff` stays empty for the
  crates not touched.
- Judged later: `spinext` against this step on the blocks that time `simd`.

## Now: the tests, written and not compiled

A timing run holds the machine: **no cargo, no rustc, no GPU, no app.** Tests
come from another agent than the implementation (D-19). Tests and outline go
to the scratch directory `tr5-t`.

## Rulings after the tests were written (2026-12-23)

- **Ranges inside one large fill get no slice of their own**: they would
  grow with the number of large fills and could pass 300 a frame. The
  argument `shared` counts such fills. The first "Must pass" item reads: a
  batch slice a range that a call hands out over fills or tile rows.
- The names `simd_...`, one range a leaf of rayon's splitting, one track name
  for all workers, and an own override of `rasterize_all` with the same body
  stand as the tests have them.
- **Memory:** a worker's buffer is made when it first records, not when it
  starts, if the tracer's interface allows that without a change; else it is
  reported, and nothing in `spinext-trace` changes here.

## Correction (2026-12-23, after the code was written)

The ruling on memory went against design/021, which allows no first touch of
a buffer in a timed frame. The design holds: the harness asks a `simd`
renderer that a traced block times to make its workers' buffers before the
first timed frame (a method on `SimdRenderer` that runs once on every
worker), so that reference renderers still take none. The lazy way stays as
the fallback for a renderer nobody asked. The stale comment at the head of
`trace_sites.rs` is corrected with it.
