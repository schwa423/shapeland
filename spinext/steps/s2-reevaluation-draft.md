design/003's first setting asks the main session, before S4, to weigh
S2's measurements, amend the plan for S4 onward if they change it, and
record the reasoning here. This section is that record, and it is also
the recommendation on options (d) and (e) that design/003 moved from
the measurement report to this one. It was written by the main
session, not by the agent that drafted the rest of this report. The
option letters are those of
[research/spinel-like-renderer.md](../../research/spinel-like-renderer.md):
(a) compose only the damaged tiles' keys each frame and throw the
composition away; (d) leave a raster's tile data where it was binned
and apply an instance's offset when a tile is composited; (e) keep an
index of keys across frames and update it instead of rebuilding.

**The conclusion: design/003's plan for S4 stands unchanged, and the
run continues.** S4 builds option (a), from the last stage backwards,
as planned. Nothing in the measurements calls for (d) or (e) in S4.
Both stay candidates for S5, each with the one timing that would
decide it.

What the measurements say, with the section of
[s2-measurements.md](s2-measurements.md) each comes from. All counts
are from generated recordings on the CPU renderer; none is a time on a
GPU.

- **Compositing is where the work is.** Each damaged key leads to 50.9
  to 54.6 blends and 2.43 to 2.63 entry reads at 8-pixel tiles (1d). In
  the CPU renderer's timings for the three multi-app scenes,
  rasterizing every shape takes 5.18 to 20.07 ms and rendering the
  whole frame from the rasters takes 36.78 to 39.63 ms
  ([s2-timing.md](s2-timing.md)). So S4's order, compositing first,
  puts the first Metal work where most of the time should be.
- **Option (a) is enough for S4.** For window-sized damage a full
  rebuild places only 1.71 to 2.01 times the damaged keys (1b), and if
  placing and sorting a key costs no more than a few blends, placing
  and sorting the damaged keys is a small share of a damaged frame.
  Whether "a few blends" holds is a timing question that S4's own
  stage timings answer.
- **Option (e), a persistent key index: not now.** It looks large by
  key count: 0.681 to 1.000 of damaged keys belong to instances that
  did not change (1g). But those keys are the cheap ones (in the
  scroll recording they are 0.881 of the keys and 0.259 of the entries
  read), an index has a per-frame cost of its own that the counters do
  not price, and the measured scenes have no nested groups. I would
  reconsider it only if S4's stage timings show place and sort
  together taking more than about a fifth of a damage-sized frame.
  That threshold is my judgment, not a measurement.
- **Option (d), render-time translation: a candidate for S5, and only
  with a stored cover prefix.** Applied to moving content only, it
  costs 1.093 to 1.793 source-tile reads per damaged key where
  something moves (3f), which is modest. Without a stored prefix of
  the cover to a tile's left, the same content adds 1.24 to 5.92 carry
  reads per damaged key for line text (3k), and 18.57 to 25.85 per key
  of the moving instances themselves (3j). So (d) is only sensible if
  each stored raster tile carries that prefix, as Spinel's do. That is
  a change to the raster's stored form, which S4 should not take on
  while it is being brought up against `cpu`. What would decide it:
  the time of a four-source-tile composite against a one-tile one on
  Metal, and a count of re-bins when content comes to rest, which the
  counters do not price.
- **Option (b), tile-multiple moves: no evidence either way** (section
  2). The generated recordings move by arbitrary pixel steps.
- **Tile size stays a run-time parameter.** From 8 to 16 pixels,
  whole-surface keys fall 3.15 to 3.52 times while entries read barely
  move, and the median keys per tile is 3 at every size (4a to 4c).
  The counts favour neither clearly; S4 times 8 and 16.
- **Text granularity is the scene layer's choice, not the renderer's.**
  Per-line text has 10.72 times fewer instances than per-glyph for
  nearly the same keys, and re-rasterizes its line per keystroke
  (section 5). All three granularities stay in the workloads.

Three things for S4's design that the measurements and this period's
decisions add, none of which changes design/003:

- The compositing kernel's per-tile group stack should take its depth
  from the `max_depth` counter's range, and keep its element type a
  parameter, so that wider intermediates (OQ-28) stay cheap to try.
- Path clips (design/005, D-9) are built before S3, so S3 and S4 are
  built against a SPEC that has them.
- The radix sort S4's sort stage needs is being built and tested on
  its own branch (design/004, D-10), so S4 can take it as a tested
  part.

What I could not weigh: anything that needs a time on the GPU, real
application traces, and nested views. If S4's first stage timings
contradict the first bullet (compositing not dominant on Metal), that
is a change of plan and the run stops for Josh.
