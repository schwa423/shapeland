# 032 — Spinext: sharing across detail levels with nothing asked of the caller
Status: Approved (2026-12-23)
Answers: OQ-63. Amends design/027, design/018 section 3 and design/031
section 2, as "Amendments" says. No `SPEC.md` rule.

## Summary

**design/027 holds a path that has no curves once for all detail
levels. Its timed savings are far past its limits on every row, but two
of the three rows read "drift" (the machine moved) and are timed again.
As built, the caller must find those paths when a scene loads and ask
for them through a second call. Here the flattener notes, while it
flattens, that it met no curve; the note travels with the flattened
path in a form no caller can forge; the retention layer reads it and
keeps the path for every level. The caller sorts nothing. No pixel, no
kernel and no `SPEC.md` rule changes.**

- **What the caller writes:** `flats.request_path(id, &path, rule)`:
  the layer flattens, so no caller can pick a wrong line. A flat made
  elsewhere (design/031's thread) comes by `CheckedFlat::flatten` and
  `request_flat_checked`.
- **Old callers** (`request_flat`, or `CheckedFlat::new(flatten(..))`)
  get correct pixels and none of the gain, with no sign of it but
  `flats_shared` at 0. The docs of both say so and name the new entry.
- **Approval is subject to `out-seen`'s second verdict** (D-121).
- **Speed: predicted equal to the form as built** [reckoned, section
  6]. D-121 accepts this form only if no row is slower; the judging
  rule calls a row slower from 2% (design/009): 0.5 ms on a zoom frame.
- **The one hard part** is knowing, before searching, whether a path is
  shared. Searching both maps costs up to 1.3 ms a Paris zoom frame; a
  table of bits answers it for about 0.15 ms [reckoned, section 3].
- **Size** [reckoned from the branch's diff]: about 125 lines come and
  170 go, against `spinext-sl`; `spinext-core` gains a constructor.

| Question | Pick | Gives up |
|---|---|---|
| Q1. Where the fact lives | on the flattened path's witness, set only by the flattener | `spinext-core` is edited (no rule) |
| Q2. How one flat serves every level | the layer hands out its figures with the frame's level written in | the stored record keeps the level of its first flattening |
| Q3. A flat made for another level | accepted if marked, refused as today if not | nothing |
| Q4. A path from a file | room for a source type that cannot hold a curve; no claim taken on trust | ready-flattened files are not served (OQ-79) |
| Q5. What a curved path pays | one bit read; a second search for 1 curved path in 30 (view A) to 18 (view B) | a table of 128 KB on Paris |
| Q6. Always on | on by default in the layer; the demo's raster cache stays off | the bench shows it only after OQ-78; a path id must name one content until `clear` for every caller of the new line |
| Q7. The cap | 16 MB, as design/027; still an assumption | OQ-80 |
| Q8. Who flattens | the layer, in a new entry; the entry for ready flats stays | two entries on one route |

## Terms

**Curve-free path**: one with no `QuadTo` or `CubicTo` command.
**Witness**: a `CheckedFlat`, a flattened path with its checked
figures, which only `spinext-core` constructs (design/018 section 3).
**Mark**: a private bit of the witness, true for a curve-free path.
**As built**: branch `spinext-sl` at `cab3b83`. Figures:
[M] measured, [R] read (lines on `spinext-sl`, under `spinext/crates/`),
[C] counted, [I] inferred, "reckoned": worked out here, not measured.
Under `spinext/reports/`: "the report" is `shared-levels.md`, "the
review" `review-027.md`, "the second review" `review-032.md`, PF3
`second-loop-profile-2.md` (one run).

## Context

- As built, the demo finds the curve-free fills at load, asks for them
  by `request_flat_shared` at the level `f64::MAX`, and checks the level
  itself after placing [R, `spinext-timing/src/demo/frame.rs` 186-222,
  1190-1214; `spinext-retain/src/layer.rs` 155-183].
- The report: Paris 1280 × 800, `out-seen` 73.1 to 43.3 ms, `in-cold`
  42.2 to 32.6, `out-cold` 73.7 to 60.2 [M]; no row slower. Only
  `in-cold` is judged: 9.6 ms saved where 11 to 17 was predicted, past
  its limit of 5. The other two read "drift" and are timed again.

## Goals / Non-goals

Goals: one call that cannot be made wrongly; the frames, counts and
bytes of the form as built; no row slower; no test on `spinext`
edited. Non-goals: paths with some curves; a file format; any rule of
R19b.

## Design

### 1. Where the fact lives (Q1)

**Pick: on the witness.** `CheckedFlat` gains a private `every_level:
bool`, the constructor `CheckedFlat::flatten(path: &Path, rule, level)
-> Result<Self, Error>` and the reader `every_level(&self) -> bool`.

| | |
|---|---|
| How it is set | `flatten` already visits every command to count points [R, `spinext-core/src/flat.rs` 281-336]. Its body moves to a private function that also returns whether it met a `QuadTo` or `CubicTo`; `flatten` drops that answer. The constructor runs it, then `validate_flat`, and keeps the answer. `CheckedFlat::new(FlatPath)` keeps false: a flat of unknown origin counts as curved |
| Exact | by design/027 section 1, which the review could not break: a curve-free path's flat is the same at every finite level > 0 in every field but `level`, and `validate_flat` reads the level only to check and copy it [R, `flat.rs` 678, 735] |
| Not forgeable | The field is private, as the witness's figures are. design/027's guard (a curved path fails at `f64::MAX`) goes. The witness's derived equality includes the mark, which is wanted: the two kinds are held differently |
| Lost | **a public field of `FlatPath`** (18 places in 14 files build one by literal, most in tests that may not be edited [C, the second review]; any could claim it); **on the source `Path`**, alone or as well (its `commands` are public, so a stored fact could go stale) |

### 2. What the layer does with it (Q2, Q3, Q8)

**Conclusion: the layer flattens in a new entry, shares a marked upload
at commit, and hands out a marked flat's figures at the frame's level.**

| Part | Rule |
|---|---|
| The entry (Q8) | `Flats::request_path(id, &Path, rule)`: on a miss the layer runs `CheckedFlat::flatten` at the frame's level; else it is `request_flat_checked`, which stays for a witness made elsewhere. Both take one route, so a path pending from either is a hit for the other. About 15 lines; no cost in a frame |
| Holding | At commit a marked upload is held in the shared map, keyed by the path alone, as an upload at `f64::MAX` is as built |
| Serving | Every figure an entry returns for a marked flat, from the shared map, from the frame's pending uploads or fresh from `make`, has `level` set to the frame's: one store. They are what a fresh flattening would give (section 1), so the caller's `place_figures` applies R19b's G2 (refusing a transform above the level) as today, with today's error. The demo's `place_shared` goes |
| Another level (Q3) | A fresh witness whose level is not the frame's, bit for bit, is refused [R, `layer.rs` 119-133]. That stays for an unmarked one; a marked one is accepted, and served as above. With sharing off no witness counts as marked |
| The contract | A path id names one content until `clear` (today: until its level goes). A caller that reuses ids would draw old outlines with no error; it turns sharing off or gives changed content a new id |
| `request_flat` | wraps a bare `FlatPath` unmarked [R, `layer.rs` 102-112]: never shared |
| The stored record | keeps its first level. No kernel, row, raster key or timing item reads it, and a placement's check against its flat does not compare levels [R, `flat.rs` 1024-1043; the review (e)] |
| Other requests | Pending uploads are found by path, as today. A path already in a level's map stays there until that level goes |

### 3. One search a path (Q5)

**Conclusion: a table of bits tells the layer which map to search
first. A curved path pays a bit read, or a search on a collision.**

Paris, view A: 35,876 curve-free and 14,744 curved paths; view B:
14,752 and 5,836 [C, the review]. A search costs up to 90 ns: 4.63 ms
a zoom frame [M shares, I ms, PF3] over 50,620 paths, if it asks for
all. The table is reckoned from that; none of its ways has been timed.

| Way | Paris, each zoom frame | Paris, cold crossing to A | Tiger |
|---|---|---|---|
| Shared map first, then the level's: curved paths search twice | up to 1.3 ms (0.5 at B) | up to 1.3 ms | nothing: an empty shared map is skipped |
| Level's map first, then shared: curve-free paths search twice | up to 3.3 ms | up to 3.3 ms: the search goes through the map of the level being left [R, `layer.rs` 761-764] | nothing |
| Level's map first, shared paths copied into it at a level change | nothing | up to 3.3 ms and 1.3 ms of searches, 2.2 of inserts | nothing |
| **Bit table (pick)** | about 0.15 ms | about 0.15 ms, and one rebuild | one length test a request |

The first three are near or over the 2% that makes a row slower.
Tiger most likely has no curve-free fill [I, the review].

| The bit table | |
|---|---|
| What it is | A power of two of bits, at least 16 a shared flat (Paris, view A: 2^20 bits, 128 KB, 3.4% set; view B: 2^18, 5.6% [C]); none while nothing is shared. A path's bit is named by the high bits of its id times a fixed odd number (the low bits would keep the pattern of ids that share a factor); it is set when the flat becomes shared. Sized once a commit: `out-cold`'s timed frame rebuilds it once, a walk of the shared map, a few tenths of a ms at most [I] |
| Reading it | Clear: certainly not shared; search the level's map, then the pending uploads, as today. Set: search the shared map first; on a miss, go on as for a clear bit |
| It only orders searches | A set bit for an unshared path costs one failed search and changes no result. A clear bit for a shared path must never occur: the table is rebuilt from the shared map when outgrown and after the cap retires flats, and emptied with the map |
| What it replaces | the demo's mark, read at each raster miss as built [R, `frame.rs` 648-658] |

### 4. A path from a file (Q4, OQ-63)

**Pick: no claim is trusted and none is checked at a cost. Only a
constructor of `spinext-core` sets the mark.**

| What a file could bring | Worth | Here |
|---|---|---|
| A flag beside a path stored with command kinds | none: finding the fact is free | ignored |
| Points and subpath ends, no command kinds | OQ-63's compact file and cheaper import | **the room:** a lines-only source type in `spinext-core` and a marking constructor over it; true by the type. Built when a format is designed; the layer needs nothing more |
| The flattened form itself | import skips flattening | not served: the mark would rest on the file's word; a false one draws coarse curves when zoomed in (memory stays safe: the witness is still checked). OQ-79 |

### 5. The cap and the default (Q6, Q7)

| | Pick |
|---|---|
| Taken over as built | `Layer::set_shared_levels(Option<u64>)`, a cap in bytes or off; the cap's rule; the third sum of bytes; `flats_shared` [R, `layer.rs` 580-705] |
| The layer's default | **on, 16 MB.** A layer shares nothing until it is handed a marked witness, so no caller or test that exists today sees a count change. Off remains for a caller whose path ids do not name one content until `clear`, and for the bench |
| The demo's `RasterCache` | **off by default**, set where it builds its layer [R, `frame.rs` 533-540], so a cache made without a `Stage` is off too. The demo always asks by `request_path`, so a default of on would change `bench-second`'s crossing blocks and the tests that pin flat counts. The window and the `shared-levels` group turn it on (OQ-78) |
| The figure | 16 MB is still an assumption. Paris holds at most 5.92 MB [C, the review]; the report has not yet read the largest sum |

Lost: **no off state** (the bench needs one); **off everywhere** (a
new caller would have to know of the setting); **no cap** (design/027).

### 6. What stays, what goes, and the speed

| | Items |
|---|---|
| Unchanged from `spinext-sl` | the shared map and its sums; the cap's thinning; the setting and `flats_shared` on layer and stage; `take_all_flats`' order; the group `shared-levels`, its kinds, constant and checks |
| Goes | `request_flat_shared`, `SHARED_LEVEL`, its float test, two panics (layer, about 70 lines); `DemoScene::curve_free`, `curve_free_fills`, `place_shared`, the instances' marks, the branch in the miss closure (demo, about 100) |
| Comes | constructor, field, reader (core, about 30 lines); `request_path`, routing by the mark, the level written in, the marked exception, the bit table (layer, about 95) |
| Tests of the branch that go or move | `place_shared`'s cases; `a_path_is_curve_free_without_quad_or_cubic`, `the_loaders_mark_every_fill`, `bench_scenes_are_marked`, `a_clear_finds_the_curve_free_marks_again` (their by-hand cases suit a0); the models in `demo_second_shared.rs` and `shared_levels_common` that use `SHARED_LEVEL`; in the layer's file, cases that rest on a layer being off at first turn it off by hand |

A frame's work against as built [reckoned; nothing timed]: the same
flattening, uploads and tree searches. Gone, per raster miss: the
mark's read and an out-of-line call with a second norm. Come: a bit
read a request, a store a shared hit. Each is a few ns over at most
50,620 requests: under 0.3 ms either way on any row.

### Amendments

| Design | Change |
|---|---|
| 027 | Q5 and "G2 under S" go (no fixed level, no check on the caller's side); section 2's "The request" is section 2 here; the layer's default is on; section 5's "found once, at load" goes; "`spinext-core` is not edited" no longer holds; "Lent threads" is void (D-125) |
| 018 section 3 | The witness gains the mark and a second constructor; the refusal of another level gains "unless marked"; the contract on path ids (section 2) |
| 031 section 2 | The lender calls `CheckedFlat::flatten`, so each result says whether it is shared. The demo's miss closure sees each mark at the request and feeds the mirror of shared paths; a commit that fails leaves the mirror stale, which costs an ordinary miss. A marked result need not match the frame's level at handover. `upload_ahead` sets the bit for a marked flat |
| 031 section 3 | A curve-free flat uploaded ahead is shared at once, so `drop_ahead` does not remove it: a changed scene also retires the shared flats (setting off, then on) or gives the changed fill a new id |

## Steps

Tests first (their own agent), then the build; one mutation caught.

| Step | Does | Must pass |
|---|---|---|
| base | `spinext-sl` takes in current `spinext` (65 commits ahead in these crates [C, the second review]); this is "as built" for a2 and a3 | its own tests and checks, as before the merge |
| a0 | `spinext-core`: constructor, mark, reader | its new tests; every existing test unedited |
| a1 | `spinext-retain`: sections 2, 3, 5 | `flat_layer_shared.rs` revised; every test that exists on `spinext` unedited, the layer's default on |
| a2 | The demo: `request_path`, the removals, the cache's default | the branch's tests of the setting on against off, and of counts against a model [R, `spinext-timing/tests/demo_second_shared.rs` 400-560, 820], revised; the check items of the group equal between the base and a2, on `cpu`, `simd`, `metal` |
| a3 | `compare` base against a2, blocks `shared-levels,bench-second`, 16 a side; report | "Predictions" |

The base and a2 are built from the same `spinext`: if one takes in
more of it, both do, so that a3 measures this form and nothing else.

## Predictions

Against the form as built; Paris 1280 × 800, `frame_wall`.

| Row | As built | Predicted | False if |
|---|---|---|---|
| `out-seen`, `in-cold`, `out-cold` | 43.3, 32.6, 60.2 ms [M, the report] | no verdict | slower, established and repeated (D-66) |
| `zoom`; Tiger's rows; every `bench-second` block | | no verdict | the same |
| Bytes of every check frame | | equal | any difference |
| `paths_uploaded` of the timed frames | 14,744; about 5,840; about 35,860 [C, design/027] | equal | any difference |
| `flat_bytes_held`, `flats_shared` after each block | | equal | any difference |

Every row of `shared-levels` must be judged: one that reads "drift"
is timed again until it is. The form is accepted when all are judged
and none is slower. A slower row that repeats ends it, and design/027's
code is then not merged (D-121).

## Testing plan

| Step | Tests |
|---|---|
| a0 | the constructor's path, figures and errors equal `CheckedFlat::new(flatten(..))`'s over the corpus; the mark is true for the empty path, moves only and lines, false for any curve command (one with its points on a line included) and from `new` |
| a1 | `flat_layer_shared.rs`'s cases that do not name the second entry, with marked witnesses. New: both kinds through `request_path`, and a path pending from one entry asked through the other; figures handed out at three levels carry each frame's level and place as a fresh flattening does; a marked witness made at a level below and above the frame's: the figures of its first request, of a second in the same frame and of a later frame all carry the frame's level, G2 refuses and accepts as for a fresh flattening, and the frame's bytes equal those with a witness made at the frame's level (the mutation "level written only on a shared-map hit" must fail); an unmarked witness at another level refused; the layer against a model with no bit table, ids dense and scattered, through growth, the cap and a clear (the mutation "bit not set" must fail) |
| a2 | as its row of "Steps"; a fill replaced under its id shows its new outline after the setting goes off and on |

Tests on `spinext` that must change: none. Protected files: none.

## Portability notes

The mark is a fact of R19b's flattening on any backend; the maps and
bit table are layer policy; Forma is untouched. That 128 KB stays in a
near cache is assumed of this Mac, not checked for a phone [I].

## Alternatives considered

In each section. Also:

- **Only the entry that takes a witness** (the caller writes
  `CheckedFlat::flatten` in its closure): a caller can keep the old
  line and lose the gain unseen. Kept as the second entry.
- **Only `request_path`:** design/031 could not hand a ready flat over.
- **One tree keyed by the path alone for both kinds**: no bit table,
  but every level change walks and splits it.

## Open questions introduced

- **OQ-78.** When the demo's stages default to sharing on: the bench's
  crossing tables stop being comparable; tests that pin counts change.
- **OQ-79.** Whether a file may bring flattened paths marked on trust.
- **OQ-80.** The cap's figure; whether it should follow the view's size.

## Approval, and what is not known

- **Covers:** the steps, the amendments, the predictions and what ends
  the form; the parts of design/027 that section 6 lists as unchanged,
  and its amendments to design/017 and design/018, as changed here.
  Subject to `out-seen`'s second verdict. Not: the merge, the cache's
  default, a file format.
- **Not known:** what a search and a bit read cost alone (90 ns is one
  run's share over a count); the second timing of `out-seen` and
  `out-cold`; the largest shared sum; whether `zoom`'s frames ask for
  all 50,620 paths.
