# Spinext clip milestone report: path clips and pass-through groups

Plan: [design/005](../../design/005-spinext-path-clips.md) (D-9, amended
by D-11) under [design/003](../../design/003-spinext.md). Step log:
[PROGRESS.md](../PROGRESS.md). Spec: [SPEC.md](../SPEC.md). Counters:
[COUNTERS.md](../COUNTERS.md). Measurements:
[clips-measurements.md](clips-measurements.md). Review ledger:
`//private/reviews/spinext-clips/ledger.md`. Range: `ae9d6d4` (tag
`spinext-s2`) to the tag `spinext-clips`. All dates 2026-12-13; commit
times are PST.

## Terms

A *raster* is a fill rasterized once and kept. An *instance* is one use
of a raster in a frame: an offset, a colour, a clip rectangle and a
group. A *group* is a set of instances composited together and then
blended as one, with an opacity; groups nest.

- *Clip*: a raster and a whole-pixel offset attached to a group. Its
  coverage at a pixel, c, is 0 to 255.
- *Factor*: what a group's result is scaled by at a pixel,
  f = div255(c·o) for clip coverage c and opacity o (c is 255 for a
  group with no clip). This is rule R48.
- *Passed through*: where f is 255 the group has no effect of its own,
  and its contents are composited as if the group were not there.
- *Isolated*: where f is below 255 the group's contents are composited
  onto a transparent buffer first, which is then scaled by f and
  blended. Where f is 0 nothing of the group shows.
- *Check 14*: the conformance check for clipped frames, added by this
  milestone.
- *Edge key* and *span key*: one (raster, surface tile) pair of the
  tiled pipeline S4 plans. An edge key's tile has pixels the outline
  crosses; a span key's tile lies wholly inside the shape.

## Summary

The milestone adds path clips to the specification, the Python
prototype, the test kit and the `cpu` renderer, and replaces "every
group is isolated" with one rule for all groups: a group is passed
through wherever its factor is 255 (option C′, D-11).

1. Tests at the tag, as the main session reran them after the last fix
   step (c-f3) on Rust 1.100.1 with the corpus required: the
   presubmit (format, lint, every test in the workspace) passes with
   451 tests passed, 0 failed and 3 ignored; the release tests of
   `spinext-core`, `spinext-cpu` and `spinext-testkit` pass, 402 and 0
   failed; the fixtures match the prototype. The measurement program
   last regenerated its four data files byte for byte at c-f2; c-f3
   changed no code it runs.
2. design/005's checks: every number of the three new worked examples
   (9.7 to 9.9) is reproduced by the prototype; the 23 clip fixtures
   and all earlier fixtures regenerate byte for byte; check 14 passes
   on `cpu` with 803 cases and fails against eleven deliberately
   wrong compositors, each under the rules its test names.
3. Rendered bytes changed in exactly the four goldens design/005 item 6
   allowed (see "Goldens"). No other golden, fixture or worked example
   changed.
4. The review took two rounds. Round 1 had 47 items and no must-fix;
   the one defect was a generator panic that no caller reached. Round
   2 had 7 items and no must-fix. Josh confirmed that no third round
   was needed.
5. A side effect: full renders of the multi-app scenes in `cpu` went
   from about 41 ms to about 20 ms, because windows are opaque groups
   and no longer get a buffer.
6. Corner pieces for rounded windows (design/005 decision 2) were
   measured and are not built.

## Delivered

| What | Where |
|---|---|
| Spec text | `SPEC.md`: R13 (a group may carry a clip), R48 (the factor), R40 and R41 reworded, properties P5 and P6, a note on coverage at clip edges, examples 9.7 to 9.9 |
| Prototype and fixtures | `spec-check/` extended; `spinext-testkit/fixtures-clip/frame-clip.json` (23 cases); `check-fixtures.sh` checks it |
| Core types | `spinext-core`: `GroupClip { raster, dx, dy }`, `Group.clip`, two validation errors (`UnknownGroupClipRaster`, `GroupClipOffsetOutOfRange`) |
| `cpu` | `spinext-cpu/src/lib.rs`: per-pixel factor, pass-through, isolation; `tests/clips.rs` (the worked examples and a per-pixel reference on an 11-group frame) |
| Conformance check 14 | `spinext-testkit/src/conformance/clips.rs`; faulty compositors in `spinext-cpu/tests/conformance.rs` |
| Generators | `generate::Options { clips }`, off by default; four clip step kinds; one sequence player |
| Corpus | 28 resvg `masking/clipPath` entries added to the manifest (545 in scope, was 517); none failing, none excepted |
| Goldens | `example/clipped-windows` (hand-built, imaged) and the 28 corpus entries; `goldens.txt` gained 29 lines |
| Counters | `COUNTERS.md` "Group clips"; `spinext-cpu/src/counters.rs`; `tests/counters_clips.rs` and a per-pixel cross-check |
| Measurements | Multi-app scene with rounded window clips (`MultiApp::set_window_radius()`, off by default); `s2-data/clipped-frames.tsv`, `clipped-summary.tsv`; `tables.py` tables 8a to 8f; [clips-measurements.md](clips-measurements.md) |

Steps and commits: c-1 `4e8509e`, c-2 `79cba39`, c-3 `ba90ac5`, c-4
`6fed7e6`, c-4b `2b82d7b`, c-4c `d037d19`, c-5 `1afd279`, c-5b
`10e67a4`, fix steps c-f1 `d6f7e7b`, c-f2 `53a96fa`, c-f3 `d29bfbd`.

## What the rule is

For each group g and pixel, f_g = div255(c_g·o_g). A group is skipped
where f_g is 0, passed through where it is 255 and isolated elsewhere.
Three consequences are stated in the spec and tested:

- P5: a clip that is one rectangle on whole-pixel boundaries gives the
  same bytes as the instances' clip rectangles.
- P6: a group of opacity 255 with no clip gives the same bytes as its
  instances outside any group.
- Coverage is one number per pixel. Where a clip's edge and a content
  edge cross the same pixel, the result is the product of the two
  coverages, not the area of their geometric intersection. Josh chose
  to accept and document this (design/005, "Coverage is one number per
  pixel"); examples 9.8 and 9.9 work two such pixels.

## Goldens

Passing opaque groups through changes rounding wherever an opaque
group held overlapping translucent content. Before regenerating, the
main session rendered the affected scenes with the renderer of the
commit before c-3 and with the new one, at tile sizes 4, 8 and 16:

| Golden | Pixels that differ | Largest difference in a channel |
|---|---|---|
| `multiapp/glyph`, `multiapp/line`, `multiapp/paragraph` (identical pixels) | 273 of 256,000 | 1 level |
| `corpus/painting/context/in-nested-use.svg` | 302 of 40,000 | 1 level |

Up to three channels differ in one pixel. `goldens.txt` changed in
exactly those four lines, with one stored image
(`images/multiapp_glyph.png`). This is the set design/005 item 6 named
in advance; a different set would have stopped the run. The check was
made with a throwaway test that is not in the tree.

## Headline measurements

From [clips-measurements.md](clips-measurements.md), for the multi-app
recordings with a rounded clip on each window, per-line text. Counts
are from the data files; times are `cpu` on this M1 Max under load.

| Quantity | 4 px tiles | 8 px tiles | 16 px tiles |
|---|---|---|---|
| Clip edge keys, frame 0, whole surface | 762 | 384 | 193 |
| Clip span keys, frame 0, whole surface | 62,008 | 15,454 | 3,875 |
| Group-tiles counted as isolated, frame 0 | 1,172 | 588 | 364 |
| Group-tiles with a partly covered pixel, frame 0 | 76 | 44 | 24 |

- Outside the fade recording, at most 0.2% of wanted group-tile pairs
  have a pixel with 0 < f < 255, which is what needs a buffer. The
  older "isolated" count says 1.6% to 4.0%, because it includes tiles
  a clip's straight edge crosses on a pixel boundary. In the fade, 63%
  need a buffer (64% isolated), as a fading window must.
- Rasterizing a window-sized rounded clip takes about 107 µs once (a
  plain rectangle 97 µs). No recording makes a new clip raster after
  the first frame.
- `cpu` with clips: a full frame takes about 25.6 ms rounded against
  20.5 ms plain, about 1.25 times; damage of 640 × 400 pixels 8.2 ms
  against 6.4 ms.

## Review

Process: the review-panel skill as `spinext/REVIEW.md` sets it, with
decisions under design/003's standing authorization and the items that
needed Josh brought to him. No readability rewrite was run.

| Round | Range | Reviewers | Items | Must-fix |
|---|---|---|---|---|
| 1 | `ae9d6d4..db0fb96` | LS, TE, ST, PF, API, RM, control, plan checker | 47 (B 8, C 27, D 8, E 1, F 3) | 0 |
| 2 | `db0fb96..0abe486` | LS, TE, control | 7 (B 3, C 4) | 0 |

Round 1's findings of substance:

- D1: the clipped sequence generator panicked on a `ClipAdd` step once
  no fill was in use. No caller reached it (it needs more than the 40
  steps callers use). Fixed in c-f1 with a regression test.
- D2: closing a group composited pixels whose factor was 0. Skipping
  them changes no byte; the performance reviewer measured about 7.5 ms
  of the 13 ms that clips then added to a full frame in `cpu`.
- D7: the "isolated" count overstated buffers; the counter
  `group_tiles_partial` was added (c-f2) and the report leads with
  clip edge keys.
- The report's wrong or loose figures (a corner bound that was not an
  upper bound, a per-window key figure) were corrected by the main
  session.
- B1 to B7: test gaps, all in tests or code this milestone added.

Round 2 confirmed 39 of the 40 round 1 fixes it could check (the 40th
is the golden evidence in this report, C27). Its findings:

- B9: the conformance cases that compare clip coverage with the
  exact-area oracle were tested by a fault that failed only at pixels
  no edge meets, and their even-odd half used triangles, on which the
  two fill rules agree. c-f3 adds a fault that is wrong only at partly
  covered pixels, and four cases with a pentagram, whose inner
  pentagon the two rules treat differently, with a fault that reads a
  clip under the other rule.
- B10: the generator regression test now asserts that it reaches its
  case.
- B11: the corpus converter's root-clip test now nests two clips.
- C28 to C31: a misplaced doc comment, one test running check 14
  twice, a comment's wording, and `COUNTERS.md` wording.

On the round rule: the synthesizer read B11 as a gap in older code,
because the converter function was written in step c-4c, before the
fix range. The main session read it as a gap in the test that c-f1
added for round 1's B2, which the amended rule of design/003 lets the
main session fix and check by mutation. Josh agreed: "Your reading of
the round rule is fine; no third round". c-f3 therefore had no panel
review. The main session reran its checks and made four mutations of
its own, reading each output: the per-edge bound made ten times looser
fails the new rounding-fault test; the generator fix reverted panics
in the regression test; the regression test given another seed fails
its new assertion (the step is a `ClipMove`, not a `ClipAdd`); clip
groups made siblings fails the two-clip converter test in a test
binary that does not need the corpus. Each file was restored byte for
byte.

Refuted in round 2: that `StepKind::ALL` now silently includes clip
kinds elsewhere (no other user is affected); that the counter should
stop early (finding a partly covered pixel needs the whole tile); a
degenerate-triangle failure path (the oracle cannot return that
error).

## Decisions Josh made

| Decision | Effect |
|---|---|
| D-11: option C′, one pass-through rule for every group; accept and document coverage at clip edges | design/005 amended; SPEC R48, P6, the coverage note |
| `clip: None` at twelve `Group` literals in four protected files; the clip fixture loader in `fixtures.rs`; `check-fixtures.sh` checking the clip fixture file | c-2 `79cba39`, c-4 `6fed7e6` |
| The two `goldens.rs` lines of `d0a76b2` that S2's report listed as not separately approved | Approved as committed |
| The four SPEC additions beyond design/005 item 1 (review E1), with R41's lowering example narrowed to one whole-pixel rectangle (C21) | `fb1345c` |
| Corpus clip scope is every clip the converter maps exactly; ten `masking/clipPath` entries left out (D8) | design/005 amendment |
| Add a counter for tiles with a partly covered pixel (D7) | `COUNTERS.md`, c-f2 |
| `with_rasters()` and `FrameCase::frame_with()` in `fixtures.rs` substitute a group clip's raster (D4) | c-f2 `53a96fa` |
| Leave the hand-built golden scene inline in `builtin_scenes()` (C18) | No change |
| Accept that steps c-3 and c-5 wrote their own tests (B8) | Noted in design/005 and below |
| Corner pieces not built; S4's design holds span keys as intervals of a tile row; reconsider only if clip keys cost more than a few percent of a frame in `metal` | design/005 amendment |
| The 119 further corpus files that would now load are decided after S3, and must be raised then | design/003 amendment |
| Before S4 the main session uses its discretion, and stops only if scope changes drastically | design/003 amendment |
| No third review round for this milestone | Ledger B11 |

## Changes to the specification

`SPEC.md` changed in two commits: `4e8509e` (the amendment, written by
the main session under design/005 item 1 and applied by the c-1
builder) and `fb1345c` (R41's narrowing). In full:

- R8, R13, R16: a group may carry a clip (a raster and an offset);
  rasters are referred to by instances and by group clips.
- R48, placed before R38 where it is first used: the factor and the
  three cases.
- R40: a group's buffer is scaled by its factor and composited onto
  the buffer of the nearest enclosing group that is not passed
  through.
- R41: the allowed shortcuts gain "lowering a clip that is one
  rectangle on whole-pixel boundaries ... to clip rectangles, as P5
  states" and "removing a group of opacity 255 that has no clip, as P6
  states"; the forbidden "merging groups" excepts that removal; an
  older example about a single-instance opaque group was deleted,
  since P6 covers it and it was wrong for a clipped group; two
  sentences no longer assume a buffer exists.
- R46: invariance also covers "whether a clip raster is also used by
  an instance".
- A "Properties" heading with P5 and P6; an informative note on
  coverage at clip edges; examples 9.7 to 9.9.

Four of these went beyond what approval item 1 lists (R48's position,
the two R41 examples, the "merging groups" exception, R46's clause).
The review raised them as E1 and Josh approved them with the
narrowing.

## Changes to protected tests and check inputs

From `git log spinext-s2..HEAD` on each path. The oracle
(`exact_area.rs`), `compare.rs`, `tests/compare.rs`,
`corpus-exceptions.txt` and the three earlier fixture files have no
change.

| Commit | File | Change | Approved by |
|---|---|---|---|
| `4e8509e`, `fb1345c` | `SPEC.md` | As listed above | design/005 item 1; Josh (E1, C21) |
| `d4bf15e` | `COUNTERS.md` | New section "Group clips"; `max_depth` reworded to the chain length it has always counted, no value changed | design/005 item 7; rewording by the main session |
| `30e4ec2`, `82c05bd` | `COUNTERS.md` | Three rewordings, no definition changed | Main session (review C13, C25, C31) |
| `fb1345c` | `COUNTERS.md` | `group_tiles_partial` defined | Josh (D7) |
| `4e8509e`, `fcfb80b` | `spec-check/`, `fixtures-clip/frame-clip.json` | Prototype extended; 23 clip fixtures; one invalid fixture corrected (see below) | design/005 item 2; main session |
| `79cba39` | `conformance/frames.rs` (6), `fixtures/examples.rs` (3), `fixtures.rs` (1), `cpu/tests/counters.rs` (2) | `clip: None,` added at twelve `Group` literals, nothing else | Josh |
| `6fed7e6` | `fixtures.rs`, `check-fixtures.sh` | Loader reads `fixtures-clip/frame-clip.json` and its `group_clips` field; the script checks that file regenerates | Josh |
| `6fed7e6`, `d037d19` | `conformance.rs` | `Check::ClippedFrames` registered as number 14; it takes the prepare function | design/005 item 3 |
| `ba90ac5` | `goldens.txt`, one image | The four goldens above | design/005 item 6 |
| `d037d19` | `goldens.rs`, `goldens.txt`, `corpus-manifest.txt` | Scene list and imaged list gain `example/clipped-windows`; 29 golden lines and 28 manifest entries added, none removed | design/005 items 4 and 5 |
| `53a96fa` | `fixtures.rs` | The two helpers substitute a group clip's raster | Josh (D4) |
| `53a96fa` | `fixtures.rs` | Four doc comments reworded to describe that | Reported to Josh as beyond what he named; a separate approval is not recorded |
| `53a96fa` | `conformance/clips.rs` | The check's own duplicate substitution removed; no case, value or rule changed | Reported to Josh as beyond what he named; a separate approval is not recorded |

`conformance/clips.rs` is the new check itself and was open to the
steps that built and fixed it (c-4 to c-4c, c-f1, c-f3).

## Departures and things the main session did itself

- An invalid fixture. The c-1 generator produced a clip fixture
  (`p6-alone-group`) whose instance order broke R15, which the
  prototype does not check. `cpu` rightly refused it. The main session
  corrected the layout in `gen_fixtures.py`, added an assertion of R15
  to the generator, and regenerated: only that case's instance groups
  changed, and its expected bytes are the same (`fcfb80b`).
- Six older SPEC sentences that the new rule contradicted were fixed
  by the main session when c-1 landed (part of `4e8509e`).
- Tests-first. design/003 has a milestone's tests written first by a
  different agent. c-3 (`cpu` clips) and c-5 (counters) wrote their
  own tests beyond the ones prepared for them. The review's mutations
  found those tests effective (B8).
- A recorded result that was wrong. After c-4b the main session logged
  one of its own mutations as caught before reading the output; it had
  survived. The log was corrected in the next entry and the gap closed
  in c-4c with a test that fails under that mutation. Since then a
  mutation's output is read before its result is recorded.
- c-4b stopped on two items (clips could not reach a frame from a
  scene description; mapping `clip-path` would bring many other corpus
  files in; generated scenes cannot be goldens). The main session
  decided within design/005 items 4 to 6: `scene.rs` and `play.rs` may
  change, only files directly under `masking/clipPath/` enter the
  manifest, and the new golden is a hand-built scene with literal
  geometry.
- `MultiApp::set_window_radius()` is a setter and not a `Config` field,
  because the protected `goldens.rs` builds `Config` field by field.
- The clipped data files carry both the damage (`d_`) and whole-surface
  (`w_`) forms of the clip counters, where the brief asked for ten
  columns.
- c-5 changed one existing unit test in `counters.rs`: its per-pixel
  reference computes the older counters only, so the test now compares
  every older field and leaves the ten new ones to the new
  cross-check.
- design/005 item 3 says the existing sequence and tile-size checks
  run on clipped scenes. Checks 9 and 11 are untouched; check 14
  carries both properties on clipped scenes, which keeps the protected
  checks unedited (F1).
- design/005 step 5 says to add a section to the S2 report. The clip
  measurements are a separate report (F2).
- Two fix-step choices differ from the ledger. One call the review
  wanted removed from the generator stays, with a comment (C17):
  removing it changes generated scenes. In c-f3 the new rounding fault
  rounds only coverage within 24 levels of 0 or 255, because rounding
  every partly covered pixel is too gross for the per-edge bound to
  matter, and the point of the item was that a loosened bound must
  fail a test.

## Unverified or known to be weak

- No recording resizes a window, so no measurement prices making a
  new clip raster per frame. That is the one clip-specific cost
  design/005 names.
- The recordings are the generated ones of S2, with one layout of
  three windows.
- `cpu`'s clip timings were taken under load (load average 12 to 22)
  and are for a per-pixel factor map, not for the tiled structure S4
  plans.
- `group_tiles_partial` still counts a group inside a group that is
  skipped in the tile, as `COUNTERS.md` says.
- No hand-counted counter test has a clip at the edge of a surface
  that is not a multiple of the tile size; the per-pixel cross-check
  covers that case.
- A test of one faulty renderer ("stale after release") depends on the
  raster ids that earlier cases of check 14 happened to use. c-f3's new
  cases were placed and offset so as not to disturb it.
- The pixel skip on closing a group has no test of its own, which is
  consistent with its changing no byte; round 2's reviewer removed it
  and every test passed.
- `frame_counts()` spends most of its time in tiles far outside the
  surface for generated fills much larger than the surface (F3). This
  is older code and only slows the measurement program and one test.
- Descriptions store a clip's fill id in a field typed as a raster id;
  the convention is documented, not typed.
- Two citations in round 2's synthesis did not resolve to a line when
  linked.
- c-f3 had no panel review.

## Waiting for Josh

Nothing blocks S3.

- `goldens.rs:33` says "beside the twelve" where there are now thirteen
  other checks. The file is protected, so the comment waits for a yes.
- The 119 further corpus files: to be raised after S3.
- From earlier reports, still open: the window demo, upstream bug
  reports (nothing is filed), OQ-28 (byte-exactness) and OQ-29 (colour
  space) after S4.

The decisions made during S0 and S1 now have D-numbers (D-12 to
D-17 in `plan/decisions.md`), each pointing at design/003's
amendments.

## What comes next

S3, the `simd` renderer, on the same spec and checks. The sort side
track continues on branch `spinext-sort` (its own progress file and
report); which sort path Spinext uses is decided with S4's design.
