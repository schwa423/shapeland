# Flattening on the GPU: study charter

Status: Charter (2026-12-22). Findings go to
`spinext-gpu-flattening-findings.md`. Basis: design/012 topic 2 (B),
design/017, design/018, SPEC R19, D-103.

## Why

Flattening curves on the CPU is a large share of a frame that enters a
new zoom level. Splitting it over CPU threads is being timed now; the
owner asked about doing it on the GPU instead. The scaling study names
it and leaves it undesigned.

## Questions

1. **What it could save.** From committed tables: the CPU time of
   flattening, its share by frame kind (zoom, rotate, crossing a level,
   first frame), and what early starts (design/019) and retained levels
   already hide. The best case for the whole frame, not the stage.
2. **Exactness.** R19 is stated for the CPU. Which operations of today's
   flattening have no exact equal in Metal or Vulkan shaders (64-bit
   floats above all)? Three ways: integers that every backend shares; a
   GPU rule that every CPU backend copies; a tolerance. What each does
   to goldens, to retained levels and to parity between backends.
3. **Output of unknown length.** Count then write, a bound from Wang's
   formula, fixed subdivision with instancing, one dispatch a frame:
   memory, passes, failure when a bound is passed. Nothing may make the
   number of dispatches grow with the number of items.
4. **How it meets the rest.** Items per segment, bounds and tile counts
   that the CPU takes from flattened paths today; strokes; the per-tile
   path's tables; early chains.
5. **How others do it:** Vello's compute flattening (Euler spirals) and
   why the newer Vello flattens on the CPU; Rive; Impeller; Skia
   Graphite; published work.
6. **Mobile and Vulkan:** no 64-bit floats, 16-wide and 128-wide
   subgroups, a weaker CPU beside the GPU.
7. **Verdict:** worth a probe now, later or not; the smallest probe; the
   figure that would end it.

## Method

Reading and arithmetic only: the repo and its committed tables, the
local Skia, Flutter and Vello checkouts, the web. Nothing is built or
timed.
