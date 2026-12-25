# The stroking probe: lines made directly, against kurbo's outline

Probes P1 and P4 of `research/stroking-findings.md`, for our own stroker (OQ-105).
Tables: [holes](data/stroke-probe/holes.md), [counts](data/stroke-probe/count.md),
[times](data/stroke-probe/time.md). Code: branch `probe-stroke`, example
`stroke_probe`. Timed 2026-12-25 on a quiet machine: middle of 41 rounds, one run.

**Making lines directly is worth it on curved art, but the first figure flatters.**
0.13 to 0.16 of kurbo's time on the Tiger belongs to a route that exceeds the
tolerance on 13 to 22 of its 52 strokes. Held nearly to the tolerance (three checks a
step: 1 to 3 strokes, 5% over) it is 0.19 to 0.22, with 0.47 of the edges. Against kurbo with
its error split the best way found, 0.24 to 0.38.

## Times

The set, in µs; in brackets, over today's route. Straight and curved are the corpus's.

| set, px a unit | today: kurbo | kurbo, fit 0.025 | direct, middle check | direct, three checks |
|---|---|---|---|---|
| Tiger, 4 | 1271 | 729 (0.57) | 206 (0.16) | 278 (0.22) |
| Tiger, 16 | 2484 | 1672 (0.67) | 336 (0.14) | 476 (0.19) |
| Tiger, 64 | 4429 | 3553 (0.80) | 593 (0.13) | 869 (0.20) |
| curved, 1 | 285 | 250 (0.88) | 120 (0.42) | 164 (0.58) |
| curved, 4 | 389 | 359 (0.92) | 195 (0.50) | 281 (0.72) |
| curved, 16 | 567 | 528 (0.93) | 344 (0.61) | 518 (0.91) |
| straight, 1 / 4 / 16 | 32 / 33 / 33 | the same | 13 / 14 / 14 (0.42) | the same |

## What the saving is made of

| | kurbo's fit against our points | fewer edges to store | storing an edge more cheaply |
|---|---|---|---|
| Tiger, 4 / 16 / 64 | 85 / 86 / 86% | 9% | 6 / 5 / 5% |
| curved, 1 / 4 / 16 | 68 / 58 / 34% | 9 / 12 / 18% | 23 / 30 / 47% |
| straight | none | 57 to 60% | the rest |

So on the Tiger it is the route: with our edge count kurbo would still take 5.7 to
6.9 times as long. Fewer edges matter later, where each is drawn. (Fewer edges are
charged at today's cost of storing one, 10 to 12 ns; straight 19.)

On straight strokes there is nothing to gain in the stroker: kurbo takes 6.7 µs,
we 6.9. The 0.42 is design/036's corners (715 edges for 1,280) and a finish that skips
`flatten()`'s checks. Through `flatten()` it is 0.69.

## By the rules written beforehand

| Rule | Result | So |
|---|---|---|
| kurbo leaves holes in tight bends | as predicted, 3 of 3 | the finding stands |
| direct leaves one | none in those cases; 4 points on single Tiger curves at 64 | since explained and closed (fl2) |
| today / direct at least 3 | 6.2, 7.4, 7.5; three checks 4.6, 5.2, 5.1 | **lines (Q1 a) stand on speed** |
| keeping kurbo's outline for a factor of 16 in zoom is cheaper | flattening a kept one costs as much as direct on the Tiger (0.94 to 1.04), 0.56 to 0.57 of it on the curved corpus; over 4 levels direct takes 0.27 to 0.39 of fit and flattening on the Tiger. Curved corpus: 0.98, 0.96, **1.21** | Q5 a stands on the Tiger, not on strokes like the corpus's at 16 |
| direct over 0.3 ms at any level | 0.34 at 16, 0.59 at 64; none over 1 | **lent threads from the start** (Q6) |
| over 1.1 of today's edges | 0.47 | nothing |
| over 1.25 of the fewest | 1.13 to 1.17 | no probe of Euler spirals |
| own steps for each side | would save 2% | no |
| the middle check is not enough | 1.3 to 1.8 tolerances off | three, or a bound |
| no check will do | up to 19 tolerances off on the Tiger | no |
| tight steps over 1 in 100 | 1.2 to 1.3 in 100 | count them on more art (P2) |

Guessed: a third fewer edges, a fifth to a third of the time. Both were too careful
for the Tiger; for the curved corpus the time was too hopeful.

## Fair, and not

**Fair.** kurbo's time holds its fit, the conversion and `flatten()`; both end in the
stored form. One error budget, 0.0686 px. The same input, joins and caps: with kurbo's
own corners the Tiger's ratio is 0.16, 0.13, 0.12, so design/036 gives none of it.
Working buffers are kept in both; allocations are 2.0 a stroke against 2.0 to 4.0.

**In direct's favour.**

- *Accuracy.* kurbo never exceeds the budget and uses 0.82 to 0.93 of it. Direct
  exceeds it as said; and one corpus stroke with nearly no control legs is 10.8
  tolerances off at 16 px a unit, three checks or not.
- *Today's split of the budget is poor.* A fit of 0.025 px is quicker, within the
  budget on every stroke of the Tiger and the corpus, with 9 to 14% more edges on the
  Tiger, 16 to 17% on the curved corpus. Changing that constant is a gain to have now.
- *Its own finish.* Through `flatten()`: 0.19 to 0.22 on the Tiger.
- No dashes, no checks of the input; kurbo is general code.

**Against it.** Edges saved again in every frame that draws them are not counted.

## P against G

This run holds neither. fl2 timed them on a busy machine; its times for the routes in
both runs (best of 40 there, middle of 41 here) are within 6%, so they will do for
ratios.

| Tiger, 4 / 16 / 64 | three checks | P | G |
|---|---|---|---|
| time, ms | 0.28 / 0.48 / 0.87 | 0.47 / 0.81 / 1.26 | 0.64 / 0.93 / 1.45 |
| today / it | 4.6 / 5.2 / 5.1 | 2.7 / 3.1 / 3.5 | 2.0 / 2.7 / 3.1 |
| kurbo, fit 0.025 / it | 2.6 / 3.5 / 4.1 | 1.5 / 2.1 / 2.8 | 1.1 / 1.8 / 2.5 |
| edges, of today's | 0.47 / 0.47 / 0.47 | 0.63 / 0.58 / 0.54 | 0.51 / 0.47 / 0.45 |
| Tiger strokes over | 3 / 1 / 1 | 0 | 0 |

- **G over P still.** P saves 0.12 to 0.18 ms a level and draws 2,000 to 5,200 more
  edges. At 11.65 ns to prepare a line (design/013) G is even after 3 to 7 frames that
  prepare them anew. P breaks the rule of 1.25 times the fewest (1.34 to 1.57), G
  does not (1.10 to 1.23). On the curved corpus P takes 10 ms, G 0.26 to 0.66.
- **But the real rival is the probe's own rule.** It takes about half of G's time for
  as many edges, within 8%. It pays with misses: small on the Tiger, not on the
  corpus stroke above, which G gets right. With G the speed argument is
  weak: 1.1 against the best kurbo at 4 px, and no gain on the curved corpus (0.85,
  0.99, 1.14 of today's time). G then rests on its edges and its error.
- **Both pass 1 ms at 64**, which by the rule above reopens where the stroker runs.
- **Worth trying first:** the probe's rule for where steps go, G's bound as its only
  check. One bound a step, where G takes 1.6 to 2.2. Not written.
- G's bound is a sketch: searched to the end it was 2.7 tolerances off once.
