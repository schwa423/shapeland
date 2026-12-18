# sq1: the core crate's square root by the CPU's instruction

Step sq1 (D-48), commit `9f0464a`, against the commit before it,
`29f9f37`. Machine and method as design/009: `spinext-timing compare`,
16 runs a side in ABBA order, back-to-back rows judged (D-44), guards
of D-45. Tables: [data/sq1/](data/sq1/) (blocks `prepare` and `b2b`)
and [data/sq1-b2b-rerun/](data/sq1-b2b-rerun/) (blocks `b2b` alone).
The samples files stay in `target/timing-data/` (D-46); the tables'
headers hold their checksums (D-47).

## Result

`prepare` is 2.0 to 2.9 times faster and its output is the same.

| Block | Row | Before, µs | After, µs | Ratio (95% interval) |
|---|---|---|---|---|
| `prepare/glyph` | `prepare_wall` | 446.0 | 223.2 | 0.500 (0.496 to 0.503) |
| `prepare/line` | `prepare_wall` | 2,410.8 | 858.7 | 0.356 (0.353 to 0.360) |
| `prepare/paragraph` | `prepare_wall` | 2,568.6 | 893.9 | 0.348 (0.346 to 0.351) |

The `prepare_cpu` rows agree with the wall rows to within 0.1%. The
harness's hash of every prepared fill's output (`outputs_sha256`) is
equal between the builds on all three blocks. The profile's scratch
copy had predicted 2.0 to 2.9 times
([flattener-profile.md](flattener-profile.md)).

The whole-frame rows (`b2b-full`) are not expected to move: those
blocks prepare their fills before timing starts, and `prepare.rs` is
the only user of the square root. No renderer's source holds one.

## One whole-frame row was established slower, and did not repeat

In the first comparison, `b2b-full/glyph` `frame_cpu` came out
established slower: 331.2 to 338.3 µs, ratio 1.021 (1.001 to 1.063).

- Four of the new build's 16 runs of that block (runs 7, 10, 11, 15)
  sat at a slower level: run medians of `frame_wall` 2,447 to 3,547 µs
  against about 1,850, of `frame_cpu` 394 to 580 µs against about 331.
  Its other 12 runs and all 16 of the old build's sat at the usual
  level.
- The block's `probe_after_wall_us` row had a slow share of 0.38 in the
  new build against 0.06 in the old (Fisher p 0.04). No probe row met
  the established rule, so the drift guard did not withhold the block.
- The comparison repeated on the `b2b` blocks alone established
  nothing: `frame_cpu` 329.0 against 328.8 µs, ratio 0.999 (0.989 to
  1.082); all nine rows within 0.994 to 1.005.

So the row is read as the machine's two-level behaviour falling on one
build's runs, not as an effect of the change. It is the first
established verdict on a whole-frame row that a repeat did not confirm.
Both comparisons are kept as they came.

## Not verified

- The x86_64 path (`sqrtsd`) is not compiled on this machine; the
  Ubuntu CI job compiles it at the next push.
- A single wrong result for one input value is not found by the tests
  (a mutation of one input passed); they cover classes of inputs, and
  the equality rests on both routines being correctly rounded.
