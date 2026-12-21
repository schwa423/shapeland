# Gathering note: Spinel, subgroups, flattening, and Metal SIMD-group facts

Scope: pull statements from existing notes and from the web for the GPU scaling study. No builds, no cargo, no downloads, no tracked file changed.

**Conventions.**
- `R:path:line` means a note in the worktree `/Users/josh/code/shapeland/.claude/worktrees/spinext/`, so `R:research/spinel-like-renderer.md:36` is `research/spinel-like-renderer.md` line 36 of that worktree.
- `W:URL` means a web page read by this agent.
- Every quote is 15 words or fewer.
- Tag per statement: **[measured]** the source reports a measurement; **[asserted]** the source states it without a shown measurement; **[inferred by note author]** a repo note's own inference, carried over and labelled as such; **[snippet]** seen only in search-result text, not in a fetched page.
- "not found" means the search or the fetch did not produce the item.

---

## Part 1: from the repository's notes

### 1a. Spinel rasterization stages and what one invocation processes

1. **Paths.** Built on the host from lines, quadratics, cubics, rational and projective variants, copied to the GPU. [asserted; R:research/spinel-like-renderer.md:32-34, tagged [V] by the note, meaning verified in source by the main session]
2. **Rasters.** "flattened and rasterized on the GPU into per-tile segment records". [asserted; R:research/spinel-like-renderer.md:35-40, tagged [R], a reader subagent's report not spot-checked]
3. **Compositions.** Rasters placed on layers become composition keys (TTCK), radix-sorted and segmented into per-tile runs. [R:research/spinel-like-renderer.md:40-41, tag [R]]
4. **Stylings.** A per-layer command program (fill rule, colour, blend, group enter/leave). [R:research/spinel-like-renderer.md:42-44]
5. **Render.** One subgroup per tile; the kernel walks sorted keys and runs the styling program. [measured? no: asserted by the note as [R]; R:research/spinel-styling.md:192-196, "Each render subgroup takes one offset (render.comp 1627-1654)"]
6. **Store.** "Copy the whole surface into the caller's Vulkan image." [R:research/spinel-like-renderer.md:47]

Per-invocation work for each stage (what one thread, one workgroup or one subgroup processes): partly found.
- Rasterize: "Lines are cut into per-pixel-row slivers and split at pixel columns, with rounded slice points". [V for the y slivers in `rasterize.comp`, C for the x split; R:research/spinel-like-renderer.md:51-57]
- Render: per-tile subgroup, see 1a.5. Each lane holds one tile row, or part of a row. [R:research/spinel-styling.md:170-172]
- Raster and sort per invocation: not found beyond the above.

**Conflict to note.** R:research/spinel-like-renderer.md:36 says Spinel flattens on the GPU. R:research/gpu-2d-state-of-the-art.md:89 says "There is no CPU flattening" and cites R:research/spinel-like-renderer.md:28-47. R:research/gpu-2d-state-of-the-art.md:68 says the CPU does flatten in `vello_hybrid`. The Spinel GPU-flatten claim is tagged [R]; no other note checked it.

### 1b. Cost versus input size (paths, segments) and output size (surface, tiles, pixels)

- **Keys.** "Keys scale with covered tile area × depth, not with edges: each interior span expands to one key per tile at placement." [C, the critic subagent's conclusion; R:research/spinel-like-renderer.md:82-83]
- **Sort cost.** Each sort is a constant chain: "one 5-pass radix sort" over composition keys. [R:research/gpu-2d-state-of-the-art.md:97]
- **Radix traffic formula.** "This keeps traffic near N·K·(1 + 2P)." [I, the note's recommendation; R:research/radix-sort-fuchsia.md:575-577]
- **Radix wait.** "The bound is still keyval traffic per pass." [I; R:research/radix-sort-fuchsia.md:626-627]
- **Whole-surface copy.** Spinel "copies the full extent to the caller's image on every submit". [R:research/gpu-2d-state-of-the-art.md:102, measured? the source is R:research/renderer-damage-findings.md:358-386, which this agent did not read; tag [R]]. Cost: "copies the whole 4 MB target every render (161 µs)" [measured by the Spinext cost audit as cited; R:research/gpu-2d-state-of-the-art.md:351]
- **Empty tiles.** "Tiles with no keys are not visited, so the render writes nothing to them." [R:research/spinel-styling.md:238-239, tag [R]]
- **Per-tile traversal.** A tile's layer walk runs whether or not a layer covers it; "Early exit. There is none in the sense of stopping." [R:research/spinel-styling.md:227-229, tag [V/R]]
- **Measured GPU scaling with path count (Vello, not Spinel).** "2223 paths take 2.0 ms against 1.2 ms for 209 paths." [measured on M1 Max; R:research/gpu-2d-state-of-the-art.md:294]
- **Spinel scaling.** Not measured anywhere in the notes. "Numbers: none published." [R:research/gpu-2d-state-of-the-art.md:103]
- **Spinel key bit widths.** TTRK 35 key bits, TTCK 36 key bits, each up to 2^20 keys. [V; R:research/radix-sort-fuchsia.md:50-53]

### 1c. Where curves are flattened and how variable-length output is allocated

- **Spinel flattening.** GPU, per R:research/spinel-like-renderer.md:36 [R]. Not verified against Spinel source by this agent. See the conflict in 1a.
- **vello_hybrid flattening.** CPU, on one thread: "Each `Scene::fill_path` flattens the path and generates sparse strips" [V; R:research/gpu-2d-state-of-the-art.md:68]
- **Vello flattening.** GPU, no per-path CPU work: "There is no per-path work on the CPU: no flattening, tiling or sorting." [V; R:research/gpu-2d-state-of-the-art.md:54]
- **Mindbrix flattening.** CPU, on all cores: "The CPU, on all cores, flattens and transforms every large path each frame". [V/S; R:research/mindbrix-rasterizer.md:20]
- **Rive flattening.** Recording on CPU counts segments (Wang's formula); the GPU computes vertex positions. "The CPU does not compute vertex positions; the GPU does". [S; R:research/rive-renderer.md:61]
- **Forma flattening.** CPU. [R:research/spinel-like-renderer.md:444]
- **Output allocation in Spinel.** Blocks come from a shared pool and are refcounted. "block ids from an atomic pool depend on scheduling". [R:research/spinel-like-renderer.md:34-39, 264-266]
- **Output allocation in the sort.** The caller sizes buffers from a maximum count N: "K × round_up(round_up(N, S), H)" [V; R:research/radix-sort-fuchsia.md:71-81]
- **Mindbrix allocation.** Edge cells are packed "into horizontal strips" in an atlas; "when it fills, a new 'pass' begins". [S; R:research/mindbrix-rasterizer.md:72]
- **Rive allocation.** Buffers grown by 25% and trimmed every 5 seconds. [S; R:research/rive-renderer.md:72]

### 1d. Tile size and per-tile structures

- **Tile size per GPU target.** "4×4 (ARM Bifrost-4), 8×8 (Bifrost-8, Intel Gen8, lavapipe), 16×16 (AMD, NVIDIA)." [V; R:research/spinel-like-renderer.md:58-59]
- **Block size.** "Block size varies too (32 to 256 words)." [V; R:research/spinel-like-renderer.md:59-60]
- **Apple tile size.** "The right tile size on Apple GPUs is unknown." [R:research/spinel-like-renderer.md:466-467]
- **Per-tile structures in Spinel.**
  - Colour accumulator, cover registers (WIP, accumulator, mask) per pixel. [V; R:research/spinel-styling.md:134-146]
  - One fill colour per tile on every shipped target. [V/R; R:research/spinel-styling.md:138-143]
  - An integer area buffer in shared memory, `(tile width + 1) × tile height` words per subgroup. [V; R:research/spinel-styling.md:147-153]
  - Per-tile traversal state. [V; R:research/spinel-styling.md:154-156]
- **Vello tile size.** 16×16. "Workgroup counts scale with tags, draws and 16 × 16 tiles." [V; R:research/gpu-2d-state-of-the-art.md:59]
- **Mindbrix band height.** "Each segment is split into 16-pixel-high 'fat lines'". [S; R:research/mindbrix-rasterizer.md:69]

### 1e. Every use of subgroup operations, with the stage

- **Radix sort, scatter stage.** Ballot match per digit: "eight subgroup ballots, one per" digit. Three variants are described, the default being ballot. [V; R:research/radix-sort-fuchsia.md:317-319]
- **Radix sort, rank within a row.** "via the 'less-or-equal' lane mask" [V; R:research/radix-sort-fuchsia.md:204-214]
- **Radix sort, prefix stage.** "a serial loop of subgroup-inclusive scans". [V; R:research/radix-sort-fuchsia.md:299-302]
- **Radix sort, required features.** "basic, ballot, arithmetic (inclusive add), vote, plus memory-scope semantics." [V; R:research/radix-sort-fuchsia.md:541-542]
- **Radix sort, broadcast match.** "Broadcast match is selected for subgroups of 16 or fewer". [V; R:research/radix-sort-fuchsia.md:456-457]
- **Radix sort, Apple.** "Apple SIMD-groups are 32 wide and have ballot, so the default ballot match applies." [R:research/radix-sort-fuchsia.md:615-616, the note's recommendation, tag [I]]
- **Spinel render, opacity test.** "takes the maximum `color_acc.a` over the subgroup's pixels." [V; R:research/spinel-styling.md:110-112]
- **Spinel render, subgroup-wide colour.** "one subgroup-wide fill colour" [V; R:research/spinel-styling.md:10]
- **Spinel render, lanes.** Each lane holds one row of the tile. [R:research/spinel-styling.md:170-172]
- **Spinel render, prefix sum.** "The cover opcode then runs a prefix sum across the tile's columns". The note does not say subgroup. [V/R; R:research/spinel-styling.md:384-386]
- **Spinel, subgroup-size constraint.** "subgroup support suffices (unverified)". [R:research/spinel-like-renderer.md:277]
- **NoGraphicsAPI.** "essentially no subgroup support". Not Spinel. [R:research/spinel-like-renderer.md:409-410]

### 1f. Published or measured numbers

- **Spinel.** None published. [R:research/gpu-2d-state-of-the-art.md:103]
- **Spinel, Spinext's own rows (not Spinel).** Preliminary: "Spinext Metal, 640 × 400 damage" 0.70 ms GPU, 2.96 ms wall. [R:research/gpu-2d-state-of-the-art.md:35]
- **Vello compute, Glyph, M1 Max.** GPU per frame 1.96 to 1.98 ms; CPU 0.83 to 0.88 ms. [measured; R:research/gpu-2d-state-of-the-art.md:287]
- **vello_hybrid, Glyph, M1 Max.** CPU 3.36 to 3.43 ms; GPU 0.46 to 0.56 ms. [measured; R:research/gpu-2d-state-of-the-art.md:259]
- **Mindbrix, Paris-30k, M4 Air, 2048².** Rasterizer 4.9 ms, Vello 28 ms, Graphite 34.6 ms, wall. [R:research/mindbrix-rasterizer.md:5, from the author's README; tag [W]; not reproduced]
- **Rive.** "there is no published frame time for the Rive Renderer on any hardware." [R:research/rive-renderer.md:155]
- **Radix sort, Fuchsia.** Throughput: "the README's benchmark results are images; this researcher did not extract numbers." [R:research/radix-sort-fuchsia.md:552-553]

---

## Part 2: the web

### 2a. Metal Shading Language SIMD-group functions

**Read in full:** not possible. The MSL Specification PDF and the Metal Feature Set Tables PDF were not read in text form. A WebFetch of `https://developer.apple.com/metal/feature-sets` returned a PDF, saved by the tool to `/Users/josh/.claude/projects/-Users-josh-code-shapeland/16ff184f-cdc2-4136-99f6-1137cfe0f68f/tool-results/webfetch-1797879160273-gbutcy.pdf`. The text was not extractable. Not read further.

Function names and availability, with sources:

- **`simd_sum`, `simd_product`, `simd_prefix_exclusive_sum`, `simd_prefix_exclusive_product`.** Named as the Metal targets of WebGPU builtins. "subgroupAdd | simd_sum", "subgroupExclusiveAdd | simd_prefix_exclusive_sum". [asserted by Dawn commit; W:https://dawn.googlesource.com/dawn/+/e7de00bb0466a6c9ecb55c490fdff377d0c2d616]
- **`simd_ballot`.** Not found by that name. The ballot type is `simd_vote`. "which in practice is a thin wrapper around `uint64_t`". [asserted; W:https://github.com/gpuweb/gpuweb/issues/3950]
- **`simd_shuffle`, `simd_shuffle_down`, `simd_shuffle_xor`, `simd_broadcast`.** Named only in a forum summary. "shuffle instructions aren't supported on iOS" for early devices. [snippet; W:https://developer.apple.com/forums/thread/84306, not fetched]
- **Quad-group functions.** "A quad-group function is a SIMD-group function ... with an execution width of 4." [asserted; W:https://developer.apple.com/forums/thread/699551]
- **`quad_sum`.** "Quad-scoped reduction operation are available in Apple7." [snippet, Apple DTS reply; W:https://developer.apple.com/forums/thread/761283, not fetched]
- **Full list of SIMD-group functions with signatures.** not found.

Width and family:

- **SIMD-group width on Apple silicon.** "on all Apple Silicon that has shipped so far, the subgroup size is 32." [asserted; W:https://github.com/gpuweb/gpuweb/issues/3950]
- **Maximum.** "The maximum subgroup size is also constrained to be 64." [asserted; same URL]
- **Metal version.** "Metal added initial support for subgroups in Metal 2.0 on macOS," with iOS "in 2.2" on "A13 GPU and iPhone 11." [asserted; same URL]
- **A11.** "A11 doesn't support full simd groups, but it does support quad groups." [snippet; W:https://developer.apple.com/forums/thread/84306]
- **A15.** Shuffle-and-fill instructions. [snippet; W:https://developer.apple.com/videos/play/tech-talks/10876, not fetched]
- **Restrictions.** "They sometimes cause undefined behavior when simds within a threadgroup try to communicate." The author hedges: "This statement may be false". [asserted; W:https://github.com/philipturner/metal-benchmarks]

### 2b. Performance of SIMD-group functions, and of atomics and scattered writes on Apple GPUs

- **SIMD-group instruction latency.** A measured table, in cycles: "PREFIX_ESUM<F32> | 11.57 | 20.07-23.63 | 21.93". "Throughput and latency are measured in cycles." [measured by a third party, unverified; W:https://github.com/philipturner/metal-benchmarks]
- **Atomics.** "at a 2.5x bandwidth/5x latency cost." [asserted; the author reports a discovery, not a measurement; W:https://github.com/philipturner/metal-benchmarks, Nanite atomics section]
- **M2 atomics.** "Apple added hardware acceleration to the M2 series of GPUs for Nanite atomics." [asserted; same URL]
- **Atomics on M1 Pro, correctness.** An atomic fence was violated across threadgroups at grid sizes of 8193 and up. [snippet; W:https://developer.apple.com/forums/thread/771118, not fetched]
- **Scattered device-memory writes.** Not found.
- **Compute kernels with atomics, measured.** not found beyond the 2.5x figure above.

### 2c. WebGPU subgroup built-ins mapped to Metal

- **WebGPU built-ins.** "The listed functions include subgroupAdd, subgroupBallot, subgroupBroadcast, and subgroupShuffle." [snippet; W:https://developer.chrome.com/blog/new-in-webgpu-134]
- **Stable in Chrome.** "Chrome shipped subgroups as a stable feature in Chrome 134 (February 2025)". [snippet; same URL]
- **Tint (Dawn) mapping.** Four mappings in one commit: `subgroupAdd` to `simd_sum`; `subgroupExclusiveAdd` to `simd_prefix_exclusive_sum`; `subgroupMul` to `simd_product`; `subgroupExclusiveMul` to `simd_prefix_exclusive_product`. [asserted by the commit; W:https://dawn.googlesource.com/dawn/+/e7de00bb0466a6c9ecb55c490fdff377d0c2d616]
- **Naga.** Validator tracks "ballot, shuffle, shuffle-relative, and quad operations." [snippet; W:https://wgpu.rs/doc/naga/valid/struct.SubgroupOperationSet.html]
- **Naga Metal backend.** Open: "metal out, figure out what needs to be done in validation". [snippet; W:https://redirect.github.com/gfx-rs/naga/pull/2523, not fetched]
- **Naga Metal for shuffle and ballot.** Current status not found. The wgpu issue for built-ins is `gfx-rs/wgpu#4190`; its merge state not checked.

### 2d. Flattening Bezier curves on the GPU

- **Vello's stroke paper.** Levien and Uguray, "GPU-friendly Stroke Expansion", HPG 2024. "Threads reserve storage buffer regions for their output" (section 8.1). [W:https://arxiv.org/html/2405.00127v2, read]
- **Output allocation.** "allocate the storage buffer in advance" (section 9.3), because target APIs lack dynamic allocation. [asserted; same URL]
- **Output size estimate.** "compute a conservative estimate of the required output buffer size" (section 9.3), using Wang's formula. [asserted; same URL]
- **Estimate versus actual.** Estimates "always overshoots the actual memory requirement" (Table 4 caption). [measured on four scenes; same URL]
- **Flatten cost.** "adds up to less than 1.5 ms on all GPUs except the mobile unit" (section 9.2, Figure 17). [measured, covers stroke expansion and flattening kernel; includes M1 Max; same URL]
- **Long-path scene, M1 Max.** "the GPU time to render the scene is 9 ms" (Figure 20(c) caption). [measured; covers the whole GPU pipeline, not flatten alone; same URL]
- **Mali-G78 flatten-like time.** "still capable of processing waves in 3.48 ms on average" (section 9.2). [measured on Mali-G78; same URL]
- **Euler-spiral subdivision.** "using a simple power law formula with an exponent of 2/3" (Figure 4 caption). [asserted; same URL]
- **Euler-spiral flattening optimality.** "near-optimal flattening", argued analytically, not measured. [asserted; same URL]
- **Levien's Euler-spiral blog posts.** "Cleaner parallel curves with Euler spirals" (2021) is cited by the paper; its URL is `raphlinus.github.io/curves/2021/02/19/parallel-curves.html`. [snippet; not fetched]. A mirror "Accelerating Vector Graphics with Euler Spirals" on hackernoon. [snippet; not fetched]
- **Implementation caveat.** The companion write-up "notes that the implementation sequentializes some work". [snippet; W:https://linebender.org/gpu-stroke-expansion-paper/, not fetched]
- **Other renderers that flatten on the GPU.** Rive, in its tessellation pass: "one curve vertex per texel" [S; R:research/rive-renderer.md:81]. Vello's stroke pipeline above. Spinel, per R:research/spinel-like-renderer.md:36 [R, unverified].
- **Other renderers that flatten on the CPU.** Mindbrix [S; R:research/mindbrix-rasterizer.md:69], vello_hybrid [V; R:research/gpu-2d-state-of-the-art.md:68], Forma [R:research/spinel-like-renderer.md:444].

### 2e. Public statements by Spinel's author about scaling

- **Author name.** "Allan MacKinnon's name appears in a FIXME comment in the header" (Spinel `core.h`). [snippet; W:https://fuchsia.googlesource.com/fuchsia/+/038d2b9/src/graphics/lib/compute/spinel/core.h, not fetched]
- **README, tile-based renderer.** "effectively a small 'virtual machine'". [snippet; W:https://fuchsia.googlesource.com/fuchsia/+/main/src/graphics/lib/compute/spinel/, not fetched; the same phrase is in R:research/spinel-like-renderer.md:43-44]
- **README, GPU offload.** "All processing is offloaded to the GPU and every stage ... is parallelized." [snippet, one version of the README; same tree URL, not fetched]
- **Attempt to read the README directly.** A WebFetch of `https://fuchsia.googlesource.com/fuchsia/+/main/src/graphics/lib/compute/spinel/README.md` returned HTTP 404. Not retried.
- **Talks, slides, mailing list, blog posts by the author on scaling.** not found.
- **Statements on input or output scaling.** not found.

---

## Items marked "not found"

1. Per-invocation work for raster, sort and render stages beyond the subgroup-per-tile fact (1a).
2. Spinel scaling measurements or published statements (1b, 1f, 2e).
3. Scattered-write and atomics performance measured on Apple GPUs (2b).
4. Full MSL SIMD-group function list with signatures; the `simd_ballot` name; per-family availability table (2a).
5. Naga's current Metal emission of shuffle and ballot (2c).
6. Spinel author's talks, slides or scaling statements (2e).

## Leads not followed

- `https://developer.apple.com/metal/Metal-Shading-Language-Specification.pdf`: the authoritative list, PDF, not read.
- `https://developer.apple.com/metal/Metal-Feature-Set-Tables.pdf`: PDF, not read.
- `https://developer.apple.com/videos/play/tech-talks/10876`: A15 shuffle-and-fill, not fetched.
- `https://developer.apple.com/forums/thread/761283`: quad_sum on Apple7, search snippet only.
- `https://developer.apple.com/forums/thread/771118`: atomic fence across threadgroups, search snippet only.
- `https://developer.apple.com/forums/thread/841598`: relaxed threadgroup atomics in Metal 4.0 feature set.
- `https://github.com/philipturner/ue5-nanite-macos/blob/main/AtomicsWorkaround`: atomics workaround, not read.
- `https://github.com/gpuweb/gpuweb/issues/4306`: WebGPU subgroup issue, not read.
- `https://github.com/gfx-rs/wgpu/issues/4190` (built-ins PR for Naga): not read.
- `https://redirect.github.com/gfx-rs/naga/pull/2523`: Naga subgroup PR, not fetched.
- `https://raphlinus.github.io/curves/2021/02/19/parallel-curves.html`: Euler spiral blog, not fetched.
- `https://linebender.org/gpu-stroke-expansion-paper/`: companion page, not fetched.
- `https://github.com/linebender/vello/issues/303`: stroke issue, not read.
- `https://developer.chrome.com/blog/new-in-webgpu-128`: subgroup experiment, not read.
- `R:research/compositing-order.md` (cited by R:research/gpu-2d-state-of-the-art.md:86-105): not read by this agent.
- `R:research/renderer-damage-findings.md:358-386` (Spinel copy-out): cited but not read by this agent.
