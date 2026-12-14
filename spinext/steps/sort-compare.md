# sort-compare: our sort against Fuchsia's, by a reader of both

design/004's last step. You are a reader, not a builder: you change no
code. You are the one agent in this work that reads Fuchsia's radix
sort source.

## Read

- `design/004-spinext-sort.md` (what was asked for and why).
- Ours: `spinext/crates/spinext-sort/README.md`, `src/sort.metal`,
  `src/lookback.metal`, `src/metal.rs`, and `spinext/reports/sort.md`
  (the findings; its last section is the newest).
- `research/radix-sort-fuchsia.md`: an earlier researcher's prose
  findings on Fuchsia's sort, which our builders were allowed to read.
  It names the commit read (`e6d45db4f47ad782e436af136eeead11dbfa268a`)
  and the paths. Check it against the source as you go; say where it
  is wrong or silent.
- Fuchsia's source, read only, from history at that commit:
  `git -C /Users/josh/fuchsia show <commit>:<path>` and
  `git -C /Users/josh/fuchsia ls-tree -r --name-only <commit> -- src/graphics/lib/compute/radix_sort`.
  Do not check anything out, do not modify that repository, and read
  nothing in it outside `src/graphics/lib/compute/radix_sort/` except
  what that directory's build files or headers directly include.
- `research/radix-sort-gridwise.md` only for its list of differences
  D1 to D5, so that you can say where Fuchsia stands on each.

## Write

`research/radix-sort-comparison.md`, for Josh, who knows Fuchsia's
graphics stack and follows summaries: lead with the result, define
each term, plain prose. Prose only: no code from either side beyond
identifiers and short expressions, so the note can be given to a
builder later. Cite Fuchsia as `path:line` at the commit and ours as
`path:line` at this branch's head. Mark each statement about Fuchsia's
code as verified in the source or inferred.

It must cover:

1. A table of the two designs side by side: digits and passes, what a
   pass dispatches, how counts are made, how prefix sums are made, how
   the scatter ranks keys within a block or workgroup, block or
   workgroup sizes, how the key count reaches the GPU, buffers and
   their sizes, what is specialized per vendor or device.
2. Where ours differs by decision (design/004 says so), where it
   differs by accident of being written without the source, and where
   the two arrived at the same thing.
3. Anything Fuchsia's sort does that ours lacks and that plausibly
   matters for speed or memory on Apple GPUs, each with what it would
   take to try and what measurement would show whether it helps. Say
   plainly when nothing can be concluded without measuring. Fuchsia's
   sort has no Metal port and was not run here: make no speed claim
   about it on this machine.
4. Where Fuchsia stands on each of the Gridwise note's D1 to D5, and
   on the two things our report could not explain (threadgroup memory
   size moving speed in opposite directions at blocks of 1024 and
   2048; removing the diagnostic counters slowing blocks of 2048), if
   its structure suggests anything; otherwise say it does not.
5. Corrections to `research/radix-sort-fuchsia.md`, if any, as a list
   (do not edit that file).
6. What you could not establish.

## Rules

- May change: `research/radix-sort-comparison.md` only (new file). Do
  not commit. No builds, tests or GPU runs.
- Every `git diff` carries `--no-ext-diff`; Python as `python3 -I`.
- No em-dashes or Unicode ellipsis; wrap prose at 72 columns; do not
  aim at a length.

Reply in at most 300 words: the three findings that matter most, any
correction to the earlier note, what you could not establish, and
`Friction:` lines.
