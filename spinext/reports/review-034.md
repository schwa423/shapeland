# Review of design/034 (building per-tile and its coverage rule)

Reviewed: `design/034-spinext-per-tile-build.md` as committed at `bda25ef2` (Draft), by
`spinext/steps/r034.md`, against design/023, D-84, D-109, D-112, D-122, D-138 to D-140, D-142,
D-148, D-151, D-153, the reports it cites, the study (`spinext-pt1`, `2534e33e`), the probe
(`spinext-pt0`, `1015ff8e`) and the crates of `spinext`. Reading only: nothing was built or run. Marks:
[R] read at the place cited; [M] measured in the report named; [C] worked by hand here; [I] inferred.
"Line n" is the design's; crate paths are under `spinext/crates/`.

## (a) Verdict

**The course is right: rule first, in one merge, then per-tile on the new rule only. Not ready to put
before the owner as written; one revision is enough.** Nothing found speaks against D-151. The
faults: section 1's list, which is what he approves, misses protected files; section 7 breaks a rule
of his (D-84) without saying so; section 6 counts four things as landed that are not on `spinext`; and
the comparison, by its own rule, would keep the old path as the default on two rows already measured.

9 must-fix, 12 should-fix.

## (b) Must fix

### M1. Protected files missing from section 1 (lines 89-100, 402-406)

| File | What is pinned | Certain? |
|---|---|---|
| `spinext-metal/tests/image_sources/mod.rs` (used by `image_source.rs`) | `PLAIN`: the hash of the generated source of `composite`, `place`, `rasterize`, `flat` and `xform.metal`. **Came after the study's base.** | **Yes, all five values.** `rasterize.metal` changes with the emit. The other four change too if `PIECE_AREA_BIAS` goes from 2016 to 2047, since the constant is in the header every file gets (`spinext-core/src/layout.rs` 621, 671; `spinext-metal/src/msl.rs` 885-895) |
| `spinext-timing/tests/demo_second_checked.rs` | `RECORDED_KEPT_1` and `_2`: 14 stored frame hashes (5 distinct) of a scene with curves and slanted strokes. A golden outside `goldens/`; `gpu_demo_second_checked.rs` names it as its pin | Nearly: any one changed pixel changes a hash. The study did not run `spinext-timing` |
| `spinext-metal/src/model/rasterize.rs`, unit tests | `example_9_2_pieces_in_parameter_order`: today's six pieces of example 9.2, value by value | Yes |
| `spinext-metal/src/raster.rs`, unit test `piece_bound_bounds_the_pieces` | that the bound is *exact* for more than 4,000 of 5,000 segments, and (3, 2) for a diagonal; both use `count_pieces`, whose meaning changes | To be checked in r4, and it must be on the list to be editable |

So the last row of the table is 23 files, not 19, if all four stand. Two more pin nothing exactly
but state today's piece counts in a comment (`gpu_early.rs` 98, `gpu_flush_overlap_rows.rs` 417):
name them as "comment only". `gpu_bounded_loops.rs`,
`model_narrow_coverage.rs`, `model_flat.rs`, `timeline_early.rs`, and the content hashes of
`multiapp.rs` and `textpage.rs` were read and pin nothing the rule changes.

Consequence for section 6 and t7: "composite's generated source must keep its hash" cannot mean
today's hash. Say: the hash as r4 leaves it. Or r4 keeps the shared header unchanged, by giving the
new bias a name of its own in `rasterize.metal` only; then four hashes stand. That is the better way.

### M2. The rules and examples listed are not the ones that change (lines 91, 400)

- **Example 9.9 needs no change**: one pixel, coverages given as 128, no edge [R, `SPEC.md` 1123].
- **Examples 9.1 and 9.3 do**: 9.1 derives its contribution from "no cuts", "one piece" and
  px = ⌊192/64⌋; 9.3 from "px = 3, la = lb = 16" [R, 931-937, 999-1001]. Values stay, text goes. As
  written the approval does not cover them.
- **R47 item 2 does not belong to the rule.** Raster value equality stands under rule I. What
  loosens it is a per-tile raster having no such value (OQ-55). r5 would relax the specification
  weeks before anything needs it. Move it to the step that adds `Error::Unsupported` (t2).

### M3. Section 7 breaks D-84, and the owner is not told (lines 229-232)

D-84: dispatches a batch are a fixed number, and "nothing else may make dispatch count depend on the
number of fills, paths or segments". ⌈s / 4,096⌉ − 1 extra dispatches depend on the segments of the
largest fill. Cases by hand [C], with the measured 5.9 us an idle indirect dispatch (M4):

| Chain | Extra dispatches | Idle cost |
|---|---|---|
| Fills of at most 4,096 segments | 0 | 0 |
| One fill of 40,960, thousands of small ones | 9 | 0.05 ms, though no slot holds over 4,096 |
| One fill of 2^20 (R7's limit) | 255 | 1.5 ms (2.6 at the design's 10 us) |
| Paris | not 0: nine shapes hold 61,026 of the segments made again on `remake` (`per-tile-pieces-count.md`), 6,800 on average, so at least one is over 4,096; the deepest slot holds 315 records | a few in each chain with such a shape, always idle |

"None for small fills" is true, but a chain takes the cost of its largest fill.

**A form with a fixed count exists** [I, not built]: the list of slots gets one item for each 4,096
records of a slot. All items run in the *one* coverage dispatch; an item of a crowded slot adds its
256 sums to scratch with atomic adds (sums do not depend on order, P1) in place of writing bytes. One
further dispatch turns the scratch of crowded slots into bytes. Two dispatches always, no OQ-93. The
scratch is bounded by the chain's record capacity / 4,096 blocks of 1 KB; state it. Either take this
form or ask for an exception to D-84 by name in Q4.

Also say why 4,096 at all. Today's composite loops over a tile's keys without a limit
(`composite.metal` 393). If the reason is macOS stopping slow work, splitting a slot over dispatches
of one command buffer may not help [I].

### M4. The 10 us is wrong, and with it t6 fails its own test (lines 227-228, 318, 339, 383, 417)

"An idle dispatch's cost: not known" is not so. `spinext/reports/dispatch-cost.md` [M]: 1.4 to 1.7
us for one that does nothing inside a real frame; 2.2 direct and **5.9 indirect** for one word of
work outside a frame. The merge passes take their size from the GPU, so 5.9 is the figure.

- At 10 us, five passes are 0.05 of 3.6 ms: **1.4%, over t6's limit of 1%**, a stop.
- At 5.9 us, 0.029 ms: 0.8%, under it with little room. Paris 2048 × 2048: 0.4%.

Use the measured figure and restate Q4. The pass counts are right [C]: Tiger 0; Paris 5; R7's most,
(2^20 + 2^16) / 2,048 = 544 runs, 10.

### M5. A long tile is sorted but not drawn; what a merge pass works on is not said (lines 223-228)

- **The blend.** The probe's blend also stops after 2,048 keys (`per_tile.metal` 1208, `step <
  PT_MAX_RUN`) [R]. Section 7 lifts the limit of the sort only. Add: the blend loops to the list's
  end, as composite does.
- **Which buffer.** Passes go back and forth between two key buffers, so the store doubles. A tile
  of 3 runs is done after 2 of 5 passes, and the blend must know which buffer holds it. State the
  second buffer, its bytes, and the rule (for example: every flagged tile is copied through).
- **Which threads.** "A thread a key" over flagged tiles only needs a list or a prefix sum over
  those tiles, one or two more fixed dispatches. Count them.
- **A fill split over chains** (line 176: a shape too large for a chain is split). Its slots then
  have records in two chains, so neither can finish coverage or kinds: sums and carries must live
  across chains. This is a harder case than the crowded slot and is not designed. Either size one
  chain to hold R7's largest fill, and say what that takes in memory, or design it.

### M6. By section 9's rule the old path stays the default on rows already measured (lines 263-273)

Pans that leave the guard, `frame_wall`, per-tile over present
(`spinext/reports/data/pt0t-pan/compare.tsv`) [M, all marked drift]:

| | CPU prepares | GPU places |
|---|---|---|
| Tiger 1280 × 800 | 1.125 [1.115, 1.131] | **1.062 [1.043, 1.076]** |
| Tiger 2048 × 2048 | 1.131 [1.082, 1.158] | **1.092 [1.061, 1.115]** |
| Paris 1280 × 800 | 1.239 [1.209, 1.254] | 1.009 [0.978, 1.032] |
| Paris 2048 × 2048 | 1.069 [1.051, 1.087] | 0.934 [0.919, 0.943] |

Q5's fix keeps *prepared* segments. It does nothing for the two placed Tiger rows, whose whole
interval is above 1.03. If they repeat, per-tile does not become the default, over 0.05 and 0.18 ms.
The owner should decide that now, before the run: a fix for placed shapes too, these rows reported
and not judged, or the outcome accepted.

Line 272 also misquotes: prepared rows read 1.07 to 1.24; 1.01 is a placed row. And "a cause outside
the path" is not right: trimming is per-tile's, and the present path makes 0 or 1 shape again.

### M7. Section 6 lists as gained what is not on `spinext`, one item against a decision (lines 201-216, 320)

| Row | State [R] |
|---|---|
| Frame slots (design/025) | only the CPU model (f1) is merged. D-122: the renderer's part waits, "**and Josh is asked again before f2**". t3's "a set a render" and t8's "design/025's cases" build it for per-tile without asking |
| Shared levels (design/027, 032) | on `spinext-sl`; merges if its timing passes (D-148) |
| Failure recovery (design/030) | on `spinext-gf`, in test |
| Fewer CPU maps, shapes sent while placing (design/033) | on `spinext-stream` |

Give the table a column "on `spinext`?", make each of t5 and t8 depend on the merge it needs, and ask
the f2 question or keep today's two sets a renderer.

### M8. t4 cannot pass where it stands (lines 316, 185-187, 169)

t4 must show section 5's ratios on the twelve zoom rows, but depends on t2 only. Those rows need the
frame part (t3), and eight of the twelve are placed rows with trimming (t5). The ratio check belongs
to t5; t4 can check the four `bench` rows once t3 is in, and the replay of the probe's log.

Line 169 says nine of the twelve rows are placed. It is eight: `bench-second` and `crossing-back-in`
(`per-tile-pieces-count.md`, last table).

### M9. D-153 is not taken in; r0 cannot do what it promises (lines 41, 98, 307, 309, 409)

- D-153 (committed before this draft) approves the exception for `M-A-trimmed.svg` **if our pixels
  are at least as close to the exact shape as resvg's**. The design still says it is asked
  separately and not covered. Put that comparison in r2's must-pass, with "back to the owner if not".
- r0 has "no code", yet its table is to have *final* counts, including the image goldens (40) and
  image fixtures (38), marked [N]. The study has no images and is based before them. Those counts
  need rule I run on today's tree. So: r0 the text, with counts "expected"; r2 the final table; the
  owner's word at r5 is on r2's table.

## (c) Should fix

- **S1. The checks on goldens can miss a shared misreading** (lines 107-120). Check 2 allows about 4
  levels a segment, so a floor taken as a rounding, a row cut that breaks ties the other way, or a
  floor on T in place of K all pass it; check 1 passes if both writers read alike; checks 3 to 5 do
  not look at the rule. What closes it is a check of the *text's integers* against rationals, not of
  the picture: for each band piece of a fixture and each column line, 0 ≤ exact doubled area − (sum
  of T) < 1, and each row cut equal to the exact crossing rounded half up. The study has the first
  as a test (`area_is_within_one_floor_of_exact`, `spinext-cpu/tests/rule_i.rs` 721). Run it on the
  prototype's own output, and store r0's 20 hand cases, ties and negative coordinates included, as
  fixtures worked by neither writer.
- **S2.** Check 2 needs "where R36's condition holds": in a pixel where the winding takes three
  values, or two that are not consecutive, the bound does not apply. Check 3's "437 unchanged" is of
  `goldens.txt`; give a figure for the 40 image goldens after r2.
- **S3. The block bound row is mistaken** (lines 209, 416). The probe's `flat_blocks` starts from
  `PlacedBounds::pieces`, which is computed from the placement's matrix times the outline's extents
  (`spinext-core/src/flat.rs`, `piece_bound`) [R]. So it measures the *drawn* outline at any scale,
  above 1 too. Nothing must be scaled; keep the test and drop the worry from "Not known".
- **S4. Q5's figures** (line 387): 5.3 and 2.2 ms are from a smoke run; the judged run gives 2.6 ms
  at both sizes (`per-tile-pan-trimmed.md`), and the frame rises by 3.8 and 1.4 ms. In a long pan the
  fix removes less: 101,615 of 175,136 segments in the worst frame.
- **S5. Can the four changes hide a slowdown?** 1: no. 2: it goes to the owner, so not hidden, but
  equal GPU work and equal CPU time also fit a frame that *waits* longer, a real fault of early
  commits. Require `gpu_gap` and the closing buffer's time beside it, and say how the GPU is kept
  busy (the staged form drops the early commits it should judge). 3: the added rows have no computed
  capacity; compute text, typing and images before c1, or a small scene's fixed first size may break
  1.25 by itself. 4: M6.
- **S6. Rows missing.** The first frames of a scene: the pool is replaced up to 9 times, 1,449 MB
  copied, never timed, and OQ-94 leaves it open. The groups `first-heavy` and the side scroller exist
  and are not named. Peak memory while old and new pool both live (973 MB): report it.
- **S7. 1.75 beside 1.71.** D-140 excuses 1.71. t4 stops at 0.02 over the computed ratio, so 1.73;
  c1 then allows 1.75. Use 1.73 in both, or say why the slack.
- **S8. Gate minutes.** `spinext` takes a commit only after a full check, and recent ones took 37 and
  51 minutes (`PROGRESS.md`, 2026-12-23 10:18 and 11:53). t2 to t9 at 10 to 15 minutes each leave
  that out: too low by 3 to 4, or say they land in two or three batches. c1 at 180: the twelve zoom
  rows took 21 minutes a comparison, the pans 11, the image groups about 58; with text, typing,
  windows and multi-app, each twice, 250 to 350. "About 8 hours" is nearer 12.
- **S9. Sizes.** The rule's 3,000 lines look right (the study alone is 2,900). The per-tile model at
  2,000 looks low: today's model files for the same stages are about 4,200 lines [R]. The renderer
  at 5,500 against the probe's 3,700 is plausible.
- **S10. The setting.** An environment variable read by the *product* at creation lets a stray
  variable change a user's renderer. Keep it behind the test hooks. And until t7 and t8 land, say
  what `Path::PerTile` does with an image, a paint or a second render: an `Error`, never wrong pixels.
- **S11. What removal loses that he may not expect** (line 280). He asked for the old path to be
  aligned first; the design does that. Say plainly: r4 is about 900 lines and a gate for code that
  lives until c1; `raster_value()` on `metal`, and with it conformance check 2 there, goes for good;
  so does the only second GPU answer to compare a doubtful pixel with; and on a GPU with slow
  contended atomics (no phone is measured) nothing is left to fall back to but a tag that has to be
  brought over every later paint and recovery step.
- **S12. Other branches.** r5 regenerates goldens that arrived *before* it. A branch that merges
  *after* it (gradients, recovery, shared levels) may bring goldens made under the old rule. One
  line: such a branch takes `spinext` in first and makes its new goldens again.

## (d) Order of the tracks

- **Built twice?** Nothing in the rule-first order. If r4's hashes change for all five files, t7
  edits `image_sources/mod.rs` a second time; M1's separate constant avoids it.
- **Two rules on one commit?** No, if r5 is a merge commit that is never fast-forwarded; say
  `--no-ff`. The branch's intermediate states never reach `spinext`'s first parents.
- **A working default at every commit?** Yes: the sort-based path is the default from r5 to c1.
- **t1 has no home.** It starts "on the rule's branch", but r5 merges that branch, perhaps with t1
  half done, and the approval names r1 to r4 only. Give it a branch of its own off r2.

## (e) Q1 to Q6

| | Pick | Agree? | Why |
|---|---|---|---|
| Q1 | (a) model at once, kernels after | **Yes** | the model needs only `cpu` under the new rule; on its own branch (section d) |
| Q2 | (a) four changes | **Yes, after M6, S5, S7** | without a decision on the placed Tiger rows the outcome is known today |
| Q3 | (a) removed, with a tag | **Yes** | parked is the worst of the three, as the design says. Tell him S11, and let him decide after c1, as D-151 has it: here it should be a leaning, not an approval |
| Q4 | (a) merge passes | **Yes for keys, no for slots as designed** | about 0.03 ms on Paris at the measured cost. The question is silent on crowded slots, where D-84 is broken (M3) |
| Q5 | (a) keep prepared segments | **Yes, as half a fix** | cheap (1.5 MB), but it does not touch placed shapes (M6), and its figures need S4 |
| Q6 | (a) v0 and v1 after t2 | **Yes** | D-128 waits for the per-tile decision, which D-151 gave; the scan it describes is then the right one |

## (f) One sitting?

Not quite: 418 dense lines and about 60 figures. He needs the summary, section 1's table, sections 3,
7 and 9, the questions and the approval. To cut:

- "What approval covers" repeats section 1's list of files; point to the table instead (two lists
  already disagree with the crates in the same places).
- Section 8's bullets on OQ-61, OQ-62 and OQ-69; section 5's page bits and OQ-84; section 10's
  reasons: move to an appendix for the builders.
- The step table can go after the approval, as the builders' part. He needs the order and the total.
- Three sentences he should not have to look for: what changes on screen (at most 7 levels on 0.2%
  of the goldens' pixels), what he is asked again (r5, the default, removal), and what is not known.

## (g) Checked and found right

- Goldens 729 + 729, fixtures 171, 52 and 23, pictures 19 [R]. 292 of 729, 59,301 pixels and 14 of 19
  were not recounted.
- 0.79 to 0.995 and 0.81 to 0.91; 0.51 to 1.14, 1.71, 1.31; 1,449 and 973 MB; 1.25 to 1.47 and 1.6 to
  8.1 blocks reserved; 17 to 50% more slots for Q5 (b): as their reports have them.
- 465 minutes, 17 steps and 13 test steps add up; 2^19 blocks of 256 bytes are 128 MiB.
- Rule I needs no 64-bit integer (design/023 section 1); the check of kernel source in t2, t3 and t6
  is the right way to keep it so.
- The answer to OQ-55 (a raster's bytes against `cpu`'s raster value through R32 or R33) is sound.

## (h) Not checked

- The 60 tests one by one: the study names no list, and nothing was run here.
- Whether the four files of M1 are the whole of what is missing: found by a search for piece values,
  walks, stored hashes and example numbers. r2 and r4 should run every crate's tests, not the 13
  targets of the study, before the list is called final.
