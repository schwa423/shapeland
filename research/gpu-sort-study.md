# Charter: a design study of published GPU sorts, for Spinext's sort
Status: Draft (charter; not yet approved)
Date: 2026-12-17 · From: D-36 · Feeds: the sort design that follows ·
Related: [radix-sort.md](radix-sort.md) and its findings, OQ-31

## Summary

The study answers: what do published GPU sorts, and renderers in
Spinext's family, do at the sizes and key widths Spinext sorts, and
which of their techniques could make Spinext's sort cheaper on Apple
GPUs with no dispatch count that grows with the keys and no read-back.
A research agent reads sources and writes
`research/gpu-sort-study-findings.md`: one record per source, answers
to the questions below, and techniques ranked for the design to weigh.
It builds nothing. What the sort then changes, and whether builders
may read published source, is for the design that follows (D-36).

## Why now

Sort is the largest cost on most damage-sized frames, and most of it is
fixed cost.

- Sort is the largest render stage on 52 of the 66 damage-sized frames;
  place and sort together are 0.56 to 0.74 of their GPU time
  ([s4-timing.md](../spinext/reports/s4-timing.md) items 2 and 3; the
  52 sums item 2's "largest stage" column). The frame's sort stage
  takes 131 to 480 µs over the 78 frames (item 4).
- In the Glyph batch's 532 µs rasterize chain, sort is 259 µs
  ([s4.md](../spinext/reports/s4.md), "Headline measurements").
- One key sorted in 6 passes takes 190 µs; 59 to 69% of a random-key
  sort's time at 5,986 to 16,971 keys is present at one key
  ([spinext-metal-cost-audit.md](spinext-metal-cost-audit.md) §5).
- At 2^24 keys the ranking scatter, as first measured, moved bytes at
  0.115 to 0.203 of the M1 Max's copy bound
  ([sort.md](../spinext/reports/sort.md), "The ranking scatter").

## What we have

**The present sort** (`spinext-sort`, design/004; chosen in design/006,
"The sort"; `SORT_PATH` in `spinext-metal/src/renderer.rs`) is an LSD
(least significant digit first) radix sort of 64-bit words on bits `lo`
to 63, with 8-bit digits, stable. The payload (a 21-bit record index)
rides in the low bits, so the sort is key-only. Each pass is a count
(one threadgroup per block of 1024 keys), a scan of four dispatches and
a ranking scatter (one SIMD-group ballot per digit bit), alternating
buffers `A` and `B`. A one-thread setup kernel reads the GPU-written
count and sizes every later dispatch, so a sort is 1 + 6P dispatches
for P passes, whatever the key count, with no read-back. design/007
packs keys into the bits a frame uses: 3 or 4 passes for frame keys and
for the batch's piece sort, which uses the same sorter. A look-back
path with Decoupled Fallback was faster on 76 of 78 key sets in a
standalone run on unpacked keys (s4-timing.md item 4); which path to
use (design/006 Q5, s4.md F2) is open.

**The existing radix-sort research**, all written for design/004:

- `radix-sort.md` (charter, 2026-12-12).
- `radix-sort-survey.md` (2026-12-12): published LSD and MSD designs
  from Satish et al. to Onesweep and Decoupled Fallback, with reported
  throughput; open compute-shader sorts with licence and Fuchsia
  lineage; Apple's limits; memory-traffic bounds; stability.
- `radix-sort-fuchsia.md` (2026-12-12): Fuchsia's `radix_sort` in prose.
- `radix-sort-gridwise.md` (2026-12-13): Gridwise's Onesweep against our
  look-back path.
- `radix-sort-comparison.md` (2026-12-14): our sort against Fuchsia's.

**The gap.** All five aim at throughput at 2^16 to 2^24 keys. None
covers Spinext's regime (20 to 70,000 keys, where fixed cost per pass
dominates), few-dispatch or one-threadgroup sorts, merging into a mostly
unchanged sorted run, segmented sorts, or what renderers do instead of
a global sort.

## Questions

1. Which published designs fit 10^4 to 10^6 keys, and 20 to 10^4, with
   21 to 64 sorted bits, on Apple GPUs (tile-based; SIMD width 32;
   32 KB of threadgroup memory)?
2. Passes and dispatches per sort as a function of n and key bits. Does
   any keep dispatches independent of n? Does any need a read-back
   between passes?
3. What sets the fixed cost floor (one-threadgroup sorts, fused passes,
   a path chosen by size), and where does each cross over?
4. Digit width against threadgroup memory and occupancy: what do
   designs choose, and why?
5. Key-only 64-bit, 32-bit key with 32-bit value, or an indirect sort
   (indices sorted, payload gathered after): which moves fewer bytes
   for Spinext's packed keys?
6. Which designs are stable, and at what cost?
7. What does a mostly unchanged input allow (D-33): merging a small
   sorted delta into a large run, or sorting only the damaged range,
   against a full sort; with what cost model?
8. What do Spinel, Vello's compute pipeline, `vello_gpu`, Forma and Rive
   do instead of or around a global sort (binning, per-tile lists,
   segmented sorts, prefix sums), and what does each give up?
9. What are the fastest published figures, on what hardware, normalized
   as a fraction of that device's copy bandwidth and as keys per second
   scaled to the M1 Max's measured copy bound (385 GB/s, sort.md)?

## Sources

"Repo" means cited in the named doc; "memory" means from the charter
writer's memory, to be verified in the study, existence included. Any
network fetch is a **download**; only the Fuchsia checkout is local.

| Source | What | Licence | Where | Download |
|---|---|---|---|---|
| *Papers* | | | | |
| Satish 2009; Merrill, Grimshaw 2010; Stehle, Jacobsen 2017; Onesweep 2022; Decoupled Fallback 2025 | radix sorts, scan | n/a | repo: survey | yes, Q2 and Q3 only |
| Merrill, Garland 2016 | look-back scan | n/a | repo: survey (unopened) | yes |
| Schmid et al. 2022 | segmented sort | n/a | repo: survey (second-hand) | yes |
| Odeh et al. 2012, Merge Path; Green et al. 2012, GPU Merge Path | parallel merge | n/a | memory | yes |
| Ashkiani et al. 2016, GPU Multisplit | bucketing | n/a | memory | yes |
| *Implementations* | | | | |
| Gridwise, GPUSorting, FidelityFX, VkRadixSort, vulkan_radix_sort, forge-sort, AppleNumericalComputing | radix sorts | survey table | repo: survey | yes |
| CUB segmented and merge sorts | CUDA reference | BSD-3 (memory) | memory | yes |
| ModernGPU | merge, segmented sort | unknown | memory | yes |
| MLX sort | native Metal | MIT (memory) | repo: survey, unread | yes |
| *Renderers* | | | | |
| Spinel, Forma | sort of tile keys; Forma's GPU sort from memory | BSD; Forma to verify | repo: spinel-like-renderer.md, gpu-2d-state-of-the-art.md | no (local) |
| Vello compute, `vello_gpu` | binning, no key sort; `vello_gpu`'s strip sort from memory | Apache-2.0 or MIT (memory) | repo: gpu-2d-state-of-the-art.md | yes |
| Rive, mindbrix Rasterizer | CPU sorts | in their notes | repo: their notes | no new reading |
| Gaussian splatting (Kerbl et al. 2023) and ports | per-frame (tile, depth) key sort | varies | ports in survey; paper's use of CUB from memory | yes |

Fuchsia-derived ports (wgpu_sort and those built on it) add nothing
over Fuchsia's own and are not read.

## Method

- **Order:** renderers (Q8); small-n and merge sources (Q3, Q7);
  implementations (Q2, Q4, Q5); papers only where the survey has gaps.
- **Record per source:** algorithm; pass structure; memory;
  dispatches as a function of n and key bits; read-backs; reported
  performance with hardware, key type and n; fit to Metal and to
  Spinext's packed keys; licence; [V] and [I] marks as in the survey.
- **Measurement:** no new implementation. Once design/009's harness
  exists, at most one baseline run of the present paths on the frames'
  packed keys, which also closes F2.
- **Box:** one research agent; at most 20 sources in depth; if the box
  runs out, the findings list what is unread.

## Rules

- Only the research agent reads source; builders read the findings.
- Findings describe techniques, data layouts, pass structures and
  results in prose, tables and diagrams, with citations; no quotation
  beyond a line or two; licence noted per source. No code is copied.
- Nothing under `//private/` is quoted; nothing in the Fuchsia checkout
  is modified; what of it is read is decision 2 (design/003 bars
  builders, not researchers, from Spinel's source).

## Deliverable

`research/gpu-sort-study-findings.md`: summary; answers to Q1 to Q9;
source records; a table normalized as in Q9; techniques ranked by
expected gain on Spinext's frames against risk, each with the test or
measurement that would confirm it; "Not known". The sort design takes
the candidate structures, their dispatch and memory costs at Spinext's
sizes, and a reading list it may give builders.

## Decisions needed from the owner

1. **Sources and downloads.** (i) The repo's citations only; (ii) those
   plus the "memory" entries, fetched as the list approved here;
   (iii) open search. **Pick (ii):** it reaches Q3, Q7 and Q8, which no
   existing doc covers, and every fetch is on an approved list.
2. **The Fuchsia checkout.** (i) Not read; (ii) Spinel's place and sort
   call sites and Forma's sort, not `radix_sort` again; (iii) all.
   **Pick (ii):** `radix_sort` is read twice already; Q8 needs how the
   renderers use a sort.
3. **The timing harness.** (i) Wait for it; (ii) run in parallel and
   add the baseline when it lands. **Pick (ii):** the study is reading,
   and the harness's first step is being built now.
4. **Incremental sorting (D-33).** (i) In this study, with a design;
   (ii) techniques and costs only (Q7), the index left to the flattening
   design; (iii) out. **Pick (ii):** that design needs the cost model,
   and designing the index here would duplicate it.

## Not known

- Whether the "memory" sources exist as described, and their licences.
- Whether Forma's GPU backend sorts on the GPU, and how.
- The frame's packed sort timed alone (s4.md, "Unverified"); the
  fixed-cost figures above are from unpacked keys at 6 passes.
- Whether keys in place order sort slower than random ones (cost
  audit §5).
