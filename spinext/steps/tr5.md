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
