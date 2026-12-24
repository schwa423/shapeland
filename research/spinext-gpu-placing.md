# Charter: placing a zoomed scene's shapes on the GPU

**Question.** While a whole scene zooms or turns, the CPU visits every shape
every frame: it transforms its box, culls it, makes its key, looks it up and
hands it over. On Paris at 1280 × 800 that is most of the 18.6 ms the CPU
builds in a 25.5 ms frame (`spinext/reports/cpu-trace-paris.md`): 10.2 ms
placing, 7.8 at commit. When every shape moves by the same transform, how much
of it could the GPU do, so that the CPU's share no longer grows with the
number of shapes?

**Why now.** design/033 takes a few ms off this path and is close to what
reworking the CPU loop can give (`research/spinext-cpu-frame-cost-findings.md`
rejects the rest). design/017 already transforms the points on the GPU; the
per-shape work around it stayed on the CPU.

**To find out**

1. What each per-shape output of the CPU is needed for (cull, key, slot,
   bounds, the capacities checked before a dispatch, the counters), and which
   of them the CPU must know before the GPU runs.
2. Which frames qualify: a common transform over a long run of shapes whose
   paths, paints and order did not change. How a frame would be told so: a
   retained list of instances in GPU memory, edited by difference.
3. The kernels it takes: cull, bounds, allocation by prefix sum, indirect
   dispatch. Their expected cost on an M1 Max from measured rates in this
   repository, with the number of dispatches fixed, never per item.
4. What happens to rasters kept from frame to frame, detail levels, early
   flushes, capacity failures and byte-identical output with `cpu`.
5. How it fits the per-tile design (design/023, undecided), a Vulkan port with
   16-wide subgroups and 128 MiB bindings, and the Fuchsia subset.
6. What others do: Vello's scene encoding, Rive, Spinel's place stage (from
   this repository's own notes only), GPU-driven rendering in game engines.
7. The cheapest probe that would settle whether it is worth a design, with a
   rule fixed beforehand.

**Not in question:** changing pixels; the paint order; flattening (settled in
`research/spinext-gpu-flattening-findings.md`).

**Method.** Reading code and this repository's reports; web sources for 6.
No builds, no GPU. Findings go to `research/spinext-gpu-placing-findings.md`,
claims marked measured, read, inferred or guessed.
