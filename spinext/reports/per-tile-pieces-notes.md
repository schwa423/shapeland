# pt0q notes: large shapes as a grid of squares

Reading and arithmetic only; nothing built, run on the GPU or timed. The
counting program is commit 789a0ce5 on `spinext-pt0`, **never compiled or
run** (only parsed, by rustfmt). Marks: [K] read in the code; [T] from
pt0p's and pt0t's tables; [C] arithmetic on [T] or on geometry
(a small script, not kept); [S] a smoke timing; [I] judged, not
checked. Scene files were not read by any script.

Two forms. **A**: a raster a square, as the brief says. **B**: the shape
stays one raster; a small table (a *directory*) says where each square's
slots are, and squares are filled as frames need them.

## First: does anything kill it?

No. Pixels can be equal, and the outline need not be cut.
But **A cannot pass the brief's rule at 256 or 512**, by arithmetic: on
Tiger 2048 `crossing-back-in` the frame has 144 items, so 2% allows 146.
Its boxes cover 424,386 slots on the surface [T]; an undivided shape or a
square holds at most (s/16 + 1)² of them, so there are at least 1,469 items
at 256 and 390 at 512 [C]. (Leaving empty squares out could lower this, but
that row's shapes are placed by the GPU, so the CPU does not know which are
empty.) At 1,024 the bound is 101 and says nothing; there a shape that
spans a 1280 × 800 surface holds 1.02 times G's area on average, up to 1.54
[C], so little is left to gain at that size. B adds no items, so all three
sizes stay open for it. The absolute number is small (some 250 items): the
clause bites because Tiger has so few.

## 1. Pixels: equal

- **Winding from the left** [K]. A square's raster is today's trimming with
  the square in place of G: `cut_box` plus the clamps of `pt_enumerate`. A
  segment wholly left of the box adds its cover to the box's column 0; the
  records of a tile are whole segments, never cut, so R24's rounding is the
  same. Coordinates stay the shape's own, so `pt_cover` gets the same
  numbers for a tile whichever box it is in. pt0t tested exactly this:
  crossing each edge and corner, wholly left, both fill rules, negative
  coordinates, all twelve zoom frames, the planted fault caught.
- **Fill rules** work on the finished sum a pixel: nothing changes.
- **Translucent shapes, opacity** [K]. A's squares share no pixel, so one of
  them covers a pixel and the others give 0, and `pt_blend` skips a
  coverage of 0. Neighbours in z-order, in the same group: equal.
- **Group clips** [K]. `GroupClip` names one raster. A cannot divide a clip
  shape without changing the frame format; it would stay trimmed to G. B
  can.
- **Open outlines** (covers of a row do not sum to 0) [K]. Such a raster's
  last column stands for everything right of it, and `cut_box` keeps that
  flag: under A each square would paint the ones right of it. Only a row's
  last square may keep the flag, or open shapes stay undivided. (The
  counting program does the latter.) In B the last square stands for it.
- **Whole-pixel pans** move all squares alike. **Phase, zoom, rotation**
  change the key, so every shape is made again, as today; the squares are
  axis-aligned in the new pixel grid. They gain most there: only visible
  squares are made.
- **Not pixels, but work, A only** [K, C]: a surface tile that straddles two
  squares is solid for neither, so what lies under it is blended. At an
  offset off the 16-pixel grid that is 12% of a shape's tiles at 256, 6% at
  512, 3% at 1,024. B reads both slots through one raster and keeps the
  mark.

## 2. Figures there are now

| | s = 256 | 512 | 1,024 | G today |
|---|---|---|---|---|
| Area made for a shape that spans the surface, in surfaces, 1280 × 800: mean | 1.58 | 2.29 | 4.10 | 4.00 |
| The same, 2048 × 2048 | 1.26 | 1.56 | 2.25 | 4.00 |
| Squares visible of it: mean, most (1280 × 800) | 25, 30 | 9, 12 | 4, 6 | |
| The same, 2048 × 2048 | 81, 81 | 25, 25 | 9, 9 | |
| Pan of 1/12 surface a frame both ways: share of frames in which it gains a square, 1280 / 2048 | 0.57 / 0.89 | 0.31 / 0.55 | 0.16 / 0.30 | 1 in 6 to 7 |
| New tiles a frame, mean, 1280 / 2048 | 805 / 2,946 | 977 / 3,286 | 1,321 / 3,966 | 2,462 / 10,082 |

All [C], for a shape larger than the surface in both axes, mean over where
its grid falls.

- **The most a zoom frame can save** [C from T]: no square scheme goes below
  the slots on the surface. Rows with something to save, trimmed to G ->
  least: Tiger 1280 crossing 244,763 -> 100,927; Tiger 2048 crossing
  1,136,544 -> 424,386; Paris 1280 crossing 607,942 -> 152,514; Paris 2048
  crossing 2,073,654 -> 483,458; Paris `bench` 353,273 -> 286,289 and
  999,000 -> 700,009. Tiger `bench`: nothing (0.3%).
- At pt0t's by-slot time (0.9 to 1.0 ns a slot [S]) the most that is worth
  is 1.4 ms of Paris 2048 crossing's 19.0 ms and 0.7 ms of Tiger 2048's
  4.8. Coverage outside the surface is saved too, not counted here.
- **Pans, what trimming makes on leaving G** [T]: 438 shapes, 93,373
  segments (Paris 1280); 412, 97,887 (Paris 2048); 3, 4,014 and 3, 6,241
  (Tiger). A quarter: 23,343, 24,471, 1,003, 1,560.
- **The pan clause is the doubtful one** [I]. A new square needs its shape's
  whole outline walked, so a shape larger than G costs the same segments as
  under trimming, and does so in 31% of frames at 512 against one in 6 or 7.
  The three Tiger shapes average 1,338 segments: one of them gaining one
  square is likely to pass 1,003. What the count reads is
  `segments_prepared`, whole outlines, since that is what trimming's figure
  is; it prints the segments really handed to squares beside it.
- Shapes divided, squares made, MB held, the mean and worst pan frame of the
  scenes: **not available without the count.** The logged requests are a
  chain's, not a shape's.
- **Memory of Tiger 2048's crossing** (the row over 1.25): not fixed by this
  alone [C]. Its reserve is 310,232 blocks, by outline length; the slots on
  the surface alone are 424,386. Squares help only where a shape's own
  squares are fewer than its length bound.

## 3. Where the outline is cut

Nowhere; it is handed out. A square needs the segments that pass it, and the
cover of those left of it in its rows.

- **No kernel change (A)**: each square is a fill of its own with the whole
  outline: q squares, q times the segments. For 9 to 25 visible squares that
  costs more than it saves on shapes with long outlines. Not advised.
- **One CPU walk (A, prepared shapes)**: a segment goes to the squares it
  passes; those left of a square become vertical segments on its left edge,
  joined end to end, which give the same covers exactly, since a cover
  depends on y alone. The clipper's projection (`demo/clip.rs`) does this
  for one rectangle today. It cannot serve GPU-placed shapes: the CPU has no
  segments of them.
- **One GPU walk (B, or A with the same kernel change)**: `pt_count` and
  `pt_write` keep a thread a segment. For each tile passed, find its square
  in the shape's table; if it is being made, count the slot. After the
  row's last tile, add the cover to column 0 of each square being made
  further right as well as to the next slot: at most 6 at 256, 4 at 512 on
  1280 wide (9 and 5 on 2048), a bound the CPU writes. `pt_carry`,
  `pt_kinds`, `pt_slots` and `pt_cover` then see each square as a fill of
  their own and do not change.
- To make a square later the outline must still be there. Placed shapes: the
  flat path is kept on the GPU already. Prepared ones: keep the segments (16
  bytes each, 1.5 MB for the 93,373 above) or prepare again on the CPU,
  which is what makes trimming's pan slow today (+5.3 ms on Paris 1280 [S]).
  **Keeping them matters more than the squares do for that frame.**

## 4. When squares are dropped; a fast pan

- The layer retires each key a frame does not ask for [K], so A must ask for
  the squares it wants kept. Proposed: keep a square while it meets the
  surface grown by half (G's size, moving with the view), else drop it. No
  timer, no budget; held slots are G's area plus a rim of up to a square.
  This is what the program counts.
- The pool frees a chain when its last raster goes [K]. Squares made in one
  frame go at different times and hold the rest; those of the first frame
  share a chain with every small shape. Squares need chains of their own.
  The program prints slots held with and without this.
- A fast pan of a surface a frame makes every visible square each frame: a
  zoom frame's work, less the small shapes. No worse than trimming, which
  makes four surfaces' area on such a frame.
- Shapes no larger than a square stay whole and are still culled to G, so
  the harness's full pass when G is made again (about 12 ms of CPU on Paris
  [S], both paths) **stays**.
- A move inside G is now a shift of the last frame, no list rebuilt [K].
  Under A a new square is a new item in the middle of a 50,620-item list. B
  leaves the list alone.

## 5. A against B

| | A: a raster a square | B: one raster, squares filled in |
|---|---|---|
| Items | grow; fails 2% at 256 and 512 | unchanged |
| Clip shapes | not divided | divided |
| Solid mark at seams | lost | kept |
| Frame shift on a move | list changes | unchanged |
| Kernels changed | 0 (walks q times), or 2 | 4: `pt_count`, `pt_write`; the slot read (`pt_word`) in `pt_keys` and `pt_blend` |
| Cost to every read | none | one more read for a divided raster |
| New state | layer keeps unasked keys | a raster that changes after it is made; its table must be versioned for frames in flight |
| Lines, code and tests [I] | 300 + 250 with a CPU walk | 450 + 400 |

**B is the better form if either is built**, chiefly for items, clips and
seams. Its price is that a raster is no longer fixed once made. That bears
on the owner's remark about images re-rendered by a client, and on R46/R47
as well as design/015's rule that equal keys give equal rasters (still true
of any square, not of which are present).

Of design/023: section 3, "Slots belong to rasters" (slots belong to a
square of a raster); section 4 (what is kept); the slot-read step in keys
and blend; the block bound (a shape's length bound shared by its squares,
or min(slots) a square). Tests: pt0t's edge and corner cases a square, open
outlines, clips, seams at offsets off the grid, squares added over frames in
flight, and each changed kernel dispatched twice without shader validation.

## What the count must settle

1. The pan clause, at each size, on Tiger above all.
2. Zoom slots against trimming, now that shapes up to a square's size are
   kept whole; and against option (a).
3. How many shapes are divided, and the MB held, with and without chains
   shared.

If option (a) alone passes its zoom rows, it is about 10 lines against 850 [I].
The program prints both side by side. Its command is in
`tests/per_tile_squares.rs`; expect compile errors to fix first.

## 6. Second reading: an index made once a shape and transform

**The claim holds [K], with one definition fixed.** In `pt_count` a segment
that in a tile row ends left of the box adds its cover, a pixel row at a
time, to the carry of the box's column 0. Nothing else of it is used:
`pt_carry` sums along the row, `pt_kinds` and `pt_cover` start from that sum,
and the fill rule is applied to the finished sum. So both rules hold, and a
sum is a plain integer with no rounding, since a cover depends on y alone.

- **The sum is not the winding at the square's edge line.** A segment that
  crosses the edge within a tile row is one of the square's own there: its
  record gives the part left of the edge too. The row sum must hold only
  segments whose tiles, *in that tile row*, are all left of the square.
  Taking the winding on the line would need the segment cut there (R24
  rounds differently), or would count part of it twice.
- **One segment can be both** for a square: left of it in one tile row,
  passing it in another. `pt_count` would then add its left rows a second
  time. A square made from the index must seed its column 0 with the row sums
  and skip the carry where `k1 < tx0`. That is one condition and one new
  input in `pt_count`; `pt_write` lists tiles alone and needs neither.
- **Open outlines**: their row sums are right as well. What stands apart is
  only the flag that repeats the last column to the right (section 1).
- **Nothing to keep up to date as squares are added**: true. A new phase or L
  (zoom, rotation, fractional pan) makes another index.
- This is the owner's long straight edge in exact form: a run of equal row
  sums is one vertical edge. Runs could be stored instead of rows; not
  counted.

**When it pays** [I]. In whole-pixel pans only. Every zoom frame has a new L,
so an index built with the shape is thrown away unused each frame. Building it
at need, on the first pan frame that adds a square to the shape, costs zoom
nothing, but that frame walks the whole outline once more. The program counts
both.

**Bytes** [C]. A row sum needs 4 bytes (a row can hold more than 1,023 full
covers of one sign, past 16 bits). They cover the shape's whole box, off the
screen too: about 4, 2 and 1 bytes a slot of the box at 256, 512 and 1,024.
If every shape were divided: Paris 2048 `bench` about 4 MB at 512, its
crossing row about 23 MB (47 at 256). The real figure is lower, as shapes up
to a square's size have none. Add 4 bytes a (segment, square) pair, and the
segments, 16 bytes each, which must be kept.

**The clause as written adds row sums to segments one for one, which is
hard on Tiger.** Two full squares of 512 take in 1,024 row sums; Tiger
1280's quarter is 1,003 [C]. A row sum is one stored integer read, a segment
is a walk over tiles, so the sum mixes unlike work. I have not changed the
rule: the program reads it as written and prints segments without row sums
beside it. If another reading is wanted, it should be fixed before the count
is run.

**What the program now prints** for each square size: segments handed, row
sums, segments of undivided shapes (still walked whole, so in this reading
too); indexes built and the segments walked to build them, when first made
and at need; bytes; worst and mean pan frame of the three readings, each with
its own worst frame; the clause for each. One test with figures worked by
hand. Not compiled.

**Size** [I]: about 200 lines more on form B (a build of count, prefix and
write over squares, the row sums' prefix, the seed in `pt_count`), with tests
about 350.
