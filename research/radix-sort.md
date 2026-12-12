# Charter: a GPU radix sort for Spinext
Status: Charter; findings pending · Date: 2026-12-12
Feeds: a design doc for the sort (`design/004`, not yet written)
Related: [spinel-like-renderer.md](spinel-like-renderer.md),
[design/003](../design/003-spinext.md) (milestone S4's sort stage)

## Why

Spinext's `metal` implementation needs to sort tile keys on the GPU
(design/003, S4). A sort is generic, has a trivial oracle, and is the
first Metal compute code the plan needs, so it can be built and tested
ahead of S4 as a standalone library. Nothing is built until its design
doc is approved (D-1). This research feeds that doc.

## What Josh decided (2026-12-12)

- **Keys are 64 bits.** Spinel uses only the 64-bit variant of Fuchsia's
  `radix_sort`; no 32-bit variant is planned here.
- **Partly clean room.** One researcher reads Fuchsia's `radix_sort` and
  writes down its requirements and notable design points in prose. The
  builder implements from those notes and never reads that source. The
  result is compared with Fuchsia's implementation afterwards.
- **Look beyond Fuchsia.** Published work and other implementations may
  inform the design, and should give a way to say how close the result
  comes to the best achievable.

## Questions

### A. Fuchsia's `radix_sort` (findings: `radix-sort-fuchsia.md`)

The source is in the local Fuchsia checkout's history at commit
`e6d45db4f47ad782e436af136eeead11dbfa268a`, under
`src/graphics/lib/compute/radix_sort`, with its caller under
`src/graphics/lib/compute/spinel`.

1. What does a caller have to provide, and what does it get back? (key
   width, count limits, buffer sizes and padding, whether the count may
   be known only on the GPU, which buffer holds the result)
2. Which bits are sorted? When the sorted bits are not a whole number of
   digits, what happens to the extra bits of the partial digit? Is the
   result a stable sort on exactly the requested bits?
3. What is the structure of a pass (histogram, prefix sum, scatter), how
   many dispatches per pass, and what is shared across passes?
4. What does each per-vendor configuration vary, and why?
5. How does Spinel call it: which bits, how many keys, how often?
6. What is notable or unusual in the design, and what constraints of
   Vulkan or of particular GPUs shaped it?

### B. Published work and other implementations (findings: `radix-sort-survey.md`)

1. What are the main published GPU radix sort designs, what does each
   change, and what throughput does each report, on what hardware and
   key type?
2. Which open implementations target compute shaders (Vulkan, Metal,
   WebGPU, HLSL)? Which of them derive from Fuchsia's `radix_sort`? The
   builder must not read those.
3. Does Apple ship a GPU sort, or guidance that bears on one (Metal
   compute limits, threadgroup sizes, atomics, memory on Apple GPUs)?
4. What bounds the throughput of a least-significant-digit radix sort,
   and how would we measure that bound on an M1? (memory traffic per
   pass against measured copy and scatter rates is the expected answer;
   say whether the literature supports it)
5. Does stability cost anything, and do the fastest designs keep it?

## Rules for both researchers

- Prose only: no source code copied into the findings, from any
  implementation. Cite files with line numbers, and papers and pages by
  title and URL.
- Mark each statement as verified in a source, or as inference.
- Facts only where the charter asks for facts; recommendations go in a
  final section, kept apart.

## Out of scope

The sort's API and design (that is `design/004`), tuning, and any change
to design/003's milestones.
