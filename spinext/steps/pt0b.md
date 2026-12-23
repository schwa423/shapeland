# pt0b: design/023's zoom step of the per-tile probe (builder; never merged)

Design: `design/023-spinext-per-tile.md` (Approved for pt0a to pt2,
D-112): sections 2 to 6, **the Steps table's row pt0b**, "How a row is
judged", predictions 2 to 4 and the stop figures. You built pt0a and
pt0d on this branch (`spinext-pt0`); pt0a's judged run met no stop
figure (Paris pan `frame_wall` 0.848 and 0.840, Tiger 0.80 and 0.94;
2026-12-22), so this step follows. Your own list "For pt0b" in pt0d's
report holds, with these rulings:

- **Reservation** by bound (5) of pt0d (outline tiles counted in the
  walk that queues a fill's segments), whose walk time is a row of its
  own; if it costs more than 5% of `frame_cpu` say so, do not tune.
- **Reuse:** released blocks return to a pool and are reused; the
  design's section on the pool decides its form, and where it is silent
  take the simplest that never lets a frame in flight lose its bytes.
  A growth's copy and both buffers' bytes are items.
- **A chain that fails** (crowded slot, bound passed): the probe's frame
  is an error that names the fill, never a wrong picture. What a product
  would show is a question for the owner, listed in your report.
- **Error words of early chains** are read when the frame is waited for,
  before its pixels are used.
- Rule I in the kernel follows `spinext-pt1`'s Rust (`2534e33`) and its
  open points for Metal: empty runs, the w < 2^13 gate, row cuts outside
  a run. Read it with `git show`; do not merge that branch.

Both sides of a block do the same work from the same inputs, as in
pt0a; early starts on both or on neither, as the row says.

Must pass: the row's; `check.sh fast OUT spinext-metal spinext-timing`
every stage 0; one smoke run; the judged run's exact command and minutes.

Binding: `spinext/steps/night-rules.md`. Report as pt0a's.

## Rulings on the open points of phase 1 (2026-12-22 21:06 PST; a probe, never merged)

1, 2, 5, 6, 9, 10: as built; the report names each as a limit of the
probe, with its effect on the memory and time rows. 3: the row is
labelled an upper bound. 4: as built; report how much looser the bound
for placed flat fills is, in bytes on both scenes. 7: the checks of this
branch name `spinext-cpu` too. 8: one Paris frame at 1280 × 800 is
compared with the CPU's once, outside the timed blocks. 11 goes to the
owner. The limit lowered to 2^29 stands, with its test; say in the report
whether any pan frame timed on 2026-12-22 could have met the old one.
