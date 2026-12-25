# Decision Log

Decisions that shape the project, most recent last. A decision is recorded
here once the user has agreed to it. "Provisional" means we're proceeding on
it but expect to revisit at a named trigger.

---

## D-1 — Design docs are approved before implementation
**Date:** 2026-08-16 · **Status:** Accepted

Each subsystem gets a short design doc in `design/`, and the user
explicitly approves it before implementation code is written. The workflow is
encoded in `.claude/skills/design-doc/SKILL.md`. Rationale: this is a
prototype in *platform fidelity* only; the engineering process is deliberate
and collaborative, not one-shot.

## D-2 — Vello-first, behind a renderer abstraction
**Date:** 2026-08-16 · **Status:** Accepted

The prototype renders with Vello (actively developed; best trajectory for
effects). The renderer sits behind a narrow abstraction so that Forma — live
in the Fuchsia tree as Carnelian's renderer, and required *unmodified* for a
Fuchsia port — could plausibly sit behind the same interface. Damage-rect
computation is a scene-graph responsibility, not a renderer feature, keeping
it renderer-portable.

## D-3 — Workflow: direct commits to master, with CI
**Date:** 2026-08-16 · **Status:** Provisional (revisit trigger: OQ-13)

Solo repo, and design review already happens in-chat before implementation
(D-1), so mandatory PRs add ceremony without adding review. Instead: CI
(GitHub Actions: fmt, clippy, tests) runs on every push to master, and a
local presubmit script runs the same checks before committing. Switch to
PR-based flow with branch protection when parallel multi-agent work begins —
branch isolation and merge gating is where PRs start paying rent.

## D-4 — First implementation track: rendering harness
**Date:** 2026-08-16 · **Status:** Accepted (parallelization option open)

M1 (rendering harness: window + Vello + double-buffer blit loop +
`PixelsMatch` tooling) proceeds before M2 (toy platform). It derisks the
core efficiency thesis and builds the test tooling everything else leans on.
M1 and M2 are genuinely independent, so the user may later choose to run
them in parallel (also as an exercise in multi-agent orchestration).

## D-5 — M1 renders via vendored vello_hybrid + damage-rects PR; seam, not mode
**Date:** 2026-08-17 · **Status:** Accepted

M1 aims directly at meaningful near-optimality: the renderer is
vello_hybrid consumed as a pinned git fork with upstream damage-rects PR
#1737 (plus companions as needed) merged — vendoring a PR branch is
acceptable for this prototype, and the fallback mode (full-size offscreen
render + damage-rect copies) doubles as correctness oracle and safety net.
The per-rect translated-scratch strategy is rejected outright (recorded as
a "never do this" lesson in design/002's Alternatives). The renderer trait
stays consume-hints-only — **seam, not mode**: `frameloop` isolates
blit-forward-plus-invariant as one replaceable stage, and self-healing
renderers (Forma) are a port adaptation through that seam, specified in
002's portability notes. Refines D-2.

## D-6 — The project and repo are named `shapeland`
**Date:** 2026-08-17 · **Status:** Accepted

Resolves OQ-12: `shapeland` everywhere. The GitHub repo
(`schwa423/sketchy-rs`) is to be renamed in place — GitHub auto-redirects
old web and git URLs after a rename, preserving history, issues, and
links — rather than recreated under a new name. Designs 001 and 002 were
approved the same day, unblocking M1 implementation.

## D-7 — Private material lives in a nested private repo
**Date:** 2026-08-18 · **Status:** Accepted

Resolves OQ-22. Josh's live self-instruments — the diary (verbatim
reflections) and the understanding ledger (OQ-21) — stay out of the public
repo, for candor and reversibility rather than secrecy. They live under
`private/`, a checkout of the private repo `schwa423/shapeland-private`
nested inside the public working tree; the public repo gitignores
`/private/` wholesale. Diary content may be distilled into `plan/` but
never committed or quoted verbatim without an explicit decision. Should
the methodology deserve publication, the vehicle is a snapshot essay about
the instruments, not the instruments themselves.

## D-8 — Spinext is built unattended on a branch, per design/003
**Date:** 2026-12-12 · **Status:** Accepted

Josh approved [design/003](../design/003-spinext.md) (on the `spinext`
branch): a Spinel-like renderer as three implementations of one
specification (plain CPU, SIMD, Metal), built step by step by subagents
with the main session as evaluator, and reviewed at each milestone by
Josh's `review-panel` skill on Opus 5.5. The design carries a standing
authorization: commits on the `spinext` branch, pushes of that branch at
milestone completion, and fixing review findings without a decision turn,
within the limits the design states. Settings chosen at approval: before
S4 (Metal) the main session re-evaluates what is worth building from S2's
measurements, amends the plan if they change it, and continues; review
records live under `//private/reviews/`; the resvg corpus is downloaded
at a pinned commit; the run stops when weekly usage passes 80%. D-1 still
holds: the design was approved before implementation, and changes of
scope beyond the S4 re-evaluation need re-approval.

## D-9 — Spinext gets path clips, on groups, per design/005

*2026-12-12.* Josh requires clipping to a path and chose the semantics
in [design/005](../design/005-spinext-path-clips.md): a group may carry
a clip raster; at a pixel the clip fully covers, the group's contents
composite directly; at a pixel it misses, they contribute nothing; only
on the clip's edge is the group isolated. Rectangle clips on instances
stay as they are, whole-pixel and exact, and a whole-pixel rectangular
path clip must render the same bytes. Clips are built as a short
milestone of the Spinext run after S2 and before S3, under D-8's
standing authorization and design/003's rules. Inverse clips, masks and
corner decomposition are left for later.

## D-10 — A GPU radix sort is built ahead of S4, per design/004

*2026-12-13.* Josh approved [design/004](../design/004-spinext-sort.md): a
stable 64-bit radix sort in Metal compute, as a crate of its own on the
branch `spinext-sort`, with its tests and measurements, wired into
nothing until S4. Partly clean room: builders read the design, the
charter and the two research notes, and no sort implementation; the
result is compared with Fuchsia's `radix_sort` afterwards. The first
version is count, scan and scatter; look-back with Decoupled Fallback
comes later, after measurements, with a count of how often the fallback
fires. Approval extends D-8 to that branch: commits there, review fixes
without a decision turn, and its merge into `spinext`. The main run has
priority for usage.

## D-11 — Every Spinext group with factor 255 is passed through

*2026-12-13.* Amends D-9 and [design/005](../design/005-spinext-path-clips.md).
A group's factor at a pixel combines its clip's coverage (255 when it
has no clip) with its opacity. Where the factor is 255 the group is not
isolated: its contents composite directly onto the enclosing level.
That holds for unclipped groups too, which changes the approved SPEC
for a group of opacity 255 by a rounding level where its contents
overlap with partial alpha (measured: 4 of 580 goldens, one level at a
few hundred pixels each). In exchange a clip that fully covers a pixel
gives the bytes no clip gives, and an opaque group costs no layer. Josh
also chose to accept and document the coverage error where a clip's
edge and a content edge cross the same pixel (at most a quarter of a
pixel's coverage), with the advice that clipped content extend past
the clip's edge.

## D-12 — Rules Josh set for the Spinext run during S0, S1 and S2

*Recorded 2026-12-13 for decisions of 2026-12-12 and 2026-12-13.* Each
was written into [design/003](../design/003-spinext.md) when Josh made
it; its "Amendments" section and the milestone reports
(`spinext/reports/`) carry the detail. D-13 to D-17 number them so
later text can cite them.

## D-13 — Adding a Spinext corpus exception stops the run

*2026-12-12 (S0 review, item E4).* A builder may not add an entry to
the corpus exceptions file; a corpus failure that would need one stops
the run and goes to Josh. He asked that the rule be revisited later.
The 39 entries excepted in S1 were approved by him, by cause.

## D-14 — Spinext fixtures come from the prototype, and a disagreement is investigated before it stops the run

*2026-12-12 (S0 review, item E3).* The Python prototype's fixtures are
part of the test kit. When `cpu` disagrees with one, the builder tries
to make `cpu` agree; failing that, the main session investigates and
carries out a resolution that is clear on its merits (a fix to `cpu`,
to the prototype, or an amendment to the spec that is right in itself
and not a way to proceed), recording it in the milestone report.
Otherwise the run stops and asks.

## D-15 — A gap in a test that a fix step added needs no further review round

*2026-12-12 (S0 review, rounds 3 and 4).* From a milestone's second
round on, a test gap in a test that a fix step added is fixed and
checked by the main session's own mutation, without another panel
round. A must-fix item, or a gap in older tests or code, still calls
for one, and after three rounds the run stops and asks. Josh applied
it in closing S0, S2 and the clip milestone.

## D-16 — What a Spinext approval covers, and the policy for stroked corpus entries

*2026-12-12 (S1 review; design/003 "Clarifications from S1").* An
approval of a change to a protected test input covers what the request
lists; anything a builder adds beyond it is reported as such and
approved separately. For the resvg corpus: "Keep stroked entries but
stop chasing SVG stroking fidelity", so a stroked entry is a source of
fill outlines and a stroking difference from resvg is not a defect to
fix. `COUNTERS.md`'s definitions are protected once tests are written
from them (S2 review, item F1).

## D-17 — Before S4 the Spinext run continues at the main session's discretion

*2026-12-13.* The re-evaluation before S4 is not a hard stop. The main
session keeps bringing decisions to Josh as they arise and stops to
work the plan out with him only if the scope changes drastically. Two
things are fixed in advance: whether the 119 corpus files that load
once clips are mapped join the manifest is raised after S3, and corner
pieces for rounded windows are not built unless S4's measurements show
clip keys cost more than a few percent of a frame.

## D-18 — Spinext timing baselines may depend on Vello as dev-dependencies

*2026-12-13 (S3 review, item E1).* CLAUDE.md's rule that nothing
outside the renderer crate may depend on Vello types protects
Shapeland's renderer abstraction, so that Forma can replace Vello
behind it. A Spinext timing program that measures `vello_cpu` as a
baseline sits behind no abstraction and is in no library's dependency
graph, and design/003 names `vello_cpu` among the baselines. Such a
dev-dependency is outside the rule; CLAUDE.md now says so. A normal
dependency on Vello from a Spinext crate is still not allowed.

## D-19 — A Spinext step that only optimizes may add its own equality tests

*2026-12-13 (S3 review, item E3).* design/003 has tests written first
by a different agent from the implementation. A step that changes no
specified behaviour (an optimization) may add its own tests that
compare the new path with the reference, as unit tests of the crate
with a mutation listed for each, provided the protected tests already
cover the behaviour. The milestone's report says which tests the
implementing agent wrote.

## D-20 — Forma is timed from a copy of the Fuchsia tree, kept as it came

*2026-12-13 (S3 review, item E4).* Josh: "we don't need to pull it off
crates.io, we can just copy it from the Fuchsia tree." `forma` and
`surpass` are copied to `third_party/fuchsia/` (source revision and
differences in its README), outside the workspace, for Spinext's
timing programs only. No source file is changed. Their Cargo manifests
are, where Fuchsia's GN build has left them behind: the `gpu`
feature's dependencies and `etagere` go, `zerocopy` is named. So that
the copy keeps Fuchsia's formatting, `scripts/presubmit.sh` runs
`cargo fmt --check` without `--all`, which still checks every
workspace member. Josh approved each.

## D-21 — GPU tests run only when asked for

*2026-12-14.* The sort's GPU tests (and the Metal renderer's, when it
exists) run only when `SPINEXT_REQUIRE_METAL=1` is set; with it set
they fail if there is no Metal device. `scripts/presubmit.sh` and CI
leave it unset, so they print a skip message and pass. A step that
touches a GPU crate, and every milestone's closing check, sets it.
Reason: in a debug build with shader validation the sort's GPU tests
take about 37 minutes on the M1 Max, on every presubmit run, and CI's
macOS runner may have no usable device. Josh approved.

## D-22 — Corpus: clip paths are mapped for every file

*2026-12-14.* The corpus loader maps SVG `clip-path` onto Spinext's
group clips for every file, not only those under `masking/clipPath/`
(design/005 limited it). A survey found 120 more files load: 107 pass
against resvg's reference and join the manifest and goldens; 13 fail
only on strokes of at most one pixel, which resvg's rasterizer draws as
hairlines, and join `corpus-exceptions.txt` under its existing group
for that cause (Group H). With their clips removed those 13 have the
same number of differing pixels or more, so the cause is not clipping.
Josh approved, after choosing "survey first and add the ones that
pass".

## D-23 — The sort's reading rule after the look-back measurements

*2026-12-13, recorded 2026-12-14.* Amends D-10. After the look-back
measurements Josh allowed a researcher to fetch and read Gridwise's
WebGPU sort and the code published with the Decoupled Fallback paper,
and to extend the prose notes from them
([research/radix-sort-gridwise.md](../research/radix-sort-gridwise.md)).
Builders still read no sort implementation; what they may use is the
prose. One more build step from our own ideas (sort-7) came before
that reading. The rule as amended is in
[design/004](../design/004-spinext-sort.md), under its Steps table.

## D-24 — The sort's test and measurement hooks move to a `testing` module

*2026-12-14.* `spinext-sort`'s Metal module exports the sorter, its
creation options, `sort`, `sort_indirect` and the error types as its
interface. The stage encoders, counter readout, layout constants,
buffer helpers and the test-only options move into a `testing` module
documented as not a stable interface; items with no caller become
private. No test is weakened. Josh approved, from the panel review.

## D-25 — Spinext's Metal renderer is built per design/006

*2026-12-14.* Josh approved [design/006](../design/006-spinext-metal.md)
with the pick in each of its nine choices: a CPU staged model as the
reference for each GPU stage; rasters stored as untiled entry lists;
place and rasterize writing at fixed positions; one span key per tile;
the ranking sort path at blocks of 1024; the sort's interface changed
first (which includes D-24); a batched rasterize method on the trait;
key capacity that grows and then splits the frame into bands; and full
shader validation for 20 of the repeated runs, API validation for the
200. The doc marks which alternatives are directions to come back to
(tiled rasters for render-time translation, atomic appends, span-key
intervals, look-back) and when. The approval adds design/004's line on
ordering the sort against other GPU work. Compositing order is left as
OQ-30.

## D-26 — `simd` rasterizes fills in parallel, after S4

*2026-12-14.* Approved by Josh and deferred until the Metal renderer
is built: `simd` overrides the batched rasterize method that
design/006 adds to the `Renderer` trait (its Q7) with a parallel loop
over fills, and the step times it against `vello_cpu`. The aim is
approximate parity on frames made from scratch, not a win. S3's
timings show why threads alone will not reach it on the text-line
scenes: there `simd`'s flattening and rasterizing take about 4.9 ms on
one thread against 3.2 ms for `vello_cpu`'s whole frame, with
`vello_cpu` given every instance as a plain path and no glyph cache.
A profile of flattening and rasterizing on those scenes comes before
any decision to tune them.

## D-27 — S4's timing step also times composite with two wider level types

*2026-12-16.* Approved by Josh, for timing only: step s4-12 of
design/006 times the composite kernel with 16-bit integer
intermediates and with float16 beside the exact 8-bit mode, each a
compile-time variant of the level type and its blend functions. The
question it answers is whether integer blending costs more than
float16 on the M1 Max, which bears on OQ-28 and on Josh's two-mode
idea recorded there. The variants are not renderers and no
correctness test runs them; the exact mode is unchanged. Also
approved the same day: the step reports, per timed frame, how many
pixels each variant changes from the exact mode and the largest
difference in a channel. Whether and
how a wide mode is specified and tested stays open under OQ-28.

## D-28 — Spinext's Metal renderer is measured against the best GPU renderers

*2026-12-16.* Josh, on S4's first timing trial (rasterize issued a
chain of about 35 kernel dispatches per fill, so 385 glyph fills took
161 ms; a 1280 × 800 render took about 2.8 ms of GPU time and 2 ms of
CPU time): the goal of the Metal renderer is state-of-the-art
performance among GPU implementations, not parity with `simd` or
`vello_cpu`. The targets: at least competitive with Vello's GPU
renderer (`vello_gpu`, formerly `vello_hybrid`) on a full redraw, and
faster than it when retained resources (rasters, and whatever else a
frame can keep) are reused. A first version within 2 to 3 times of the
state of the art is an acceptable starting point for optimization; a
design whose speed is bounded by CPU overhead is not. Consequences the
same day: the S4 timing run was stopped as not worth finishing; the
timing report, the two timing-only level types (D-27), the S4 panel
review and the S4 report are deferred; a new design (design/007)
reworks the Metal renderer's structure for performance and needs
Josh's approval before any code (D-1). design/006's non-goal
"performance tuning, which is S5" stands for constants only: what the
number of dispatches, buffers and waits scales with is design, and is
decided before a stage is built.

## D-29 — Spinext's Metal renderer is restructured per design/007

*2026-12-16.* Josh approved design/007 with the pick in each of its
choices: (Q1) the reference is `vello_hybrid` and the compute Vello at
the pinned revision, every renderer timed to GPU completion with no
read-back, back to back and at one frame per 16.7 ms; (Q2) rasterize
is deferred and batched, a raster existing on the GPU after the next
frame or a flush; (Q3) piece keys and render keys are packed into the
bits a batch or frame uses, widths as parameters, so the sort runs
only the passes those bits need; (Q4) the raster pool lives on the
GPU, appended in place, compacted when holes exceed the live size;
(Q5) the key capacity comes from the candidate count and no frame is
rendered twice to find its size; (Q6) the exact opaque skip of R41 is
part of this design; (Q7) if the last step misses the targets the run
stops and brings the gap by stage and a further design. Targets for
the Glyph scene on the M1 Max: 3 ms for a full redraw, below 3 ms for
a retained whole-surface frame, 1 ms for a retained frame with a
640 × 400 damage; a first version within 2 to 3 times is a start.
The S4 panel review and report follow design/007's last step and
cover both designs.

## D-30 — Spinext's rasterize emit does bounded work per thread (design/008)

*2026-12-16.* Josh approved design/008, which amends design/007's
"count and emit run one thread per segment", with the pick in each
of its choices: (Q1) count and emit run one thread per item, a run
of cells of one segment along its major axis, started from a state
computed directly, the pieces and their order unchanged; (Q2) an
item is at most 8 cells (16 pieces), the timing step free to change
the number on measurement; (Q3) the CPU builds the item table when a
fill is queued; finding items on the GPU is the form to take if
segments come to live on the GPU (OQ-31). Found by measurement after
design/007's step p4: one rectangle's two 576-piece edges set the
emit stage's time (2.2 of a 4.9 ms full redraw).

## D-31 — Spinext's S4 closes as a first version after the division-free emit

*2026-12-16.* Shown the full redraw timed like for like (every path
new, flattening inside the frame: met on the Glyph scenes, missed on
Line and Paragraph at 1.14 to 1.40 times the best reference back to
back, flattening being 63% of that frame's CPU time), Josh chose to
make the fix and then close the milestone. Built before the S4 panel
review: the emit kernel without a 64-bit division per piece (the
option design/008's open question names), and, as the main session
read "the fix" and said so in chat, one bounds walk in place of
three when a fill is queued. S4 then closes with the miss on goal 1
stated and its cause named; flattening (path creation, OQ-31) gets
a design of its own after S4.

## D-32 — Caching policy lives above the Spinext renderer

*2026-12-16.* Josh: the renderer holds no caching policy. An
encapsulating layer uses the renderer to render the outputs of its
stages into buffers, and uses those buffers to implement whatever
caching policies it wishes (for retained flattened paths, OQ-31:
which levels to keep, when to reflatten, what to evict). The
renderer offers the stages and the buffers; rasters, added and
released by id, already have this form. The interface is for the
flattening design after S4.

## D-33 — Spinext's S4 closes with the place-and-sort finding stated; the persistent key index goes to the design that follows

*2026-12-17.* [spinext/reports/s2.md](../spinext/reports/s2.md) set
two conditions on S4's measurements: the run stops for Josh if
compositing is not the dominant cost on Metal, and a persistent key
index (the frame's sorted keys kept between frames and updated,
instead of placed and sorted again each frame) is reconsidered if
place and sort together exceed about a fifth of a damage-sized frame.
Both hold in S4's data
([spinext/reports/s4-timing.md](../spinext/reports/s4-timing.md)):
composite is below half of the GPU time on 77 of 78 frames, and on
damage-sized frames place and sort are 56 to 74% of it, one of the two
being the largest stage on 58 of 66. Shown this, Josh chose to close
S4 with the finding stated in its report and to put the persistent
key index into the design that follows S4 (the flattening and
path-creation design, OQ-31, with D-32 and OQ-32), rather than design
it inside S4.

## D-34 — What is surfaced to Josh after an unattended stretch

*2026-12-17.* After a long stretch of work without him (a milestone
of the Spinext run, for example), Josh is given, besides results and
open questions, a short list of the choices made along the way,
filtered by these criteria rather than told in order. He is most
interested in the tradeoffs chosen and in guidelines that were
followed and may deserve another look.

1. A guideline that was obeyed and cost measurable performance.
2. A contract or public-interface choice where an interim option was
   taken.
3. Something built that he did not ask for, or that goes beyond a
   design's wording.
4. A constant chosen without measurement.
5. A claim that rests on reading, not on a test or a measurement.
6. A result that contradicts something he was told earlier.
7. A rule of the run's own process that shaped the product.

Within each, what is cheap to change now and expensive later comes
first. The milestone report carries the same list.

## D-35 — Timing harnesses run the renderer under a production thread profile

*2026-12-17.* In production (the system compositor above all, and as
the backend of something like Chrome or Flutter) Spinext runs on a
specialized thread profile. The test and timing harnesses should
therefore influence the scheduler to show the renderer in its best
light: its threads are not to be scheduled on an efficiency core.
S4's paced figures were taken without that (the measuring thread at
user-interactive quality of service started paced frames on an
efficiency core in 11 to 24 of 31 frames,
[s4-metal-performance.md](../spinext/reports/s4-metal-performance.md));
they are restated once the harness does it. How (a time-constraint
thread policy, a workgroup interval, or another means) is for the
step that builds it (OQ-33 (b)).

## D-36 — A design study of published GPU sort implementations

*2026-12-17.* Sort is the largest GPU stage on most damage-sized
frames of `spinext-metal` and about half of the rasterize chain, and
the sort was built without reading any other implementation
(design/003's rule for builders). Josh: it is time for a design study
of published GPU sort implementations. It is a research investigation
(charter first, then findings, under `research/`); what it changes in
the sort, and whether builders may then read published source, is for
the design that follows it.

## D-37 — Josh's answers to the questions S4's review left for him

*2026-12-17.* Thirteen questions waited for Josh when S4 closed
([s4.md](../spinext/reports/s4.md), "Waiting for Josh"; the ledger
ids are the review's). His answers:

1. **`release()` must not block** (D4). Releasing a held raster, and a
   render with queued fills, are not to wait for the previous frame's
   GPU work: staging is double-buffered, a release is recorded and
   folded in when its size is next learned, a queued fill is released
   by dropping it from the queue. It changes what design/007
   specifies; it is built from a measurement of what the wait costs,
   in the design that follows S4.
2. **Test hooks move behind an extension trait** in
   `spinext_metal::renderer::testing` (D9), so that a caller must
   import it. Which methods stay production API is the main session's
   to analyze; its list: `new()`, `render_in_place()`, `InPlace`'s
   methods, the `Renderer` trait, `queued_fills()` and `flush()`
   (a caller that schedules its own work needs both; whether a
   production flush may wait is settled with item 1). The logs
   (`frame_log`, `key_log`, `flush_log`, `pool_log`), the statistics
   that read the GPU back (`keys_skipped`, `solid_keys`) and the timing
   probe are hooks: what a production caller observes is to be
   designed, not inherited from the tests' seams.
3. **What `InPlace` promises** (A3) stays as built (a read waits for
   every render issued before it) until the windowed timing harness
   shows how a target is presented; that decides between one buffer
   with a weaker stated contract and a buffer per frame slot.
4. **`render_in_place()`'s `damage` parameter** (A4): Josh took the
   main session's pick (drop it) and asked whether there are cons.
   There is one: with a target buffer per frame slot, or a swapchain,
   the damage to render into a buffer is the union of the damage since
   that buffer was last drawn, not the frame's own. So it is held with
   item 3.
5. **Steps p9 to p11 are accepted** (E1): the copy-back removed, the
   piece walk at queue time removed, `paced_cpu.rs` added, the timing
   program's full redraw corrected to time flattening. They followed
   design/007's p8 without Josh's being asked; D-31 followed them.
6. **A test agent reviews `gpu_frame_cost.rs`** against design/007's
   testing plan (E2): the implementing agents wrote it, D-19 covering
   only the unit tests of a step that optimizes.
7. **design/006 and design/007 are amended to what was built** (F1),
   as one amendment drafted for Josh's review.
8. **CLAUDE.md's exception for timing baselines is widened** (F4) to
   the crates the baselines need. Josh: at some point the baselines
   will probably be removed, and Spinext improved against itself.
9. **`clip_paths_for()` and its test are deleted** (C8).
10. **The forced-capacity test is restated** to what it checks, without
    `Forced::grows` (D11); one assertion goes with the removed path.
11. **`FrameKey` and `BatchPieceKey` get private fields with getters**
    (D12).
12. **`keep_flush()`'s panic text is reworded**, and its test's
    expected string follows (C28).
13. **Retained stage outputs are called intermediates** (OQ-31).

Josh also said to proceed in the order proposed in s4.md's "What comes
next", the timing harness first.

## D-38 — The full test suite stays the gate; it is made cheaper, not sampled

*2026-12-17.* Josh asked whether a smaller representative suite while
iterating, with the full suite at milestone boundaries, would speed
development or let bugs through. Agreed: builders iterate on the tests
they name, as they do; the full suite remains the gate on every commit
of renderer code, because the bugs it exists for are rare-input ones
(one corpus file, one generated sequence) that a sample misses; tests
are selected by what a change can reach (a change confined to
`spinext-metal` does not need the CPU presubmit), and the full suite
is made cheaper (profile `gpu_render`, which is 234 s of the GPU
suite's 368 s, first). Measurements and candidates: OQ-33 (e).

Also, on D-37 item 4: Josh holds the `damage` parameter of
`render_in_place()` as it is. Which damage a render takes ties into
Shapeland's overall damage design, not only into how the harness
presents a target.

## D-39 — design/009 approved: the Spinext timing harness

*2026-12-17.* Josh approved
[design/009](../design/009-spinext-timing-harness.md): one program in
a crate of its own (`spinext-timing`) replacing the timing examples,
the measuring thread on a production-like profile (D-35), the
machine's state recorded, comparisons of two builds as a built-in
alternated operation, and an early experiment (three variants) that
names the reference host for reported figures. His conditions and
answers:

- Every workload stays runnable from the command line and from the
  windowed app; the same core tests run in both.
- The display-paced cadence runs at 120 Hz from the start.
- Its questions as recommended (among them: the workgroup interval in
  the profile; no private API for the GPU clock unless the experiment
  leaves the slow state unexplained; AC power required). The machine
  is set to High Power when plugged in.
- The baselines stay offscreen for now; if Spinext's performance
  improves significantly, presenting the baselines in the same window
  becomes the fair comparison.
- The renderer should write the layout the platform presents directly
  (configurable, or BGRA by default), not coupled to the first
  harness: OQ-36.

CLAUDE.md's exception for timing baselines names the harness's
`baselines` feature beside dev-dependencies, as the design requires.

## D-40 — The embedder sets the thread profile; Spinext takes a deadline. Probes after blocks and at the cadence

*2026-12-17.* On design/009's OQ-34, Josh took the main session's
suggestion: Spinext owns no threads and sets no scheduler policy. It
offers two things: a documented expectation (the render thread, and
worker threads an embedder lends, are not to run on efficiency cores,
with the measured cost when they do), and a per-frame deadline passed
in by the caller, which the embedder maps onto its platform's
mechanism (a workgroup interval on macOS, a deadline profile on
Fuchsia) and which Spinext only passes through to work it starts on
lent threads. Spinext does not create or join workgroups. It is
designed where lent threads first appear, in the flattening and
threading design (OQ-31).

design/009 is amended, with Josh's yes: the calibration probes run
after every block as well as before, and in paced and display-paced
blocks also at the cadence, in frame slots that carry no timed frame.

OQ-35 (how figures are stated if the GPU's performance state explains
the slow state) is considered if the experiment points there.


## D-41 — Committed timing data names no process but the harness

*2026-12-17.* design/009's machine state records the name of every
process holding a GPU connection and of the frontmost app, and the
data files are committed to a public repository. Josh chose: the
committed files hold only the count of GPU clients and whether the
harness itself is frontmost; the names go to a local file beside
them that git ignores (`names.local.tsv`). design/009 is amended
accordingly, with his yes.

## D-42 — The GPU sort study's charter is approved

*2026-12-17.* Josh approved `research/gpu-sort-study.md` (D-36) with
the scope it recommended: sources are the repo's citations plus a
named list of further papers and projects, each fetch on a list he
approves first; in the Fuchsia checkout the research agent reads how
Spinel and Forma call and use their sorts, not the radix sort again,
and builders stay barred; the study runs in parallel with the timing
harness and adds a baseline when the harness can take it; for
incremental sorting (D-33) it gathers techniques and costs only, and
the persistent key index is designed in the flattening design.

## D-43 — The GPU sort study's fetch list is approved

*2026-12-17.* Under D-42, Josh approved fetching these for the study,
read through the web, nothing cloned and nothing saved into the
repository: the papers of Satish et al. 2009, Merrill and Grimshaw
2010, Stehle and Jacobsen 2017, Onesweep 2022, Decoupled Fallback
2025, Merrill and Garland 2016, Schmid et al. 2022, Odeh et al. 2012
(Merge Path), Green et al. 2012 (GPU Merge Path), Ashkiani et al.
2016 (GPU Multisplit) and Kerbl et al. 2023 (Gaussian splatting); and
the sources of Gridwise, GPUSorting, FidelityFX's sort, VkRadixSort,
vulkan_radix_sort, forge-sort, AppleNumericalComputing, CUB's
segmented and merge sorts, ModernGPU and MLX's sort. Anything outside
this list needs a new approval.

## D-44 — Back-to-back rows are the benchmark metric; paced rows are reported, not judged

*2026-12-17.* The harness's first comparisons (16 runs a side)
showed paced rows varying by a factor of 1.13 or more between runs,
against about 1.03 for back-to-back stage rows, and a paced frame
costing about three times its back-to-back cost on both the CPU and
the GPU, in a frontmost display-paced window as on the command
line. Josh's reading: every implementation suffers under pacing to
some degree, a benchmark picks the fastest and steadiest metric, and
pacing is worth work only to find a way to speed it up (cores,
clocks). He approved amending design/009 so that back-to-back rows
are the benchmark metric, paced rows are reported but not judged,
and paced work is limited to the gap experiment (t4) and one
cross-renderer table. The amendment adds back-to-back whole-frame
wall and CPU rows, so that a renderer's CPU side is in the metric.

## D-45 — Whole-frame rows stay; two guards on what a comparison judges

*2026-12-17.* Josh confirmed the back-to-back whole-frame wall and
CPU rows that D-44's amendment added, and approved two guards on
the established rule, both seen needed in the harness's first
comparisons: a row is not judged when its block's calibration
probes show machine drift between the two builds' runs (five GPU
rows of one small-damage block came out at 0.35 to 0.61 between
identical builds, with that block's probes at 0.62), and a row is
not judged when its median is near zero (a ratio of -0.6 on a row
of about 0 µs). design/009 states them: drift is a probe row
meeting the established rule; near zero is a median under 1 µs.

## D-46 — Per-sample timing files are not committed

*2026-12-17.* A 16-run comparison writes about 37 MB of per-sample
data, against 1.4 MB for all of `spinext/reports/data/` before the
harness. Josh decided the sample files are not committed and are
kept under `target/timing-data/`; the small tables (`runs.tsv`,
`summary.tsv`, `compare.tsv`) are what a report commits. design/009
is amended accordingly.

## D-47 — Committed timing tables record the checksum of their samples

*2026-12-17.* With the sample files kept off the repository (D-46),
Josh approved recording the SHA-256 and size of each samples file in
the headers of the committed tables computed from it, so that a
later re-summary (after a change of rule, for one) can tell whether
its inputs are the same files. design/009 is amended accordingly.

## D-48 — The core crate's square root uses the CPU's instruction

*2026-12-17.* The flattener profile
(`spinext/reports/flattener-profile.md`) found about two thirds of
`spinext_core::prepare`'s time in the software square root of R19's
segment counts, and measured 2.0 to 2.9 times on the three scenes
from the CPU's own instruction with bit-identical output: the SPEC
asks for a correctly rounded root, which the instruction gives.
Josh approved replacing it, as a step of its own without a design
doc, measured by an A/B in the timing harness. The profile's other
two changes (counts in their own pass with reused scratch; threads)
go to the flattening design.

## D-49 — design/010 approved for its first step; the flattening design comes next

*2026-12-17.* Josh approved design/010's step sp1 (the frame sort
on the tile fields only) with Q1 (a): one clip item order for both
models. Steps sp2 and sp3 are not approved and are revisited after
the flattening design, which comes next because the flattener
profile's remaining changes are worth about ten times the sort
design's. For sp2, should it be approved, he took the main
session's pick: the one-group scan only, design/006's rule against
reading another threadgroup's writes kept. He asked that the
options not taken on Q1 to Q3 be remembered as still available to
try. Q6 (what happens to a step whose A/B establishes nothing) is
not yet decided.

## D-50 — design/010's step sp1 is kept unless a row gets slower

*2026-12-17.* On design/010's Q6, Josh decided for sp1: the step is
kept unless a judged row of its A/B is established slower. sp1 only
removes sort passes and adds no GPU code. For a step that adds code
(sp2), the main session's stated view is that it must show a
measured gain to stay; that is not decided, since sp2 is not
approved.

## D-51 — design/011 is the flattener's restructure alone; design/012 co-designs what Spinext retains

*2026-12-17.* Josh agreed that the relaxed flattening rule, paths
retained and transformed on the GPU, the persistent key index
(D-33) and the timeline of stage outputs (OQ-32) are designed
together, since they share one question (what keeps an identity
across frames, who owns its memory, when it goes stale) and the
real benefit of Spinext is its retained intermediates. design/011
is narrowed to the restructure of `prepare` (counts in their own
pass, reused scratch), which holds under any of those choices.
design/012 is an architecture document for the rest: decisions,
options with picks and the order of building, no kernels; a build
design follows per piece. Threads for flattening are decided in
design/012, not before, because retained paths take flattening off
the per-frame path.

## D-52 — design/011 is held until design/012 is reviewed

*2026-12-17.* No renderer calls `prepare` itself (renderers take a
`PreparedFill`), so design/011's gain reaches only a caller that
keeps a `Preparer` across frames, and design/012 decides who that
is. Josh decided design/011 waits for design/012's review.

## D-53 — Josh's answers to design/012's questions (the document itself is not yet approved)

*2026-12-17.* Reviewing the draft of design/012, Josh decided:

- **Transforms** are an argument of raster generation; there is no
  transformed-path handle. The raster is the baked form of a
  flattened path under a transform.
- **The retention layer sits below Shapeland's renderer
  abstraction**, as Spinext's adapter (Q3 (a)).
- **Handles are issued by the renderer** for now (Q1 (a)).
  Flatland's ids are chosen by the client, to avoid a FIDL round
  trip; Spinext could switch to that later with Flatland's rule
  (creating an object under an existing handle is an error).
- **Memory stays in the renderer's pools**, the layer deciding
  lifetime (Q2 (a)). Lifetime classes for rasters (a raster used
  for one frame allocated differently from a long-lived one) are
  measured first: what pool management costs today.
- **No protocol hints** to the retention layer for now (Q10 (a));
  Flatland itself gives none.
- **The persistent key index is deferred behind a measurement**
  (Q9 (a)), and the measurement includes a frame with place and
  sort skipped outright, not only the per-key cost.
- **One timeline per renderer** (Q11 (a)); its interaction with
  effect stages between vector passes is noted under OQ-32.

Open: the change to the flattening rule (Q4, Q5) and fractional
translation (Q8); the remaining picks (Q6, Q7, Q12, Q13) stand
unless Josh objects.

## D-54 — design/012 proposes an exactly specified 32-bit transform, not a tolerance

*2026-12-17.* Josh asked why the flattening rule must loosen when
every implementation could share one flattener. Decided: design/012
is revised so that its proposed rule keeps byte equality from paths.
Flattening at a level is one shared CPU function; the transform of a
flattened path (2×2 part, translation with its fractional part, and
R20's rounding) is specified exactly in 32-bit floats in a stated
order of operations, run on the CPU by `cpu` and `simd` and on the
GPU by `metal`. The level becomes part of the input. The wording by
a distance bound is the fallback, taken only if a test shows the GPU
does not give the CPU's bits. Fractional translation is an argument
of raster generation (Q8 (a)). The SPEC itself is still amended only
by a later, explicit decision.

## D-55 — Conformant and fast modes are a principle of Spinext; each fast variant needs a measurement

*2026-12-17.* A renderer is created in a conformant mode, in which
every stage gives the specified bytes (what the byte-for-byte tests
and CI run), or in a fast mode, in which a stage may run a variant
built from the same source that differs within a stated bound,
checked by that bound and by a diff golden per hardware (the pattern
of OQ-28 (E), generalized). A fast variant is added only where a
measurement shows it is faster, and with its own approval. For
design/012 this means byte equality does not depend on the GPU
reproducing the CPU's 32-bit arithmetic: if it cannot, the
conformant mode runs the specified transform on the CPU and the GPU
transform is a fast variant.

## D-56 — The exact transform is in fixed-point integers; the GPU's 64-bit multiplies are measured first

*2026-12-17.* Amends D-54's "32-bit floats". design/012's second
preparation stores a flattened path's points as integers on a
per-path grid and transforms them with an integer matrix and offset
scaled per fill, every intermediate fitting 64 bits, with one stated
rounding at the end. Integer arithmetic is exact on every CPU and
GPU, so byte equality needs no compiler setting, no fused
multiply-add and no experiment on float behaviour; a backend without
64-bit integers carries each value as two 32-bit halves and gets the
same bits (OQ-38). Before the piece is designed for building, the
cost of the 64-bit multiplies on the GPU is measured against a float
version of the same kernel, at about the segment counts of the Line
scene. If they measure slow, the choice returns to Josh.

## D-57 — design/012's remaining questions take their picks; Tiger and Paris-30k are fetched as local benchmark scenes

*2026-12-17.* Josh decided the picks on design/012's remaining
questions: stored points are 32-bit integers on a per-path grid; the
integer kernel stands if it takes at most 1.5 times the float
kernel's time and at most 20 µs more at the Line scene's point
count; a fill the second preparation refuses is prepared by the
first; a level bounds the Frobenius norm of the 2×2 part;
zero-length segments are kept; the mode (D-55) is chosen when the
renderer is created; flattening on the CPU at levels with the
transform on the GPU; no flattening threads; `simd`'s own pool is
left. The document as a whole is not yet approved.

He also approved downloading two benchmark scenes, kept out of git
(their licences are unclear: the tiger is AGPL by Ghostscript's
statement, Paris-30k has none stated) under `target/bench-scenes/`:

- `tiger/Ghostscript_Tiger.svg` from
  `https://raw.githubusercontent.com/linebender/vello/237b71a3e096c648a704bae0c2608747e66e6f30/assets/Ghostscript_Tiger.svg`,
  62,946 bytes, SHA-256
  `ff81e7cb36b08a3b3103c0c268083cf816d2ff969486166337ce692025dd87ee`.
- `paris/paris-30k.svg` from
  `https://raw.githubusercontent.com/google/forma/681e8bfd348caa61aab47437e7d857764c2ce522/assets/svgs/paris-30k.svg`,
  14,005,761 bytes, SHA-256
  `26ee4c4deaab627448d453ce4dcc9bf15dc674d8330e7fc274ddb10cf8387948`.

A loader for them and the interactive demo (OQ-39) need a design
first (D-1).

## D-58 — design/012 approved: what Spinext retains

*2026-12-17.* Josh approved design/012 as it stands, with D-53 to
D-57 folded in. The approval records decisions only: the identity
and ownership model (renderer-issued handles, renderer pools,
policy in a retention layer below Shapeland's renderer
abstraction); the second preparation (flatten at a level on the
CPU, an exactly specified fixed-point integer transform) as the
proposed rule; conformant and fast modes; the experiments that come
before each piece; the build order (timeline and non-blocking
release; the intermediate interface and a raster-only retention
layer; the second preparation and its conformance checks; the
transform stage in `metal`; raster lifetime classes and the
persistent key index only if their measurements pay). It authorizes
no implementation and does not amend `SPEC.md`: each piece needs its
own approved build design (D-1, D-51), and the SPEC amendment a
separate, explicit decision.

## D-59 — design/013's questions: deep zoom by CPU clipping; the other picks stand

*2026-12-17.* On the draft of design/013 (the interactive demo,
OQ-39) Josh decided: Paris-30k gets deep zoom by clipping oversized
fills to the view on the CPU, in the demo, not a zoom clamp at
R17's limit; the demo is a subcommand of the harness's binary; pans
snap to whole pixels, with a key for fractional pans; the multi-app
scenes pan and zoom but do not rotate; strokes are outlined by
kurbo's stroker; the readout is in the window title. The document
is not yet approved.

## D-60 — design/013 approved: the interactive demo and outside scenes; sp1's amendments to design/006 and design/007

*2026-12-17.* Josh approved design/013 with the picks on its two
remaining questions: only oversized fills are clipped to the guard
rectangle (Q7), and a kept segment longer than the vertex range is
shortened (Q8). Its steps dm1 to dm3 may be built; dm4 (timing
blocks) waits while benchmarking is held. He also approved amending
the sentences of design/006 (the place items' order; what the frame
sort covers) and design/007 (the frame sort's passes) that step sp1
of design/010 makes wrong.

## D-61 — design/014 approved (the timeline): steps tl0 to tl3 now, tl4 and tl5 held; the demo's window size

*2026-12-17.* Josh approved design/014 with the picks on its six
questions: releasing a queued fill flushes it without waiting (Q1);
a compaction that is due waits for rasters whose size is not yet
read (Q2); a flush takes the first free staging set and waits for
the older when both are busy (Q3); a failed command buffer panics
where it is first seen (Q4); the value is `TimelineValue(u64)`
(Q5); the build does not wait for the experiment (Q6). Steps tl0 to
tl3 (the churn block, the model, the renderer on the timeline with
no change of behaviour, the queries) are built now; tl4 and tl5
(non-blocking release, the second staging set) are held until a
caller exists that does not wait for each frame.

The same day he asked for a bigger demo window: design/013's demo
takes `--size WxH` (fixed when the window opens, each dimension up
to 2048 physical pixels, the range its Limits table covers); the
window stays not resizable.

## D-62 — design/013: a shortened segment's error is up to 4 coverage levels

*2026-12-18.* Building the clipper showed that a kept segment
shortened to the vertex range (Q8's pick) can change the pixels it
crosses by up to 4 coverage levels of 255, not about one, and by
none when the shortened end is a lattice point. Josh accepted this
and the correction of design/013's three sentences. No Paris fill
was shortened in the builder's run from 10 times home to the clamp.

## D-63 — design/011 approved: `prepare` restructured, scratch reused; two answers on design/015

*2026-12-18.* Josh approved design/011 with the picks on its six
questions: the one-shot `prepare(fill)` stays (Q1); scratch is kept
until its owner calls `release_scratch` or drops the `Preparer`
(Q2); an output under half its reservation is shrunk (Q3); a
comparison that establishes nothing either way keeps the step if
outputs are equal and no judged row is slower (Q4); no existing
caller moves (Q5); the test oracle lives in `spinext-testkit` (Q6).
Steps rs1-h, rs1-t and rs1 go ahead. D-52's hold ends: design/012
is approved (D-58) and names the retention layer as the caller that
keeps a `Preparer` across frames. Q4 is read as covering a noisy
run: if the `prepare-reused` rows come out no faster, the result
goes back to Josh before the step is kept.

The same day, on design/015 (a draft, not approved): the layer
reaches the timeline through a sibling trait in `spinext-core`,
with the timeline value type moved there (its Q2 (a)); eviction in
that piece is "retire what the frame just built did not request"
(its Q4 (a)); and design/011 lands first, so the layer holds a
`Preparer` from its first commit (its Q7 (a)).

## D-64 — design/015 approved: the retention layer, rasters only

*2026-12-18.* Josh approved design/015 with the picks on its eight
questions: a new crate `spinext-retain` depending only on
`spinext-core` (Q1); a sibling trait `Intermediates` in
`spinext-core`, with `TimelineValue` moved there (Q2); the caller's
own key type, under the contract that equal keys give bit-identical
prepared fills (Q3); eviction is "retire what the frame just built
did not request", with no keep-for-N-frames rule and no byte budget
in this piece (Q4); retirees are tagged with the last issued frame
and released once it completes (Q5); the demo moves, and through it
the `bench` blocks (Q6); design/011 lands first (Q7, D-63); a
raster's size before read-back is an upper bound flagged as not
exact (Q8). Steps rl0 to rl4 are built now; rl5 is approved in
principle and waits for design/014's tl4. The clause excluding the
A/B "while benchmarking is held" was removed from "What approval
covers" at approval, since benchmarking is allowed again.

## D-65 — design/011: the output is shrunk at "at most half" its capacity

*2026-12-18.* design/011's step 5 and Q3 said an output is shrunk
when its length is under half its capacity, while its testing plan
requires a capacity under twice the length, which a length of
exactly half does not meet. Josh agreed to "at most half" in both
places; rs1 was built that way.

## D-66 — rs1 is kept; a "slower" verdict must repeat before it reverts a step

*2026-12-18.* rs1's comparison established every `prepare` row
faster (1.34 to 2.30 times, outputs equal) and three rows of one GPU
block slower by 2 to 4%; a second run of those blocks established
nothing and the three rows changed sign
(spinext/reports/prepare-restructure.md). Josh decided rs1 is kept,
and as a general rule: an "established slower" verdict that would
revert a step must repeat in a second run of the affected blocks
before the step is reverted. A design's "revert on any judged row
established slower" is read with this rule; both runs are reported
as they came.

## D-67 — design/015: `TimelineValue` gets a public constructor in `spinext-core`

*2026-12-18.* Moving `TimelineValue` to `spinext-core` with its
field private leaves one unit-test helper of `spinext-metal`
(`model/timeline.rs`, `mod tests`, `v`) unable to build a value by
the tuple constructor. Josh picked a public
`TimelineValue::new(u64)` in the core crate with that one helper
line edited to call it, over a public field. `ZERO`, `next` and
`get` stay public, because `metal` issues values from outside the
core crate; this closes the earlier proposal to hide them.

## D-68 — design/015: a raster's reported size is what its renderer stores

2026-12-18. rl0-t found that `metal`'s exact `bytes` exceeds the
formula on the raster value in the row term (Glyph: 192 of 291
fills, at most 4 bytes each; corpus: 1,249 of 2,331 rasters, at
most 724 bytes, 25,796 in all; never below): its pool reserves a
fill's row starts from the fill's row bound before the GPU has
rasterized it and does not shrink them. Josh agreed that each
renderer reports what it stores: the entry term is the value's on
every renderer, the row starts are the ones the renderer keeps, and
`exact` means final, not equal across renderers. design/015's text
and `RasterBytes`'s documentation say so; no renderer code changes.

## D-69 — design/015: a want is resolved by indexing the commit result

2026-12-18. The rl3 builder found that nothing public turned a
`Want` into its place in `Committed::rasters`, so a caller could
not tell which raster belongs to which request. Josh agreed to
`Index<Want> for Committed<V>` (`committed[want]` gives the raster
and the caller's value), with the want's number kept private, over
a public index on `Want`. A want of another frame is not detected.
His idea of ids set aside by the layer, so that a request returns
the renderer's handle at once, is recorded as OQ-40 and not done
now.

## D-70 — The two ignored `metal` size tests are deleted

2026-12-18. After D-68, `glyph_bytes_exact` and
`corpus_bytes_exact` in `spinext-metal/tests/gpu_intermediates.rs`
(ignored since they were written, "rl0: metal rows") assert an
equality design/015 no longer claims. Their running siblings
(`glyph_bytes_entries`, `corpus_bytes_entries`) check what holds:
never below the formula, the entry term the value's, the row starts
within the fill's row bound. Josh agreed to delete the two.

## D-71 — design/014: releasing a queued fill drops it from the queue

2026-12-18. design/014's Q1 pick (a), flushing the queue at the
release of a queued fill, contradicts its invariant 4 (a release
makes no wait), since that flush can wait for the older staging set
or a due compaction. It also set aside D-37 item 1, where Josh had
said a queued fill is released by dropping it from the queue; the
draft's reason was one existing test's expectation, and that was
not put to him as a reversal when he approved the picks (D-61).
Josh now restores D-37 item 1: the release of a queued fill drops
it from the queue, nothing is submitted for it, and invariant 4
holds without exception. He agreed that
`spinext-metal/tests/gpu_batch.rs`'s case of a release after a
frame, and the timeline model with its seeded tests, change to
match. The amendment's text is drafted for his approval with
design/014's other open amendments; tl4 and tl5 stay held until
then.

The same day he agreed to a one-line
`#[allow(clippy::missing_const_for_thread_local)]` in
`spinext-retain/tests/allocation.rs`, which the non-macOS clippy run
rejects although the initializer is already `const`.

## D-72 — design/014 amended for what its build found

2026-12-18. Josh approved design/014 as amended (commit `9361ffd`
plus two corrected sentences): a queued fill's release drops it
from the queue (Q1 (b), D-71); pending releases are settled before
a compaction is encoded, in the compacting flush's one counted
wait; `ready_at` answers with the later of the raster's writer's
value and the pool's layout value, built as a new step tl3a before
tl4, which runs the ignored case `raster_value_after_a_compaction`
with its expectation changed; the text matches what tl1 to tl3
built (lists of values, `wait_until` polling first, the panic
texts) and D-67's `TimelineValue` in `spinext-core`. The existing
expectations that change at tl4 are listed in the design by test
and line. tl3a may be built; tl4 and tl5 stay held (D-61) until
Josh lifts the hold.

## D-73 — design/014: the hold on tl4 and tl5 is lifted

2026-12-18. D-61 held tl4 (non-blocking release) and tl5 (the
second staging set) until a caller existed that does not wait for
each frame. With the retention layer built and the demo on it
(design/015, rl0 to rl3), Josh lifted the hold: tl3a, tl4 and tl5
are built, then design/015's rl5. The expected gain was put to him
as at most about the CPU's share of a back-to-back frame (9% on
Glyph, 4% on Line in the churn block), possibly more where the
caller has CPU work to overlap, not measured. It is judged by
design/014's churn A/B (tl0's commit against tl5's) and the demo's
bench blocks, under D-66. design/016 (the second preparation,
which cuts the CPU cost of zoom and rotate frames directly) is
taken up alongside: its questions with Josh while this builds.

## D-74 — design/016 approved (the second preparation)

2026-12-18. Josh approved design/016 with the draft's picks on its
seven questions: the range check is on the four corners of the
path's box under (M, t), within 2^20 − 2 subpixels (Q2), and the
shift is fixed at k = 39 as its consequence (Q1), the box check
being O(1) per placement and sufficient for every vertex, at the
cost of refusing some legal fills near the range limit under
rotation, which fall back to the first preparation; K is the f64
nearest 64/15 and 64/5, given by bits (Q3); a half-extent outside
2^−960 to 2^960 is an error (Q4); R19's evaluation is shared by
both preparations (Q5); new `Error` variants with refusals under
one case (Q6); the test agent's reference writes the fixtures (Q7).
Steps p3-t1 to p3-5 may be built. The approval does not amend
`SPEC.md`: the proposed text (R19b and the changes to R10, R21,
R36, R47 item 1, example 9.10) is adopted only by Josh's separate
decision (p3-0), taken after p3-t1's independent reference has
confirmed example 9.10. The design does not move the demo onto the
second preparation; that is a later piece.

## D-75 — rl3 is kept despite a repeated 2% CPU slowdown on one block

2026-12-18. rl4's A/B (report
[retention-layer.md](../spinext/reports/retention-layer.md)) found
the demo on the retention layer faster on zoom, rotate and fracpan
frames (`frame_wall` 0.85 to 0.98, from the reused `Preparer`) and
unchanged on moves, but about 2% slower on Paris 2048×2048
deep-zoom in `prepare_wall` (12.73 to 13.02 ms) and `frame_cpu`,
established in a second run (D-66), so design/015's criterion "no
judged row established slower" is not met for that block. The GPU
rows of the block did not move; the whole increase is in
preparation, which there is mostly the unchanged clipper. Josh
agreed to keep the migration, with the diagnosis (the clipper timed
alone in both binaries, to tell a cost in the layer's handling of
clipped fills from code placement) folded into the next timing run
on these blocks.

## D-76 — The SPEC adopts R19b (the second preparation), with nine clarifications

2026-12-18. After p3-t1's independent reference confirmed example
9.10 on every figure, Josh adopted design/016's proposed SPEC text
(R19b; the additions to R10, R21 and R36; R47 item 1 replaced;
example 9.10), step p3-0, with the main session's picks on the nine
places the test agent found silent: (1) a non-finite A_ij or C in
G5 is a refusal (matrix); (2) F1's order is path validity, then s,
then finite coordinates; (3) F2 checks every curve's r ≤ 2^20 in
path order before the path's stored segment count; (4) a curve with
r > 2^20 is the error of too many segments (R21); (5) the count
that error carries is not specified, conformance compares the kind;
(6) "each fits a signed 32-bit integer" is informative, a
consequence of F5 and F6; (7) the empty path has no box, origin, h
or e, and placing it checks G1 only and gives no segments; (8) the
prepared fill's segments are in stored order, normatively, and
conformance compares them in order; (9) G7's products are as
written (2^−50·Σ is exact). Two informative notes: G6 is implied by
G2 to G5 and stays as the overflow guarantee; a non-finite ‖M‖_F
fails G2. The text is applied to `spinext/SPEC.md`, and p3-t1's
tests are tightened for (8), before p3-1 is built.

## D-77 — The SPEC defines a refusal

2026-12-18. R19b used "refusal" without saying what it means for
the fill; R7 defines errors only. Josh agreed to one sentence where
placing is introduced: "A refusal is not an error: the fill is not
prepared by this rule, and the caller may prepare it by R19
instead." R21's "order carries no meaning" stands beside R19b's
order for conformance, reconciled inside R19b (the raster value
does not depend on the order).

## D-78 — `chunks_at` flushes explicitly

2026-12-18. The helper `chunks_at` in
`spinext-metal/tests/gpu_rasterize_all.rs` measured a fill's chunk
count by `rasterize`, `release`, then `rasterize_chunks()`, relying
on the release to flush the queued fill. With a queued fill's
release a drop (D-71), five cases using it read 0 chunks; design/014's
list of expectations changing at tl4 did not name it. Josh agreed
to one added line, `probe.flush()` between the rasterize and the
release; its call sites and assertions are unchanged.

## D-79 — R19b F6 clamps a stored point to the box

2026-12-18. p3-1's builder found R19b's informative "each q fits a
signed 32-bit integer" false: R19's weighted sums, evaluated in
f64, can land a curve point outside the box when a coordinate is
huge beside h (q about 2^43, or a non-finite point), and the
placement checks assume stored points lie in the box. Options: an
error, or a clamp. Josh: "Clamp to box is fine." F6 is to read: q_x
is rnd((P_x − o_x)·2^(−e)) clamped to the range from
rnd((x_min − o_x)·2^(−e)) to rnd((x_max − o_x)·2^(−e)), q_y
likewise; an evaluated point with a non-finite coordinate is an
error (the main session's pick within the answer: F5's error, as
p3-1 built it). Not yet applied: the SPEC sentence, the reference
and fixture cases (test agent) and `flatten`'s change (builder) go
together, before p3-2; until then `flatten` returns F5's error for
a q that does not fit an i32.

## D-80 — rl5 is built as a reorder of the release

2026-12-18. design/015's rl5 says the demo calls the layer's
`release_due` right after `render_in_place`. Two ways were put to
Josh: (A) move the existing release of `Built::stale` before the
wait, in the demo's window and in the bench blocks, touching no
test; (B) the stage leaves retirees in the layer, which tags them
(`issued`) and releases them by frame completion (`release_due`), a
new build mode through three files and two changed assertions.
Today both behave alike, since the demo waits for each frame and
every tag is complete. Josh: "A sounds reasonable." B is built when
a caller stops waiting for each frame; its benefits then are in the
PROGRESS log of this date. The ignored test
`gpu_gap2_releases_across_a_compaction`, which drives the layer and
`metal` directly, is un-ignored at rl5 either way.


## D-81 — Place timed on the demo's scenes; a release polls only when it can fold; a push

2026-12-19. After design/016's steps were done and measured
([second-preparation.md](../spinext/reports/second-preparation.md):
`place` takes 0.24 to 0.33 of `prepare`'s time; a transform-change
frame of the text scenes is 2 to 3% shorter on `simd` and up to 6%
longer on `cpu`), three things were put to Josh, who answered "Yes
to all":

1. Timing units for `flatten` and `place` against `prepare` on the
   demo's scenes (Tiger, Paris), which design/016 does not name, and
   their timing run. The result decides whether a design for the
   retention layer keeping flattened paths is drafted.
2. The fix for the cost that sank rl5's reorder
   ([retention-layer.md](../spinext/reports/retention-layer.md)):
   `release` polls the timeline on every call, about 0.55 µs a
   release while a command buffer is in flight. A release with no
   pending release and a learned raster has nothing to learn from
   the poll and skips it (design/014, "Release, fold and reuse": a
   held, learned raster folds at once). An existing test that would
   have to change for it is brought back to Josh first.
3. A push of `spinext` (done: `bdde663..938d066`).

## D-82 — The reorder stays out; the Paris zoom frame is profiled first
2026-12-19. Josh took both picks put to him after the reorder's
second trial (`spinext/reports/retention-layer.md`, "The reorder
again, after tl6").

1. The Paris zoom frame is profiled at the current build before any
   design for the retention layer keeping flattened paths is
   drafted: `prepare` is 13.3 ms of the frame's 51.6 ms build at
   1280 × 800, so about 38 ms is something else. Findings only; no
   code changes.
2. The reorder (a frame's stale rasters released before the wait
   for its render) stays out for now: nothing in the demo gains from
   it, since the demo waits for each frame, and it costs about 2% of
   CPU time on Paris 2048² deep-zoom. **It is one cherry-pick
   away** for a caller that does not wait per frame: `git
   cherry-pick c27f34a` on `spinext` (the same change as `c9f113f`;
   reverted by `d1d957f`). tl6 (`65cb67e`), which it needs to be
   cheap, stays in, as does the test
   `gpu_gap2_releases_across_a_compaction`.

## D-83 — Standing approvals for an unattended stretch
2026-12-19. Josh wants work queued to run unattended, up to 95% of
the weekly quota if useful work lasts that long, and answered "Yes
to all four" to these, each as put to him:

1. **Optimizations the profile of the Paris zoom frame points at
   that change no behaviour** (inside one function or data
   structure) are built without asking per item: each a builder
   step with its own tests, timed before and after, and reverted if
   a slowdown repeats (D-66).
2. **Two measurements**: the tile-size comparison (4, 8, 16) on the
   current build (OQ-41), and timing the Metal renderer with
   second-preparation fills, which needs new timing units.
3. **Designs that need approval** (D-1 otherwise unchanged): after
   a reviewer agent's pass, a drafted design may be built on a
   separate branch off `spinext`, never merged into `spinext` until
   Josh approves the design. Limited to designs that the profile's
   numbers directly support.
4. **`spinext` is pushed after each checked step.**

Everything else that needs Josh still does (protected files, new
downloads, corpus exceptions, the private repo, filing upstream).
The run stops when useful work runs out, not at a quota figure.

## D-84 — What a frame's dispatch count may depend on
2026-12-19. design/017 (Draft) has the CPU bound a frame's pieces
from per-path figures, since the CPU no longer walks the
transformed segments; a loose bound cuts more rasterize chains than
the exact count would. Josh: if deriving the bound on the CPU is
the best way to do it, do it; the earlier rule (D-28's bar: counts
must not scale with the number of fills, instances or keys) was
written before this work moved to the GPU and should not constrain
it. He agreed to this wording:

> Dispatches per batch are a fixed number. The number of batches is
> the frame's bound on pieces divided by the sort's capacity.
> Nothing else may make dispatch count depend on the number of
> fills, paths or segments. A loose bound is a cost to be measured
> and stated, not a violation.

("Batch" is a rasterize chain: design/007's 6 dispatches, the sort
and 14 dispatches; the sort's capacity is 2^21 keys.) The rule
describes today's renderer too, whose chains follow the exact
piece count. design/017's Q4 (which bound) stays open until step
g0 has measured the bounds and one more chain's cost.

## D-85 — design/017's eight questions answered
2026-12-20. Josh: "Go with your picks for all." Each of the
questions design/017 (Draft) puts to the owner is answered (a):

1. **Q1**: the layer places and validates a fill and hands the
   renderer a placed fill (`rasterize_placed(FlatId, &Placed)`).
2. **Q2**: a stored point takes 8 bytes.
3. **Q3**: items are expanded on the GPU.
4. **Q4**: the piece bound is the loose bound P (O(1) a fill,
   nothing at upload; one more rasterize chain on Paris, about 0.3
   ms, two at 2048 × 2048), under D-84's rule.
5. **Q5**: levels are powers of two with hysteresis, per layer.
6. **Q6**: the demo's "oversized" test uses the control box, then
   the exact box past 2^14 px.
7. **Q7**: flat fills go in chains of their own; a fill over the
   sort's capacity is rasterized on the CPU.
8. **Q8**: SPEC R47 item 10 gains "and with fills prepared by R19b
   from flattened paths kept across frames". No rule changes
   meaning; no conformance check is edited.

This answers the questions; it is not approval of design/017, which
stays Draft, built on the branch `spinext-017` and unmerged (D-83
item 3) until Josh approves it.

## D-86 — Tile size 16 stays `metal`'s default
2026-12-20. Josh: "Go with your picks for all." Measured on Tiger
and Paris at 1280 × 800 and 2048 × 2048 (whole-surface move, zoom
and deep-zoom frames; `spinext/reports/tile-sizes.md`): 16 is
fastest on 9 of 10 block kinds and at most 2.4% behind on the
tenth; 8 wins only Paris 1280 × 800 move and needs a second key
pass at 2048 × 2048; 4 is slower everywhere. Small-damage frames
are not measured. Resolves OQ-41.

## D-87 — The demo stays on the first preparation until design/017's last step
2026-12-20. Josh: "Go with your picks for all." The CPU-side second
preparation (`place` and `transform_flat`, design/016) gains 15% on
a Paris frame on `metal` and loses 5% on Tiger
(`spinext/reports/second-preparation.md`); the demo is not switched
to it meanwhile. The demo's default changes once, at design/017's
step g7, if that design is approved and its measurement supports it.

## D-88 — Outdated sentences in six approved designs replaced
2026-12-20. Josh: "Yes, approved, apply all 26". The 26 replacements
listed in `spinext/reports/design-tidyups.md` are applied to
design/007, 012, 013, 014, 015 and 016 as worded there. Each records
a decision already made or a figure already measured (D-63, D-67,
D-71 to D-73, D-80 to D-82, D-84, D-85; the 3n piece bound; Line's
0.82 MB; the poll's 0.55 µs); none changes what was approved to be
built. Two that Josh was pointed at: design/007's Goal 3 joins
D-84's list (fills, paths, segments) with the goal's own
(instances, groups, keys); design/012's "Levels" paragraph names
power-of-two levels kept down to a quarter (D-85 item 5) where it
said a factor of 4 apart.

## D-89 — design/017 approved; the side branch merged into `spinext`
2026-12-20. Josh: "Mark 017 approved." design/017 (flattened paths
kept and transformed on the GPU; design/012's piece 4) is Approved
as built on the side branch `spinext-017` (steps g0 to g7 and the
speed-ups that held when timed), which is merged into `spinext`
(D-83 item 3). Told to Josh before he approved: a Paris 1280 × 800
zoom frame takes 33.2 ms under the second preparation against
66.7 ms under the first, Tiger 1.84 against 2.69 ms, pan-only frames
unchanged; the dearer frame at a level crossing costs more than the
first preparation's zoom frame (about 85 ms on Paris, 6.0 ms on
Tiger), which a later design takes up; the demo's default becomes
the second preparation (`--preparation first` selects the first,
D-87); two GPU timings are unexplained
(`spinext/reports/second-loop-speedups.md`,
`spinext/reports/gpu-transform-g7.md`).

## D-90 — Tiger and Paris timed against the Vello renderers, in the harness
2026-12-20. Josh, asked whether to build the Tiger and Paris
comparison against `vello_cpu`, `vello_hybrid` and the compute
Vello: "Yeah!" Built as design/009's `baselines` feature of
`spinext-timing` (its goal 6 and step t7), for the bench scenes
only: back-to-back whole-frame rows per renderer on the bench's
zoom views, beside Spinext's own `bench` and `bench-second` rows in
the same run. Nothing is downloaded (the crates are in
`Cargo.lock`, D-18, D-37 item 8). The December example programs
stay and are rerun on today's build for the three small scenes.

## D-91 — design/018 approved; the side branch merged into `spinext`; threads not built for now
2026-12-21. Josh: "018 approved. Let's not build the 'demo lends at
most two extra threads' right now, leave that for after quota
reset". design/018 (the level crossing under the second
preparation) is Approved with its picks as built on the side branch
`spinext-018` (steps h0 to h2 and the report
`spinext/reports/level-crossing.md`), which is merged into `spinext`
(D-83 item 3): the layer keeps the level it left when "levels kept"
is 2 (a setting, default 1; the demo window sets 2); each path and
placement is validated once through the witness types `CheckedFlat`
and `CheckedPlaced`; the `bench-second` group has a block per
crossing kind; overlapping CPU and GPU work stays OQ-43. Its Q2 (the
demo lending at most two threads for flattening, which would amend
D-57 and design/012) is not answered: step h3 is not built and D-57
stands until Josh takes it up again. Told to Josh before he
approved: Paris 1280 × 800 returning crossings 58.2 and 84.2 ms →
26.6 and 30.6 ms; first-time crossings 59.0 and 85.1 → 54.7 and
83.2 ms; the zoom frame 33.6 → 32.7 ms; two of the design's
predictions were false (single validation's gain on the zoom frame,
0.5 ms against 1.0 to 1.8 expected; Tiger's returning crossing
inward, 3.75 ms against a 3.5 ms bound); h1's test step amended
assertions of the design's own h0 test. Josh names the GPU side's
scaling with surface size as the next work
(`spinext/reports/vello-scenes.md`: Spinext's GPU time on Paris
about doubles from 1280 × 800 to 2048 × 2048 while the compute
Vello's frame does not grow), and is curious about flattening on
the GPU.

## D-92 — The GPU scaling research is started

2026-12-21. Josh: "Start the GPU scaling research. Have subagent use
Fable if there's some hard thinking/synthesis to do, and cheaper
models to pull in and search through relevant information." Charter:
`research/spinext-gpu-scaling.md`. Gathering agents run on cheaper
models; the synthesis runs on Fable; measuring uses a probe that is
never merged; nothing is built on `spinext`; the findings feed a
design that needs approval as any other (D-1).

## D-93 — design/018's Q2 answered (a): the demo lends at most two threads for flattening

2026-12-21. Josh: "Yes to threads". design/018's Q2 option (a) is
approved: the demo, not the layer, runs a frame's flattening misses
(256 or more) on at most two scoped threads plus the render thread
(OQ-31), each at user-interactive QoS; the layer gains only
`flat_held` and the checked request; `spinext-retain` and
`spinext-core` gain no thread (D-40); the per-frame deadline of D-40
is deferred until a frame passes one through. This amends D-57 ("no
flattening threads") and design/012's "Threads for flattening" as
design/018 section 2 (b) states. Step h3 is built on a branch off
`spinext` and merged when checked and timed (D-66).

## D-94 — Three application studies are started
2026-12-21. Josh proposed three further research streams: the damage
swapchain read again in the light of Spinext; whether a Rust UI
framework that draws with Vello (Xilem, Masonry) could be sped up by
retained rasters, how scrolling and text should be done, and what the
harness's Glyph, Line and Paragraph cases mean for production UI; and
whether Spinext could drive a cartoon side scroller with parallax.
Charter: `research/spinext-applications.md`. They read and reason
only: no code, no measurement, no download.

## D-95 — design/019 approved: a frame's rasterize chains are committed early
2026-12-21. Josh approved [design/019](../design/019-spinext-flush-overlap.md)
with its five picks: early flushes at each chain's close and at the end
of a batch call over a floor (Q1 (a)); four early staging sets, the k-th
flush of a group writes set k, so a waiting caller's logs are fixed by
its calls (Q2 (a)); only a group's first flush may start a compaction,
amending design/014 Q2 (a) (Q3 (a)); overlap with preparation and a
keep-alive load are not built here (Q4, Q5: OQ-44, OQ-45). Josh's
proposal of a cap on flushes in flight is recorded there as the rule
OQ-44 needs. Steps f0 to f4 are built on the branch `spinext-019`; each
is merged when checked and timed (D-66). Resolves OQ-43.

## D-96 — design/018 section 2 (b) amended: lent threads only where much is to be flattened
2026-12-21. The h3 judged run (`h3-bench`) found the crossings faster
(Paris `crossing-out` 0.94, `crossing-in` 0.96 to 0.97 of `frame_wall`)
but every steady full pass on Paris 3.3 ms slower (zoom 1.10 and 1.07),
against the design's "steady blocks unchanged": the two loops and a
`flat_held` lookup per unclipped instance ran in every full pass. Josh
agreed to amend, with the criterion being the amount of flattening a
frame needs, not the level as such: **the embedder takes the two-loop,
threaded path only in a frame where it expects at least 256 paths to
be flattened, by an estimate that costs nothing per instance; every
other frame runs the single loop as before h3.** The demo's estimate:
the frame's level is fresh (neither the layer's current nor its kept
level, so every requested path misses), or the previous frame itself
flattened 256 paths or more. The 256 threshold on the collected count
stays inside the threaded path. Built as step h3b on `spinext-h3`,
tests first (D-19); merged when the steady blocks show no slower
verdict and the crossings keep theirs.

## D-97 — Four test-cycle changes approved
2026-12-21. From `spinext/reports/test-cycle.md`, Josh approved: (1)
the GPU test harness of `spinext-metal` runs up to four child cases at
once inside one test run (still one test run at a time under the GPU
lock; the watchdog stays per child), loosening D-21 to that extent;
(2) a `--pause-s` option for `spinext-timing compare`, passed as 0 by
`gpu_compare.rs`; (3a) `repeat/two_hundred` in `gpu_render.rs` drops
its second run of the once and twenty cases; (4) the long loops of
`model_items` (long segments) and `counters_clips_brute` run their same
cases on several threads. No assertion changes. The main session also
changes `check.sh` (the 200 repeats in the full tier only; GPU crates'
CPU-only test files outside the lock) on its own authority.

## D-98 — design/020 approved: application-shaped measurements
2026-12-21. Josh approved
[design/020](../design/020-spinext-application-blocks.md) with its nine
picks: Vello's atlas rows through the `text` feature of the optional
`vello_cpu` dependency, checked offline first (Q1 (a)); the phases a
glyph pool keeps are judged relative to glyph size, 2 phases for 28 to
55 px text and 1 from 56 px expected, both criteria reported (Q2 (a));
the `warm` and `spin` rows of `first-heavy` (Q3 (a)); the
code-generated hills scene beside Tiger's in `game` (Q4 (c));
`scroll-blit`, its verdict read on `simd` (Q5 (a)); 8 runs a side
(Q6 (a)); the four thresholds as stated: 45 µs a step for a tile copy,
1.25 for a bitmap glyph cache, 0.75 for a renderer-side pixel cache,
0.8 for a keep-alive load (Q7 (a)); all steps approved, a0 to a10
(Q8 (a)); the new code behind the cargo feature `app-blocks`, about 2 s
on the default check (Q9 (c)). The main session's full tier before a
merge sets `FEATURES=baselines,app-blocks` once the feature exists, so
a break in the gated code is seen there. **The committed timing runs
(about 3 hours alone on the GPU) are made overnight or when no agent is
active**, group by group; they do not hold up other work. Follows D-94.
Adds OQ-46 and OQ-47.

## D-99 — Design/019's first-step row tests may follow the later steps (2026-12-21)

Josh approved having a test agent update the first-step assertions in
`spinext-timing/tests/gpu_flush_overlap_rows.rs` on the design/019
branch: `gpu_bench_paced_rows` (its Paris paced blocks pinned f0's
zeros, which f2's early flushes end) and `gpu_flush_apart_rows` when
f3's end-of-batch trigger changes its `joined` block's values. The new
assertions: the blocks, the pacing item, `frame_wall` and the six rows
present as before; early-flush CPU time, early-flush GPU time and the
overlap window above 0 on every sample; total GPU time equal to the
frame's own plus the early flushes'; at least one early flush and none
deferred; no value pinned for the time before the first early flush
and the idle gap. The approval covers that file's f0-value assertions
and nothing else (D-16). Follows D-95.

## D-100 — The per-tile path is judged against an improved present pipeline (2026-12-21)

On the probe's fourth round (`research/spinext-gpu-scaling-followup.md`
section 7) Josh's direction: a per-tile path under today's coverage
rule, with pixels unchanged, is a good intermediate step, ahead of any
change to the rule; and before a per-tile redesign is decided, today's
kernels get the improvement the probe found needs no spec change (the
64-bit paths moved out of their hot loops), and every per-tile figure
is compared with that improved pipeline, not with today's. No design
is approved by this; the kernel change falls under D-83 item 1.
Follows D-92.

## D-101 — D-99 extends to `gpu_bench_second_rows` (2026-12-21)

Step f3's end-of-batch trigger also fires on Tiger 1280 × 800's
level-crossing blocks of `bench-second` (timed at 4 times the home
view), which `gpu_bench_second_rows` in
`spinext-timing/tests/gpu_flush_overlap_rows.rs` pinned at f0's
zeros. Josh approved updating that test the same way as D-99's two.
Blocks where no early flush happens keep their f0 assertions. Follows
D-99.

## D-102 — The effects taxonomy research is started (2026-12-22)

Josh asked for research into how to match Skia's effects, and worked
the prompt out in chat: framed around the effects, with Skia and
Impeller as exemplars on equal footing and Vello as a third; consumers
(Flutter's framework, Android, Chrome, Fuchsia, Core Animation, CSS);
a standing question on what is retained from frame to frame; the
2.5D lighting and shadows met in the synthesis only; options with
evidence, a recommendation only where the evidence is strong. Charter:
`research/effects-taxonomy.md`. Opus gatherers, a Fable gap pass and
synthesis. For this research agents may read the Fuchsia checkout
(not Spinel or its sort library), and Josh allowed a Skia checkout at
`~/hacking/skia` and a fresh Flutter one beside his old
`~/hacking/flutter` (left untouched: it holds uncommitted changes).

## D-103 — Android on Vulkan will be an important target (2026-12-22)

Josh (2026-12-22): "while we're doing our work on MacOS/Metal
currently, Android/Vulkan will be an important target." Recorded as
direction, not as a design: the port itself stays OQ-38's question.
What it asks of work done meanwhile (my reading, to be corrected by
Josh where wrong):

- A design that changes the renderer's structure (the per-tile
  direction, GPU flattening, a coverage-rule change, effects) states
  which of its assumptions are Metal's or Apple GPUs' and what each
  would cost on Vulkan and on a mobile tile-based GPU; a result
  measured on one Apple GPU is said to be that.
- Research separates desktop from mobile evidence and Metal from
  Vulkan from GLES, and does not average across them
  (`research/effects-taxonomy.md`, "Target platforms").
- Portable crates stay free of Apple-only dependencies; the check
  script's Android clippy stage already holds the Spinext crates to
  building for `aarch64-linux-android`.

## D-104 — design/021 approved: nested-slice tracing of the Spinext frame loop (2026-12-22)

Josh approved design/021 with its picks (2026-12-22: "Approve
design/021 with your picks"):

1. The recorder is our own crate, `spinext-trace`, with no dependency
   (not the `tracing` crate).
2. The file is Chrome JSON written by hand; a Perfetto protobuf writer
   may follow behind the same recorder.
3. Stage and batch sites are always compiled, in `spinext-timing`,
   `spinext-metal` and `spinext-simd`, so the binary a comparison
   judged is the binary that is traced.
4. Slices stop at the per-instance loop; the function inside it is
   named by a sampling profile of the two judged binaries and by
   `symbol-diff`. The item level (t4) is designed but not approved.
5. Steps may run the Perfetto query tool already on this machine,
   offline, on trace files they wrote. Nothing is fetched.
6. The budgets as the design states them.
7. All of t1a, t1b, t2, t3, t5 and t6 are approved, run in order; any
   stop comes to Josh.
8. `spinext/TRACE.md` is not a protected file.
9. The macros are `scope!` and `span!`.

Ruled by the main session and stated in the design: a traced side in
`compare` gets the verdict `traced`; the check script's Android list
gains the crate; `symbol-diff` is part of t1a; the first unit is t1a +
t1b + t2 with the replay of the inlining case as its acceptance.
Approval covers the amendment of design/009 that the design lists
(the `traced` flag and verdict, the counts line, the new options and
subcommands), `serde_json` as a direct dependency of `spinext-timing`,
OQ-48 and OQ-49, and about five hours of quiet machine time, to be
scheduled overnight (D-98). Bases: t1a and t1b on `spinext` after the
inlining fix `ab24a2c`; t2 and t3 after design/019's steps.

## D-105 — design/019 is merged with its small CPU cost (2026-12-22)

Josh approved merging design/019 (early flushes, steps f0 to f3) into
`spinext`. Over the whole design (`spinext/reports/data/019-bench/`),
Paris zoom frames are 10 to 16% faster in `frame_wall` and no
`frame_wall` row is established slower. `frame_cpu` rises by 0.6 to
1.3 ms (3 to 6%) on Paris zooms of `bench-second`, about 0.2 ms on
Paris deep zooms and up to 10 µs on Tiger; the last two repeat step
f3's own table, so D-66 would have allowed a revert. The cost is
accepted for the frame time. The merge waits for the full check on the
merged tree.

*Correction, 2026-12-22, after the merge.* What Josh was told left out:
on `bench` at 2048 × 2048 the zoom's `frame_cpu` also rises, by 1.7 ms
(1.033, `drift`); the Paris level-crossing return frames rise by 0.5 to
1.0 ms (4 to 6%); and the design's prediction of at most 1.03 for
`frame_cpu` failed on `bench-second` at 2048 × 2048 (1.060). The full
list is in `spinext/reports/flush-overlap.md`.

## D-106 — Timing binaries are built as one codegen unit a crate; the tracer's default buffer is 2^16 events (2026-12-22)

Josh approved both, on two findings of design/021's step t1a.

- **One codegen unit.** With cargo's default, code added anywhere in a
  crate can change how the compiler splits it and so what is inlined
  elsewhere: that is what made design/019's first step look slower than
  it was. Built as one unit, the binary that misled then has the cache
  key's hash inlined, and the tracer's unexplained symbol differences
  fall from 80 to 11. `spinext/scripts/build-rev.sh` builds this way
  into `target/timing-bin/REV-c1`, from the gate of 2026-12-22 on.
  Figures of the two kinds of binary are not compared with each other.
- **This amends design/021's symbol check** (its Predictions and Steps
  ask for an empty `symbol-diff`): both binaries are built as one unit,
  every line outside the tracer's own code is explained in the step's
  report, and the judged comparison decides.
- **`--trace-events` defaults to 2^16 a thread**, in place of the
  design's 2^18: an event is 248 bytes, not 64, so this keeps the
  design's 16 MB. The design expects at most 300 slices a frame over 31
  frames, about 9,300.

## D-107 — A design for effects on nodes is drafted from the study's five picks (2026-12-22)

Josh approved drafting an effects design on the picks of
`research/effects-taxonomy-findings.md` section 1.3: closed kinds, one
a node, nested to a depth; groups with opacity and clip only across the
renderer boundary; shape-based shadows first; backdrop blur specified
early, gated and built late; an effect's input and output retained
separately and never stale. Nothing is built before the design itself
is approved (D-1).

His correction on shadows: those of the 2.5D plan are sharp-edged
"unless we have a smart idea how to do better", and are cast across an
arbitrary distance that depends on height, possibly entirely apart from
the caster on screen. The design treats the projected shadow and the
soft drop shadow as two mechanisms.

## D-108 — design/020: two rules are read without page-building; three a4 tests gain an arm (2026-12-22)

Josh approved both.

- **Two decision rules of design/020** ("What the results decide":
  joining glyph rasters into lines, and the bitmap glyph cache) are
  read on `frame_wall` less `build_wall`, a sample at a time, in place
  of `frame_wall`. The report gives the total beside it. Reason: at
  32,000 glyphs about 1.0 of 1.8 ms of a frame's CPU time (smoke
  figures) is the harness assembling its page. Most of it is
  `SceneDesc::to_frame`, which a real client has a cheaper form of, so
  neither figure alone is a client's. No row and no timed span changes.
- **Three tests of step a4** in `spinext-timing`'s
  `workloads/app_text.rs` (`counts_as_the_table`, `rows_of`,
  `rows_of_every_kind`) each gain one unreachable arm for the scrolling
  kinds of step a5, and their module gains the line `mod scroll;`. No
  assertion changes.

## D-109 — A per-tile design is drafted on the integer rule; n4's kernels may run again to find a hang (2026-12-22)

Josh approved both.

- **The per-tile design.** After steps n1 and n2 the per-tile path
  under today's coverage rule no longer leads the present pipeline
  (`research/spinext-gpu-scaling-followup.md` section 9), so D-100's
  intermediate step has lost its case on speed. A design is drafted on
  the integer rule (rule I of section 7 there): one rule for every
  backend, results equal byte for byte. It covers what is kept between
  frames and whether the sort-based path stays. This approves a draft:
  neither the rule's change in `SPEC.md` nor any build is approved.
- **The hang of step n4.** The kernels that failed twice on 2026-12-22
  (`spinext/reports/n4-hang/` on `spinext-n4`) may run again in the
  night of 2026-12-22, after the timing gate, in the runs needed to
  isolate the cause.

## D-110 — design/021 amended: the renderer's trace markers (2026-12-22)

Josh approved three changes for step t2 of design/021:

- **The renderer's CPU leaf `commit` is named `submit`**, under `flush`
  and under `render_call`, since a name may not repeat along a path and
  the harness's `commit` stands above it. The flow from a commit to its
  GPU slice starts at `submit`.
- **Three tests of step t1 look at the harness's own slices only**
  (category `timing`), as strictly as before, and let the renderer's
  be: `a_traced_block_of_zooms` and `a_traced_block_of_moves` in
  `spinext-timing`'s `workloads/trace_glyph.rs`, and
  `a_traced_runs_files` in its `tests/gpu_trace.rs`.
- **Markers are added for parts of the renderer the design does not
  name** and that take time on a Paris zoom: settling before a
  compaction, clearing the queues after a flush, placing items from
  bounds, and validating the frame. `write_tables` also covers the flat
  fills' tables.

## D-111 — design/022 (effects on scene nodes) approved (2026-12-22)

Josh approved the design with its eight picks. On Q1, how an effect's
output enters the z-order, he took the narrow image item (whole-pixel
offset, enlarged by a power of two), **with the possibility of growing
into the wide one** (any position, scale and rotation) later: the
separate design for the image item (step e3) keeps that way open.

What it covers is the design's section "What approval covers": the
design as the contract, probes e1 and e2, and the writing of e3's
design. No change to `SPEC.md`, a renderer or the `Renderer` traits.
OQ-11 is answered; OQ-8 and OQ-50 in part; OQ-51 to OQ-54 are added.

## D-112 — design/023: the per-tile probe and CPU study approved (2026-12-22)

Josh approved the design's six picks as the basis of a probe, and
steps pt0a to pt2 on branches that are never merged, with about 80
minutes of GPU time at timing gates. Not approved: any change to
`SPEC.md`, `COUNTERS.md`, a golden, a fixture, a protected test or a
kernel on `spinext`. The design's stop figures hold: the work ends by
itself only if Paris's pan is no faster at both sizes in two
comparisons; every other bad figure stops for him. OQ-55 and OQ-56 are
added.

## D-113 — One line of an a6 test counts text pairs only (2026-12-22)

Josh approved it on the `spinext-020` branch:
`app_text_baselines::tests::app_counts_ratios_takes_the_pairs` counts
the pairs of `ratio_pairs()` whose numerator starts with `text/`,
since later groups of design/020 add their own pairs to that list. No
other assertion changes.

## D-114 — design/022 amended after probes e1 and e2 (2026-12-22)

Josh approved the change **and asked to go over it with him later**.
The probes (branch `spinext-e1`) found the design's scale rule over
its own bound of 4/255 near sigma 8, 16, 32 and 64.

- m = max(0, ⌊log2(sigma / 2.5)⌋) in place of sigma / 2, so a sigma is
  at least 2.5 texels: at most 2.76/255 for a closed form and 3.72 for
  a path caster over sigma 1 to 80.
- The variance taken from sigma_t² is 1/6 + 1/(12·4^m) texel² for a
  closed form and 1/12 more for a path caster, in place of 1/4.
- A path caster at sigma under 2.5 px is rendered in half-pixel texels.
- Scratch between passes holds 16-bit floats, at twice the bytes.

Following from it: where m drops, an image has four times the texels
(a 400 × 300 caster at sigma 8: at most 39,375 bytes, not 9,944), and
prediction P3 is restated so. Q7 is answered by the design's own rule:
**(A), full size then halved**, since (B), rasterized small, fails the
bound (up to 21/255 where strokes cross, 71 at abutting tiles).

## D-115 — Step t2's five compiled differences accepted (2026-12-22)

Josh accepted the five lines of `symbol-diff` between `34cb92d` and
`a488645`, **and asked to go over them with him later**: four are a
renumbered closure in `trace::diff::run`; one is
`RawVec<FillRule>::grow_one`, from the dependency line of `df7ceea`.
None comes from a marker. Step t3 may start; the merge still needs the
judged comparison.

## D-116 — design/024 (the image item) approved (2026-12-22)

Josh approved the design with its ten picks, **and asked to go over it
with him later**. It covers what its section "What approval covers"
says: Appendix A as the amendment to `SPEC.md`, the one sentence of
`COUNTERS.md`, the protected files of Appendix C and no other, probe i0
and steps i1 to i7 each on its must-pass, about 30 minutes of GPU time
at gates, and the writing of design/025. OQ-51 is answered; OQ-25 and
OQ-53 in part; OQ-57 and OQ-58 are added.

## D-117 — Helpers of the side scroller's tests edited (2026-12-22)

Josh approved it on the `spinext-020` branch, **and asked to go over it
with him later**: in `game/tests.rs`, `GameBlock { policy }` gains
`pace: GamePace::B2b`, and four matches gain an arm for the policies
that step a9 adds, unreachable in step a8's tests. No assertion
changes.

## D-118 — One assertion of a tracer test looks at the measuring thread only (2026-12-22)

Josh approved it on the `spinext-trace` branch: `frames` in
`spinext-timing`'s `tests/gpu_trace_renderer.rs` asserts that the first
track is the measuring thread's, in place of asserting that it is the
only one, since step t3 of design/021 adds GPU tracks. Every other check
stays.

## D-119 — Small exceptions may be made without asking, and are gone over later (2026-12-22)

Josh, after approving D-118: "Please make any other such exceptions to
keep yourself unblocked, and walk me through them with everything else".
Read narrowly, as exceptions of D-118's kind:

- **Covered:** on a side branch, the smallest edit of an existing,
  unprotected test that an approved step makes necessary, with no check
  loosened beyond what the step changes; and a ruling where an approved
  design contradicts itself or leaves a small detail open.
- **Not covered, still asked:** protected files beyond what a design
  names, goldens, fixtures, corpus exceptions, the meaning of a rule in
  `SPEC.md` or `COUNTERS.md`, approval of a design, merging work whose
  design he has not approved, downloads, installs.
- Each one is entered in `plan/walkthrough.md` when it is made.

## D-120 — Per-tile: the cause of its slow crossings is measured before anything is rebuilt (2026-12-23)

Josh: "Yes, do the per-tile measurement". Covered: experiments 1 and 2
of `research/spinext-per-tile-slots.md` section 6, on the per-tile side
branch only: the records stage's by-slot and by-segment dispatches timed
apart, and empty and solid slots counted; one short GPU run; no kernel
changes; nothing merged. If the by-slot part is under 80% of the stage on
Paris 2048 x 2048 `crossing-back-in`, the rebuild (form F1) is dropped
and per-tile stays an option for pans and shapes drawn once. If not, the
rebuild comes back to him as a question of its own.

## D-121 — design/027 is timed as built; its automatic form is what may be merged (2026-12-23)

design/027 shares straight-edged paths across detail levels. As built, the
caller sorts the paths: it finds the curve-free ones at load and asks for
them through a second call. Josh asked for the sorting to happen by
itself, at a path's first flattening. "Yes, time it as built, then draft
the automatic version and make sure that's no slower than as built before
accepting it."

- The judged run of design/027's step s3 goes ahead, unchanged. If it
  misses its targets, the design ends and its code is not merged.
- If it meets them, an amendment is drafted: flattening marks a path
  without curves, such a path is valid at every level, and the layer
  chooses the map, so the caller keeps its one call. It goes to Josh
  before it is built.
- **The automatic form is accepted only if it is no slower than the form
  as built**, by a judged comparison of the two on the same blocks
  (`shared-levels` and `bench-second`), any slower verdict repeated
  (D-66).
- design/027 is not approved for merging as written; the form in which
  the caller sorts does not enter `spinext`.

## D-122 — design/025, one slot a frame, is approved with its seven picks (2026-12-23)

"For now, approved with 7 picks, building only CPU model first."

- Built now: f1, the CPU model, which already stands on a side branch;
  it is merged when the full check passes.
- f2 to f4, the renderer's part, wait until a trace or `Blur` shows the
  wait (design/025, Q7), **and Josh is asked again before f2**.
- The alternatives carry fuller reasons for and against, as he asked,
  with a note on which parts callers will come to lean on.
- He wants to understand this one better some day: it is a design that
  could be accepted, never looked at again, and still shape later ones.
  It is therefore gone over with him before f2, and before a Vulkan port
  (design/026) or an effects API builds on `begin_frame` or on the rule
  that fills come first.

## D-123 — The full check runs the renderer's GPU tests with debug checks on (2026-12-23)

When `spinext-metal` differs from what is pushed on `spinext`, the full
tier of `spinext/scripts/check.sh` runs that crate's tests a second time:
optimized, with debug assertions and overflow checks on. Reason: the check
that would have named the compaction fault of 12-18 was there, but only in
debug builds, and the full tier runs release builds. The checks of rules
I2 and I3 are now on in every build; this run covers the others.

## D-124 — The two compiler faults are reported to Apple, by Josh (2026-12-23)

The report's text and the example programs are prepared
(`spinext/reports/pt0k2/standalone/REPORT.md`); Josh reviews and submits
them under his own account. Nothing in them names this project. The
examples are run again after each macOS update, since Apple may not say
when it is fixed.

## D-125 — Flattening on extra CPU threads is dropped (2026-12-23)

"Yes, drop the multithreaded flattening." design/018's step h3 and its
amendment (D-96) are not merged: Paris's crossings to a new level come
out about 10% shorter, but steady zooming on Paris 3 to 5% slower, twice
(`h3c-bench`), against D-96's condition. The branch `spinext-h3` stays
until the timing of design/027 is in.

`plan/branches.md` lists every unmerged branch with its status, as he
asked in the same message; it is kept current with each branch made,
merged, parked or dropped.

## D-126 — Three sentences on images in SPEC.md, and design/022's P6, say what they mean (2026-12-23)

No pixel changes. Josh approved the changes and asked that the first not
lean on words a reader has to look up ("kind", "marking").

- **R46**: two paints draw alike when their images have equal texels, are
  both colour or both coverage, and, if colour, are both marked opaque or
  neither. The old text was false for the other cases.
- **R49**: an opaque mark on a coverage image has no effect. That is what
  every renderer does; one new test pins it.
- **R37**: the cut to the footprint is said of an instance painted with
  an image, so that it will not cut a gradient, which has no footprint.
- **design/022, P6**: both sides are averaged over the pixel's area; at a
  single point the 32 × 32 reference is itself off by about 4/255.

design/024's Appendix A keeps the first wording; SPEC.md is what holds.

## D-127 — Per-tile: boxes trimmed to the guard are tried; the rebuild is dropped (2026-12-23)

pt0m's repeat on mains power puts 76.8% of the worst frame's records
stage on slots, under the 80% agreed in D-120: form F1 (about 480 lines)
is not built. "Approve trying that trimming experiment on the per-tile
side branch, with nothing merged": form (d) of the study, step pt0t. If
the crossing is still not level with the present renderer, per-tile stays
an option for pans and shapes drawn once.

## D-128 — design/026, a Vulkan backend: only m1 starts now (2026-12-23)

"design/026 with only the side-by-side experiment on Metal started now
and everything else waiting for the per-tile decision." m1 asks whether
independent dispatches run side by side beat a barrier after each, on
Metal; it needs no download and changes nothing in `spinext-metal`, and
its answer serves today's renderer too. v0 and v1 wait for the per-tile
decision. The SDK (393 MB, its licence for Josh to accept) and v2 to v5
are asked for again. The other picks (Q2 to Q7) stand as written.

## D-129 — Tracer and blur choices gone over; GPU stages placed by a paired clock reading (2026-12-23)

Kept as they are: the cut GPU stage, the arrow's start, the blur's scale
rule (D-114). Josh asked for the lasting fix of the first: a `testing`
hook reads the CPU's and the GPU's clocks together
(`MTLDevice sampleTimestamps:gpuTimestamp:`, OQ-48), and the trace places
stages by it instead of counting back from the command buffer's end. The
cut stays for what the reading's own error leaves. If the call does not
return a usable pair, the present placing stays and he is told. All of
the blur's design is looked at again before a product (OQ-67).

## D-130 — "Opaque" is said at each use of an image, not at its creation (2026-12-23)

Josh, on OQ-65 (1): Flatland1 set the blend mode on the image and it was
a mistake; today it is set, and stays set, on the layer, while the image
attached to the layer can change every frame. "For us, moving to 'draw
this image' command seems right."

- `opaque` moves from `ImageDesc` to `Paint`, in the spec (R46, R49, R50
  and the reasons that name the mark), design/024, all renderers and the
  tests that set it. Expected: every golden image stays as it is; if one
  changes, the step stops. Done after the GPU image merge and before
  images are exposed outside Spinext (step i6).
- **What the word means here, and does not.** It is not a blend mode. A
  blend mode says how a pixel is combined with what is below; REPLACE
  writes even translucent pixels as they are. Opaque is a statement about
  the texels. Spinext does not trust it: it *reads* alpha as 255 (R50),
  so a wrong statement gives a defined picture on every renderer, and
  coverage and opacity still blend. A REPLACE mode does not exist in
  Spinext and is not added by this; OQ-68.

## D-131 — The image design's choices 3 to 5 stand; HDR to be thought about (2026-12-23)

Going through D-116 with Josh. Kept: images live in a plain buffer (3),
with a second form of the drawing kernel that reads textures to be added
later for images from outside (OQ-65); an image Spinext draws is ready by
queue order (4); a texel whose colour exceeds its alpha is clamped after
filtering, and opaque reads alpha as 255 (5, as changed by D-130). Josh on
5: HDR should be thought about at some point; OQ-70.

## D-132 — A script that measures how full the GPU is (2026-12-23)

Josh approved a script built on Apple's `xctrace` that records a short run
and prints how full the GPU was. It is built after the per-tile timing
run. The counter as a track in our own traces is not part of this
approval; it is raised again once the script has been used.

## D-133 — The damage idea is parked; the image design's choices 6 and 8 stand (2026-12-23)

OQ-69 waits until something downstream can redraw part of the screen; a
visible region given by a compositor is noted with it. Of D-116's last
choices Josh kept 6 (limits) and 8 (the text now in `SPEC.md`); 7, 9 and
10 are being explained.

## D-134 — The image design's last choices stand (2026-12-23)

7: a frame's image draws are a list of their own on `Frame`; a field on
every shape is ruled out because plain text would pay for it. It can be
revisited, and a public API may present it differently. 9: enlargement by
powers of two only, for now. 10: a frame with images uses the larger form
of the drawing kernel throughout, and its tiles are split if measurement
shows that costs more than 5% of the drawing step. All ten choices of
D-116 have now been gone over with Josh.

## D-135 — Vulkan 1.3 is the floor of a future port (2026-12-23)

Josh agreed, on condition that the case is not overstated. Of recent
Android report entries, 59.5% are Vulkan 1.3 or later and 10.1% are 1.4 or
later. 64-bit integers in shaders are in 79.16% and 98.16% of those. So
devices with both are about 47% and 10% of entries: 4.8 times as many, not
6, while the coverage rule needs 64-bit integers; 6 times if per-tile with
the new integer rule, which needs none, is what is ported. These count
submitted reports, not devices in use. No port is started by this (D-128).

## D-136 — The side scroller of Tigers is timed once more, then retired (2026-12-23)

Both side scrollers get one judged timing. After it only the drawn one
(`meadow`) is part of regular timing runs. The old units and their code
stay, to be run by hand for questions about how scrolling is done, which
the new scene does not ask (it scrolls by whole pixels only).

## D-137 — Decisions that keep the work going are made without asking, and gone over later (2026-12-23)

Josh: "same policy as before: make decisions to keep yourself unblocked,
and we'll go through everything later." D-119 again, with its limits: the
picks and rulings inside steps already approved are made and entered in
`plan/walkthrough.md`. Still asked: approval of a design, merging work
whose design he has not approved, the per-tile and coverage-rule decision,
protected files beyond what a design names, goldens and fixtures, the
meaning of a rule in `SPEC.md` or `COUNTERS.md`, downloads, installs, and
anything sent outside this repository.

## D-138 — design/032 is built on its side branch; D-137 goes on (2026-12-23)

Josh approved building design/032 (paths without curves are found by the
flattener and shared by all detail levels, with nothing asked of the
caller), with its picks, on `spinext-sl`. As the question put to him said,
it is merged only if both timings hold: the repeat of design/027's rows,
and the automatic form judged no slower than the form as built (D-121).
He is told both results before the merge.

He also confirmed the way of working of D-119 and D-137: picks that keep
the work moving are made without asking, inside the same limits, and every
one is entered in `plan/walkthrough.md` and gone over with him.

## D-139 — Per-tile: the coverage rule is judged by GPU work at an equal clock (2026-12-24)

One test (Paris, 50,620 shapes, 2048 x 2048, a zoom) ran 3.8% slower with
the new coverage rule than per-tile with the old one, over the 2% agreed
beforehand as the end of the new rule. Josh was told that this moves a line
after it was crossed, that a slower GPU clock is the likely but unproven
cause, and that the figure at an equal clock (0.79) is rough. He chose to
compare the GPU's work at an equal clock rather than keep the line or time
again with the GPU kept busy. The new rule stays a candidate; whether
per-tile replaces the present path is still open, with the points on memory
and on the slow frame in pans
(`research/spinext-per-tile-open-points.md`, sections 2 and 3).

## D-140 — Per-tile: full buffers grow by a quarter (2026-12-24)

Josh chose to let per-tile's two pool buffers grow by a quarter instead of
doubling, knowing that by calculation Paris at 1280 x 800 falls to 1.02 of
the present pool's memory and Tiger crossing a detail level at 2048 x 2048
to 1.71, over the 1.25 agreed, as an exception, and that the first frames
copy up to three times as much, which is not timed. Before the exception is
final, the bound on a shape's tiles is counted against what is used.

Tightening that bound as well (about ten lines, 1.31 at best on that row) is
kept as a later option (OQ-83). Whether coverage can be stored in fewer
bytes, and how other renderers' memory compares, is studied without hurry
(`research/spinext-coverage-storage.md`).

## D-141 — Paints placed anywhere: images, linear and radial now, sweep later (2026-12-24)

design/029, question 1, option (a): six integers a paint say where in an
image each pixel reads; linear and radial gradients are built on that,
sweep gradients later. Josh knows that stops closer than a pixel can be
visibly off on one or two pixels, and that a probe comes first and returns
to him if a gradient pixel costs over 1.5 flat ones. The design's other
questions are open, so the design as a whole is not approved yet.

## D-142 — Per-tile: large shapes as a grid of pieces, counted first (2026-12-24)

Josh proposed that a large shape is not cut to the guard rectangle but
divided into coarse squares whose coverage is made when a frame first needs
it. It is counted before anything is built (`spinext/steps/pt0q.md`);
cutting only shapes larger than the rectangle
(`research/spinext-per-tile-open-points.md`, section 3, a) stays as the
fallback.

## D-143 — Paints: smaller copies of an image come from above; no dither yet (2026-12-24)

design/029, questions 2 and 3, the picks. An image drawn much smaller than
it is needs a copy within a factor of two of its drawn size, supplied by the
layer above the renderer. Josh's reason: the higher level is where the
flexibility belongs (a caller may do something simple, or keep a chain of
smaller copies made when needed); it may move into the renderer some day.

No dither against bands in long soft gradients now. Before dither is added,
the state of the art in dither and noise is studied, blue noise and the
rendering talk on the game "Inside" as starting points; what is found may
serve the effects as well (OQ-85, `research/spinext-dither.md`).

## D-144 — Paints: the renderer knows screen positions only (2026-12-24)

design/029, questions 4 and 5, option (a) and its point of process. A paint
is given in screen coordinates; the layer above ties it to a shape by giving
its place anew each frame, so that moving with the shape and staying with
the screen both work, under rotation and scale too. The new text of the
pixel rules is written in step p1, checked by the prototype, and shown to
Josh before anything merges. With D-141 and D-143 every question of
design/029 is answered; approval of the design as a whole is asked for
separately.

## D-145 — Images from outside: both forms designed, the bookkeeping built now (2026-12-24)

design/028, question 4, option (a): images another renderer draws are
designed in both forms, copied into our image memory and read in place, and
only the bookkeeping (fences, who uses which image) is built now, with no
GPU code. Josh added that copying is not feasible for pictures used once,
such as video: those are read in place, whatever the copy's measured time,
so a video producer is by itself a reason to build that form. A higher-level
API may decide by an image's lifetime which form it gets.

The exception to the constant number of GPU steps (one step for every eight
changed images copied) is asked for again when copying is to be built. The
design's other questions are open.

## D-146 — design/029 (paints) is approved (2026-12-24)

Josh approved building design/029, gradients and images at any scale and
rotation, with the picks of D-141, D-143 and D-144, and the changes to the
protected files its section "What approval covers" names and no others
(shown to Josh as a table before the answer). The speed probe comes first
and returns to Josh if a gradient pixel costs over 1.5 flat ones; the new
text of the pixel rules is shown before anything merges.

## D-147 — Images from outside: the caller waits on the CPU; order is kept (2026-12-24)

design/028, questions 1 and 2, option (a) of each, both open to a later
change:

- **Who waits:** the caller, on the CPU, before a frame's content is fixed,
  with that moment pushed as late as possible. Josh expects the likely
  destination to be (c): the CPU now, the GPU later for trusted producers
  (OQ-72).
- **Late content:** order is kept. The long-term shape Josh has in mind is
  a queue for each layer, of pairs of image and fence, from which the
  newest ready image is taken, as Fuchsia's display coordinator does
  (`display/drivers/coordinator/layer.cc`,
  `Layer::ActivateLatestReadyImage`). Not built now (OQ-86).

## D-148 — Designs 028, 030 and 033 approved; shared levels merge if the timing passes (2026-12-24)

Josh approved four things in one answer, each with the pick put to him, and
wants to **revisit 1, 3 and 4 later** (`plan/walkthrough.md`):

1. **design/028, images from outside.** Question 3, option (a): the renderer
   tells the producer from the CPU, once all earlier GPU work has finished,
   that it may draw into the image again. Built now: the bookkeeping (steps
   o1 and o2). Copying, with its exception to the constant number of GPU
   steps, is asked for again before it is built (D-145).
2. **design/030, when the GPU fails.** Reset in place: the last picture
   stays, the failing call returns an error, all that the GPU held is
   dropped, the application draws again.
3. **design/033, less CPU work.** Its picks: both steps, each kept only by its
   rule (the first: at least 2 ms on Paris zooming back in to a held level);
   the one frozen builder used by tests that the second step changes.
4. **design/027 with design/032 on top** is merged without asking again if the
   automatic form, as mended, is judged no slower in its next timing. He was
   told that one main row was never officially judged, though three runs
   agree on about 40% less.

## D-149 — design/029 goes on after its speed probe (2026-12-24)

Josh saw both readings of p0 (`spinext/reports/paints-probe.md`): a
full-screen gradient costs what a flat colour does, a see-through gradient
layer in a stack 2.5 to 3 times a flat one, about 0.2 ms more at 2048 x 2048.
"Yes build gradients further." So steps p1 to p7 are built as approved in
D-146; the new rule text is still shown to him before any merge (he is
reading it). His idea for the layered cost, bringing a tile's colour stops
into the kernel once a tile and not reading them for every pixel, is tried as
one more form of the probe before p5.

## D-150 — Skip closed loops that are off screen, on a side branch (2026-12-24)

Josh approved building, on a side branch, a box for each closed loop of a
shape too large for the renderer's grid, in the demo's clipper only: a loop
whose box misses the prepared area is not walked
(`spinext/reports/outline-chunks-count.md`; computed, about 1.2 ms of
Paris's 7.6 ms deep zoom; scenes without such shapes test no box). Cutting
long outlines with straight lines standing in stays parked (OQ-89). His
approval includes the merge, without asking again, if a judged timing shows
Paris's deep zoom at least 0.8 ms faster and nothing else slower.

## D-151 — Per-tile rendering is adopted, with the new coverage rule (2026-12-24)

"Yes, adopt per-tile." The new coverage rule (rule I of design/023) goes
into `SPEC.md` and the reference images it changes are made anew; per-tile is
built behind a setting; the sort-based path stays the default until one
judged side-by-side comparison (design/023, section 5). It settles which path
the Vulkan port follows (design/026, D-128).

Josh asked whether both paths can follow the new rule once the goldens
change: they can (design/023, section 2), so both draw the same pixels and
share the goldens. He was told the cost only in outline before his yes (most
images change; more memory on one Tiger row; measured on one Mac), and in
figures after it: 292 of 729 goldens by up to 7 levels, 128 of 171 raster
fixtures, `simd` 6 to 12% slower in a rough run, and one corpus image past its
limit, which is asked of him separately (D-13). The build beyond the probes
gets its own design document first (D-1), and he sees the rule text before
any merge.

Added the same day: Josh wants the sort-based path given one last piece of
work, the new rule, before it is parked or removed. What becomes of it is
decided after the side-by-side comparison.

## D-152 — Frosted glass is never dropped to save time; its cost is reported (2026-12-24)

Josh turned down a limit in time or area inside Spinext: it is tied to the GPU
it was measured on, and clients should not be given wrong output. Agreed in
its place, changing design/022 (section 1 "Allowances" and section 6
"Fallback", as far as they limit a backdrop blur by cost): Spinext draws what
it is asked to draw; it reports what each frosted panel costs (the area drawn
again, and measured GPU time); the layer above decides what to ask for, and a
compositor may hold clients it does not trust to limits of its own. Memory
stays a hard limit, and running out is reported, not hidden. The amendment is
written as a design of its own (design/035).

## D-153 — `M-A-trimmed.svg` may become a corpus exception (2026-12-24)

Under the new coverage rule this image has 83 pixels beyond the tolerance
against resvg, where 80 are allowed (0.2% of 200 x 200). Josh approved listing
it as an exception if our pixels are at least as close to the exact shape as
resvg's; if they are not, it comes back to him. The two exceptions that the
rule makes unnecessary leave the list.

## D-154 — The three habits of design/025 stay; a false "opaque" is defined on Spinext only (2026-12-24)

1. Callers announce a frame, hand over all its shapes before its first
   drawing, and expect its drawings to run in the order called (design/025,
   confirmed after D-122). Josh's reason: strict rules can be relaxed later,
   for example by keeping more sets of tables, and no caller breaks; adding
   them later would break callers.
2. An image marked opaque that is not: Spinext reads every pixel as opaque
   (D-130); Vello blends as usual and is left alone. The promise is written
   down as Spinext's only. A possible security side is noted as OQ-99, not
   pursued now.

## D-155 — design/035 approved: effects report their cost, and only memory and nesting limit them (2026-12-24)

design/035 is approved with its steps c1 to c3, the rewriting of the effects
tests its Appendix A lists, and one call in `spinext-metal` that gives a
finished image render's GPU time. The four questions:

- **Q1 (a):** the limit of 16 effects a display goes. Nesting stays at 4
  deep, and an effect it drops is reported.
- **Q2 (a):** over a limit set by the layer above, the frame is drawn with
  the effect's fallback, and the client is told in that same frame.
- **Q3 (a):** only the session that owns the display gets the measured GPU
  time and what a frame in fact redrew; it may pass figures on. This part is
  Shapeland's (a compositor's), not Spinext's: Spinext only says how long a
  finished render took.
- **Q4 (a):** effects may hold 6 times the display's own size in memory, with
  the shared working memory (scratch) charged once a session. The layer above
  may change the number; what does not fit is drawn as its fallback and
  reported.

## D-156 — design/034 approved: the new coverage rule, then per-tile, then one comparison (2026-12-24)

design/034 is approved within the limits it names. Three things come back to
Josh: the final list of changed files, with the rule's text, before the rule
is merged (r5); making per-tile the default; what becomes of the sort-based
path. The six questions:

- **Q1 (a):** per-tile's CPU model starts on a branch of its own as soon as
  `cpu` is on the new rule; its kernels wait until the rule is merged.
- **Q2 (a):** per-tile becomes the default by design/023's rule with the four
  changes of design/034 section 8 (Tiger's memory row up to 1.73; a row slower
  without more work goes to Josh; rows for images, effects, text, typing and
  first frames; pans that leave the guard judged with their fix in).
- **Q4 (a):** a frame with more than 2,048 shapes gets three merge dispatches,
  others none; one more dispatch a chain finishes slots crowded with edges.
- **Q5 (a):** the slow frame in long pans is mended in two stages: keep the
  prepared outlines at the edge; remake those shapes ahead only if a steady
  pan still shows a bad frame. A row that still loses goes to Josh.
- **Q6 (a):** the Vulkan port's table and planner start once per-tile's first
  GPU step exists (t2); per-tile shaders in GLSL wait for the comparison.
- **Q3 (a), a leaning, decided after the comparison:** the sort-based path is
  removed, with a tag. Suggested to Josh with it: not before per-tile has run
  on a phone, which cannot be measured now.

## D-157 — Where pixels may differ between renderers (2026-12-24)

Of `research/spinext-graded-identity.md`'s questions:
- **Q1:** coverage of ordinary shape edges stays exact for now, identical on
  every backend. Josh expects that a float form will be wanted at some point;
  deferred, not refused.
- **Q2:** differences are allowed first in coverage made from distance
  formulas (OQ-61), on paper and on the CPU only.
- How differences are controlled (Q4 to Q7): D-158.

## D-158 — How allowed pixel differences are controlled (2026-12-24)

For a stage that may differ (D-157), each test scene keeps one record per
device, from Josh's idea: a fingerprint of the exact result (the daily check,
equality), the histogram of differences from the reference renderer, and a
compressed list of the exact differences. **A record is stamped with the OS
and driver version it was made on** (Josh). A device must give the same bytes
on every run.

Limits judge only a new record, as after a driver update: a few numbers per
stage, never one per picture, raised only by Josh with the cause named.
Differences are compared right after coverage; everything later stays exact.
Next: a count on the CPU after quiet run 9, with the size of the lists of
differences. Nothing is built before that.

## D-159 — Test edits for design/035's step c1 beyond its Appendix A (2026-12-24)

Four hand-made `Decisions` in `spinext-effects`' tests take the new fields'
defaults (`common/cases.rs`, `glass/cases.rs` twice, `edge_cases/mod.rs`), and
`the_hidden_make_room_for_the_glass` uses an area limit, with sigma 0.6 on its
panel where the glass falls back.

## D-160 — Images in Shapeland's interface, and absurd shapes (2026-12-24)

- A colour on a colour image stays refused while nothing needs it. Multiplying
  is the natural meaning if tinting is added later; refusing now keeps that
  open.
- An empty source rectangle draws nothing and is no error.
- Images are resent whole for now; later only what changed (OQ-101).
- **Shapes that are not finite, and huge circles: as built, gaps included.**
  A scene with an infinite or undefined number is refused, and the error names
  the item and the reason. The class of such refusals is documented, with the
  two gaps, in `crates/render`.

## D-161 — An image's use is stated by the caller, later; shadows and blur as built (2026-12-24)

- **Images (OQ-102):** the caller will say whether an image is fixed or
  changeable, and the renderer picks the place. Built when something draws
  many small images; until then every image is changeable, and each Vello
  image is a texture of its own. Every renderer that draws images cuts them
  to a shape.
- **Soft shadows:** the CPU form and the GPU form both stay.
- **Blur:** the first pass is counted at its real size; its working memory
  counts towards the effects' memory limit; its strength is held to 1% on
  average and 2% at any edge.

## D-162 — `M-A-trimmed.svg` is listed as a corpus exception (2026-12-24)

D-153's condition holds on the curve (ours closer to the exact shape on all 75
pixels) and by sums, but on 4 of the picture's 83 pixels resvg is closer: inner
corners of the 1-pixel frame, which the old rule draws the same. Josh approved
listing it all the same. It is edited in step r2's tree with the rule, and the
two exceptions the rule makes unnecessary leave the list. To come back to:
OQ-103.

## D-163 — design/036: inner corners of strokes made well by our own function (2026-12-24)

Josh approved the five picks: our own inner corners (his word: for now);
corners beside curves as a second step under its stop; a module of the test
kit that needs kurbo alone; after the coverage rule merges (r5), both steps
together, goldens made once; fonts with overlapping contours later (OQ-104).
The protected files of its section 5 change; Josh sees the final list before
the merge.

Beyond it, Josh wants a standard stroker of our own, of high quality and good
speed: stroking is not part of the renderer, but it is standard vector
graphics. Dashes can wait. A width that varies along the stroke, or a brush
that follows an animation curve, may interest him later, not now (OQ-105).

## D-164 — Code says why, not only what (2026-12-24)

Josh: it is annoying when authors do not document their reasons (kurbo's inner
joins were the occasion). New code gives the reason at each choice a reader
would question: what was the alternative, why it lost, what would break. Some
day everything should read like literate code; that is not an immediate goal,
and nothing is rewritten for it now.

## D-165 — Loop skipping merges on its first timing (2026-12-24)

Josh approved the merge into `spinext` of loop skipping (D-150) on the result
of `loops-1`, once its full check passes: Paris zoomed far in 3.1 ms a frame
faster at both sizes, no row established slower. He was told that both far-zoom
blocks are marked `drift` (only the GPU's probe moved) and that other rows are
marked too, so that "nothing slower" is not fully confirmed. No recorded
verdict changes.

## D-166 — A block whose GPU probe alone moved is judged by parts (2026-12-24)

Amends D-45. Josh's choice, from now on: when only GPU-time or wall probe rows
of a block meet the established rule, (1) its GPU-time rows stay `drift`;
(2) its rows of thread CPU time are judged by the ordinary rule; (3) a wall row
is judged with its interval widened on both sides by the change of the block's
GPU time a frame, over the row's median, and is established only if the widened
interval lies wholly outside 0.98 to 1.02. A CPU-loop probe that moves still
withholds the whole block. D-66 stands: a slower verdict must repeat before a
step is reverted for it.

It holds for comparisons started after this decision (15:22 PST): not for
`loops-1` or `gf-1`. The table shows what the old rule would have said beside
it. Basis: `research/spinext-drift-guard.md`.

## D-167 — design/033 ends: its first step misses its own rule, the second goes with it (2026-12-24)

By the rule Josh approved with the design (D-148), not by a new decision.
Step S (shapes sent to the GPU while the frame is still being laid out) was
to be kept if Paris at 1280 x 800, zooming back in to a held level, became at
least 2.0 ms shorter. In `fc-S` (16 runs a side) it went from 17.80 to
16.96 ms, 0.84 less, 1.25 at the far end of the interval. Not merged. Step M
is dropped with S, as the design says.

- Given up: 4.3 ms on the same frame at 2048 x 2048, and 1.1 to 1.5 ms on
  steady Paris frames there.
- Avoided: 7 to 8% more CPU time on steady Paris frames (judged by D-166,
  one run), and frames that zoom out to a new level 6 to 12 ms longer
  (withheld by the CPU probe).
- No sound and small rule was found for sending early only where it helps.
  What sorts the frames (the GPU being the longer half) is known only from
  the frame before.
- The branch `spinext-stream` stays as a record. If per-tile rendering
  changes how the frame divides between CPU and GPU, M's saving may be asked
  for again on its own.

## D-168 — The approved-exceptions test follows the approved list (2026-12-24)

Josh approved the edit of the literal list in
`spinext-testkit/tests/compare.rs` on branch `spinext-rule`: `M-A-trimmed.svg`
joins (D-162), `M-C.svg` and `invalid-transform.svg` leave, since the new
coverage rule no longer needs them; 52 names become 51. The merge of that
branch still waits for his word on the final list and the rule's text.

## D-169 — Our stroke corners beside curves stay, with no fallback (2026-12-24)

Josh chose to keep design/036's second step everywhere, as an exception to its
own stop ("if any corpus, Tiger or random outline loses covered area beyond the
stroker's tolerance, s2 is dropped").

- Counted: no path of the corpus (2,566) or the Tiger (52) loses area that
  kurbo's outline has; one Tiger path gains. Losses are known only in built
  cases, about 1 in 1,000 random paths full of curves tighter than half the
  width.
- A fallback to kurbo at tight curves would have given up 80 of the Tiger's
  155 mended corners, and kurbo leaves holes of its own there.
- The limit is written down in the code and in design/036's text on tight
  curves. Our own stroker (OQ-105) has to do such curves right.

## D-170 — A partial row slower twice is investigated, not waved through (2026-12-24)

D-66 stands: a row established slower in two runs forces the step out. Asked
whether only whole-frame and total CPU rows should have that force from now on,
Josh said no to a relaxed rule. Instead, where the slower rows are parts of a
frame (a gap, a span, one stage) and no whole frame or total CPU row is slower:

- the step is held as it is, neither dropped nor called passed, while its full
  pros and cons are investigated: what the row measures, why it grew, what could
  come of it later, and what the step gains;
- with a clear winner the main session acts on it and tells Josh, who
  acknowledges it; without one, Josh decides.

The first case is `cpu1-C` (curves counted once), which was kept without asking.
It stays in until its investigation is with Josh.

## D-171 — design/031 waits (2026-12-24)

Preparing the next detail level ahead of a zoom is not built now. It is looked at
again after per-tile has landed at the earliest, since per-tile changes how the
frame that crosses a level is prepared.

## D-172 — How Spinext reaches Shapeland's screen (2026-12-24)

Josh, on the draft design/038, which is not approved yet:

- **Q1 (a):** a new crate for Spinext, on one new trait in `crates/render` that
  names no graphics library.
- **Q2 (a):** finished pixels are copied and uploaded first. **Spinext putting its
  own picture in the window is the definite next step**, with a design of its own;
  it no longer depends on what the copies cost, which is still measured.
- **Wanted as an option after that:** Spinext drawing straight into the window's
  image, for scenes such as games where most of the picture changes each frame.
  Nothing is known of what that image held, so such a frame draws everything.

## D-173 — Coverage chunks: when, and what frees one (2026-12-24)

Josh, on the draft design/037, which is not approved yet:

- **Q4 (a):** built before per-tile's first GPU step.
- **Q5 (a):** a chunk is free once every shape in it is gone.
- **In addition, later:** move the live blocks out of nearly empty chunks a little
  at a time while the renderer is idle. The same principle could serve imported
  pictures. It adds to (a) and does not replace it (OQ-106).

## D-174 — design/037 approved; design/029 amended in two places (2026-12-24)

- **design/037** (per-tile's coverage memory in chunks) is approved by Josh with
  each question as its option (a), D-173's included: growth by exactly what is
  missing while a new page can be made, then in sixteenths of the pool; Tiger's
  crossing at 2048 may take 1.31 of today's memory waited for and 1.53 with two
  frames in flight, each with 0.02 (D-140 allowed 1.71); at most 1 GiB; one buffer
  if several slow the drawing past the design's stop. Not covered: stock by need
  with a dropped frame (OQ-107), moving blocks while idle (OQ-106).
- **design/029, section 3:** the figure for uneven stops was true of some colours
  only; the text now states the bound the tests hold.
- **design/029, section 5:** a gradient that has no map shows its last stop's
  colour, not the middle one, so a disc squashed through nothing does not flash.
  Two tests change with it.

## D-175 — Shapeland names shapes; two errors reach the caller (2026-12-24)

Josh, on the draft design/038 (not approved yet):

- **Q3:** what the interface gains is a lasting name for a shape, an error for a
  failed GPU and an error for a scene the renderer refuses. The list of items is
  still sent whole, damage stays rectangles.
- **Q4 (a):** an owner above the renderers issues the names.
- **Q5:** the renderer is chosen by a setting when Shapeland starts; a second one
  may draw the same scene off screen. Spinext against `cpu` is byte for byte;
  against Vello a histogram is measured first, then Josh sets the limits.
- **Q6:** a shape past the coordinate limits is cut to about the surface's size.
- **Q7:** images, gradients and effects on Spinext, sweep gradients, strokes and two
  windows come later; the first version draws filled shapes.
- **Q8:** built after `spinext-paint-core` has merged, in steps s1 to s3.

## D-176 — design/038 approved: Shapeland draws with Spinext (2026-12-24)

Josh approved steps s1 to s3 with the picks of D-172 and D-175, and the one line
that changes in `crates/render/src/spinext_tests.rs`. They start once the new
coverage rule and then the gradients have merged. Not covered: Spinext putting its
own picture in the window (a design of its own, next), the limits against Vello.

## D-177 — Chunks stay at 64 KB, looked at again when it can be timed (2026-12-24)

After the counts for 4 KB to 1 MB (`spinext/reports/chunk-sizes.md`) Josh keeps
design/037's 64 KB. The size is compared again, 16 KB against 64 KB on Paris's pans
first, once per-tile draws whole frames on the GPU (OQ-106).

## D-178 — A glossary, and its first words (2026-12-25)

Josh asked for a glossary (`plan/glossary.md`): one word for one thing, entries added
as he decides them, and one pass over all documents and code later. First entries:
**render target** ("target" alone only where it repeats close by and is clear), **window
image** for Metal's drawable and Vulkan's swapchain image, and **draw** and **copy** for
the two steps. design/039 (a draft) is brought into line now; approved documents wait
for the later pass.

## D-179 — design/039 approved: Spinext copies its render target into the window (2026-12-25)

Josh approved picks 1 to 7 and steps p1 and p2, on macOS, after design/038's s3. Spinext
draws into one render target, and a copy on the same GPU queue takes it to the window
image, with no wait on the CPU and up to two frames in flight. The whole window is copied
each frame on macOS, where a window image's age is unknown. After a GPU failure up to two
bad frames may show before a full redraw. While the window is hidden nothing is drawn: the
changed areas are gathered, and the next visible frame draws the current scene in them.
Not covered: drawing straight into the window image (picks 8 to 11, d0), Vulkan, a display
link in Shapeland.

## D-180 — The tracer's paired clock reading comes out; images stay in; four small test edits kept (2026-12-25)

The placing of GPU stages before D-129's step t7 was right to about 42 ns on this Mac,
which is close enough for stages of tens to thousands of microseconds, and a port to
another graphics API would need a reading of its own. So t7 is taken out again (about 300
lines, 750 of tests and a check command); it stays in the history at 07cfa8d7. This
replaces D-129's second point. Kept: images on the GPU, though the timing their step asked
for came late; the demo's title and size tests; no trace slice for the parts of one very
large fill in `simd` (its count only).

## D-181 — GPU steps side by side stay dropped; kurbo's error split is tried with the corner fix (2026-12-25)

Steps side by side saved 99.5 us a round where 100 was the bar, an estimated 2 to 4% of
Paris's zoom frames: dropped, to be thought of again once per-tile lands, together with
OQ-110. Another split of the allowed error between kurbo's curve fitting and our
flattening (20 to 43% less stroke time on Tiger, 9 to 14% more edges, slightly other
pixels; `spinext/reports/stroke-probe.md`) is built with design/036's step s3, whose
reference images are remade anyway, and kept only if whole frames get faster.

## D-182 — Per-tile's pool is one buffer on the Mac; a shape's work is limited (2026-12-25)

One large buffer that is copied when it grows, for now (choosing among eight cost 4 to 10%
of making coverage); several stay built for phones. A pool that gets its memory by the
page is looked into (OQ-113), and with it Metal 4's queue (`research/spinext-metal4.md`),
not before per-tile's comparison. A single shape estimated at more than about 1 s of GPU
time is refused before anything is drawn, one more of the "absurd refusals"; the figure is
timed before per-tile merges.

## D-183 — Per-tile waits once when its pool is full, and compiles everything at the start (2026-12-25)

A batch of shapes that does not fit waits once for the coverage batches already handed to
the GPU, since the real sizes then replace their upper bounds, and only where that could
make room; after it the answer is an error with nothing changed. All of per-tile's kernels
are compiled when the renderer is made, until the start is measured in a new process.
Later, if needed: OQ-114, OQ-115.

## D-184 — The curve count saving stays; failure recovery's small CPU cost is accepted (2026-12-25)

Josh acknowledged `cpu1-C` after its investigation (D-170): kept. Recovery from GPU
failures makes the CPU's work for early batches up to 0.1 ms longer on Paris frames that
prepare new shapes: accepted, and tracked down after per-tile lands if it is still there.

## D-185 — Client mistakes with images stop at the session layer; the renderer is strict (2026-12-25)

As in Flatland, the layer that talks to clients checks what they send (format, size, part
shown, changed rectangles) before it is queued, so nothing illegal reaches the renderer.
What still arrives there wrong is a fault of ours: Spinext refuses the call, and the layer
above treats that as a bug, not as a client's mistake. For a refused content:

1. The client is told which content and why, apart from one skipped for being late.
2. The image keeps its previous content, in shapes newly filled with it too.
3. A debug mode draws a loud pattern in every shape that shows a refused image.

A refused hand-over does not enter the queue, so a wrong changed rectangle cannot hold up
later ones; the next content is copied whole. design/028's latch keeps its own rule for
refusals that are nobody's mistake (no memory, a lost GPU), with point 2 added when the
session layer is built (roadmap M4).

## D-186 — After a GPU failure the failure is told first; batches may end by tiles too (2026-12-25)

Until the application recovers, every call about a frame returns the failure, also for a
frame that had finished before it. For now: what an application should see is looked at
again once there is a better model of one. And D-84's rule is widened: the number of
coverage batches may follow the total of edge pieces and the total of tiles that shapes
span, still never the number of shapes.

## D-187 — Colours, the old GPU tests on per-tile, one reason for a refused effect (2026-12-25)

- Spinext refuses a colour outside its range and Shapeland holds its colours to 0 to 1 when
  it translates them. A colour that is not a number is refused by both (Spinext takes floats
  for a gradient's stops only, and refuses there already; Shapeland's check is to be added).
- A build option for tests, off by default, makes per-tile the default, so that the old GPU
  tests run on both paths. It goes once per-tile is the default.
- An effect that breaks several limits is refused with the first, in a fixed order. For now:
  who is told, and why, waits for a model of an application (OQ-116).

## D-188 — The rule on checking input is written down; small rulings kept (2026-12-25)

D-185's rule stands in `CLAUDE.md`, `plan/background.md` and `spinext/README.md`, the last
two so that it does not depend on one tool (Josh). The fifteen small rulings of the
walkthrough are kept; the demo's wait for frames with effects is looked at again when it is
made into a product. The renderer's part of design/025 waits for a recording of real frosted
glass under per-tile.

## D-189 — Frosted glass reads the scene beyond the screen's edge (2026-12-25)

Kept as built. The layer above is to give the scene content there, such as a background that
reaches past the screen; Spinext's public documentation says so (`spinext/README.md`, and
`spinext-effects`' own at its next step). Images of effects beneath the glass: OQ-118.

## D-190 — The CPU tells a producer that its image is free; shared levels stay (2026-12-25)

- design/028's question 3, gone over: option (a) stays. A signal by the GPU is looked into only
  if profiling shows the wait for the CPU to matter; the note stands in `latch.rs`, and step
  o3 records the time.
- design/027 and 032 stay. The unjudged row is timed again under D-166's rule in a long
  quiet run; nothing waits for it. The README tells the layer above when a path is cheap to
  zoom.

## D-191 — The full check: the sort's GPU suite when needed, the timing tests once (2026-12-25)

Josh approved both (`spinext/reports/test-reference.md`), about 11 of 36 minutes:

- `spinext-sort`'s GPU suite runs when the crate, the dependencies, the compiler or macOS has
  changed since it last passed on this machine.
- `spinext-timing`'s tests run once, with the features; the few that only the default build has
  run there. Given up: seeing a fault that shows only without the features.

## D-192 — A probe of images against buffers, after per-tile's comparison (2026-12-25)

Approved as a throwaway, nothing merged (OQ-120): a blur with its in-between steps in buffers
and in textures; a render target in a compressed texture; the window image by the copy and
drawn straight into. The question stays a topic of its own for the Vulkan and phone versions,
where bandwidth is scarcer and compute writes lose compression on Mali.

## D-193 — Our stroker: lines for a level, and never a hole (2026-12-25)

Two of the six questions of `research/stroking-findings.md`; the design is still to be written,
after design/036. Q1 (a): it emits lines at a level's tolerance, without a curve fit; which
layer knows the level is OQ-121, and the design weighs it. Q2 (a): the swept shape, never a
hole, and winding 0 or 1 wherever a local rule can give it.

## D-194 — Our own stroker is parked; kurbo stays (2026-12-25)

Josh: the renderer is already being rewritten, so the stroker need not be too. Strokes stay
with kurbo, with design/036's corner fix and the error split of D-181. What is given up for
now: kurbo's holes where a stroke is wide against its bend (three of five test shapes), about
half of the Tiger's edges, some speed, and strokes whose width varies.

Taken up again when one of these comes: a use that wants more expression than SVG-like strokes
(a width that varies along the line; Josh's first reason for a stroker of ours), a hole seen in
real art, or strokes that matter in a real application's frame time.

All of this is weighed again when the stroker is taken up, D-193 included: circumstances may
have changed (Josh). Where it would start: D-193, and the picks for the other questions of
`research/stroking-findings.md`, which are not decisions: Q3, steps estimated by curve and by
angle, each checked against G's bound (`spinext/reports/stroke-probe.md`; that bound is not
fully proved, and the two were not tried together); Q4 (a), through the centre points. OQ-121
rests with it.

## D-195 — Per-tile is tested by its coverage (2026-12-25)

A renderer that keeps finished coverage and no list of entries is compared with `cpu` by that
coverage, byte for byte and zero elsewhere, in place of R47's item 2. The exact words for
`SPEC.md`, with one more sentence for R30, are shown to Josh before per-tile merges. Coverage
is not stored on disk. What this buys is written for newcomers in `spinext/TESTING.md`;
diagrams come later (Josh). Also kept: what lies behind a wrong coverage batch counts as lost.

## D-196 — Scrolled content snaps to whole pixels; a memory limit for kept shapes (2026-12-25)

Both above Spinext, which places a shape wherever it is told and does not know what a glyph
is. Neither is built before per-tile lands.
1. **Snapping** is the default of whoever turns a scroll offset into positions (the UI toolkit
   or Shapeland's client library), and an application can turn it off. Everything in one
   scrolled area snaps by the same amount. **Josh looks at slow scrolling of body text in a
   window, snapped and not, before the default is settled.** Kept phases between pixels only
   if he sees jerks.
2. **A limit in bytes, least recently used first**, in the retention layer, which knows keys and sizes only.
   The caller says which of its shapes to keep beyond the frame, as text code would for glyphs.
   First count what a page of Chinese or Japanese needs; the count may show that today's rule
   (drop what a frame did not use) is enough.

## D-197 — The new coverage rule (rule I) is approved, contingent on its checks (2026-12-25)

Josh looked at the pixels ("Pixels look fine") and approved the rule: its text in `SPEC.md` and
`COUNTERS.md` and the remade reference images and fixtures, as `spinext/reports/rule-i/`
on `spinext-rule` lists them (`for-owner.md`, `final-list.md`). It merges into `spinext` as
design/034's step r5 without another question if both hold:
1. the Tiger's timing with the faster form (`rule-r4-5`): no `frame_wall` row established more
   than 1.03 times today's, twice;
2. the full check on the merged tree.
If either fails, back to Josh with the numbers.

Told to him with it: per-tile does not strictly need the rule. Under today's rule it draws the
same pixels but loses its lead on speed (D-109).

## D-198 — The coverage rule merges with one Tiger view about 3% slower (2026-12-25)

The Tiger's timing (`rule-r4-4`, `rule-r4-5`) left one view at the edge of the limit: 2048 x 2048,
zooming back into a kept level, `frame_wall` 1.031 (established) and then 1.051 (drift, 1.008 to
1.113). The wording of D-197 lets it pass, design/034's stop ("above 1.03, twice") does not. The
real cost read from both runs is 0.12 to 0.17 ms of shape preparation on the GPU. Josh accepts
it: the merge now waits for the full check alone.

It is a cost of the sort-based path. The comparison with per-tile therefore runs against a
path up to about 3% slower than before the rule in a few views: to be said beside the results,
and where a view is that close, per-tile is also set against the times under the old rule.
