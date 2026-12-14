# 004 — A GPU radix sort for Spinext
Status: Approved (2026-12-13)
Answers: none; supplies the sort stage of [design/003](003-spinext.md), milestone S4

## Context

Spinext's `metal` implementation sorts tile keys on the GPU (design/003,
S4, the "sort" stage). A sort is generic, its correct output is easy to
state, and it is the first Metal compute code the plan needs. This doc
proposes building it ahead of S4 as a standalone crate, tested and
measured on the M1, and wired into nothing.

Two research docs feed it, under the charter
[research/radix-sort.md](../research/radix-sort.md):

- [radix-sort-fuchsia.md](../research/radix-sort-fuchsia.md): what
  Fuchsia's `radix_sort` requires of callers and how it is built, in
  prose, with no code.
- [radix-sort-survey.md](../research/radix-sort-survey.md): published
  designs, other implementations, Apple's constraints, and a throughput
  bound.

Three findings shape the design:

1. **Fuchsia's sort and the fastest published stable design (Onesweep)
   have the same structure:** 8-bit digits, least-significant digit
   first, every pass's histogram built in one read of the keys, then one
   scatter per pass. Each scatter block finds its output positions by
   reading the progress of the blocks before it ("look-back").
2. **Look-back is not safe on Apple GPUs as it stands.** It needs the
   GPU to keep other threadgroups running while one waits. Metal
   promises that only within a threadgroup, a published test campaign
   found Apple GPUs do not provide it across threadgroups, and a WebGPU
   implementation reports lock-ups on Apple machines without a fallback.
   A 2025 paper (Smith, Levien, Owens, "Decoupled Fallback") supplies
   that fallback for prefix scans: a block that finds an earlier block
   unfinished after a few re-reads recomputes that block's total from
   the input itself. On an M1 Max it measured 98% of copy rate, where
   plain look-back often timed out. It has not been published for a
   radix sort's scatter.
3. **Fuchsia's sort compares whole bytes.** Asked for 36 bits it sorts
   40, so ties on the requested bits are ordered by 4 payload bits.

## Goals

- **A stable sort of 64-bit keys on a caller-given bit range, in Metal
  compute.** The output is byte-identical to Rust's
  `sort_by_key(|k| k >> lo)` on the same input.
- **No dependence on progress between threadgroups.** No kernel waits
  on another threadgroup.
- **The key count may live on the GPU,** so a renderer stage that
  produces keys can feed the sort without a CPU readback.
- **A measured bound.** Copy and scatter rates are measured on the same
  machine, and the sort's throughput is reported as a fraction of them.

## Non-goals

- **Tuning.** The first version aims at correct and measured. A second
  version is planned in two steps ("Second version"): faster in-block
  ranking, then look-back with a fallback. Each is built only if the
  measurements call for it and Josh agrees.
- **32-bit keys, separate payload buffers, descending order.** A 64-bit
  key sorted on its top bits carries its payload in its low bits.
- **Wiring into Spinext.** That is S4, after the re-evaluation that
  design/003 requires before S4.
- **Other GPUs or APIs.** Metal on Apple silicon only.
- **A fast CPU sort.** `cpu` and `simd` can use the standard library's
  stable sort; a CPU radix sort is S3's question.

## Design

### Crate and interface

A new crate `spinext/crates/spinext-sort`, depending on `objc2-metal`
(already an expected dependency of design/003) and on no other Spinext
or Shapeland crate. Shader source is in the crate and compiled when a
sorter is created, as design/003's `metal` does.

The interface, in outline (names are the builder's to settle):

- **A sorter** is created for a device and a maximum key count. It owns
  its pipelines and its internal buffers, and can be used for many
  sorts.
- **`sort`** takes a key buffer `A`, a scratch buffer `B` of the same
  size, a count, and the lowest sorted bit `lo` (0 to 63). It encodes
  the sort into a command buffer the caller supplies and reports which
  of `A` and `B` will hold the result.
- **`sort_indirect`** is the same, with the count read from a GPU
  buffer at a given offset. The caller still gives the maximum count
  and `lo` on the CPU.
- **`sort_reference`** is the CPU oracle:
  `keys.sort_by_key(|k| k >> lo)`.

What the caller must provide, stated so that nothing is implicit:

- **Buffer sizes.** `A` and `B` hold at least `count` keys (for the
  indirect form, the maximum count). No rounding up to a block size is
  required of the caller.
- **Two different buffers.** `A` and `B` are different buffers that do
  not overlap. The same buffer given for both is refused at the call
  (`SortError::SameBuffer`); overlapping ranges of one allocation
  cannot be detected and are the caller's to avoid. (Josh, 2026-12-14,
  from the panel review.)
- **Ordering against other GPU work.** `A`, `B` and the count buffer
  are hazard-tracked, or the caller orders the sort after their
  writers and before their readers with fences or events. This
  applies to the keys as well as the count. (Josh, 2026-12-14, with
  design/006.)
- **Nothing is written past `count`.** Fuchsia's sort writes padding
  keys into the caller's input buffer; this one handles the last
  partial block by bounds in the kernel.
- **Count limit.** At most 2²⁸ keys per sort, checked at the call. A
  GPU-side count above the maximum is clamped to it by the setup
  kernel.
- **Which buffer holds the result** depends only on `lo`: `A` when the
  number of passes is even, `B` when it is odd.

### Which bits, and stability

Digits are 8 bits, taken upward from `lo`: digit `i` is bits
`lo + 8i` to `lo + 8i + 7`. There are `P = ceil((64 - lo) / 8)` passes,
and the top digit is simply narrower when `64 - lo` is not a multiple
of 8. No bit below `lo` is ever compared, so the result is a stable
sort on exactly bits `lo` to 63, and the oracle needs no special case.
For Spinel's composition keys (`lo` = 28) that is 5 passes, as in
Fuchsia's sort, but ties keep input order.

Stability is required, not incidental: design/003's S4 compares each
`metal` stage's output with `cpu`'s byte for byte, and a stable sort is
an order both can produce without agreeing on anything further.

### Algorithm

Each pass is three dispatches, none of which waits on another
threadgroup:

1. **Count.** The keys are divided into fixed-size blocks. For each
   block, count how many of its keys have each of the 256 digit values,
   and write the 256 counts to a table (blocks × 256).
2. **Scan.** Turn the table into output positions: for each digit, the
   position of a block's first key with that digit is the number of
   keys with a smaller digit, plus the number of keys with that digit
   in earlier blocks. This is a prefix sum over the table.
3. **Scatter.** For each block, read its keys in input order and write
   each to its digit's next position.

Passes alternate between `A` and `B`. A one-thread setup dispatch
before the first pass reads the count (for the indirect form), clamps
it, and writes the dispatch sizes for the later stages, as Fuchsia's
sort does.

This is the "reduce then scan" structure in the survey. It moves
`24 × P` bytes per key (three reads or writes of 8 bytes per pass),
against `8 × (1 + 2P)` for Onesweep and Fuchsia: 120 against 88 bytes
for 5 passes. That is the price of not depending on progress between
threadgroups, and the measurements say whether it matters.

**Within a block,** the first version has one GPU thread own one
block and process its keys in order. That is stable by construction,
uses no threadgroup memory, and needs no atomics. Block size is a
parameter.

### Second version

Planned, and not part of the first build. It is two steps, in this
order, each measured before the next, as the survey recommends. Both
restructure the scatter kernel around a block owned by a whole
threadgroup, so the first prepares the ground for the second:

- **In-block ranking by the threadgroup.** The block's keys are ranked
  across the threadgroup's threads, as in the published designs,
  instead of by one thread in sequence. Count and scan stay as they
  are.
- **Look-back with Decoupled Fallback,** replacing the count and scan
  dispatches of each pass. Every pass's histogram is
  built in one read before the first pass. In the scatter, a block
  posts its 256 digit counts and reads the running totals of the blocks
  before it. If an earlier block has not posted after a fixed number of
  re-reads, the waiting block counts that block's keys from the pass's
  input, which does not change during the pass, and posts the result
  for it. Every wait is bounded and nothing depends on another
  threadgroup being scheduled. It needs only 32-bit atomic load, add
  and max, which the M1 has.

The second step moves about 88 to 93 bytes per key at 5 passes,
against 120.

Each step is built only when these hold:

1. The measurements call for it. For the ranking step, the first
   version's table (sort-4) shows the sort well below the scatter
   bound. For the look-back step, the table after the ranking step
   shows the count pass costs a share of the time close to its share
   of the memory traffic.
2. Josh agrees, having seen the table.
3. The earlier version stays in the crate, selectable, to compare
   against and to fall back to.

The ranking step passes the first version's suite unchanged. The
look-back step must also pass these on the M1, each under the
child-process timeout and each compared with the oracle byte for byte:

- **Forced fallback:** the re-read limit set to zero, so every
  look-back that meets an unposted block recomputes it.
- **Withheld posts:** a test-only switch that stops chosen blocks from
  posting (every k-th, random, and the first), so their successors must
  fall back.
- **Delayed blocks:** a test-only bounded busy loop before chosen
  blocks post, so that fallbacks race with the real post.
- **Counters** for fallbacks started and completed, reported with each
  run, and many repetitions at 2²⁰ to 2²⁴ keys.

The evidence for the technique is one paper on prefix sums, measured
through WebGPU and not on a base M1, with the guarantee argued in prose
and not proved. That is the reason it is second and not first.

### Protecting the machine

design/003's rules for S4 apply from the first kernel: every GPU test
runs in a child process with a timeout and is killed when it expires;
kernels have bounded loops; Metal API and shader validation are on; GPU
tests run one at a time; the branch is committed before a new kernel
first runs. A GPU test that times out twice on the same kernel stops
the work.

### How the work is run

- **Its own branch and worktree.** Branch `spinext-sort`, from `spinext`
  at the commit that approves this doc or later (the tag `spinext-s0`
  predates this doc, its research notes' last updates and the lint
  fixes Rust 1.100 needs), in `.claude/worktrees/spinext-sort`, so the main run's
  file checks are not disturbed. It merges into `spinext` after its
  review, at a milestone boundary of the main run.
- **Same method as design/003:** one builder subagent per step, on
  Opus; the main session reruns each step's checks and commits; briefs
  and progress are recorded as in `spinext/steps/` and
  `spinext/PROGRESS.md`.
- **Partly clean room.** Builders read this doc, the charter and the
  two findings docs. They read no sort implementation: not Fuchsia's,
  not one derived from it, and not the others the survey lists. A
  builder that needs more than the notes give stops and says what is
  missing, and a researcher extends the notes.
  Josh keeps this bar for the first version and revisits it after
  sort-4's measurements, when the second version is decided: its
  look-back step is where reading an independent implementation
  (Gridwise's) would help most.
- **Authorization.** Approving this doc extends D-8 to the branch
  `spinext-sort`: commits there, fixes from its review without a
  decision turn, and its merge into `spinext`. It is pushed only as
  part of `spinext`.
- **Usage.** It shares the 5-hour limit with the main run. The main
  run has priority: a sort step starts only when no main-run step is
  waiting to start.

### Steps

| Step | Builds | Passes when |
|---|---|---|
| sort-1 | the crate, the interface, `sort_reference`, and the test suite, run against the reference and against deliberately faulty sorts | the suite passes the reference and fails each faulty sort, naming the fault |
| sort-2 | Metal setup and the sort with a CPU-side count | the suite passes on the M1 |
| sort-3 | `sort_indirect` | the suite's indirect cases pass, including a count above the maximum |
| sort-4 | the bound kernels and the measurement table | the table is produced and committed |
| review | panel review (LS, TE, PF, API, control), fixes | no new settled must-fix or test item |
| compare | a reader with access to Fuchsia's source compares the result with it and writes `research/radix-sort-comparison.md` | the doc is written; anything worth adopting becomes a follow-up for Josh |

Steps run after these: sort-5 to sort-8 built the second version
(ranking by the threadgroup, look-back with Decoupled Fallback, a round
of our own ideas, staged write-out), and sort-f1 to sort-f4 fixed the
panel review's findings. Their briefs are `spinext/steps/sort-5.md` to
`sort-8.md` and `sort-f1.md` to `sort-f4.md`; the results are in
`spinext/reports/sort.md`. The reading rule below is decision D-23.

**After the look-back measurements (Josh, 2026-12-13).** A researcher
may fetch and read Gridwise's sort and the Decoupled Fallback paper's
code and extend the prose notes from them; builders still read no
implementation. Before that, one more build step (sort-7) tries our
own ideas: a threadgroup count for the ranking path, larger look-back
blocks, and posting counts before ranking so earlier blocks have more
time to post. The researcher's reading follows that step's table.

## Portability notes

Prototype-only: the sort exists for Spinext's `metal`, which design/003
already places outside the core-portable subset. Nothing in it touches
the renderer abstraction or Forma. On Fuchsia, Vulkan and the tree's
own history provide a sort; this one is not a candidate for porting.

## Testing plan

The oracle is `sort_reference`. Every test compares the whole output
buffer with it, byte for byte.

- **Sizes:** 0, 1, 2; one below, at and one above a block boundary, for
  one block and for several; 2²⁰; and 2²⁴ in the measurement run.
- **Bit ranges:** `lo` of 0, 1, 7, 8, 28, 29, 56 and 63, so that the
  top digit takes every width class and both result buffers occur.
- **Key distributions,** all seeded: uniform; all equal; already
  sorted; reversed; few distinct values in the sorted bits; and keys
  shaped like Spinel's (tile Y, tile X, layer, payload) with clustered
  tiles.
- **Stability:** keys that tie on the sorted bits carry their input
  index in the low bits; the output must keep each tie's indices
  ascending. This is the test Fuchsia's own benchmark lacks.
- **Nothing outside the keys changes:** guard keys placed after `count`
  in both buffers are unchanged after the sort.
- **Reuse:** one sorter runs sorts of different counts and bit ranges
  in sequence, and the same sort twice, with identical results.
- **Indirect:** the count read from a buffer, including zero and a
  count above the maximum.
- **The suite itself is tested** (sort-1): faulty sorts that are
  unstable, that compare bits below `lo`, that drop the last partial
  block, and that return the wrong buffer must each fail.
- **Without a Metal device** the GPU tests skip with a message, and an
  environment variable makes the skip a failure, as
  `SPINEXT_REQUIRE_CORPUS` does for the corpus. Whether GitHub's macOS
  runners can run Metal compute is not known; sort-2 finds out and the
  report says so.

**Measurement** (sort-4), on the M1, GPU time from the command
buffer's start and end times, each figure the median of repeated runs:

- **Bound kernels:** read every key; copy every key; scatter every key
  to a known destination, for three destination patterns (identity,
  shuffled within a block, 256 interleaved output streams as a radix
  pass produces).
- **The sort** at 2¹⁶ to 2²⁴ keys, for `lo` of 0 and 28, uniform and
  Spinel-like keys.
- **The table** gives keys per second, bytes moved per second by the
  formula above, and the sort's rate as a fraction of the copy rate and
  of the scatter rate. It is committed as `spinext/reports/sort.md`.

For orientation only: at the 60 GB/s the survey found published for an
M1, the ceiling for this design at 5 passes is about 500 million keys
per second, and a comparable WebGPU sort reaches under a third of its
copy rate on an M1 Max.

## Alternatives considered

- **Onesweep with plain look-back, as Fuchsia does.** Least memory
  traffic, but it depends on progress between threadgroups, which Metal
  does not promise and Apple GPUs have been observed not to give. A
  lock-up on the development machine is the failure design/003 works
  hardest to avoid.
- **Look-back with Decoupled Fallback as the first version.** It
  targets exactly this hardware and removes the progress dependence.
  It loses to the staged plan on three counts: the first version would
  then meet Metal setup, a new ranking scheme and a concurrent protocol
  at once; a first version is expected to be limited by ranking work,
  where the technique saves nothing; and with count, scan and scatter
  built first, the second version has a known-correct sort beside it to
  compare against and fall back to.
- **Read Fuchsia's source and port it.** Fastest to a working sort, and
  the licence allows it. Josh chose the partly clean room: requirements
  from notes, comparison afterwards.
- **Byte-aligned digits from the top, as Fuchsia does.** Sorts up to 7
  bits below the requested range. Deterministic, but not a stable sort
  on the requested bits, and the oracle would need the same rounding.
- **Wait and build the sort inside S4.** No early cost, but S4 would
  then meet Metal setup, the hang risk and the sort's edge cases all at
  once.
- **A merge of sorted runs instead of a sort.** The Spinext research
  note raises it for reuse across frames. S2's measurements decide
  whether it is worth designing; a sort is needed in either case for
  whatever is new in a frame.

## Open questions introduced

None for `plan/open-questions.md`. Josh approved these three choices
with the doc:

1. Builders read no implementation at all, only the notes.
2. The first version takes the 120-byte design, and look-back with
   Decoupled Fallback is the last of the second version's two steps,
   after the measurements.
3. The count limit of 2²⁸ and the largest tested size of 2²⁴.
