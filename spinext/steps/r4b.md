# r4b: why the sort-based path is slower on the new rule, and what wins it back

`rule-r4` (16 runs a side, `target/timing-data/rule-r4/compare.tsv`; A = f7250003, today's
`spinext`; B = 42ae2847, the same on the new rule): every CPU row is level, no row
under Paris at 2048 x 2048 gains, and there the GPU's flush (the rasterize chain) is
9 to 10% slower in a zoom, a turn and a pan by fractions (about 0.9 ms), 16% in the
deep zoom; 1280's deep zoom 27% (marked drift). `frame_wall`: 1.033, 1.036, 1.032,
1.030, 1.069. design/034's stop is a row above 1.03, twice; the second run is queued.

**Now: reading and writing only** (a timing run goes on: no cargo, rustc, xcrun, GPU).
Branch `spinext-rule`; work on a new branch from it, `spinext-rule-fast`, worktree
`../spinext-rule-fast`.

1. Do A and B differ in anything but the rule? Say what, and whether it could move a row.
2. From the rows alone: which views lose, which do not (Paris at 1280 is level, the
   Tiger too), and what they differ in: segments, cuts and entries a segment, key bits,
   dispatches. Use counts already recorded (`spinext/reports/data`, the CPU model by
   hand); name each source. Which stage of the chain fits: count, scan, emit, sort,
   merge? Is it more work (entries, cuts), dearer work (wider sums, a division a row
   against one a column), a larger threadgroup need, a lost early exit?
3. Up to three remedies, best first: what changes in the kernel, why the bytes stay the
   same (proof in a few lines or a case count in Python), what it should save, its risk.
   Look the hardware claims up in Apple's documents already in `research/` rather than
   from memory; mark a guess as one.
4. Write the best one if it is contained in the kernel and its CPU model, with the
   reason beside it, tests by you (D-83 item 1), `wip` commits by path.
5. The measurement that would settle the cause: one command, under 5 minutes, using what
   the harness has (stage times: `SPINEXT` counters, `gpu-stage.sh`), and what each
   outcome would mean.

Rules: `o1.md` "Rules"; "Kernel safety" of `g3.md`; `pt0k.md`'s last section. No golden,
fixture or rule text changes. Hand back in short: the likely cause and how sure, the
remedy, the command.
