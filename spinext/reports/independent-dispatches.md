# Independent dispatches side by side, on Metal (design/026, step m1)

**Four prefix sums that do not depend on each other finish in 34% to 83%
of the time when the GPU may overlap them.** Three runs agree
(2026-12-23, 09:39, Apple M1 Max, mains power, high power mode, no
compiler running, load average about 5 from other work; raw output:
[data/m1/timing.txt](data/m1/timing.txt)).

Microseconds a repeat, first run:

| Elements a chain | a: serial encoder, as today | b: concurrent, a barrier after every dispatch | c: concurrent, a barrier after each group of four | c/a over the three runs |
|---|---|---|---|---|
| 16,384 | 55.8 | 58.6 | 19.8 | 0.34 to 0.35 |
| 66,230 (Tiger 1280, cell runs) | 65.1 | 70.9 | 27.9 | 0.42 to 0.43 |
| 198,835 (Tiger 1280, pieces) | 91.0 | 93.3 | 47.8 | 0.52 to 0.53 |
| 439,393 (Tiger 2048, pieces) | 123.1 | 128.3 | 80.0 | 0.62 to 0.65 |
| 2,017,796 (Paris 2048, a mean chain) | 337.3 | 341.7 | 281.4 | 0.83 |

- **Prediction P3 holds on Metal:** c is faster than b in every row of
  every run. So a port places barriers where they are needed, and the
  planner of step v1 is more than a checker.
- **Placing the barriers ourselves costs up to 9%** when one follows every
  dispatch (b/a 1.01 to 1.09): Metal's own ordering is at least as good
  for work that cannot overlap.
- The gain falls with length, as if a short dispatch leaves most of the
  GPU idle and a long one fills it. That reading is not measured.

**What this does not show.** A frame. The scan is a small part of a
rasterize chain; chains share scratch today, so two cannot overlap as they
are; one kernel, one GPU. How much of a real frame could overlap:
`steps/ovl.md`.

Bytes equal the CPU's in all three orders, with and without shader
validation. Faults planted by the builder (three) and by the checker (the
second barrier of c left out) are caught.
