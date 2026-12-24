# Review of design/033's step S (branch `spinext-stream`, `fcdd0dc`)

By reading only. No correctness bug found in S. It may merge once its timing
rule passes and points 1 and 2 are settled.

1. **With straight-lines sharing (`spinext-sl`), whichever merges second needs
   hand work git does not flag.** `commit_flat` calls `hold_shared`;
   `commit_streamed` (`spinext-retain/src/layer.rs`) does not. A straight path
   uploaded by a streamed frame would be held nowhere, never released, and
   uploaded again by later frames. `thin_shared` reads `self.placed`, empty in
   a streamed frame, and over the cap would retire shared paths still in use.
   Needs the sharing tests in a streamed form.
2. **The branch contains the CPU savings D, E3 and E4**, still being timed. S
   edits the same file, so dropping E3 later is a revert by hand. Settle those
   first.
3. **Speed.** Zoom and fractional pan miss every shape in view, so they do go
   through S. One saving to try: `rasterize_checked` looks a path up twice; a
   single call needs the second only after an early flush.
4. **A gap in the demo tests** (not in the layer's): a refused path uploaded
   twice passes them. Close it by comparing both renderers' held paths after
   every successful frame, and by a glyph script that refuses a fill drawn at
   several phases.
5. A released path dropped by compaction while a queued fill names it: not
   reachable by the demo, covered by `arena_book_grows_releases_and_compacts`
   and `arena_growth_and_compaction`.
6. No end-to-end `metal` case where the renderer itself refuses in mid-frame.

Conflicts: none with `spinext`; with `spinext-sl` six places in `layer.rs`.
