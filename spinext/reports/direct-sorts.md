# Sorts of known size dispatched directly (step j7): not merged

One M1 Max, mains power, two runs of 16 a side (`data/j7-direct`,
`data/j7-direct-2`, 2026-12-23), commit `5591363` on `spinext-direct`.

The change starts a sort for the most items it could have, in place of asking
the GPU for the count first, which saves the GPU a dependent step. The rule
was fixed before the runs: kept if Tiger's pan or full redraw is established
faster and no row is established slower twice (D-66).

- **Gain:** Tiger at 1280 × 800, full redraws: `frame_wall` 0.973 to 0.986,
  established in four of eight rows
  (first run only; the repeat timed the rows that had read slower).
- **Loss, twice:** Paris 1280 × 800 `deep-zoom` `frame_wall` 1.022, then 1.025,
  11.50 to 11.80 ms, both established.
- The first run's other slower rows did not repeat: Tiger 2048 `move` 1.060,
  then 1.003; Paris 2048 `deep-move` 1.061, then 1.006.
- `gpu_gap` of two Tiger level crossings is slower twice, by 1 and 6 µs.

**Verdict: dropped by the rule.** Deep zoom has few segments and many possible
ones, so a sort sized for the most does needless work there (a guess; no row
shows it). A form that picks by the ratio of the two could keep Tiger's 2 to
3%; it is not planned.
