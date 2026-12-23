# pt0k: find why a build of the per-tile kernels gave varying pixels (reader, nothing run)

Worktree `../spinext-pt0` (branch `spinext-pt0`, read only). The
per-tile probe of design/023: `spinext/crates/spinext-metal/src/`,
`*.metal` files of the per-tile path and `renderer/per_tile/`.

**Observed (pt0b's builder).** With the one function `pt_div_wide`
marked noinline (an attribute, same arithmetic), in a separate binary,
the block check on Tiger 2048 × 2048, `bench-zoom`, staged, found that
the same view drawn twice differs: at 202 and 204 pixels with the
`mulhi` form and at 7 and 15 with the floor form, in 4 runs of 4. No GPU
error, no timeout. The committed build, where the compiler inlines it,
repeated exactly in every check (Tiger and Paris, both sizes, three
kinds, items shuffled) and equals the CPU reference.

**Question.** Is there a fault in our kernels, or in how the renderer
encodes them, that the inlined build happens to hide? A frame that
differs from itself means a race, a read of memory nothing wrote, a
result that depends on order or on SIMD-group composition, stack or
register pressure cutting a limit, or a compiler or driver fault. Look
for the first four in particular:

- every buffer a per-tile kernel reads: who wrote each word before, in
  this frame, with which barrier or hazard tracking between; words
  reserved and not written; slots reused between chains and frames;
- atomics: memory order against the plain reads that follow them;
- threadgroup memory: initialised by all threads before it is read,
  barriers with the right flags, sizes against the pipeline's limits;
- `simd_*` operations and code that assumes a SIMD width or that all
  threads of a group reach a point (a noinline call may change which
  threads run together, and `maxTotalThreadsPerThreadgroup` of the
  pipeline: does the encoder read it, or assume a number?);
- arithmetic whose result is undefined (shifts by 32 or more, division
  by zero, overflow of signed values, out-of-range float to int) in the
  function or its callers;
- the difference between `mulhi`'s and the floor form's counts of
  varying pixels: what does it say about where the fault sits?

For each candidate: file and line, the sequence of events that gives a
wrong word, why inlining would hide it, how likely, and **the cheapest
experiment that would confirm or refute it** (the main session runs
those, smallest input first, under the kernel safety rules of
`steps/g3.md`). Say plainly if you find none. Known facts are only those
above; `scratchpad/pt0b/REPORT.md` lines 35 to 40 hold the builder's own
words.

Rules: reading only (section "Rules" of `steps/d025.md`); no cargo, no
GPU, no edit; a timing run may be in progress. Report under 600 words,
most likely first.

## Result (2026-12-23, by reading; nothing run)

**No fault found in our kernels or in how the renderer encodes them.**
- The noinline build changes one pipeline only: `pt_div_wide` is
  compiled only into the coverage pipeline of rules 1 and 2, which has
  its own library.
- That pipeline's only input that may differ between two draws of a view
  is the order of the records in a slot (an atomic rank). Its sum over
  records does not depend on order, which is why the committed build
  repeats.

Candidates, most likely first:
1. State held across the real call in the inlined callers (compiler or
   driver): a wrong register that is itself repeatable turns into varying
   pixels because the record order varies. The `mulhi` and floor forms
   differ only on a branch that never calls, and their counts of varying
   pixels differ by 20 times, which points at the code around the call
   and not at the function's arithmetic.
2. Call stack depth: pipelines are made without a descriptor, so the
   default depth holds; an overflow should give an error, and none was
   seen.
3. Ordering of the staged form's second command buffer over shared
   scratch: judged sound.
4. Preconditions not asserted (d at most 2^21 in `pt_div_wide`; `dy` and
   `b.w` passed unchecked): would explain a difference from the CPU, not
   a frame that differs from itself.

Ruled out: words read and never written, threadgroup memory and its
barriers, SIMD-width assumptions, undefined shifts, divisions and float
conversions, untracked buffers.

## Experiments (pt0b's builder; outside the tree, never committed there)

Smallest input first, one command at a time under the lock, kernel safety
rules of `steps/g3.md`. Written now, run when the main session says so.
- **A.** The coverage dispatch encoded twice over the same scratch into
  two ranges, bytes compared, noinline build: one fill with one long
  shallow edge (band width at least 8,192 subpixels, or m·t at least
  2^32) and a short edge in the same slot. Equal: the result depends on
  record order. Unequal: the pipeline is not repeatable on equal input.
- **B.** As A with the records of the slot written in a fixed order, both
  orders tried, against the CPU's bytes.
- **C.** noinline, with the remainder returned by value in a struct.
- **D.** noinline, pipeline from a descriptor with a call stack depth
  of 4; and once under Metal's shader validation.
- **E.** On the CPU: how many segments of Tiger's and Paris's zoom views
  break the preconditions of candidate 4.
Each also with the committed inlined build, which must repeat and equal
the CPU. Stop at the first experiment that explains it, except that E is
always run. Report under 300 words.

## Experiments' result (2026-12-23, about 04:05 PST, macOS 26.6.2, M1 Max)

Reproduced in the coverage dispatch alone, over fixed buffers. No GPU
error or timeout.

| Step | Result |
|---|---|
| E, preconditions | Tiger, Paris: none broken; **0 calls to `pt_div_wide`** |
| inline build, up to Tiger 2048 | repeats; the floor form equals the CPU |
| noinline | small cases equal; Tiger 1280 differs between two dispatches over the same buffers, 4 to 34 pixels, some 255 against 45 |
| remainder by value | differs, less (0 to 7) |
| call stack depth 4 | differs (7 to 41) |
| shader validation | the floor form repeats, `mulhi` differs (2 to 7); no fault reported |

- **Shown:** record order, chains, pool, barriers and staging are not
  needed for the fault, nor is executing the call: its presence in the
  pipeline is enough. **Inferred:** a compiler or driver fault, since each
  thread only reads fixed input and writes its own word.
- **A second finding:** the committed inlined `mulhi` form departs from
  its own text at 258 pixels of Tiger 1280, repeatably. A single-precision
  model of the quotient predicts 703 of 709 cases, so the compiler may be
  replacing integer arithmetic (inferred); the same operations alone in a
  small kernel are exact. `mulhi` was therefore no valid yardstick for
  design/023's prediction 4.

**Rule for kernels from here on:** no `noinline`, no real call; and each
kernel gets a test that dispatches twice over the same realistic input,
compares the bytes, and compares them with the CPU. Small cases missed
this fault.

## pt0k-2: is the present pipeline exposed? (same agent)

`spinext/crates` holds no `noinline`, and every timing run compares its
check frames with `simd` pixel for pixel; that is a few views. Find out
properly:
1. For each kernel of the present pipeline on `spinext` (`rasterize`,
   `scan`, `flat`, `xform`, `place`, `sort`, `composite`): does the
   compiled pipeline hold a real call (from the compiler's output or the
   archive, if the tools on this machine can tell)?
2. Tiger and Paris at both sizes over at least 200 seeded views each
   (zooms over the demo's whole range, rotations, fractional pans; first
   and second preparation): the frame drawn twice, bytes equal to each
   other and to `simd`; raster values too on a subset. Time-box: 40
   minutes of GPU in lock holds of a few minutes.
3. Integer divisions, remainders and `mulhi`-like patterns in those
   kernels, with their operands' ranges; those whose operands pass 2^24
   tested in place against exact arithmetic.
4. The two faults cut to the smallest standalone kernel and host program
   that still show them, for a report to Apple (**not filed**: that is
   the owner's decision; no project text in it).
5. The proposed tests, as a patch: twice-dispatched, realistic input.
Outside the tree, nothing committed. GPU under the lock, smallest first.
Stop at once if the present pipeline is wrong anywhere, and report it.
Report under 350 words.

## pt0k-2's result (2026-12-23)

**The present pipeline: nothing wrong found** (commit `620076f`; the same
code as `12103b5`).
- 2,800 seeded views of Tiger and Paris at both sizes, two preparations,
  each frame drawn twice: 5,594 pairs equal each other and `simd`, 0
  differ (6 refused by both renderers). 1,152 of them are frames of one
  colour, which prove little. 21,712 raster values equal too.
- None of the renderer's 42 kernels holds a called function (symbols of
  the compiled archives; a control shows one).
- No `mulhi`. Only the walk's divisions in `rasterize.metal` pass 2^24;
  3,040 made-up fills, each made twice, equal `cpu`.
- `tests/gpu_twice.rs` is added: three scenes, 24 views each, drawn twice
  and compared with `simd` (20 s). A fault of one level in `div255` fails
  it. It covers the renderer as a whole, not each kernel alone.

**The faults, standalone** (`spinext/reports/pt0k2/standalone/`; nothing
filed): `repeat` (equal dispatches differ, with a function that is never
called), `quotient_call` (3,712 wrong words, every run alike), `inlined`
(182 wrong words, no `noinline`, negative coordinates only).

**The kernel rule, corrected:** forcing functions inline does not prevent
the second fault. So: no real calls; **no reciprocal by `mulhi`**; and
each kernel's test dispatches twice on realistic input, negative
coordinates included, and compares with the CPU.
