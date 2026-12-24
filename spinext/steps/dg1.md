# dg1: `compare` judges by parts (D-166; builder)

Tree: worktree `spinext-dg1`, branch of the same name, from `spinext`.
`spinext-timing/src/compare.rs` and what prints and reads its table. The rule
is "The pick, stated" of `research/spinext-drift-guard.md` and D-166; design/009
carries the amendment.

- Pure function of the samples, as the rest of `compare`; no new constant; the
  header states the rule and D-166.
- The table keeps its columns and their order; what the old rule says stands in
  a new last column. Committed tables stay readable by our readers (`export.py`
  and others read column 15 as the verdict).
- Which rows are thread CPU time, wall time or GPU time: one list in one place,
  with the reason for each class. A row in none of them stays `drift`: the safe
  side. A block with no GPU row a frame keeps its wall rows `drift`.
- An option (or a small command) that judges an existing output directory again
  without running anything: comparisons running now were started after D-166 by
  a binary without it. It writes a new file, never over `compare.tsv`.
- Unit tests; existing tests edited only where the rule changed on purpose
  (`drift_withholds_the_block` and its like): list each.
- Code says why (D-164). While a timing run is on: reading and writing only.
  Rules: "Rules" of `spinext/steps/o1.md`; `wip` commits by path.
