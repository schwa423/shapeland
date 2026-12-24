# Review of design/032 (sharing across detail levels with nothing asked of the caller)

Reviewed: `design/032-spinext-shared-levels-auto.md` at `b522d9b` (In review, 249 lines), against
`spinext/steps/d032.md`, D-121, OQ-63, design/009, 027 and 031, `review-027.md`, `shared-levels.md`
with its table `data/sl3-bench/compare.tsv`, PF3 (`second-loop-profile-2.md`), and the code of
`spinext-sl` at `cab3b83`. Reading only; nothing built, tested or timed. Marks: [R] read, lines on
`spinext-sl` under `spinext/crates/`; [M] measured, committed; [C] counted or computed here; [I]
inferred here. A bare line number is the design's.

## Verdict

**Two must-fix, eight should-fix, seven small. It can go to the owner once the two are fixed; both
are changes of a few sentences.** The idea is sound: the mark is exact and cannot be forged, the bit
table only orders searches, and the cap cannot retire a flat the frame uses. One path to a different
pixel exists, through a flat accepted from another level (M1). The acceptance rule would let the form
pass without having been judged (M2).

## Must fix

### M1. A marked flat made for another level is handed out with that level, not the frame's (96, 101, 102, 219)

- Line 96 says every figure handed out carries the frame's level. The rule under it (101) writes the
  level only on a hit in the shared map. Line 102 accepts a fresh marked witness of another level and
  does not say what figures it returns.
- In the code, a fresh witness's figures go out as they are (`push`), and a second request in the
  same frame returns the pending upload's own (`find`) [R, `spinext-retain/src/layer.rs` 187-219].
- `place_figures` then compares the norm with the wrong level [R, `spinext-core/src/flat.rs`
  770-775]. Two failures:
  - **Witness level below the frame's norm:** G2 refuses a fill it accepts today. The demo then
    prepares it by R19 [R, `spinext-timing/src/demo/frame.rs` 1203-1230], whose pixels are not
    R19b's. The next frame at a new level finds it in the shared map and places it, so the same view
    draws differently by history (R46).
  - **Witness level above the frame's:** G2 accepts a norm that today is refused.
- design/031 brings this about: the lender makes level l/4, the zoom jumps inward instead, and lines
  185-186 let the ready result through. design/031 section 2 names this very change of pixels.
- The test at 219 would not catch it: it asks that the witness is accepted, not what comes back.

Text for 101: "Every figure the entry returns for a marked flat, from the shared map, from the
frame's pending uploads or fresh from `make`, has `level` set to the frame's." For 219: "a marked
witness made at a level below and above the frame's: the figures of its first request, of a second
in the same frame and of a later frame all carry the frame's level, and G2 refuses and accepts as for
a fresh flattening." Mutation to catch: the level written only on a shared-map hit.

### M2. "Its timing met its targets", and an acceptance rule that an unjudged row passes (9, 44-45, 205-212)

- The first sentence says the timing met its targets. The report says the rows `out-seen` and
  `out-cold` got the verdict `drift`, are not judged, and that the first "decides the design" [M].
  design/027 calls its rows false if "not established". The established row, `in-cold`, saved 9.6 ms
  where 11 to 17 was predicted, above its stop of 5. Lines 59-60 say part of this; the Summary, which
  the owner reads first, does not. The savings are far outside the limits, so the outcome is hardly
  in doubt [I]; the statement is still ahead of its evidence, and D-121 lets an amendment go forward
  only if the targets are met.
- The same verdict breaks the design's own gate. Lines 205 and 211 end the form only on "slower,
  established and repeated". A row that reads `drift` is never judged (design/009, D-45), so it can
  never be slower. In the last run that was two of Paris's four rows. D-121 asks for "no slower ...
  by a judged comparison".

Text for 9: "its timing is far inside its limits on every row, but two of the three rows are not yet
judged (the machine drifted) and are timed again." Text after 211: "Every row of `shared-levels` must
be judged: a row that reads `drift` is timed again until it is. The form is accepted when all are
judged and none is slower." Say too that the owner's approval waits for, or is subject to, the second
timing of `out-seen`.

## Should fix

- **S1. `Flats::request_flat` is not mentioned, and what an old-style caller loses is not said
  (18-19, 95).** The layer keeps two entries. `request_flat` takes a closure that returns a
  `FlatPath` and wraps it by `CheckedFlat::new` itself [R, `layer.rs` 102-112], so its paths are
  never shared, whatever the caller does. Say: "A caller of `request_flat`, or one that keeps
  `CheckedFlat::new(flatten(..))`, gets correct pixels and none of the gain, with no sign of it but
  `flats_shared` at 0. Both docs say so and name the constructor."
- **S2. The form nearest to Josh's words is not among the alternatives (18, 233).** "By itself, at
  first flattening" would be an entry where the layer flattens: `request_path(id, &Path, rule)`.
  Then no caller can use the wrong line. The pick is defensible (design/031 must hand over flats made
  on another thread, and errors stay in the caller's closure), but the owner should see the choice.
  A thin entry of this kind over the marked constructor is also possible beside the present one.
- **S3. design/031 section 3 breaks for a curve-free fill replaced under its id (181-187).** There a
  changed scene calls `drop_ahead`, and a test asks that the new outline shows at the crossing. A
  curve-free flat uploaded ahead is shared at once, so `drop_ahead` does not remove it and the old
  outline stays until `clear`. The amendment covers section 2 only. Add: "a changed scene also
  retires the shared flats (setting off, then on), or gives the changed fill a new id."
- **S4. With sharing on by default, "a path id names one content until `clear`" is every caller's
  contract (151).** It now appears only as a reason to switch off. A caller that reuses ids and swaps
  the one line draws old outlines with no error. State it as the entry's contract, among the
  amendments, and in Q6's "Gives up" column.
- **S5. The bases of a2 and a3 (196, 197, 220).** (a) `spinext` is 65 commits ahead of the branch in
  these crates [C]. If a2 is built after a merge, a3 measures the merge as well. Say: "as built and a2
  are built from the same `spinext`; if one is merged in, both get it." (b) "Equal to as built" cannot
  be a test, since a2 removes that form. The tests on the branch compare the setting on with off, and
  counts with a model [R, `spinext-timing/tests/demo_second_shared.rs` 400-560, 820]. Name those, and
  a comparison of the two builds' check items for the rest.
- **S6. A wrong cell in the table of ways (120, 121).** "Near nothing: the new level's map is empty" is
  not how the layer works. At a new level a request searches the map of the level being left, whose
  keys carry the old level, to its full depth [R, `layer.rs` 761-764]; PF3 has 5.5 ms for this at the
  crossing. The cell is up to 3.3 ms, and row three pays it too. The pick is unchanged, and looks
  better.
- **S7. What approval adopts from design/027 (166-187, 244).** D-121 leaves design/027 not approved as
  written. This design builds on its map, cap, counters, group and its amendments to design/017.
  Say in "Covers": "the parts of design/027 that section 6 lists as unchanged, and its amendments to
  design/017 and design/018, as changed here."
- **S8. The tests on the branch that change (160-165, 219-220).** Section 6 counts code only. Beside
  `place_shared`'s cases, `a_path_is_curve_free_without_quad_or_cubic`, `the_loaders_mark_every_fill`,
  `bench_scenes_are_marked` and the unit test `a_clear_finds_the_curve_free_marks_again` go or move
  (their by-hand cases suit a0), and the models in `demo_second_shared.rs` and `shared_levels_common`
  use `SHARED_LEVEL`. In the layer's file the cases that rest on a layer being off at first need the
  setting turned off by hand. One row naming them is enough.

## Small

- 88: "about 45 places build one by literal": a search finds 18, in 14 files [C]. The argument stands.
- 36, 129: 1 in 30 is view A's figure. At view B the table is 2^18 bits and 5.6% set, 1 in 18; the
  rule allows 1 in 16 [C].
- 170: the bound omits the table's rebuild. The timed frame of `out-cold` grows from 14,752 to 35,876
  shared flats, so it rebuilds from 2^18 to 2^20 bits: one walk of the map, a few tenths of a
  millisecond at most [I]. Say it is sized once per commit, not once per doubling.
- 129: say that the bit comes from the product's high bits; the low bits of a multiply by a constant
  keep the pattern of ids that share a factor.
- 71: `CheckedFlat` derives `PartialEq` [R, `flat.rs` 958], so two witnesses of one flat now differ if
  one is marked. Say whether that is wanted.
- 152: a `RasterCache` made without a `Stage` builds its layer at the default [R, `frame.rs`
  533-540], so it would share. One unit test does this today, and pins no flat count [R]. Put the
  "off" in `RasterCache`'s default, not in `Stage`.
- 185: the closure sees a mark at the request, before the commit succeeds; design/031 feeds the mirror
  "with each commit's curve-free misses". A failed commit leaves the mirror stale, which costs only an
  ordinary miss. One clause.

## Checked and right

- **Pixels, M1 apart.** `flatten` reads the level in F1, in `curve_r` for the two curve commands and
  in the stored field [R, `flat.rs` 238-442]. `place_figures` reads it in G2 only. With the frame's
  level written in, G2 gives today's answer and today's error at any scale. A path refused for its
  size (over 2^20 segments) is refused alike at every level. Clipped fills never reach the flat map.
  A path with a curve can carry no mark: the one constructor that sets it sees every command, and a
  curve with its points on a line counts as a curve.
- **The stored record's level.** It is read back only by a test surface [R,
  `spinext-metal/src/flat.rs` 576-586]; the check of a placement against its flat does not compare it
  [R, `flat.rs` 1024-1043].
- **The bit table.** No way found to a clear bit for a shared path: bits are set where the shared map
  is filled (at commit, after every renderer call has succeeded, and in design/031 by
  `upload_ahead`), and the table is rebuilt or emptied where entries leave (the cap, setting off,
  `take_all_flats`, `forget_all`). An abandoned or failed frame fills neither. A stale set bit costs
  one search. A path held at a level from before the setting went on has a clear bit and is found in
  that level's map, as line 104 says. An id retired by the cap and used again gets its bit again.
- **The cap in mid-frame.** It cannot act there: it runs in `finish`, after the batch has been given
  to the renderer, and keeps every flat a placed miss names [R, `layer.rs` 546-549, 611-643]. A
  caller whose raster key lacks the level could have flats in view retired; that costs an upload.
- **Arithmetic.** 4.63 ms over 50,620 is 91 ns. 14,744 failing searches are 1.3 ms, 5,836 are 0.5,
  35,876 are 3.3. 2^20 bits are 128 KB, 3.4% set. The bit reads and about 500 collisions come to 0.15
  to 0.2 ms. The inserts' 2.2 ms is 3.1 by the share of paths. 0.5 ms is 2% of a zoom frame of 25.
  Lines out (170) agree with the branch's diff. Within one run's shares, the costs follow from their
  sources.
- **Speed.** Nothing found that makes a row 2% slower. The curved paths' work at a crossing is the
  same as in the form as built.
- **OQ-63** is answered in both parts. Refusing a claim from a file on trust is the right pick: a false
  one would draw wrong pixels, and finding the fact costs nothing where commands are read.
- **Length and reading.** One sitting. The Q1 to Q7 table serves the owner well.

## Would I build it?

Yes, after M1 and M2, and once `out-seen` is judged. It removes more than it adds, and the caller can
no longer sort wrongly. S2 is the one choice worth putting to Josh by name.
