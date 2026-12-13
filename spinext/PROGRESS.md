# Spinext progress

Plan: [design/003](../design/003-spinext.md). Rules for builders:
[steps/README.md](steps/README.md). Review settings: [REVIEW.md](REVIEW.md).

To resume: read this file top to bottom, then the brief of the first
step whose state is not `done`. States: `todo`, `building`, `checking`,
`done`, `failed (n)`. Only the main session edits this file.

## S0: specification and test kit

| Step | What | Builder | State | Commit |
|---|---|---|---|---|
| s0-1 | `SPEC.md` | opus | done | e098ad7 |
| s0-2 | test kit crate with the exact-area oracle | opus | done | 32e34ef |
| s0-3 | resvg corpus: fetch script, loader, manifest | opus | done | 0998725 |
| s0-4 | `spinext-core`: scene types, limits, validation, the implementation trait | opus | done | 2d25b23 |
| s0-5 | test kit: conformance suite, fixtures from the prototype, comparison tools | opus | done | 0e4e261 |
| s0-6 | test kit: scene descriptions, corpus conversion, random scenes, sequences, corpus and sequence checks | opus | done | 2097605 |
| s0-7 | test kit: multi-app scenes (text at three granularities, interactions) and workload statistics | opus | done | 1cee9ca |
| s0-review | panel review round 1 (54 ledger items, no must-fix) | opus | done | |
| s0-f1 | review fixes: core, scripts, small test kit items | opus | done | 3c23da8 |
| s0-f2 | review fixes: the conformance checks and their tests | opus | done | `500e7e8` |
| s0-f3 | review fixes: generators, player, workload, multi-app | opus | done | `9c35d02` |
| s0-f4 | review fixes Josh approved in `compare.rs` (D3, C25, C28) and the exceptions rule (E4) | opus | done | `2b2ea70` |
| s0-review2 | panel round 2 on the fix range (LS, TE, CT), report, tag `spinext-s0`, push | | done (round 2) | |
| s0-f5 | fixes from review round 2 (B8 to B17, C30 to C35) | opus | done | `471d565` |
| s0-f6 | the two `compare.rs` fixes Josh approved (C36, D10) | opus | done | `c6dbda0` |
| s0-review3 | panel round 3 (LS, TE, CT) on the s0-f5 and s0-f6 range | | done (round 3) | |
| s0-f7 | fixes from review round 3 (B18 to B22, C37 to C41) | opus | done | `b2cea99` |
| s0-review4 | panel round 4 (LS, TE, CT) on s0-f7 alone; if no new settled A or B item: report, tag `spinext-s0`, push; otherwise stop and ask Josh | | done (round 4) | |
| s0-f8 | fixes from review round 4 (B23 to B26, C42 to C44); checked by the main session, no fifth round | opus | building | |
| s0-close | S0 report, ledger statuses, tag `spinext-s0`, push `spinext`, clean up review scratch and worktrees | | todo | |

## Planned steps (provisional)

Milestones and their checks are in design/003, "Milestones". Briefs are
written shortly before each step, because they name what earlier steps
produced; this outline may change, and a brief wins where they differ.

**S1, `cpu` whole frames:**

1. s1-1: tests for the shared preparation function (SPEC section 3)
   wired to conformance check 1, and the `spinext-cpu` crate's test
   entry points: the whole conformance suite with
   `SPINEXT_REQUIRE_CORPUS` set, the accuracy bound against the oracle,
   the resvg manifest, tile-size invariance. Written before any
   implementation, by a builder who writes none.
2. s1-2: `prepare` in `spinext-core`; must pass check 1.
3. s1-3: `spinext-cpu` rasterization and raster values (SPEC section
   4); must pass the raster, geometry and accuracy checks.
4. s1-4: `spinext-cpu` coverage, compositing, groups and damage (SPEC
   sections 5 to 7); must pass the frame, tile-size, reuse, sequence and
   corpus checks. Fixture disagreements follow design/003, "Fixtures
   from the prototype"; no corpus exception may be added.
5. s1-5: freeze goldens from `cpu` (files and the test that compares
   against them), and a first timing table.
6. s1-review: panel review, fixes, report, tag, push.

**S2 to S5:** outlined when S1 completes. Notes already recorded for
them are in the log below (search for "S2").

## Log

- 2026-12-12: design/003 approved (D-8). Run started.
- 2026-12-12: s0-2 done (14 tests; checks rerun by the main session).
- 2026-12-12: s0-3 done (517 of 1,821 corpus tests in scope; checks rerun by the main session). Accepted deviations: the non-blank check applies only when some fill overlaps the surface; SVGs containing any `text` element are refused by scanning the XML; extra refusal reasons (non-antialiased shape-rendering, miter-clip joins, unreadable files). Watch in S1: kurbo and tiny-skia may dash closed paths differently.
- 2026-12-12: s0-1 done. The main session read SPEC.md in full and rechecked the section 9 arithmetic for 9.2, 9.4, 9.5 and 9.6 by hand. The author's prototype is kept in `spinext/spec-check/`. Plan change within S0: the shared preparation function moves to S1 (it is implementation, and its tests are written first in s0-5); s0-5 is split in two.
- 2026-12-12: s0-4 started.
- 2026-12-12: note for the s0-6 brief: the multi-app generator must draw text as per-glyph instances that share rasters through a glyph cache keyed by (glyph, size, 4 horizontal phases), so S2 measures text on cached rasters.
- 2026-12-12: note for the s0-6 brief: text granularity is a generator option (one raster per glyph, per line, or per paragraph) so S2 can compare them.
- 2026-12-12: s0-4 done (39 tests; checks rerun by the main session). SPEC.md R9 clarified: `Close` must follow a `MoveTo` or a drawing command.
- 2026-12-12: s0-5 done (61 tests in the test kit; checks rerun by the main session; fixtures regenerate byte-identically, 776 KB: 164 prepare, 171 raster and 52 frame cases). Known limits, for the S0 review: no correct Rust renderer exists yet, so the suite has only been shown to fail wrong fakes (the builder checked the R35 and R36 logic against the prototype in a throwaway script); each error fixture has a single fault, so the order in which an implementation checks faults is untested; prepared segments are compared as a multiset (R21). Text notes above were split out into step s0-7.
- 2026-12-12: s0-6 done (82 tests in the test kit; checks rerun by the main session). The sequence check runs 8 seeded sequences of 24 steps at tile sizes 4, 8 and 16. Accepted changes to existing code: `CheckSummary` gained a `skipped` field; the run-everything test no longer requires failures from the sequence check against a fake that is consistent from frame to frame (new `BoxPainter` fakes fail it instead). Notes for the S1 briefs: the corpus check reports "skipped" when the corpus is absent, so S1 must require that it ran; the skipped branch itself has not been exercised; the generators never bring a released fill id back (one hand-built sequence covers that).
- 2026-12-12: s0-7 done (102 tests in the test kit; checks rerun by the main session). Default 1280×800 scene with the synthetic glyphs, as instances / distinct fills / path commands: per glyph 2223 / 385 / 5406; per line 209 / 122 / 34831; per paragraph 194 / 107 / 36976. Notes for S2: `workload::analyze` needs the recording's per-instance keys; off-screen content is left out, so scrolling adds and removes instances; text baselines snap to whole pixels at every granularity, so a fractional vertical scroll makes new fills for shapes only (S2 should say so when it reports fractional-scroll costs); segment counts in tests use a control-polygon stand-in until S1 provides preparation.
- 2026-12-12: S0 build steps complete; presubmit passes. Panel review round 1 started on `4840698..c329167`; review directory `private/reviews/spinext-s0/` (run record in `round1/run.md`). To resume: read that run record, then check which files exist under `round1/panel/`.
- 2026-12-12: S0 review round 1 done: 54 ledger items in `private/reviews/spinext-s0/ledger.md` (7 tests, 29 nits, 9 improvements, 6 questions, 3 follow-ups; none must-fix). Decisions are recorded on each item. Waiting for Josh, none blocking S1: D3, C25 and C28 (each edits `compare.rs`), E3 to E6 (design/003 text). Until E3 and E4 are answered: a disagreement between `cpu` and a fixture stops the run, and builders may not add corpus exceptions. Fixes run as s0-f1, s0-f2, s0-f3, one after another. Extra-usage credits are off: an agent stopped by the 5-hour limit is spawned again after the reset and does not count as a failure.
- 2026-12-12: s0-f1 done (19 ledger items; checks rerun by the main session; fixtures regenerate byte-identically after the header change). Differences from the ledger: D6's note about the oracle's own `FillRule` sits at the conversion in `conformance/accuracy.rs`, since `exact_area.rs` may not be edited; the spec-check README now says `result.txt` is reproduced with `python3 validate.py 4000` (the main session's edit).
- 2026-12-12: Josh decided four waiting items: D3 option 1, C25 and C28 as recommended, E4 option 1 (an added corpus exception stops the run; he wants this revisited later, and design/003 now has the stop rule and an "Amendments" entry). They are step s0-f4, after s0-f3. Still waiting: E3 (he asked what "stops the run" means), E5 and E6 (he is reading).
- 2026-12-12: Josh decided the last three waiting items. E3: the builder tries to make `cpu` agree with a fixture; failing that the main session investigates and resolves it when a clear best resolution exists (including a SPEC amendment that is right on its merits), in its own step and listed in the report; otherwise the run stops (design/003, "Fixtures from the prototype"). E5: S2 measures with Noto Sans. E6: the granularity comparison is in design/003's S2 paragraph. No ledger item is pending. E5's doc sentence joins s0-f3; E3's script and wording join s0-f4.
- 2026-12-12: s0-f2 done (`500e7e8`): B1 to B7, C2, D2. My rerun: core 39, testkit lib 44, conformance 27, corpus 3, exact_area 1, others unchanged; clippy, fmt, the no_std build and the workspace pass; protected files untouched. Differences from the ledger, accepted: check 10 gained a public `check_reuse_seeded()` because the 50-failures-per-rule cap hid the seeded failures behind a fake's fixture failures; the duplicate-raster fault is shown by a render error, not a rule name; no tests for mutations M5 and M7 (no fault listed); mutation E1 not tried (it needs an edit to the oracle). `SPINEXT_REQUIRE_CORPUS` exists now: S1's entry points and the milestone check must set it. I reworded one doc comment.
- 2026-12-12: Josh approved deleting `private/reviews/spinext-s0/round*/scratch` (reviewers' build output, 2.0 GB after round 1) once round 2 is done. Delete only those directories; the `wt/` checkouts are removed with `git worktree remove`.
- 2026-12-12: s0-f3 done (`9c35d02`): C4, C5, C12 to C14, C17 to C20, D1, D4, D5, D7, D8, D9, E5's doc sentence. My rerun: core 39; testkit lib 44, conformance 27, generate 9, workload 15, others unchanged; clippy, fmt, the no_std build and the workspace pass; protected files untouched. Test assertions on `Step::damage` were replaced by the same assertions on `scene.frame.damage` (D5); no pinned key, count or seeded value changed. Differences from the ledger, accepted: C20 ended as one `SINGULAR_DETERMINANT` in `generate` and one `PIXEL_TOLERANCE` in `workload`; a new module `rng.rs` holds the shared generator (D7).
- 2026-12-12: s0-f4 done (`2b2ea70`): D3, C25, C28, E4's comments, E3's README and docstring, and `spinext/scripts/check-fixtures.sh` (passes). My rerun: testkit lib 45, compare 12, others unchanged; clippy, fmt and the workspace pass; the tolerance constants, the oracle, the fixtures and the spec are unchanged. I read the whole `compare.rs` diff and checked both tiny-skia facts in its new comment against tiny-skia 0.12.0's source. One existing test changed as D3 requires: a listed path that passes is now `UnexpectedPass`.
- 2026-12-12: round 2 panel (LS, TE, CT, Opus 5.5) spawned on `c329167..3223a31`; packet and run record in `private/reviews/spinext-s0/round2/`. After they reply: synthesizer, decisions, fixes if any, then the S0 report, tag and push.
- 2026-12-12: side track, a GPU radix sort ahead of S4. Josh: 64-bit keys only; partly clean room (a researcher reads Fuchsia's `radix_sort` and writes prose notes, the builder never reads that source, compare afterwards); survey other work for a performance bound. Charter: `research/radix-sort.md`. Two researchers are writing `research/radix-sort-fuchsia.md` and `research/radix-sort-survey.md` in this worktree (uncommitted until they reply). Nothing is built before Josh approves a `design/004`.
- 2026-12-12: both radix sort findings docs are committed (`research/radix-sort-fuchsia.md`, `research/radix-sort-survey.md`). Main points for `design/004`: Fuchsia sorts whole bytes (stable on 40 bits when asked for 36) and uses look-back between workgroups in its scatter; the survey reports that look-back without a fallback has locked up Apple GPUs, and that Metal promises no progress between threadgroups. Bound at 60 GB/s (a published M1 figure, to be measured here): 8 bytes × (1 + 2P) per key. Waiting for Josh on whether to draft `design/004`.
- 2026-12-12: S0 review round 2 done. The synthesizer confirmed all 49 round 1 fixes present and wrote 18 new items (B8 to B17, C30 to C36, D10; no must-fix). Decisions under the standing authorization: 16 fix in s0-f5; C36 and D10 wait for Josh because they edit `compare.rs`, and neither blocks S1. Round 2 produced settled B items, so design/003 requires this fix step and a third round. The third round is the last: if it produces a settled A or B item, the run stops and asks Josh.
- 2026-12-12: `design/004-spinext-sort.md` drafted (Status: Draft), from the two radix sort findings docs. Nothing is built until Josh approves it. Its own choices flagged for him: builders read no implementation; reduce-then-scan (no look-back) first; count limit 2^28.
- 2026-12-12: Josh decided C36 and D10: option 1 on both ("Your picks on the two compare.rs items"). Brief `s0-f6.md` written; it runs after s0-f5, and round 3 covers both. `spinext/REVIEW.md`'s rule stands: `compare.rs` changes only in s0-f4 and s0-f6.
- 2026-12-12: s0-f5 done (`471d565`): B8 to B17, C30 to C35. My rerun: core 39; testkit lib 48, conformance 32, multiapp 8, play 7, workload 17, others unchanged, in debug and in release (the z-order test runs in release); clippy, fmt, the no_std build, the workspace and `check-fixtures.sh` pass; protected files untouched. The builder reported a mutation caught by each new test. Differences from the ledger, accepted: B8 and B15 use new fakes because the 50-failures-per-rule cap hid the failures the ledger named; B11's `OutsideBox` test now requires R35 as well as P3. Note for S1's briefs: check 8 now requires that a raster made after a release gets a new id.
- 2026-12-12: s0-f6 done (`c6dbda0`): C36 and D10. My rerun: testkit lib 49, compare 13, others unchanged, in debug and release; clippy, fmt and the workspace pass; constants and protected files unchanged. I read the whole `compare.rs` diff: three code lines (`Exceptions::paths()`) and two doc comments. Round 3 (LS, TE, CT) reviews `3223a31..HEAD` without the design, research and record files.
- 2026-12-12: round 3 in progress. LS and CT each found that `scene_content_is_pinned` (added in s0-f5) hashes exact f64 bits of points made with `cos`/`sin`, so its pinned hashes may hold only on macOS (LS: must-fix, plausible; Linux not run). Josh, on being told this could stop the run at the three-round limit: "If it's a must-fix, go ahead and fix it". My reading: fix it, with the other settled round 3 items, in step s0-f7; then a fourth round (LS, TE, CT) on that step alone; if that round has a settled A or B item, stop and ask. This is a one-time extension of design/003's three-round limit on his word, not a change to the rule.
- 2026-12-12: the survey now covers the Decoupled Fallback paper (read in full from an open-access copy), the PLOS ONE paper Josh linked (not relevant) and its citations; the IEEE paper he linked (Xplore document 11621826) could not be opened. `design/004` (still Draft) now has a "Second version" section: threadgroup ranking plus look-back with Decoupled Fallback, built only after sort-4's table and with Josh's agreement, with forced-fallback, withheld-post and delayed-block tests.
- 2026-12-12: S0 review round 3 done. All 18 round 2 fixes confirmed present. 10 new items (B18 to B22, C37 to C41; no A). B18 is the platform-dependent pin; the synthesizer filed it under tests, not must-fix. Five settled B items would stop the run at design/003's three-round limit. It continues on Josh's instruction ("If it's a must-fix, go ahead and fix it"), which I read as covering this problem whatever its category, and I told him twice that I would fix all settled round 3 items in one step and run a fourth round; he has not objected. All 10 are in s0-f7. If round 4 has a settled A or B item, stop and ask.
- 2026-12-12: s0-f7 done (`b2cea99`): B18 to B22, C37 to C41. My rerun: core 39; testkit lib 51, compare 14, conformance 32, generate 10, others unchanged, debug and release; clippy, fmt, the no_std build, the workspace and `check-fixtures.sh` pass; the trig grep and the protected-files diff print nothing. B18: `blob()` uses an exact hexagon table; the three pins are new; the builder's one-ulp run on the remaining `sin`/`cos` calls passed up and down. Linux is unverified until CI runs after the push. Round 4 (LS, TE, CT) reviews this step alone.
- 2026-12-12 15:59 PST: round 4 panel (LS, TE, CT) spawned on `4ec8e16..237153e`; packet and run record in `private/reviews/spinext-s0/round4/`. Usage: weekly 18% all models, 16% Fable (10% when round 1 ended); 5-hour window 46%; credits off; this session's context 77%. After round 4: synthesizer; if no settled A or B item, have a subagent draft `spinext/reports/s0.md` from this file and the ledger (follow-ups F1 to F3, dependencies, test changes, Josh's decisions, the E4 revisit note, Linux unverified for B18, the four rounds), mark ledger items fixed, tag `spinext-s0`, push `spinext`, delete `round*/scratch`, remove the `wt/` worktrees with `git worktree remove`, commit the private review records.
- 2026-12-12: S0 review round 4 done. All 10 round 3 fixes confirmed present; the pinned-hash test survives the one-ulp run. 7 new items, all `Decision: pending` in the ledger: B23 and B24 settled (test gaps); B25, B26 and C42 need a decision; C43 and C44 settled nits. New B items per round: 7, 10, 5, 4; all four round 4 B items are gaps in tests that s0-f7 added. **The run is stopped here**, as I told Josh it would be if round 4 had a settled A or B item. Nothing further is spawned until he answers. Options put to him: (1) fix the 7 in one step, the main session reruns the checks and the two named mutations, then report, tag and push with no fifth round (my recommendation); (2) fix and run a fifth round; (3) close S0 now and carry the 7 into S1's first step. Also proposed: amend design/003 so later milestones do not repeat this (after round 2, gaps in tests that fix steps added are fixed and checked by mutation without a further round). S0 is not tagged and `spinext` is not pushed.
- 2026-12-12: the round 4 control reviewer also read the sort documents. Both of its points were right and are fixed in `637b773`: the survey's "24% to 27%" is 22% to 27%; design/004's second version is now two ordered steps (threadgroup ranking, then look-back with Decoupled Fallback), as the survey orders them. design/004 is still Draft, waiting for Josh.
- 2026-12-12: Josh answered "Option 1, and yes amend design/003". The run resumes. All 7 round 4 items are decided as fixes in the ledger and go in s0-f8. After the builder replies I rerun its Must pass, repeat the B23 and B24 mutations myself and see the tests fail, then close S0 (report, tag, push) with no fifth round. design/003's "Milestone review" now says that, from the second round on, a gap in a test that a fix step added is fixed and checked by mutation without another round; its Amendments section records why. This rule applies to S1 onward.
