# pt0m: where per-tile's records stage spends its time (D-120)

Worktree `../spinext-pt0` (branch `spinext-pt0`, never merged). Read
`research/spinext-per-tile-slots.md` (sections 1, 2 and 6),
`spinext/reports/per-tile-zoom.md`, and step pt0b's staged block.

1. **The split.** In the staged timing block only, commit the records
   stage's by-slot dispatches (zero, both scans, carry, kinds, slots) and
   its by-segment ones (count, write, the flat transform) in command
   buffers of their own, as records and coverage already are, and report
   two rows beside the present one. The dispatch order is kept. If a
   scan or a carry must run between two by-segment dispatches, use as
   many command buffers as the order needs and add up each kind. Keep
   the unsplit row in the same run: the two parts must add up to it, and
   the report gives the difference, which is the cost of splitting.
2. **The counts.** Write `count_slots`' empty and solid counts to the
   tables, and per row the box slots that lie inside the harness's guard
   rectangle and those on the surface (counted on the CPU). Settle the
   study's weak point: say whose slots `slots` counts, the timed view's
   alone or both views'.
3. **Tests.** The frames' bytes and hashes are what they were with the
   split on and off; a test that empty, solid and byte slots add up to
   all slots.

**No kernel source changes**; a frame outside the staged block encodes
what it did. One run: the 12 rows, 15 samples, under the GPU lock, on a
machine as quiet as it is; the report states the power source, the power
mode and the load, since only shares are judged here and milliseconds
are not. If the share on Paris 2048 `crossing-back-in` falls between
70% and 90%, say so: the run is then repeated on a quiet machine.

Do not build any new form (F1, (d) or another). Rules: `steps/o1.md`
"Rules", `steps/night-rules.md` phase 2, "Kernel safety" of
`steps/g3.md`. Report under 300 words: the share on each row, the
counts, the test totals, and what the figures do not show.
