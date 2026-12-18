# `prepare` restructured (rs1): A/B against the wrapper step

Design: [design/011](../../design/011-spinext-prepare-restructure.md)
(approved, D-63; its shrink rule as D-65); method as
[design/009](../../design/009-spinext-timing-harness.md),
"Measurement method". Figures are **[M]** (measured here) or **[I]**
(inferred). Nothing was tuned after the runs.

## What was compared

- **A** `7b2c1ac` (rs1-h: `Preparer` as a wrapper around the one-shot
  code, and the `prepare-reused` blocks), **B** `e4d3abf` (rs1: three
  passes, scratch held in the `Preparer`, the output reserved from the
  bound). The two differ in `spinext-core/src/prepare.rs` and in ten
  `#[ignore]` lines of a test file. Binaries by
  `spinext/scripts/build-rev.sh`.
- **Main run**: `compare A B --name rs1 --runs 16`, the default
  blocks, 16 runs a build, 10:14 to 10:38 PST on 2026-12-18; one 90 s
  pause at the start for load (1-minute load average 7.36 [M], left by
  the test suites just before). Tables: [data/rs1/](data/rs1/).
- **Rerun** of the flush blocks alone: `compare A B --name
  rs1-flush-rerun --runs 16 --blocks flush`, 10:38 to 10:42 PST, no
  pause. Tables: [data/rs1-flush-rerun/](data/rs1-flush-rerun/).
- **A/A before the change**: `compare A A --name rs1h-aa --runs 16
  --blocks prepare`, 09:17 to 09:24 PST: outputs equal on the six
  blocks, 12 rows not established, none established; interval high
  over low, median 1.004 [M]. Its tables are not exported.
- The samples files stay out of git (D-46); each `compare.tsv` records
  their SHA-256 and size (D-47). No process name but the harness's is
  in the tables (checked against the local names files: 0 hits in 10
  files).

## Result

**Every `prepare` row is established faster, by what design/011
expected, and the outputs are equal on all six blocks. Three rows of
one GPU block came out established slower in the main run and did not
repeat in the rerun.** Main run's counts [M]: 397 rows compared; 14
established faster, 3 established slower, 110 not established, 2 near
zero, 5 withheld for drift, 246 probe rows, 17 paced rows.

`prepare_wall`, medians of run medians, microseconds per frame [M]
(`prepare_cpu` agrees to within 0.3 µs on every row):

| Block | A | B | B over A (95% interval) | A over B |
|---|---|---|---|---|
| `prepare/glyph` (one-shot) | 223.5 | 166.8 | 0.746 (0.743 to 0.751) | 1.34 |
| `prepare-reused/glyph` | 223.3 | 97.2 | 0.435 (0.434 to 0.438) | 2.30 |
| `prepare/line` | 849.9 | 614.8 | 0.723 (0.723 to 0.725) | 1.38 |
| `prepare-reused/line` | 849.3 | 562.3 | 0.662 (0.660 to 0.663) | 1.51 |
| `prepare/paragraph` | 883.9 | 639.5 | 0.724 (0.722 to 0.725) | 1.38 |
| `prepare-reused/paragraph` | 882.0 | 596.5 | 0.676 (0.675 to 0.680) | 1.48 |

- design/011 expected, for the reused rows, Glyph about 2.3, Line 1.4
  to 1.6, Paragraph 1.5: met on all three [M].
- The one-shot function, which design/011 left unmeasured, gains 1.34
  to 1.38 times [M]: the counts pass and the reserved output without
  the reused scratch. The reused scratch adds most on Glyph (many
  small fills, so allocation is a larger share) [I].
- `b2b-full` (full redraw; fills prepared at block setup): nine rows,
  none established, ratios 0.993 to 1.004 [M], as expected: `prepare`
  is outside their timed region.

## The three rows established slower

All in `flush/worst3/b2b warm; each stage its own command buffer`, a
GPU block [M]:

| Row | Main run: A, B (µs) | B over A | Rerun: A, B (µs) | B over A |
|---|---|---|---|---|
| `init` | 3.9, 4.0 | 1.043 (1.010 to 1.054), established | 4.0, 3.9 | 0.969 (0.948 to 1.010), not established |
| `scan` | 17.5, 18.1 | 1.036 (1.005 to 1.055), established | 17.9, 17.5 | 0.979 (0.962 to 1.016), not established |
| `sum` | 330.5, 337.4 | 1.021 (1.002 to 1.032), established | 338.5, 331.8 | 0.980 (0.968 to 1.006), not established |

- In the same main run, `flush/glyph`'s `init` and `scan` were
  established faster (0.956 and 0.967) [M]; in the rerun neither is
  established (0.982, 0.977) [M].
- The rerun established nothing on any of its 22 judged rows [M].
- The two builds run the same renderer code, and the flush blocks'
  fills are prepared at setup, outside the timed region [I, from the
  code]. A difference of 2 to 4% on rows of 4 to 340 µs that changes
  sign between two runs is read as the GPU's clock levels
  ([gpu-levels.md](gpu-levels.md)) falling unevenly on the two
  builds' runs, not as an effect of the change [I].
- The block withheld for drift in the main run (`composite/glyph: no
  key`, 5 rows) had its after-probe at 0.870 (0.740 to 1.000) [M]; no
  row of it met the rule either way.

design/011's rule reads "Revert: any judged row established slower".
The owner decided that such a verdict must repeat in a second run
before it reverts a step, and that rs1 is kept (D-66). Both
comparisons are kept as they came.

## Not verified

- No harness row shows `prepare` inside a whole frame: the full-redraw
  blocks prepare at setup. The demo's zoom, rotate and fractional-pan
  frames call `prepare` per frame, through the one-shot function until
  the retention layer holds a `Preparer` (design/015).
- Which part of the change gives which share of the gain was not
  separated beyond the one-shot against reused rows above.
- x86_64 and real-font glyphs: not measured.
