# Charter: why Spinext's GPU time grows with the surface, and what would stop it
Status: Started (2026-12-21, D-92)
Date: 2026-12-21 · From: D-91 · Feeds: the design that follows ·
Related: [spinext-metal-cost-audit.md](spinext-metal-cost-audit.md),
[gpu-2d-state-of-the-art.md](gpu-2d-state-of-the-art.md),
[spinel-like-renderer.md](spinel-like-renderer.md), OQ-41, OQ-43

## Summary

The study answers: where does the GPU time of a Spinext `metal` frame
go when the surface grows, which element counts does it follow, and
which changes would make it grow less, ranked by measured gain and by
what each would cost in rules and tests. Gathering agents read
Spinext's kernels, the compute Vello's shaders at the pinned revision
and this repository's notes; a probe build times each kernel and
counts its elements at two surface sizes; a synthesis agent writes
`research/spinext-gpu-scaling-findings.md`. Nothing is built on
`spinext`. What the renderer then changes is for the design that
follows.

## Why now

On Paris the GPU time of a Spinext frame about doubles from
1280 × 800 to 2048 × 2048 while the compute Vello's whole frame does
not grow ([vello-scenes.md](../spinext/reports/vello-scenes.md), both
result tables; data in `spinext/reports/data/vello-scenes` and
`vello-scenes-2048`).

| Paris, ms | 1280 × 800 | 2048 × 2048 |
|---|---|---|
| Spinext, full redraw: GPU time (of `frame_wall`) | 13.1 (of 63.3) | 28.7 (of 82.6) |
| the marker interval before the key sort ("place" row) | 10.3 | 24.2 |
| sort + segment | 0.35 | 0.37 |
| composite | 2.4 | 4.5 |
| Spinext, retained zoom: GPU time (of `frame_wall`) | 11.8 (of 33.4) | 24.1 (of 45.9) |
| compute Vello, full frame: `frame_wall` | 29.1 | 29.0 |

Tiger: the same interval 1.0 → 1.9 ms, composite 0.33 → 1.33 ms. The
growth is nearer the ratio of the surfaces' edge lengths than of their
areas, the sort does not grow, and keeping content between frames
(design/012, 017, 018) removes little of it: at 2048 × 2048 the
retained zoom's GPU time is 24.1 ms against the full redraw's 28.7 ms.
The stage rows are of the sampled `bench` blocks (first preparation).

## Questions

1. **By kernel.** Which dispatches make up the interval before the key
   sort, in a first-preparation and a second-preparation frame, and
   how long does each take on Paris and Tiger at both sizes? The
   present markers give one number for all of them.
2. **By count.** How many segments, pieces, keys, tiles and spans does
   each scene have at each size, and which count does each kernel's
   time follow? What is each kernel's time per element, and how far is
   it from the machine's copy bound
   ([sort.md](../spinext/reports/sort.md), "The ranking scatter")?
3. **Retention.** Which of that work does a retained frame repeat, and
   why?
4. **The compute Vello.** Which of its stages correspond, what does
   each scale with, and where does the surface size enter? How does it
   flatten on the GPU: how is output of varying length allocated, in
   what order, and what does the stage cost?
5. **Spinel and subgroups.** What do this repository's notes say about
   how Spinel's rasterization scales with input and with output size,
   and which of its stages use subgroup operations? What does Metal
   offer for each (SIMD-group functions), and is anything published
   about their cost on Apple GPUs?
6. **Options.** For each candidate: the gain the measurements support,
   what it changes (kernels, `SPEC.md` rules, byte equality with the
   CPU backends, tests), and its risk. Candidates to weigh, not a
   closed list: a larger tile (OQ-41); coarser pieces; fewer or fused
   passes; subgroup prefix sums in place of scan passes; flattening on
   the GPU (design/012 topic 2, option (B)); skipping work for kept
   content; overlapping CPU and GPU work (OQ-43).

## Method

- **Gathering**, on cheaper models, one note each, every claim with a
  file and line or a URL: (a) Spinext's `metal` frame as an ordered
  list of dispatches with what each scales with and where the markers
  sit; (b) the compute Vello's pipeline from its shaders at revision
  `9f56470`; (c) Spinel and subgroups from this repository's notes,
  and the web for Metal's SIMD-group functions and for flattening on
  a GPU. Spinel's source is not read: where the notes do not answer,
  the findings say so.
- **Measuring.** A probe (`research/spinext-gpu-scaling-probe/`: a
  patch that adds stage markers and prints counts, with its scripts)
  applied in a throwaway worktree, never merged. The main session
  runs it on a quiet machine under the GPU lock, at both sizes, on
  Paris and Tiger, first and second preparation.
- **Synthesis**, on Fable: answers to the questions, the options
  ranked, and what the measurements do not settle.

## Out of scope

Any change to a kernel, a rule or a test on `spinext`; the design
itself; whether builders may read published source (for the design
that follows, as in D-36).
