# Review of design/026 (a Vulkan backend, started on the parts every path shares)

Reviewed: `design/026-spinext-vulkan.md` at `26cc687` (Status: Draft, 451 lines), against
`spinext/steps/d026.md`, the Vulkan findings (VF) and `kernel-needs.md` (KN), design/019, 023, 025,
D-103, and the code of `spinext-metal`, `spinext-sort` and `spinext-core`. Reading only; nothing
built, timed, run on a GPU or installed. Marks: [R] read in this repository; [S n] read in a public
specification or page, listed at the end; [C] counted here; [I] inferred here. A bare line number
is the design's.

## (a) Verdict

**Not ready: 7 must-fix, 9 should-fix.** The direction holds: a common core exists, GLSL beside MSL
is a fair choice for v0 to v5, and Q3, Q5, Q7 and Q8 stand. Three things change what the owner is
asked:

- part of v0 to v5 is present-path work that a per-tile decision throws away (M1);
- the steps never run the integer rules a port rests on, and one of those rules, truncating signed
  division, is stated by neither GLSL nor SPIR-V (M2);
- the ordering plan, the port's main safety device, leaves out two kinds of dependency (M3).

The fixes make v0 to v5 smaller, not larger.

## (b) Must fix

### M1. "The same under every choice" is not true of v0, v1 and v5 (16-21, 45, 48, 113-114, 340, 345)

Evidence.
- v0(a) tables every buffer argument of every pipeline kernel. That is 42 kernels and 225 buffer
  arguments: place 36, rasterize 131, composite 16, flat 10, sort 32 [C]. By the design's own table
  (104-111) the per-tile path deletes or replaces all but the scan's six wrappers (22 arguments)
  and perhaps `flat.metal` (10). About 190 of 225 rows go.
- v5's second kernel searches and unpacks *sorted 64-bit keys*. The per-tile path has none: its z
  keys are already two words (VF section 2, "64-bit integers as data"). P4 and Q4 go with it.
- v1 tests the planner "over the chains `timeline_model` enumerates" (341). That file enumerates
  queue, render, flush, release and completion operations. It names no dispatch and no buffer [R].
- v4 takes its slots and early chains from design/019 and 025, which serve the present path's
  rasterize flush. What a per-tile frame needs there is not designed.

What is kept, for the first page [I]:

| Part | Present or both | Per-tile only | Port dropped |
|---|---|---|---|
| v0(b, c), v1 generator and planner, v2 | kept | kept | lost |
| v0(a), the full table | kept | about 190 of 225 rows lost | lost |
| v3, scan kernels | kept (6 of 42 kernels) | kept, as the probe uses them | lost |
| v4 | kept | semaphore, deferred release and read-back kept; slots and early chains open | lost |
| v5, scan timing | kept | kept | lost |
| v5, the sorted-key kernel | kept | lost | lost |

Text:
- v0(a): "the access table of the kernels v1 to v5 run: the six scan wrappers and the test
  kernels. The other kernels get their rows with the step that ports them."
- v1: "over hand-written chains, among them two rasterize chains in one flush on shared scratch
  (M3's case)".
- v5: drop the key kernel, P4 and Q4, and say "keys: with the drawing stage, if the present path
  stays".
- Put the table above on the first page in place of 23-29. Add: "Waiting costs only the time until
  the per-tile decision; pt0a has been judged and pt0b is next (`spinext/PROGRESS.md`)."

### M2. v0 to v5 exercise none of the exactness rules, and signed division has no rule to read (24-26, 170-171, 278, 356)

Evidence.
- The scan uses unsigned add, compare, shifts of constants and one unsigned division [R,
  `scan.metal`]. No signed division, no shift of a negative, no 64-bit value, no atomic. P1
  ("integer kernels give the model's bytes") would be claimed from a prefix sum.
- **Truncation is not specified.** SPIR-V's `OpSDiv` says only "signed-integer division", with
  undefined behaviour for a zero divisor and for the least value over -1 [S1]. GLSL's operators
  chapter gives no rounding for integer `/` either [S2]. So `a - (a / b) * b` (170) rests on
  practice, and v0(b) would look for a clause that is not there. R3's `floor_div` (three copies:
  `rasterize.metal` 106 and 438, `flat.metal` 50) depends on it.
- The rest is right: `%` with a negative operand is undefined in GLSL [S2], and `OpSRem` and
  `OpSMod` give poison in Vulkan unless `maintenance8` is enabled [S3].

Text for 170: "Neither GLSL nor SPIR-V states how signed `/` rounds. Signed division is written on
magnitudes with unsigned `/`: for b > 0, floor(a / b) is `ua / b` for a ≥ 0 and
`-int((ua + ub - 1u) / ub)` for a < 0, with `ua` the magnitude. `/` on `int` is not used in a
kernel." It costs nothing to check that the plain form agrees: the kernel below runs both.

Add to v3 a **rules kernel**, needed under every path, with no further download. It reads a table of
operand pairs and writes each result; Rust computes the same. Rows:
- the division above beside plain `/`, for all sign pairs and extremes;
- `>>` of negative `int` and `int64_t`;
- wrapping add, subtract, multiply;
- `umulExtended` and `imulExtended` (rule I's `mulhi`);
- signed and unsigned `atomicMin`, `atomicMax`, and `atomicOr`;
- under `shaderInt64`: 64-bit product, division on magnitudes, shift by 39;
- two-word shifts at 0, 31, 32, 33 and 63, and the present code's sentinel of 64 (`tile_lo`), since
  the obvious `lo >> s | hi << (32 - s)` is undefined at 0 and from 32 up [S2].

Must pass: every row equals Rust's, or is listed as a rule the port may not use. P1 then reads "the
scan and the rules kernel", false if "a row or a v3 case still differs once the GLSL is corrected".
As written, "after the GLSL is shown equal line for line" lets any failure be set aside.

### M3. The planner misses write-after-read, and read-back lacks a dependency to the host (215-228, 341)

Evidence.
- "It remembers which buffers were *written* since the last barrier" (221). A dispatch that writes
  what an earlier one only read gets no barrier. Vulkan requires at least an execution dependency
  there; without one it is a data race [S4].
- It happens in today's order. Every chain shares one scratch (`batch.rs` 341) [R].
  `batch_row_words` reads the fill scratch, `batch_advance` writes only the pool's state, then the
  next chain's `batch_init` *writes* the fill scratch. The last write to it was before a barrier, so
  the planner adds nothing, and `batch_init` may overwrite the entry ranges while they are read:
  wrong row words. v1's must-pass ("every writer and a later reader") does not cover it.
- "Compute write to compute read" as the only access pair does not cover write-after-write.
- Commands of one submission are not ordered against the next by the semaphore's signal alone, so
  the planner's memory must outlive a command buffer. Not stated.
- "Flush and invalidate are always called" is not enough. Device writes must first be made
  available to the *host* domain by a barrier with the host stage and `HOST_READ`; an invalidate
  acts only on writes already there. The specification says so of fences, whose scope is
  device access only [S4]; I read the same for a semaphore wait [I]. This Mac hides it too.

Text for 220-228: "The planner keeps, for each buffer, whether it was written and whether it was
read since the last barrier, and carries that across submissions on the queue. Before a dispatch it
adds a barrier if the dispatch reads a written buffer, writes a written buffer, or writes a read
buffer. The barrier is from compute (read and write) to compute (read and write) and indirect
argument read; for the last case alone, execution only. A submission whose output the CPU reads ends
with a barrier from compute write to host read."
v1 must pass: "all three hazards within a command buffer and across two; one missing kind planted
for each". Line 226's "cannot be left out by hand" becomes "cannot be left out for a buffer named in
the table".

### M4. One descriptor set a (kernel, slot) cannot work (218-219)

Evidence. A rasterize chain runs the three scan kernels three times in one command buffer, on
different buffers and parameters (`batch.rs` 644, 775, 815), and a flush has several chains [R]. The
sort swaps its buffers each pass. A set may not be rewritten while a pending command buffer uses it
([S5], VUID 03047), and rewriting it between two binds of one recording invalidates that command
buffer unless update-after-bind is set, in which case all dispatches see the last write [I from S5].
v4's chain of scans meets this at once.

Text: "one set a dispatch, from a pool the slot owns, reset when the slot is reclaimed. The sets of
a chain are written before it is recorded." Push descriptors are the alternative; name why not.

### M5. v3's and v4's must-pass columns name tests that cannot be run that way (121-123, 343-344)

Evidence [R].
- "At every block size the Metal test uses": there is one, 1024, fixed by the constants. The only
  Metal tests of the scan alone are two cases in `gpu_bounded_loops.rs` (2048 and 2000 ones).
- `stage_check` covers rasterize, place, sort, segment and composite, and no scan. The scan's model
  is `model::flat::flat_scan`; it gives positions and total, not the block sums.
- `timeline_model.rs` and `timeline_early.rs` drive `Model` over a scripted queue. They take no
  implementation, and their cases are of rasters, compactions and staging sets, which v4 has not.
- `Intermediates` has `Renderer` as a supertrait, so its three timeline calls cannot be implemented
  before there is a renderer. The seam that exists is `model::timeline::Completion`, which
  `Timeline<C>` is generic over.

Text.
- v3: "lengths 0, 1, 255 to 257, 1023 to 1025, 2^20 and 2^20 + 1 (the first length at which
  `scan_sums` loops twice), a length word above `cap`, values whose sums wrap, outputs filled with a
  pattern first; group sizes 64, 128 and 256; positions and total equal `flat_scan`'s, block sums
  equal a scan written in the test".
- v4: "`Completion` implemented on the semaphore and used by `Timeline` unchanged; new cases:
  issue, poll, wait, two in flight, a buffer replaced while read. `Intermediates` comes with the
  renderer."

### M6. The cost of barriers is not something only this can give, and P3 cannot give it (23-27, 358)

Evidence. The scan is reduce, sums, blocks, each reading what the one before wrote. "One barrier at
its end" is therefore a program with races, whose bytes are wrong. The difference is not the cost of
planning; it is the gain of an illegal overlap. In a chain with no independent dispatches, planned
barriers equal a barrier after every dispatch. Metal can state its own barriers (a concurrent
encoder with memory barriers [I]), so this cost is measurable natively with no download; VF 8's
option (1) says as much. On KosmicKrisp one measures that layer's mapping.

Text for 24-27: "they produce the first byte comparison of our kernels across Metal and Vulkan
source (VF 5.1 found no such claim by any project), and the cost of this layer's barriers".
P3: "Four independent scan chains interleaved: planned barriers take no longer than one barrier
after every dispatch. False if longer in two comparisons." It can fail and compares two correct
programs.

### M7. The download: its size is public, its terms must be accepted, and the loader will not be found (37, 206-209, 319, 323-328, 431)

Evidence [S6]. LunarG's public file list gives, for 1.4.370.0: `vulkansdk-macos-1.4.370.0.zip`,
**393,482,926 bytes**, SHA-256 `9129b49478ec1712354b67b48bc862875cde6616eb8477a994c41b3d8aac8348`.
Installed size: not found. The scripted install takes `--accept-licenses`, so installing accepts
terms no one here has read. Copy-only exists as the design says, and this mode copies nothing into
the system folders; the guide then expects `DYLD_LIBRARY_PATH` and `VK_LAYER_PATH` to be set. `ash`'s
`Entry::load()` opens plain `libvulkan.dylib` [R], so without them it fails, and the tests "skip
themselves": a pass that ran nothing.

Text.
- Row 1's size and hash as above, with "installed size not found".
- Row 1's licence: "per component. Loader and validation layers mostly Apache-2.0, SPIRV-Tools
  Apache-2.0, glslang several licences [S7]; KosmicKrisp's not read. The installer asks for
  acceptance: **the owner accepts, or reads the terms first; no agent passes `--accept-licenses`
  without his word.**" Check the hash before running it.
- 206: "opened by `Entry::load_from` with a path from one variable of ours, which also sets the
  driver and layer paths for the child process. With `SPINEXT_REQUIRE_VULKAN=1` a missing loader,
  driver or layer is a failure, as D-21 does for Metal."

## (c) Should fix

**S1. The comparison of source languages leaves out the cost of drift and one candidate (127-140).**
The pipeline's kernel files changed in 61 commits between 2026-12-13 and 12-21 [C]; `rasterize.metal`
alone in 29. Each would now need a GLSL twin, and a stage check finds a missed one only when both
backends run. "All rewritten; every timing gate rerun" holds for replacing the MSL, not for new
kernels, and **the per-tile path's kernels are new**. "Each side reads as written" is not so on this
Mac: KosmicKrisp turns SPIR-V into MSL (VF 6.1). Text: "Q2 holds for v0 to v5. When a path's kernels
are to be written anew, one source is compared again, including a common subset of integer functions
(walk, coverage, blend) that both languages include through macros." Add to the manifest the hash of
the MSL each GLSL file was ported from: a plain Rust test then fails when the MSL changes and the
port was not looked at.

**S2. "It depends on no Apple crate" (373) is not true on macOS.** `spinext-metal` and
`spinext-sort` bring `objc2`, `objc2-foundation` and `objc2-metal` there [R]. On Android and other
hosts they bring none, so it builds where there is no Metal, and D-103 is met. Text: "on macOS it
brings the `objc2` crates through `spinext-metal`; elsewhere none. A Fuchsia build would have to
carry a crate named for Metal, which the later shared crate removes." Also say what cannot be
reused: `batch`, `flat`, `raster`, `kernels` and `renderer` are macOS-only modules, so the chain
building in them is written again. The depended-on part is only `model`, `msl` and `Timeline`.

**S3. `Intermediates::bytes` is a size, not a raster's bytes (286).** It returns `RasterBytes`, a
count of bytes and whether it is exact [R]. The seam meant is `model::pool::PoolBuffers`, fed
through `renderer::testing`. OQ-62's paragraph depends on that seam, so the name matters.

**S4. The items marked (memory), read.** These can go into the design now:

| Line | Claim | Found |
|---|---|---|
| 166 | `barrier()` with `memoryBarrierShared()` | `barrier()` alone is enough in Vulkan GLSL: it carries acquire-release on shared memory at workgroup scope; `memoryBarrierShared()` adds one at device scope [S8]. It must sit in dynamically uniform control flow [S9], which the scan's does |
| 170 | `%` undefined for negatives | right [S2] |
| 170 | shift by the width or more | undefined in GLSL, poison in SPIR-V [S1, S2]; `>>` of a signed value extends the sign in both |
| 171 | add and multiply wrap | right: low-order bits, in GLSL and `OpIMul` [S1, S10]; division overflow is undefined |
| 173 | 128 bytes of push constants | right; 256 from 1.4 [S11]. The largest parameter struct is 80 bytes [C], so only kernel-written parameters need a buffer |
| 174 | 4 storage buffers a stage | right for core; 30 in the 2022 roadmap profile [S11] |
| 164 | 128 MiB a binding | right, 2^27 [S11] |

**S5. Storage buffers a stage (174, 420): say how large it is.** With parameters as push constants,
14 of 42 kernels bind more than 4 storage buffers, up to 12 (`place_write`); the scan's largest
binds exactly 4 [C]. So v0 to v5 fit core's least, and the present path does not.

**S6. A smaller group needs no "more levels" (167).** `scan_sums()` already loops over chunks [R]. At
128 or 64 threads the same three dispatches work with smaller blocks and more turns of that loop
(2^21 values: 2, 8 and 32 turns [C]). With the group size a specialization constant this form exists
and v3 can run it. Check `maxComputeWorkGroupSize[0]` as well as the invocations: core's least is
128 for both [S11].

**S7. The stop figure and P2 need a rule for noise, and a scope (294-308, 357).** 2.0 can fail: it
is just above the worst reported ratio, 1.8, but it would be read on the scan alone. Say: N, the
lengths (for instance 2^14 and 2^21), one command buffer or N, the statistic, and D-66's rule of two
comparisons. Say that `metal`'s side is built in the new crate from `msl::SCAN_SOURCE`, since
`LoopKernel::Scan` commits and waits for every run. Add: "the figure is applied again to every later
stage; passing it on the scan says nothing about composite". P2 should be false only above 1.3.

**S8. "0 validation messages" passes if validation is not running (342-344).** Each step needs a
planted fault that the layer reports: a wrong binding for the core checks, a missing barrier of each
kind for synchronization validation. If the latter does not run on this layer, the owner should be
asked before v4, not told in v5's report.

**S9. The recompile test will fail at the next SDK (149-152).** SPIR-V bytes change with the
compiler. Keep the compiler's version in the manifest, and compare bytes only when it matches.

## (d) Notes

- 165: "a word is touched only atomically or only by one invocation" forbids plain shared reads.
  Say "a word that any invocation writes".
- Out-of-range *storage buffer* access has no row. Vulkan's `robustBufferAccess` is a core feature:
  say whether it is on, and whether the timing runs use it.
- 156-176 omit binding offsets: chains bind at offsets aligned to 256 [KN 2], and 256 is the
  largest alignment Vulkan may ask for [S11], so they carry over.
- 396: "Loses nothing but time" is fair and belongs on the first page.
- Q3 is not used by the scan. It is only first tested by M2's rules kernel.
- P6 can fail and is right to stop on. It should name D-119, which covers small edits of unprotected
  tests but neither downloads nor installs.
- The first page asks nine questions. With M1, Q4 goes; Q7 and Q8 could be notes.

## (e) Checked and found right

- `ash` 0.38.0+1.3.281 and `libloading` 0.8.9 are in the lock file and the local cache; `loaded` is
  one of `ash`'s default features, and its Android and Fuchsia library names are there [R].
- `spinext-metal` is in the check script's Android list with its Metal modules behind `cfg` [R]. No
  dependency of `spinext-vulkan` on `spinext-metal` changes `metal`'s code.
- About 17,000 lines of Rust outside the model, and about 3,000 of MSL [C]. The 2.5 ms from one
  function no longer inlined: `spinext/PROGRESS.md`, 2026-12-22 07:51.
- pt0a's 0.848 and 0.840, pt0d's 0 pixels, pt1's 292 of 729: as `spinext/PROGRESS.md` has them, with
  the drift caveat kept. Path and rule are both undecided.
- `stage_check` compiles against public items only and allows unused code, so including it by path
  works. v0 to v5 have no use for it yet.
- The scan is common to both paths (VF 4.3), and is the right first kernel.
- 55% to 95% of throughput is 1.05 to 1.8 times the time.
- Copy-only install, no password, MoltenVK optional and off by default, `VK_DRIVER_FILES`: as the
  guide says [S6].
- Nothing proposes a way round the closed phone, GLES, or a change to Forma or Vello.

**Not checked:** KosmicKrisp's own limits and whether validation runs on it (the driver's source
host refuses automated reading); SwiftShader's and lavapipe's widths (W3, W4); `subgroup size
control` and timeline semaphores by version, which I believe right from memory.

## Sources read on the web (2026-12-22)

`robots.txt` was read first and allowed the path, or the host had none, with **one exception**: a
single file of Mesa's driver was requested from gitlab.freedesktop.org in the same command that
fetched its `robots.txt`, which disallows it. The file was deleted and nothing here rests on it.

- S1: SPIR-V unified specification (`OpSDiv`, `OpSRem`, `OpIMul`, shifts, extended multiplies)
- S2: GLSL specification, `chapters/operators.adoc`, `main`
- S3: Vulkan-Docs `main`, `appendices/spirvenv.adoc` and `chapters/features.adoc` (`maintenance8`)
- S4: Vulkan-Docs `main`, `chapters/synchronization.adoc` (data hazards; host access types; the note
  on fences and the host)
- S5: Vulkan-Docs `main`, `chapters/descriptorsets.adoc`
- S6: LunarG, `sdk/files.json`, and "Getting Started with the macOS Vulkan SDK"
- S7: the licence files of Vulkan-Loader, Vulkan-ValidationLayers, SPIRV-Tools and glslang, `main`
- S8: `GL_KHR_vulkan_glsl`, "Mapping of barriers"
- S9: GLSL specification, `chapters/builtinfunctions.adoc`
- S10: GLSL specification, `chapters/variables.adoc`
- S11: Vulkan-Docs `main`, `chapters/limits.adoc`, required limits

# Second pass

Reviewed: the changed parts of `design/026-spinext-vulkan.md` at `0260fc6` (487 lines). Bare line
numbers are that revision's. Added sources: Metal's own headers in the installed SDK
(`MTLCommandBuffer.h`, `MTLComputeCommandEncoder.h`) and `objc2-metal` 0.3.2 in the local cache
[R]. No web page was read.

**Verdict: ready after 2 must-fix and 5 should-fix, all text.** M1 to M7 are otherwise taken
correctly; the planner, the descriptor sets, the rules kernel and the download are right.

## Must fix

**N1. The first page sells Q1's pick with what the pick does not buy (36-41, 53, 438-441).** "What
starting now buys" names the byte comparison, the table of integer rules and the layer's barrier
cost. All three need the SDK (v2 to v5). Q1's pick starts only v0, v1 and m1, which give a small
access table, a planner tested on the CPU, GLSL that nothing has compiled, and a figure from Metal.
It is also unclear whether approval covers v2 to v5 ("asks approval only for steps that are kept",
15-16) or not ("the SDK is asked for again", 53).
Text for 37-41: "Approval now covers v0, v1 and m1. They give a tested ordering plan, uncompiled
GLSL for the scan and the rules, and on Metal the gain from overlapping independent work. **They say
nothing yet about Vulkan.** The first byte comparison, the table of rules a driver keeps and the
layer's barrier cost come from v2 to v5, which are asked for with the SDK." With that, the pick is
sound, and so is "if builders are short, put this off".

**N2. m1's result decides nothing, and it is not the cost of Vulkan's barriers (29, 53, 389, 401).**
- *Does the encoder allow it?* Yes; the "(memory)" at 389 and 469 can go. Metal has a concurrent
  dispatch type and `memoryBarrierWithScope`, after which all earlier dispatches of the encoder have
  completed and their effects are visible to later ones, since macOS 10.14 [R, the headers]. On a
  serial encoder a barrier is ignored. `objc2-metal` binds both.
- *What does it price?* (b) against (a) is explicit barriers against Metal's own ordering, at equal
  overlap. (c) against (b) is the gain from overlap. Neither is Vulkan's cost: KosmicKrisp maps
  barriers its own way on Metal 4, and only v5 measures that.
- *What follows?* Nothing is written, yet the SDK waits for it. One thing should: a barrier after
  every dispatch is correct for all three hazards within the queue with **no access table and no
  planner**. That alternative is not in the design.

Text for 389: "Order: the four reduces, the four sums, the four blocks. Barriers have buffer scope,
as the planner's are global. Reported: b/a, explicit ordering against Metal's; c/b, the gain from
overlap; neither is a cost on Vulkan. **Decides:** if c is not established faster than b, the port
puts a barrier after every dispatch and the planner stays a checker in tests; v5 asks the same of
the layer." P3's "false if" becomes "c not established faster than b", since "no longer than" also
passes when the planner gains nothing.
To the alternatives add: "**A barrier after every dispatch.** Correct with no table; what it costs is
m1's and v5's question."

## Should fix

**N3. The scan row is kept in part (31, 116, 387).** I wrote in the first pass that the probe uses
these kernels. That was too loose. The probe has its own three (`rx_scan_local`, `rx_scan_blocks`,
`rx_scan_add`): the same prefix sum over 256 threads and blocks of 1024, but other bindings, and the
block starts added in a third pass [R, `d2.patch` 2266-2331]. Under per-tile only, the functions of
`scan.metal` carry over and the six wrappers do not. Text for 31: "kept: the rules kernel and the
scan's functions; the wrappers' bindings lost". Port the three `raster_scan_*` wrappers only:
`place`'s differ in where the length comes from and test nothing more. The other rows of the table
hold; v1's shared-scratch chain is a present-path case, but a test case only.

**N4. The stop figure at later stages has no input or scope (349-353).** The lengths 2^14 and 2^21
are the scan's. Text: "over 2.0 at either length. For a later stage, its own design names the scene,
the size and the chain, and the figure is read on that stage alone and on the whole chain ported so
far." Without the second reading, each stage may pass at 1.9.

**N5. m1 and v5 need Metal calls in the new crate (104-105, 389, 418).** `spinext-metal`'s public
`compute_encoder` is serial only [R], so the test calls `computeCommandEncoderWithDispatchType`
itself. Say the file is in `spinext-vulkan/tests/` and that the crate gains a macOS-only
dev-dependency on `objc2-metal` at the version in the lock file. Line 418: "its own code names no
Apple API outside macOS-only tests".

**N6. The loud failure works; say what it asks of the check script (242-246, 406-410).** With the
variable set and the path wrong the tests fail, and v2 tests that. But the `vulkan` stage always sets
it, so after a merge the full tier fails wherever the SDK is not installed. Add: "from then on the
full tier needs the SDK on this Mac; the fast tier runs the stage only when the crate is named".
Also require the device's reported driver name to be KosmicKrisp's, so that another installed
driver cannot stand in.

**N7. P5 (403).** "The planner's tests are then the only check of ordering" is right for the planner.
Add that the host barrier (269-272) then has no check at all: this Mac's memory hides its omission.
