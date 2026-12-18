# Sort passes (design/010): A/B results

Each step of design/010 is an A/B of two binaries built by
`spinext/scripts/build-rev.sh`, compared by `spinext-timing compare`
in ABBA order, back-to-back rows judged (D-44), guards of D-45,
verdict by D-50 (a step is kept unless a judged row is established
slower). Ratios are after over before with a 95% bootstrap interval.
The samples files stay in `target/timing-data/` (D-46); the tables'
headers hold their checksums (D-47).

## sp1: the frame sort covers the tile fields only

Commit `fd8b305` against `0ffa9be` (the commit with the harness
blocks, before the change). Tables: [data/sp1/](data/sp1/) (blocks
`b2b`, `damage`, `typing`; 16 runs a side) and
[data/sp1-typing-rerun/](data/sp1-typing-rerun/) (`typing` alone, 32
runs a side).

### Result

**Kept. Frames with a 640 × 400 damage and typing-step frames are 4%
to 11% faster end to end and 11% to 19% faster on the GPU; whole
frames 2% to 6%. No row is established slower in the rerun; two stage
rows were in the first run (below).**

Blocks without stage markers (one command buffer a frame, as an
application's frame is), first run, µs:

| Block | `frame_wall` before | after | ratio | `gpu_cb` ratio | verdict |
|---|---|---|---|---|---|
| whole frame, Glyph | 1,827.4 | 1,712.5 | 0.937 (0.927 to 0.943) | 0.912 | drift |
| whole frame, Line | 2,730.0 | 2,666.3 | 0.977 (0.976 to 0.983) | 0.964 | established |
| whole frame, Paragraph | 2,773.0 | 2,727.9 | 0.984 (0.977 to 0.989) | 0.972 | wall not established; GPU established |
| 640 × 400, Glyph | 799.5 | 745.0 | 0.932 (0.922 to 0.939) | 0.872 | established |
| 640 × 400, Glyph rounded | 824.0 | 767.9 | 0.932 (0.922 to 0.938) | 0.875 | established |
| 640 × 400, Line | 794.8 | 744.6 | 0.937 (0.929 to 0.944) | 0.887 | established |
| 640 × 400, Line rounded | 813.8 | 750.5 | 0.922 (0.908 to 0.928) | 0.867 | established |
| 640 × 400, Paragraph | 795.4 | 740.5 | 0.931 (0.926 to 0.950) | 0.890 | established |
| 640 × 400, Paragraph rounded | 808.7 | 752.3 | 0.930 (0.917 to 0.937) | 0.878 | established |
| typing, Glyph, steps 1, 15, 29 | 535.7, 535.6, 529.2 | 516.2, 499.1, 494.1 | 0.964, 0.932, 0.934 | 0.867, 0.819, 0.837 | established |
| typing, Line, steps 1, 15, 29 | 569.5, 541.4, 492.0 | 532.6, 497.5, 451.2 | 0.935, 0.919, 0.917 | 0.867, 0.848, 0.815 | established |
| typing, Paragraph, steps 1, 15, 29 | 639.7, 599.0, 661.2 | 593.9, 553.5, 591.0 | 0.928, 0.924, 0.894 | 0.870, 0.861, 0.858 | established |

`frame_cpu` is not established on these blocks but for three typing
rows a few percent faster. The rerun's rows without markers agree:
`frame_wall` 0.900 to 0.959 and `gpu_cb_plain` 0.810 to 0.877 on all
nine typing blocks (six established; the two Line blocks at steps 15
and 29 carry the verdict drift, at ratios 0.919 and 0.928). No run of
either build was slow on any block without markers, in 48 runs a side.

The `sort` stage row of the blocks with markers: 181 to 187 µs before
and 132 to 136 µs after at 640 × 400 (0.72 to 0.74); 0.57 to 0.75 on
the typing steps where established. design/010 estimated 30 to 104 µs
a frame.

### The rows that came out slower in the first run

Two stage rows of blocks with markers were established slower in the
first run: `composite` on typing Line step 15, 1.022 (1.005 to 2.034),
and `place` on typing Paragraph step 15, 1.029 (1.009 to 2.307). In
the rerun neither is: 1.886 (1.046 to 2.040) with the verdict drift,
and 1.023 (0.994 to 1.047), not established.

Both rows are in blocks with two levels. The typing blocks with
markers have runs at about 1.7 to 2 times the usual level, in both
builds and scattered over the session, not grouped. The share of such
runs differs between the builds, in both directions:

| Block with markers (rerun, 32 runs a side) | slow runs before | after | Fisher p (after slower) |
|---|---|---|---|
| typing Glyph step 1 | 0.06 | 0.22 | 0.073 |
| typing Line step 1 | 0.34 | 0.47 | 0.22 |
| typing Line step 15 | 0.28 | 0.59 | 0.011 |
| typing Line step 29 | 0.16 | 0.78 | below 0.001 |
| typing Paragraph step 1 | 0.38 | 0.09 | 0.998 |
| typing Paragraph step 29 | 0.13 | 0.03 | 0.97 |

On typing Line step 29 with markers the run medians of `frame_wall`
are near 500 to 600 µs or near 1,000 to 1,200 µs; the new build's
fast runs are faster than the old build's (about 520 against 555) and
its slow runs are more frequent (25 of 32 against 5 of 32). The
harness gives the block the verdict drift and judges no row of it.

Not explained. The blocks with markers differ from the blocks without
in how the frame is submitted and read; the same frames without
markers show no slow run at all. One hypothesis, not tested: with
less GPU work per frame the GPU spends more of a marked frame idle
and its performance state drops more often (the paced blocks of
design/009 exist because of that effect). It bears on how far the
stage rows of light frames can be trusted, not on the frames
themselves.

### Not verified

- Why the blocks with markers have two levels, and why the share
  moved (above).
- Whole frame, Glyph: the ratios are 0.937 and 0.912 but the verdict
  is drift, so it is not counted as established.
- The typing blocks read their font through a path compiled into the
  binary; for these runs the two binaries' temporary build paths were
  linked to the tree's corpus so both read the same file. The harness
  should find the corpus at run time.
