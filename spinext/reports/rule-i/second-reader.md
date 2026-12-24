# Rule I: the second reader's report (step r0)

Read: `text.patch` applied to a copy of `SPEC.md` and `COUNTERS.md`.
Nothing was built or run from the project; my scripts are standalone
Python. **[P]** a figure my scripts printed, **[A]** an argument on
paper, **[R]** read, **[I]** inferred.

## Verdict

**The rule text is right and may be shown to the owner**, once the five
must-fix items below are in. None changes an integer. I wrote a
rasterizer from the text before opening `cases.md`'s answers, the check
script or the study: all 26 cases agree. R36's bound of 132/8192 holds;
it is also looser than it needs to be (item 1), and that decides whether
three protected places change at all.

## Must fix before the owner sees it

**1. R36's constant: 129 need not be raised. Decide first, then ask.**
The largest error one segment can cause in a pixel, floors included, is
exactly 128/8192 px² (section 3). So 132 is true but loose, today's 129
stays true, and 128 is the exact figure. Raising it loosens a protected
test (`accuracy.rs`, `clips.rs`) for no reason but a shorter proof.
Pick: keep 129. Then R36's formula, its 4.02 and 4.52, and both test
files stay as they are, and only the derivation changes. Last sentences
of step 4, from "The floors of R25", would become:

> The floors of R25 change V/2048 − ∫_P w' by less than 1/2048 =
> 4/8192 px² for a band piece that crosses a column line of P, and by
> nothing for any other (R31). The two do not reach their largest values
> together: their sum is at most 128/8192 px². In doubled square
> subpixels (2048 to a pixel) the exact share of P is monotone in each
> end's x, so the first term is largest when both ends move by half a
> subpixel to the same side; it is then at most h, and at most 1024/w.
> For h ≤ 31 the sum is below 31 + 1; for w ≥ 65 it is below 16 + 1;
> for h = 32 and w ≤ 64 all cases (xl mod 32, w, side) were computed
> exactly and none is above 32. 32/2048 = 128/8192. A segment that does
> not meet the closed square of P adds neither term: [as drafted]. So
> each segment counted by n_c adds at most 128/8192 px², which the bound
> rounds up to 129.

If 132 is kept instead, `for-owner.md` should say that it is a choice.

**2. R47 item 2 leaves the patch** (section 5). With it go the bullet
"R47 item 2" and the item "R47 item 2 is needed by ..." of
`for-owner.md`, and "R47 item 2" in `files.md`'s first row.

**3. Case 23 is not a legal input.** Its x1 = 2,093,348 is beyond R7's
2^20, so a renderer must refuse it, and design/034 wants the cases
stored as fixtures. Replace by the same piece moved 32,768 pixels left:

> **23. ...** (−1048576, 0)→(1044772, 1). h = 1, w = 2,093,348,
> p = −32,768, r = 32,650, q = p + 1022 = −31,746.

The other figures of the case hold with every i less 32,768 (P2) [P].

**4. `for-owner.md`: "its worst pixel is no better" says too little.**
The progress entry for the study gives the worst error on random
polygons as 6.8 levels before and 8.3 after; the draft SPEC text says
8.22. Proposed:

> Against the true area the new rule is closer on average in every set
> measured. It is not closer at every pixel, and on random polygons its
> worst pixel was worse: 8.2 of the 255 steps off, where today's rule
> was 6.8 off.

In the same file, "Nothing by eye" is a prediction, since no one has
looked. Write "Probably nothing by eye; no one has compared pictures
yet".

**5. `files.md` and `for-owner.md` are behind design/034.** It now
counts 16 rules and 3 examples, lists 21 test files, and has a row for
stored hashes; it no longer lists example 9.9 and does list 9.1 and 9.3.
Delete the bullet on 9.9 in `for-owner.md`. In `files.md`: 17 becomes
16; "19" becomes 21; and add the files of section 4 below.

## Should fix

- **R26, informative.** "it is all that the band piece adds to V(i, j),
  whatever q is" can be read as leave to choose q. Add: "q is not free:
  the raster value (R29) and equality of rasters (R30) depend on it;
  coverage does not."
- **R8 and R35** have lines of about 100 and 80 characters; reflow.
- **R36, "Observed".** The study's 718,500 pixels, 8.22 and 0.966 have
  no source in the repository that I could find [R]. Leave the marked
  gap, drop the last sentence, or name a source.
- **`for-owner.md`**, "Two shapes sharing an edge leave no gap": add "as
  today, when the edge is the same segment in both" (P4's caveat).

## 1. Cases from the text alone

26 of 26 agree: every contribution listed, cuts, p, q, r, V and
coverage, and for cases 21 to 23 the counts (153; 32; 64,394, with 510
pairs (0, −1) before q) and the end columns [P]. Example 9.2 reads
84, 94, 11 and 104, 207, 193, 107, 17; example 9.3 is unchanged [P].

**Choices the text left open.** None that changes a raster value:

- the order in which contributions are added, and whether pairs (0, 0)
  are emitted (settled by P1 and R29);
- how band pieces are found, and the integer width (both said to be
  free);
- whether q is free (the wording above; the rule itself fixes it);
- what an input beyond R7 gives, which only case 23 raises.

## 2. Comparisons

- **Exact area, rationals** [P]: 3,917 segments, 44,475 band pieces,
  426,907 pixels; negative coordinates, R7's extremes, h = 1, ties and
  ends on grid lines among them. Every claim of R24 to R26, R28, R31 and
  R34 I could state as a test held: 0 ≤ T ≤ 64·h; T ≥ 1 from q on and
  ≤ 1 before it; |area| ≤ 2047; q ≤ r − 1 where p < r; (0, 0) outside
  p to r − 1; less than one from the piece's exact area where it crosses
  a column line and equal to it elsewhere. P2 and P4 held on 2,856.
- **The study's code** [R]: `rule_i.rs` (`band_pieces`, `k`, `t`, `q`,
  `contributions`) says what the text says; `check_cases.py`'s
  transcription of it is faithful, and its run passes. The clause
  "i = r" never decided q there.
- **`fixtures/raster.json`** [P]: today's rule, written by me from the
  old text, equals all 171 cases; under the new text 128 change. This
  confirms the study's figure independently.
- **Both rules against the exact area** [P], random triangles, 104,548
  pixels: mean error 0.69 levels against 0.85 today; farther than today
  at 14,199 pixels; largest change 7 levels.

## 3. The proofs

- **"i = r" implied**: sound [A].
- **R35**: sound [A]; V = 2048·w at all 324,106 pixels that no segment
  enters, on 2,942 random polygons [P].
- **P1 to P4**: sound [A]. P1, P3 and P4 (split along a chord) held on
  the same 2,942 polygons [P].
- **R8's ranges**: each checked [A]. A bias of 2047 still fits the piece
  key's 12 area bits: 2·2047 = 4094 ≤ 4095.
- **"A fully covered pixel ... has V = ±2048" (R31)**: true, though it
  looks doubtful where band pieces cancel inside the pixel. Pieces that
  cancel lie on one line, so their floors drop the same fraction [A].
- **R36, 132/8192 a segment**: the derivation is sound [A]. No
  counter-example exists. The largest error found is **32/2048 =
  128/8192 px²** [P], for example (17, −18)→(61, 158) at pixel (0, 0),
  where both row cuts are ties. All positions with h = 32 and w ≤ 64
  were tried with both ends moved by a full half; the rest is the
  argument in item 1. A floor's gain of nearly 4/8192 is always paid for
  by the part of the piece that lies outside the pixel.
- **R36 on whole triangles** [P]: 328,422 pixels; largest error 6.78
  levels; largest ratio to the bound 0.9662. With one segment the ratio
  cannot pass 0.973, which explains the study's 0.966.

## 4. `files.md` against the tree

**Sampled and right:** `raster.json` (128 of 171); the case counts of
the other three fixture files (52, 23, 38); 729 and 40 goldens and 19
pictures; `corpus-exceptions.txt` lines 75 and 76; the lines given in
`accuracy.rs` and `clips.rs`; `layout.rs` 620, 621, 775; the five hashes
of `image_sources/mod.rs`; `model_narrow_coverage.rs`; `gpu_render.rs`
163 to 166; `demo/clip.rs`; `counters.rs` and `model.rs`;
`gpu_trace_sites.rs` and `flat.rs`; 41 test files that name pieces. I
did not check the counts marked [M] other than the 128.

**Missing:**

| File | What |
|---|---|
| `spinext-timing/tests/demo_second_checked.rs` | 14 stored frame hashes of a scene with slanted strokes. They very likely change [I]; new values need a run. `files.md` does not name it, neither as changed nor among the timing tests it cleared. design/034 has this row |
| `spinext-metal/tests/gpu_early.rs`, `spinext-timing/tests/gpu_flush_overlap_rows.rs` | comments with today's piece counts; design/034 has them |
| `spinext-cpu/tests/conformance.rs`, about line 190 | a comment deriving a fault's margin from R36 ("about 4.5 levels", "12.6", "40.7"). It changes only if the constant does |

The other way round, design/034's table lacks three files that
`files.md` found: `model_narrow_coverage.rs`, `gpu_render.rs`'s comment
and `demo/clip.rs`'s test. By its own rule they join the owner's list.

## 5. R47 item 2 out of this patch

Until step t2 every renderer can give a raster value, so item 2 as it
stands in `SPEC.md` stays true and nothing else in the rule depends on
the new sentence. I removed that one hunk and applied the rest: it
applies cleanly and differs in those lines only [P]. Besides must-fix
2, the patch should be made again so its line numbers are exact.
`COUNTERS.md` is untouched.

**What t2 then has to carry, beyond item 2.** design/034 names item 2
alone; the same need reaches further:

- **R47 items 3, 4 and 6** also speak of raster values. Items 3 and 4
  can be compared by coverage. Item 6 (P4's sum) cannot: coverages do
  not add. Say that for such a renderer item 6 follows from item 2,
  since `cpu` is tested for it.
- **R11 and R30** define a raster by its raster value. R30 needs a
  sentence such as "An implementation may keep, in place of the raster
  value, the coverage it gives under the raster's fill rule: every
  output depends on the raster through that coverage only."
- **Item 2's wording**: "every pixel of the raster's grid" is an
  infinite set. Write "every pixel of the prepared bounding box, and 0
  outside it" for closed fills, and say what is compared for a prepared
  fill that is not closed.
- **Code**: the contract of `Renderer::raster_value` (a new error);
  checks 2 to 4 and 6 in the testkit's `conformance/rasters.rs`; and its
  other callers there, `flat.rs`, `flat_checked.rs`, `flat_renderer.rs`
  and `intermediates.rs`.
