# 003 — Spinext: a Spinel-like renderer in three implementations
Status: Approved (2026-12-12)
Answers: OQ-23 (the renderer side; its measurements feed the rest)

## Context

[research/subgraph-reuse.md](../research/subgraph-reuse.md) asks what a
Flatland-like scene can reuse between frames, and
[research/spinel-like-renderer.md](../research/spinel-like-renderer.md)
sketches a renderer built for that reuse: Spinel's paths and rasters,
with its single global composition replaced by a per-frame list of placed
instances rendered only where the frame is damaged. This doc plans
building that renderer ("Spinext") as three implementations of one
specification, mostly unattended, on a branch.

The plain CPU implementation is also the cheapest way to answer the open
uncertainties in the renderer note's section 10, so it comes first and
its measurements are reported before any GPU work starts.

Spinext does not replace `vello_gpu` in Shapeland under this design.
Connecting it behind the `Renderer` trait is a later design.

## Goals

1. Three implementations that produce identical bytes for every input:
   `cpu` (plain, single-threaded Rust; the reference), `simd`
   (multithreaded and vectorized), and `metal` (compute kernels on Apple
   GPU family 7 and later).
2. The reuse model: rasters retained across frames and placed at
   whole-pixel offsets; a per-frame instance list; rendering restricted
   to damaged tiles.
3. Measurements that settle uncertainties 1, 2, 3 and 5 of the renderer
   note.
4. A record of the unattended work that Josh can audit afterwards:
   specification, step log, review ledgers, milestone reports.

## Non-goals

- Integration with Shapeland's `Renderer` trait or wgpu.
- Vulkan, other GPUs, per-vendor tuning.
- Gradients, images, blur and other effects, arbitrary clip paths.
- Strokes inside the renderer: callers expand strokes to fills (with
  `kurbo`), as Spinel's callers did.
- Flattening on the GPU.
- Reusing a raster at a fractional offset; fractional moves
  re-rasterize.
- The per-sub-scene key index and render-time translation (options (e)
  and (d) in the renderer note). The measurements decide whether a later
  design adds them; they would not change any pixel.
- Metal performance tuning (optional milestone S5, started only on
  request).
- A file format for rasters.

## Design

### Specification

The normative text is `spinext/SPEC.md`, the first deliverable of S0.
This section fixes the choices it must follow.

- **Input.** A scene is a set of rasters and a frame. A raster is made
  from a fill: a path (lines, quadratics, cubics), a fill rule (nonzero
  or even-odd) and a 2×2 linear transform. A frame is a background
  colour, a z-ordered list of instances (raster, whole-pixel offset,
  solid premultiplied RGBA8 colour, opacity, clip rectangle, group), and
  a list of damage rectangles. Groups nest and carry an opacity, which
  is how a view's opacity applies to everything inside it.
- **Preparation is shared, everything after it is integer.** One
  function, used by all three implementations, applies the linear
  transform, flattens curves at a fixed tolerance and rounds vertices to
  a 1/32-pixel grid. From those integer polylines onward, every result
  is defined in integer arithmetic with stated rounding. Floating point
  therefore cannot make the implementations disagree.
- **Rasterizing.** Lines are cut at pixel rows and columns, with the
  rounding of each crossing point stated. Each piece adds a signed cover
  and area to one pixel. A raster stores these per tile, in the
  raster's own pixel grid, so placing it at a whole-pixel offset never
  changes a stored value.
- **Compositing.** Coverage maps to 8-bit alpha by a stated rule;
  instances blend source-over in z-order on premultiplied, sRGB-encoded
  bytes with stated integer rounding, which is also what resvg does.
- **Damage.** Damage rectangles are grown to whole tiles. Only those
  tiles are written; a damaged tile with no content is cleared to the
  background colour.
- **What must not affect pixels:** tile size (4, 8 or 16), block size,
  thread count, the order in which memory blocks are handed out, and
  whether a raster was retained or rebuilt.

### Layout

Branch `spinext`, in the worktree `.claude/worktrees/spinext`. All code
under a top-level `spinext/` directory, as members of the workspace so
that `scripts/presubmit.sh` and CI cover it:

| Crate | Contents |
|---|---|
| `spinext-core` | scene and frame types, the shared preparation function, data layouts, canonical forms for comparison |
| `spinext-cpu` | the reference |
| `spinext-simd` | the multithreaded, vectorized implementation |
| `spinext-metal` | Metal kernels and host code (macOS only; tests skip loudly without a device) |
| `spinext-testkit` | oracles, corpus loader, scene generators, comparison tools |

Timing programs are examples of the crate they measure.

No Spinext crate depends on a Shapeland crate. Expected dependencies:
`kurbo`, `png`, `rayon`, `bytemuck`, `objc2-metal`, and for tests and
baselines only `usvg`, `resvg`, `vello_cpu`. Other dependencies are
allowed when permissively licensed and widely used, and are listed in
the milestone report.

Builders work from `SPEC.md` and the research notes and do not read
Spinel's source, which keeps the implementation independent and the
licensing simple. A file knowingly adapted from Spinel would carry
Fuchsia's copyright notice and BSD licence.

### Milestones

| | Deliverable | Must pass before it is complete |
|---|---|---|
| S0 | `SPEC.md`; test kit: exact-area oracle for polygons, resvg corpus loader with a manifest of in-scope tests, seeded scene generators (including multi-app scenes: system UI, launcher, apps, text as glyph outlines), comparison tools | the oracle agrees with hand-computed cases; the loader renders the manifest through resvg |
| S1 | `cpu`, whole frames, no reuse | exact-area oracle within the bound `SPEC.md` derives; resvg manifest within tolerance; identical bytes at tile sizes 4, 8, 16; outputs then frozen as goldens |
| S2 | `cpu` with retained rasters, instances, groups, damage; counters for keys, segments and tile reads; measurement report | placing at an offset equals rasterizing the moved path; a frame sequence with reuse equals rendering each frame afresh; damage-only equals the full render inside the damage and leaves the rest untouched; fractional moves re-rasterize and still match |
| S3 | `simd` | identical bytes to `cpu` on goldens, corpus and generated sequences, at 1 and many threads; timing report against `cpu`, resvg and `vello_cpu` (Forma too, from a copy of the Fuchsia tree's `forma` and `surpass` under `third_party/fuchsia/`, if it builds there); each baseline is timed on the scenes it can load, and the report says which |
| S4 | `metal`, one stage at a time from the last stage backwards (composite, then sort, then place, then rasterize), each fed by `cpu` for the stages before it | each stage's output equals `cpu`'s, compared in canonical form where block order varies; whole pipeline identical bytes on everything S3 passed; 200 repeated runs of the generated sequences with no difference |
| S5 | optional: Metal performance tuning | every candidate passes all of S4's checks before its timing counts |

S2's report covers segment, piece and entry counts at rasterization
and key counts through placement, sort and composite on the multi-app
scenes, how often translations are whole-pixel or
tile-aligned, and what render-time translation would cost in tile
reads. It compares text drawn as one raster per glyph, per line and
per paragraph on the same scenes, measured with Noto Sans outlines
from the pinned corpus (the test kit's synthetic glyphs are for tests
that must run without the corpus). The measurement report presents
what the data supports and does not recommend. The recommendation on
whether options (d) and (e) are worth a later design is the main
session's, in `spinext/reports/s2.md`, with the re-evaluation before
S4.

### How the work is run

**Roles.** The main session plans, checks and records, and writes no
implementation code. Each step is built by a fresh subagent that sees
only its step brief, `SPEC.md` and the branch. Builders run on Opus 5.5;
a step that fails twice is retried on Fable 5.2.

**A step.**

1. The main session writes `spinext/steps/sN-k.md`: the goal, the files
   the builder may change, and the commands that must pass.
2. A builder does the work in the worktree and reports.
3. The main session runs the commands itself and checks that no file
   outside the brief changed. It does not rely on the builder's report.
4. On success it commits the step on the branch and updates
   `spinext/PROGRESS.md`. On failure a new builder gets the failure
   output. After three failures the run stops.

**Tests come first and are protected.** Within a milestone, the test
kit and tests are separate steps, built by a different subagent from
the implementation and committed before it. Implementation builders may
not change them. A test found to be wrong is fixed in its own step with
the reason recorded, and every such change is listed in the milestone
report. Changes to an oracle, a comparison tool or a tolerance stop the
run (see below).

**Fixtures from the prototype.** The Python prototype in
`spinext/spec-check/` and the fixture files generated from it are part
of the test kit: the conformance suite's expected values exist before
`cpu` does. When `cpu` disagrees with a fixture, the builder first
tries to make `cpu` agree. If it cannot, the main session investigates.
Where it finds a clear best resolution it carries it out in its own
step, with the reasoning recorded and the change listed in the
milestone report: a fix to `cpu`, a fix to the prototype with the
fixtures regenerated, or an amendment to `SPEC.md` when the amendment
is right on its merits and not merely a way to proceed. Where the
answer is not clear, the run stops and asks. After goldens are frozen
the stop rule below about `SPEC.md` applies unchanged.

**Milestone review.** When a milestone's checks pass, the main session
runs Josh's `review-panel` skill (from
`//local/Flatland2-planning/skills/review-panel/` in the Fuchsia
checkout, used unmodified) on the milestone's commit range as an
`own-local` change. All agents run on Opus 5.5. Roles LS, TE, ST, PF,
API, RM and the control run; the plan checker runs against this doc and
`SPEC.md`. Shapeland-specific settings (style sources: `CLAUDE.md`,
rustfmt, clippy; paths) go in `spinext/REVIEW.md`, the counterpart of
the work machine's `HARNESS.md`.

The skill's decision turn is replaced by this standing authorization,
recorded on each ledger item's `Decision:` line:

- Settled items in categories A (must fix), B (tests) and C (nits) are
  fixed. Settled D items (improvements) are fixed when they change no
  specified behaviour; otherwise they become follow-ups.
- A `needs decision` item takes its recommended default, except one
  that would change `SPEC.md`'s results after goldens are frozen, weaken
  or remove a check, or change this doc's scope. Those wait for Josh;
  the run continues if the item does not block later steps and stops if
  it does.
- Questions (E) are answered from this doc and `SPEC.md` where they
  answer them. Follow-ups (F) are listed in the milestone report.

Fixes are steps like any other. After them the checks run again and a
second panel (LS, TE, control) reviews the fix range. A milestone is
complete when a round produces no new settled A or B item that calls
for another round, its report is written to `spinext/reports/sN.md`,
and the commit is tagged `spinext-sN`. After three rounds without
reaching that, the run stops.

From the second round on, one kind of B item does not call for another
round: a gap in a test that one of this milestone's own fix steps
added. Such an item is fixed in a step, and the main session checks the
fix itself by making the mutation the item names and seeing the new
test fail. The same step may fix that round's nits and take the
recommended default of its `needs decision` items, under the rules
above. Settled A items, and B items about tests or code that predate
the fix steps, still call for a round. The milestone report names any
fix step that no panel reviewed.
Josh can override any recorded decision later; the ledger keeps every
item.

**When the run stops and asks.**

- a step fails three times, or a milestone's review does not converge;
- a check, oracle, comparison tool or tolerance would have to change;
- an entry would have to be added to the test kit's
  `corpus-exceptions.txt`, which relaxes the corpus check as a
  tolerance change does;
- `SPEC.md` is ambiguous in a way that changes pixels after goldens are
  frozen;
- the scope or non-goals of this doc would have to change;
- a GPU test times out twice on the same kernel;
- the account's weekly usage passes 95%.

**Protecting the machine during S4.** Every GPU test runs in a child
process with a timeout and is killed when it expires. Kernels have
bounded loops. Metal API and shader validation are on. GPU tests run
one at a time, on small surfaces until a stage passes, and the branch
is committed before a new kernel first runs.

**Records and resuming.** `spinext/PROGRESS.md` lists every step and
its state, so the work resumes from the file after an interruption or a
context compaction ("continue Spinext" is enough). Review directories
follow the skill's layout.

## Portability notes

Spinext is independent of Shapeland's crates, so the core-portable
subset and the Forma-unmodified constraint are untouched. `cpu` and
`simd` are plain Rust and would build for Fuchsia. `metal` is
macOS-only; the data layouts in `spinext-core` are backend-neutral, so
a Vulkan backend could be added without changing the other two.

## Testing plan

The milestones table lists what each milestone must pass; the
reasoning is in the renderer note's section 6. In summary:

- `cpu` whole-frame rendering is checked against an exact-area oracle
  that depends on no renderer, against resvg's suite (1,820 tests; the
  manifest selects those within the non-goals, roughly the shapes,
  painting and structure categories without gradients) with a
  tolerance, and across tile sizes.
- The reuse model is checked against `cpu`'s own whole-frame path by
  generated equivalences, run from seeds; failing seeds become
  regression tests.
- `simd` and `metal` are checked against `cpu` byte for byte.
- CI runs everything except Metal, which needs the M1.

## Alternatives considered

- **Run Spinel's Vulkan code through MoltenVK.** Keeps the global
  composition the research rejected, and its subgroup requirements on
  MoltenVK are unverified.
- **Reproduce Spinel's semantics first, change the composition later.**
  Builds the part being replaced, and its goldens would not carry over.
- **Start on the GPU with golden images only.** A partly built pipeline
  fails every image and gives no sign of which stage is wrong.
- **Floating-point pipeline compared with a tolerance.** A tolerance
  hides small real errors, which unattended work cannot afford.
- **Extend a `vello_gpu` fork.** Still the right tool for the ablation
  in the reuse note, but sparse strips are not rasters that can be
  placed at an offset.
- **A separate repository, or `master`.** A branch shares CI and
  presubmit, keeps `master` clear for M3, and is easy to drop; the
  crates can move to their own repository later since they depend on
  nothing here.
- **One long-running builder.** Its context would fill with code and
  it would be checking its own work.

## Open questions introduced

- **OQ-24.** How would Spinext sit behind the `Renderer` trait:
  handing a Metal texture to wgpu, and mapping Shapeland's scene to
  rasters and instances?
- **OQ-25.** Can gradients be specified so that three implementations
  still agree byte for byte, or do they need a tolerance?

## Settings chosen at approval

1. **Before S4.** The main session re-evaluates what is worth building
   from S2's measurements, amends this doc for S4 onward if they change
   the plan, records the reasoning in `spinext/reports/s2.md`, and
   continues without waiting. Any other change of scope still stops the
   run.
2. **Pushes.** The `spinext` branch is pushed when each milestone
   completes. No other branch is pushed without asking.
3. **Review directories** live in `//private/reviews/spinext-sN/` (the
   private repo), with the public summary in `spinext/reports/sN.md`.
4. **Corpus download.** S0 clones `linebender/resvg` at a pinned commit
   (about 26 MB) into a gitignored directory; tests that need it skip
   loudly when it is absent.
5. **Usage limit.** The run stops when weekly usage passes 95%.

## Clarifications from S1

S1 showed this doc to be stale or silent in the places below. Josh
approved these on 2026-12-12 (S1 review, items F1, F2, F3, E1 and D9).
Where a point here and older text above disagree, this section wins.

1. **What S1 and S2 contain.** S0's conformance suite already requires
   retained rasters, instances, groups and damage, so `cpu` implemented
   them in S1 and passes S2's four checks. S2 is the remaining work:
   `cpu`'s cost following the damage, the counters
   (`spinext/COUNTERS.md`), and the measurement report.
2. **Untiled rasters.** `cpu` stores a raster as its raster value, not
   per tile. SPEC R30 leaves storage open; "per tile" in this doc
   describes the pipeline S4 plans, not a requirement on `cpu`.
3. **When the corpus is absent.** A test that needs the corpus skips
   with a `SKIPPED:` line, unless `SPINEXT_REQUIRE_CORPUS` is set, in
   which case it fails. Milestone checks and CI set it. CI runs on
   pushes to `spinext` and fetches the pinned corpus.
4. **How tests come first.** The tests-first step commits its tests
   with `#[ignore = "<step>"]` and unimplemented signatures. The
   implementing step removes the ignore marks and may change nothing
   else in those tests; if it thinks an expected value is wrong, it
   leaves that test ignored and reports its own derivation.
5. **A step that stops partway.** The main session commits the part
   that passes, with what stopped it in the commit message and in
   `PROGRESS.md`, and the remainder becomes its own step once the
   question is answered.
6. **The goldens check is protected** like checks 1 to 12, and so are
   `goldens.txt` and the stored images.
   `spinext/COUNTERS.md`'s definitions are protected in the same way
   from the commit of the tests written from them: the main session
   may reword for clarity, each such commit listing what it settles,
   and a change to what a counter counts stops the run and asks.
7. **A test that cannot be written before the implementation** (for
   example one that pins a private structure) is written by the
   implementing step, in the crate's own unit tests, with a mutation
   listed for it. It does not go in the protected test files.
8. **What an approval of a check-input change covers.** The request
   lists each behaviour change, and the approval covers what is
   listed. A refinement the builder adds beyond the list is reported
   as such and approved separately. (In S1 the converter fix for
   zero-length dashes also drew round dots at a tenth of the stroke
   tolerance and turned square dots along the path; Josh confirmed
   both afterwards.)
9. **A step that only optimizes** (it changes no specified behaviour)
   may add its own tests comparing the new path with the reference,
   in the crate's own unit tests, with a mutation listed for each,
   provided the protected tests already cover the behaviour. The
   milestone's report says which tests the implementing agent wrote.
   (Added after S3, D-19.)

**Stroked corpus entries.** Spinext fills; strokes, dashes and caps in
the resvg corpus are expanded by the test kit's converter, with kurbo.
Josh's policy: "Keep stroked entries but stop chasing SVG stroking
fidelity." A stroked entry is a source of fill outlines. The converter
is fixed when it produces a wrong shape, and is not extended to match
resvg's or SVG's stroking rules. An entry that fails for such a reason
is a candidate for an exception, which stays Josh's decision.

## Amendments

- **2026-12-12, corpus exceptions (S0 review, ledger item E4).** Adding
  a corpus exception stops the run, as the stop list now says. Josh
  asked that this be revisited later; S1's report says how often the
  rule fired.
- **2026-12-12, fixtures from the prototype (ledger item E3).** New
  paragraph "Fixtures from the prototype" under "How the work is run".
- **2026-12-12, S2 report (ledger items E5 and E6).** The S2 report
  compares text granularities and measures with Noto Sans.
- **2026-12-12, review rounds (S0 review, rounds 3 and 4).** S0's
  rounds produced 7, 10, 5 and 4 new test items, and all of round 4's
  were gaps in tests that the previous fix step had added: each fix
  step gave the next round new tests to probe. "Milestone review" now
  says that such an item is fixed and checked by mutation without a
  further round. S0 itself closed this way after its fourth round, on
  Josh's decision.
- **2026-12-12, clarifications from S1 (S1 ledger F1, F2, F3, E1, D9).**
  New section "Clarifications from S1": what S1 and S2 contain, untiled
  rasters, the corpus-absent rule and CI, ignore marks, partial steps,
  the goldens check, tests that need the implementation, the scope of
  an approval, and the policy for stroked corpus entries.
- **2026-12-12, S2 review (S2 ledger E1, F1, F2).** S2's report
  paragraph names the counts as the counted pipeline has them
  (segments exist only at rasterization); the recommendation on
  options (d) and (e) moves from the measurement report to
  `spinext/reports/s2.md`; `COUNTERS.md`'s definitions are protected
  once tests are written from them. Josh approved each.
- **2026-12-12, path clips (D-9).** A milestone is added between S2 and
  S3: path clips on groups, as [design/005](005-spinext-path-clips.md)
  defines and Josh approved. It is run and reviewed as the other
  milestones are, and tagged `spinext-clips`. design/005 lists the
  approved texts and protected test inputs it may change.
- **2026-12-13, the stop before S4 (Josh).** Not a hard stop. The main
  session keeps bringing decisions to Josh as they arise and uses its
  discretion about continuing into S4. It stops and works the plan out
  with him only if the scope changes drastically (much more work than
  planned). What is learned from the sort work is folded into the plan.
- **2026-12-13, after S3 (Josh).** Decide whether the 119 corpus files
  that load once clips are mapped join the manifest. This is to be
  raised, not left.
- **2026-12-13 (Josh).** The weekly usage stop is 95%, raised from
  80%.
- **2026-12-13, S3 review (S3 ledger E1, E3; D-18, D-19).** A timing
  baseline's dev-dependency on `vello_cpu` is outside CLAUDE.md's
  Vello rule, and CLAUDE.md says so. Clarification 9: a step that only
  optimizes may add its own equality tests. Josh approved each.
- **2026-12-13, S3 review (S3 ledger E4, E5, F1).** The layout table
  loses its `spinext-cli` row, which no milestone built: timing
  programs are examples of the crate they measure. Forma is timed from
  a copy of the Fuchsia tree's `forma` and `surpass` under
  `third_party/fuchsia/` (Josh: "we can just copy it from the Fuchsia
  tree"), outside the workspace, as a dev-dependency of the crate
  whose timing program measures it. Each baseline is timed on the
  scenes it can load. Josh approved each.
