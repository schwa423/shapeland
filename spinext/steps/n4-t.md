# n4-t: audit, then tests, for what is left per pixel and per row in `composite` and `place` (D-83 item 1)

You are the test agent (D-19); a different agent builds. Branch
`spinext-n4`, off `spinext-n3` (n3 is built and checked; its judged
comparison is still to run, and n4 is not merged before it).

## Why

On a move frame `composite` is about two thirds of the GPU time
(`spinext/steps/n3-t.md`, "Why"; `research/spinext-gpu-scaling-followup.md`
section 9). Step n3 gave its coverage loop a 32-bit form. Its test
agent named two further candidates: the 64-bit keys that `composite`'s
per-pixel loop loads (and `segment` compares), and the loop over a
raster's rows in `place.metal`. **No behaviour changes: every pixel,
key, count and log stays what it is.**

## Part 1: audit (in your report, not in a tracked file)

For each candidate, and for anything else you find that is done per
pixel and could be done per tile, per instance or once:
- what is read or computed, how often, how wide; the bytes a pixel or
  a row loads from device memory; what of a key the loop uses;
- the form you would accept, with a proof sketch that its results are
  equal, and what bounds or checks it needs (`spinext/steps/g3.md`,
  "Kernel safety");
- what the committed tables under `spinext/reports/data/` and the
  follow-up's sections say its stage costs on Paris, Tiger and the
  text scenes, and so the most it could save. Mark inference as such;
- its assumption about Apple GPUs, and what it would mean on Vulkan at
  a subgroup width of 16 (D-103).

Rank them. **If no candidate could save 5% of a move frame's GPU time
on Paris, or 5% of `place` where `place` matters, say so and stop
here: that is a result.** Otherwise go on with the first one or two.

## Part 2: tests

As `spinext/steps/n3-t.md` part 2: tests the change cannot pass while
changing behaviour, on both sides of any condition and at its
boundary; equality with `cpu` for the smallest and the most instances
over a tile, z orders that cross work-group and segment limits, every
entry point that reaches the kernel, clips and opacities; any
condition as a pure function in the model with tests at its boundary.
`#[ignore = "n4"]` only where a test fails today. A skeleton or a
testing hook where the builder must add one. No kernel file is edited
in this step, no existing test, no protected file.

## Must pass

`spinext/scripts/check.sh fast OUT spinext-metal` with the prompt's
environment: every stage 0; any ignored case fails at a skeleton or
its assertion, not from a compile error or a timeout.

## Report

The audit and the ranking first; then as n3-t's report: files, each
test with the wrong kernel it catches and whether it passes today, the
check's status lines and totals, seconds added, every reading, and
what the builder needs to know.
