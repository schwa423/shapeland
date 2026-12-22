# Spinext on Vulkan: feasibility, and which variation ports best (charter)

Status: charter (2026-12-22). Findings go to
`research/spinext-vulkan-feasibility-findings.md`. Serves OQ-38 and
D-103 (Android on Vulkan will be an important target).

## The question

Josh (2026-12-22): if a Vulkan Spinext were started now, on macOS
through a Vulkan-on-Metal layer (MoltenVK, or LunarG's KosmicKrisp),
are some of the variations explored so far more amenable than others?
For example, the sort may need subgroup operations that are not
everywhere, while tile-based coverage may not. Matching the Metal
backend's GPU time on Vulkan-on-macOS would be an interesting result
(GPU time, since some CPU translation overhead is expected). And it
would be best started while the GPU backend is still byte-identical
with the CPU backends.

Scope set by Josh: devices that fall back to GLES are out of scope,
for Spinext and for the renderers it is compared with.

## Part 1: what Spinext's kernels need (from the code)

For each kernel file and each stage of the pipeline, the features it
uses, with file and line, and whether each use is essential or could
be replaced at what cost:

- SIMD-group operations (ballot, broadcast, all, prefix sum, sum,
  xor, is-first) and where the code assumes a group width;
- atomics, by operation (load, store, add, min, max, or, exchange)
  and by the memory they act on;
- 64-bit integers: keys, the segment walk, coverage; what the kernel
  steps n2 and n3 already removed;
- thread-group shared memory and barriers; thread-group sizes;
- indirect dispatch with counts written by earlier kernels;
- buffers shared with the CPU and read back; the one serial queue and
  hazard tracking that order GPU work today;
- compiling kernels from source at start; language version; any
  fast-math or precision setting; floats (which kernels, and whether a
  result depends on float rounding);
- counter sampling for stage timings.

The same inventory for the variations: today's pipeline (piece sort,
stored rasters); the per-tile form with today's rule, with the integer
rule and with float coverage (from the throwaway probe's patch and
`research/spinext-gpu-scaling-followup.md`); GPU flattening as far as
it is designed.

## Part 2: what each target provides (from sources)

For each need in Part 1: the Vulkan and SPIR-V/GLSL feature it maps
to, whether it is core or optional, and its support on:

- MoltenVK on Apple silicon (current release);
- KosmicKrisp on Apple silicon (current state, conformance claims);
- Android on Vulkan: current Adreno, Mali (Valhall and later),
  Xclipse and PowerVR, from the vendors' documents and the public
  device database (gpuinfo.org), with the share of devices where it
  is known;
- Fuchsia's Vulkan targets as far as public documents say.

Also: how the kernels would be written once for both backends (Slang,
GLSL, WGSL through naga, hand ports), and what each does to a kernel
that must be byte-identical; what other compute renderers and sorts
on Vulkan require (Vello through wgpu, public Vulkan radix sorts),
as reference points.

## Part 3: synthesis

- A table: variation by requirement by target, with what is missing
  and the cost of doing without.
- Which variation is the most portable, and whether the order of
  work changes: port before or after a coverage-rule change, before
  or after the per-tile decision.
- What byte-equality with the CPU backends buys a port (the
  conformance suite as the port's oracle; integer kernels and float
  differences between drivers), and what a float rule would cost
  there.
- What a Vulkan-on-macOS result would and would not show about
  Android.
- A staged plan as options, smallest first (for example the sort
  alone as a first target, since it has its own tests), each with
  what it would prove. No recommendation beyond the evidence.

## Method

Two Opus gatherers (Part 1 from the code; Part 2 from sources), then
a Fable synthesis. Every outside fact carries its source and date;
memory is marked. Gatherers do not read Spinel or its sort library
under the Fuchsia checkout, nor `spinext/spec-check/`, nor private
material. Nothing is built or run.
