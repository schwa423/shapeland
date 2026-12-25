# By how much pixels differ, and what storing the differences costs

Status: findings of probe gi1 (D-158), 2026-12-24. Fills in what
`research/spinext-graded-identity.md` ("the study") had no figures for.
Code: `spinext/crates/spinext-cpu/examples/gi1_differences` (branch
`probe-levels`, never merged). CPU only; no figure here is a time.
**No pair below is a second GPU.**

## What the owner asked

**Would a histogram for each picture catch a moved edge?** A histogram
here is a count of pixels by size of difference from the reference. It
depends on how it is used:

- **Compared for equality with a stored one: yes.** One edge was moved by
  1/32 pixel in each scene, once the tallest and once the one of median
  height. Of about 1,240 cases a pair that changed the picture, the
  histogram stayed the same in one, and only under a change of rule. But a
  hash of 8 bytes catches every case, and both break on any harmless change.
- **As a limit that harmless differences must fit under: yes for float
  rounding, no for a change of rule.** Under float rounding the limits catch
  647 of 649 moved tallest edges and 568 of 589 median ones. Under the change
  from today's coverage rule to rule I they catch 638 of 648 and only
  194 of 591.

What catches it is mostly the **largest difference** and not the counts. A
vertical edge moved by 1/32 pixel changes its pixels by 8 levels (a level is
1/255). Float rounding changes a picture by at most 2; the change of rule by
up to 7 (9 on Tiger), so little room is left there. The counts earn their
place on other faults: every value of one shape raised by one level is
invisible to the largest difference and caught by a count or a tile limit in
666 of 693 pictures.

**Can the exact differences be stored? Yes, and they are small.** Position
and size of every differing pixel, compressed, in bytes:

| Finished pictures | 769 goldens | Tiger, 2 sizes | Paris, 2 sizes |
|---|---|---|---|
| The pictures themselves, as PNG | 1,181,891 | 1,004,985 | 7,024,843 |
| Hashes | 6,152 | 16 | 16 |
| Float rounding (`f64, f32`) | 149 | 110 | 988 |
| Another compiler (`f32, f32 built otherwise`) | 160 | 140 | 993 |
| Rule I with its area in float | 5,351 | 16,832 | 107,174 |
| Change of rule (`today, rule I`) | 39,273 | 120,642 | 672,200 |

- Histograms are no cheaper where it matters: 32 bytes for the goldens under
  float rounding, 3,349 under the change of rule.
- At coverage, before blending, the same rows cost more on large scenes:
  goldens 202, 220, 7,149 and 39,809 bytes; Paris 6,096, 5,581, 604,740 and
  2,709,542.
- **My reading:** for a device that differs only by rounding, store the exact
  differences and not a histogram. A histogram can be computed from them, and
  they also say where. For a change of rule, store new pictures or hashes, as
  now. The size on a real second GPU is not known.

## What was compared

*Coverage*: the 8-bit value a shape gives a pixel. *Picture*: the result
after blending. *Entered value*: a pixel of a shape's tile that one of its
edges enters. *Edge value*: any pixel of such a tile (the study's base).

| Pair, reference first | Stands for |
|---|---|
| `today, rule I` | A change of rule, not a device's noise |
| `today, f32` | A float kernel of another formula than the reference's |
| `f64, f32` | Float rounding of one formula, on one CPU |
| `f32, f32 built otherwise` | One kernel, other order of sums and fused multiply-adds |
| `rule I, its area in f32` | A float kernel of rule I. None exists on a GPU |
| `its area in f64, in f32` | Rounding alone in the pair before (added after the first run) |

The f64 and f32 kernels are CPU copies of the closed form that `probe-d2`
timed; pictures of every pair are composited by the unchanged `cpu`.

## Counts

Differing values in all, and the largest difference in levels:

| Pair | Coverage: goldens | Tiger | Paris | Picture: goldens | Tiger | Paris |
|---|---|---|---|---|---|---|
| `today, rule I` | 88,754; 6 | 200,197; 9 | 2,337,791; 8 | 59,351; 7 | 84,171; 9 | 514,227; 7 |
| `today, f32` | 129,905; 7 | 255,488; 8 | 3,387,365; 8 | 85,129; 7 | 114,504; 8 | 732,720; 7 |
| `f64, f32` | 110; 1 | 51; 1 | 1,123; 1 | 84; 2 | 20; 1 | 279; 2 |
| `f32, f32 built otherwise` | 87; 1 | 47; 1 | 1,045; 1 | 58; 2 | 26; 1 | 285; 2 |
| `rule I, its area in f32` | 10,908; 1 | 17,133; 1 | 249,018; 1 | 8,181; 2 | 8,206; 2 | 58,268; 4 |
| `its area in f64, in f32` | 21; 1 | 66; 1 | 979; 1 | 12; 2 | 35; 1 | 255; 2 |
| *Entered values, or pixels* | 864,812 | 443,432 | 6,366,317 | 26,836,803 | 5,218,304 | 5,218,304 |
| *Edge values* | 8,751,104 | 5,604,608 | 88,541,184 | | | |

Scenes where a moved edge changed the picture, and what caught it (largest
difference / only another limit / nothing), goldens:

| Pair | Tallest edge | Median edge |
|---|---|---|
| `today, rule I` | 648: 613 / 25 / 10 | 591: 152 / 42 / 397 |
| `f64, f32` | 649: 645 / 2 / 2 | 589: 546 / 22 / 21 |
| `f32, f32 built otherwise` | 649: 645 / 2 / 2 | 589: 546 / 24 / 19 |
| `rule I, its area in f32` | 648: 644 / 3 / 1 | 591: 546 / 20 / 25 |

At coverage the float pairs miss 0 of 743 tallest and 2 to 4 of 698 median
edges; the change of rule misses 2 and 385.

**These limits flatter the check.** They are the tightest that all clean
scenes pass, taken from the same scenes they then judge.

## Predictions against figures

Section numbers are the study's. The conditions were written into the code
before the first run.

| Prediction | Figure | Result |
|---|---|---|
| 4.1: limits cannot stand in for a change of rule. Falls if they catch 9 in 10 of both moved edges | Pictures: 98% of tallest, 33% of median. Coverage: 99.7% and 45% | **Stands** |
| 4.3: float against its own formula differs by one level at most, at coverage | Largest is 1 in every float pair, on every scene | **Stands** |
| 4.3: on 1 to 3 edge values in 100,000 | `f64, f32`: goldens 1.3, Tiger 0.9, Paris 1.3 | **Stands**, at the low end |
| 4.3, the same for a float kernel of rule I | 125, 306 and 281 in 100,000, far over the budget of 6. Its rounding alone: 0.2, 1.2 and 1.1 | **Falls.** The cause is a design difference: rule I rounds each piece's area down and this kernel does not |
| 4.3: hardly any tile holds three differing values, since they fall independently | `f64, f32`: 10 tiles in the goldens (worst 12), 15 in two Paris pictures (worst 5) | **Falls.** They cluster |
| 2.2 (a): nothing differs where no edge enters | 0 in every pair | **Stands** |
| 2.2 (c): counts are needed beside the largest difference | They catch most raised shapes, which it misses | **Stands** |
| 2.2: runs of equal sign as a limit. Needed if clean runs are 1 or 2 and tiles do not catch the same | Clean runs are up to 2 in the goldens, 3 on Paris, 4 in its pictures with rule I in float. Raised shapes, coverage: run limit 733 of 744, tile limit 719 | **Little gained.** The length of a moved edge's runs was not printed |
| 2.4: a pixel moves by no more than its layers' coverage differences together | Never exceeded, by any pixel of any pair | **Stands**, and can be a check. Observed, not proved |
| 2.4: counts grow with depth | Stacks of 1 to 64 shifted layers: 1.2% to 11.7% of pixels under the change of rule. Among pixels under equally many layers the share stays at 7 to 10% | **Reworded**: they grow with the number of edges |
| Whether the largest difference grows with depth | One shape repeated 64 times: 2 to 35, with 4 at coverage | **Yes.** A picture needs the bound of 2.4, not one number |
| 2.3: store exact differences if the goldens need under 100 KB | 149 bytes to 5.4 KB for the float pairs | **Store them** |
| 2.3: a new compiler alone breaks a pinned hash | 12 golden scenes, 58 pixels | **Yes**: limits are needed at a compiler or driver update too |

**Why differences cluster.** In the goldens, 108 of the 110 differing values
of `f64, f32`, and all 87 of `f32, f32 built otherwise`, are ties: the exact
value is half a unit (a unit is 1/2048 pixel), and any error tips it. One
scene with a slanted line holds 85 of the 110. Rounding at a point where round
coordinates do not fall might remove most of them; that is an idea, not
tested. (Counted with an instrumented copy, not by the committed code; not
done for Tiger or Paris.)

The smallest seeded fault, one unit too much in one shape, passes every limit
of `f64, f32` in 131 of 223 scenes at coverage. The study said it could pass
in small shapes; it passes in most scenes.

## Checks

- `goldens stacks` (790 scenes) and `tiger paris` (4): no check failed.
- `cpu` gives this tree's goldens, also when its coverage takes the detour
  through bytes that the other rules take.
- **Rule I gives `spinext-rule`'s goldens.** Three image scenes failed at
  first. Their images hold coverage bytes made by each branch's own rule, so
  the input differs. With that branch's fixture file, in a scratch copy, all
  three match. The code now names them as exceptions; the fixture here is
  unchanged.
- Rule I was not checked against a golden on Tiger, Paris or the stacks.

## Not known

- **A second GPU.** Division, fused operations and fast-math rules of another
  family may give more, larger or otherwise placed differences than this
  CPU's float. The sizes above are a guide for that, not a forecast.
- **Whether a GPU repeats itself.** Stored differences need the same bytes
  every run. The float kernel as probed does not give that (the study, 4.2).
- **Whether the limits hold for scenes they were not set on.**
- **Moved edges in the Tiger and Paris pictures.** Faults were drawn into
  pictures for the goldens and stacks only, to save memory. At coverage
  every float pair caught both edges there.
- **Other stages.** Only path coverage was varied: no blur, gradient or
  distance field.
