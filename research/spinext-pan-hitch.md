# The rare slow frame in a long pan

## In plain words

While you pan, the demo reuses last frame's list of shapes and only moves
it. Now and then the view reaches the edge of the area it prepared for, and
on that one frame it starts over: it visits all 50,620 shapes of Paris, asks
of each "do I already hold this?", and builds the list anew. That visit is
11.3 of the 12 ms the frame is late, and the answer is "yes, unchanged" for
every shape but one. No renderer is to blame: the time is in the demo's own
frame code and in the cache of drawn shapes under it. My pick: keep what was
decided for each shape and, on that frame, redo only the cheap "inside or
outside?" test, about 0.5 ms instead of 11.3. It does nothing for zoom
frames, where every shape really does change.

Nothing was run: code, recorded figures, arithmetic. [M] measured (median of
16 runs unless said), [C] computed, [I] inferred; line counts are guesses.

## 1. What the frame is

G is the surface grown by half its size each way, 640 px and 400 px at
1280 × 800 (`demo/view.rs`, `Guard::around`); it holds while every edge of
the surface is more than 1 px inside. A pan of 16 px a frame along x leaves
it every 40th frame; a twelfth of the width a frame, every 6th [C].

Paris, today's renderer, shapes prepared by the CPU
(`spinext/reports/data/pt0t-pan`, side a) [M]:

| ms | 1280 × 800 pan | its slow frame | 2048 × 2048 pan | its slow frame |
|---|---|---|---|---|
| whole frame | 4.11 | 16.10 | 7.63 | 19.55 |
| build (`prepare_wall`) | 0.08 | 11.35 | 0.08 | 11.56 |
| render call (CPU less build) | 1.10 | 1.48 | 1.15 | 1.49 |
| wait for the GPU (wall less CPU) | 2.93 | 3.27 | 6.40 | 6.49 |
| GPU time of the frame | 2.65 | 2.95 | 6.08 | 6.26 |

- The slow frame is 11.99 ms late at 1280 and 11.92 at 2048: the build is
  11.27 and 11.48 of it, the render call 0.38 and 0.34, the wait 0.34 and
  0.09 [C]. With shapes placed by the GPU the build is 10.40 and 10.72 [M].
- That is 224 ns a shape (205 placed) [C]; Tiger's 182 shapes take
  0.017 ms, 93 ns each [M, C]. Shape count sets the cost, not surface size.

## 2. The passes inside the build

No recorded trace covers this frame: each pass's time is from the traced
zoom frames of the same scene (`spinext/reports/cpu-trace-paris.md`, 62
frames a block), and the placing loop is what remains, so it is [I].

| Pass (`demo/frame.rs`, `full`) | ms | What it does on this frame |
|---|---|---|
| `resolve` | 0.44 [M, six blocks, 0.42 to 0.45] | checks the scene's lists are the ones seen before: 50,620 compares |
| `place_instances` | 7.8 to 8.2 [I] | per shape: anchor to pixel offset, box looked up, test against G, an 88-byte key built, hashed, found in the frame's map and in the held map, a 104-byte want pushed |
| `place_groups` | 0.006 [M] | the same for group clips, never culled |
| end of commit (`spinext-retain`, `Layer::finish`) | 2.5 to 2.9 [M on zoom frames, where every old key also retires; here none] | a new held map of 50,620 entries, every old key looked up in it to find what to retire, the old map freed |
| `assemble`; the copy kept for the next pan | 0.14 [M]; about 0.1 [I] | the frame's instance list written |

Each shape pays four hash-map operations on an 88-byte key; two maps of
about 6 MB are made and dropped [I].

**What only finds the unchanged.** A whole-pixel pan changes neither the
matrix nor the sub-pixel phase, so the key of every shape not cut to G is
the same. On the measured frame 1 shape of 50,620 is made again, or none
(`research/spinext-per-tile-open-points.md`, section 3) [M count]:
`resolve`, the key and map work and the end of commit all rediscover that.
What can truly change when G moves: (1) a shape's box enters or leaves G,
four compares; (2) a shape cut to G (larger than 2^14 px) is cut again, 1
today, 438 with per-tile trimming (5.3 ms more at 1280; its fix is in
`spinext/reports/per-tile-pieces-count.md`); (3) every offset moves, which
the ordinary pan frame does for 50,620 instances in 0.079 ms [M].

At Paris's home view nothing is culled and the scene lies inside the new G
too, so (1) is empty [I]. In a zoomed-in pan it is not: a new G half a
surface along x is a quarter new, half a surface both ways 44% [C], and all
shapes in that strip are prepared in the one frame on top of the walk. The
16 ms is the floor of the slow frame, not its ceiling.

## 3. Zoom frames

Every zoom frame runs the same passes and makes G. The four passes' share
[C from M, shapes placed by the GPU, 1280 × 800]:

| Frame | Whole, ms | The four passes, ms | Share |
|---|---|---|---|
| steady zoom, 50,620 kept | 25.5 | 0.44 + 10.2 + 2.9 + 0.14 = 13.7 | 54% |
| crossing a level inward, 20,592 kept | 19.3 | 0.44 + 5.2 + 1.4 + 0.08 = 7.1 | 37% |
| deep zoom, 31 kept | 7.7 | 0.42 + 4.0 + 0 + 0 = 4.5 | 58% |

There the matrix is in every key, so every kept shape is truly placed
again. A zoom frame wastes less: `resolve` (0.44 ms), the visit to culled
shapes (43.5 ns each [I]: 1.3 of 19.3 ms, 2.2 of 7.7), the held map made
anew (up to 2.9). The first pan frame after a zoom is an ordinary one [I].

## 4. Ways to remove it

Excess: the slow frame less an ordinary pan frame, Paris 1280, 12.0 today.

| Way | Excess after, ms | Added code | Memory | Other scenes | What it breaks |
|---|---|---|---|---|---|
| **K. Keep each shape's result** (box under the matrix, offset, raster, culled or cut); when G moves redo only the test, place only shapes whose answer changed, write the list in scene order | 0.3 to 0.7: the test 0.1 to 0.4 (2 to 8 ns a shape [I]), the list 0.1 to 0.2; plus real work for entering shapes | demo 150 to 200, as many of tests; layer 40 to 60: a commit that keeps what was not asked for, a retire by key | 64 B a shape, 3.2 MB | full passes write the table, under 0.2 ms of a 25 ms zoom frame [I]; small scenes skip it | a third way to build a frame; the stale list's order (it follows the held map's iteration); the layer's rule "held is what the last frame asked for" |
| S. Strips: K, but a coarse grid over the boxes names the shapes in the cells G gains and loses. K's later step, not a rival: K's pass over all shapes reaches 1 ms at 125,000 to 500,000 [C] | 0.1 to 0.3, plus entering shapes | K's and 150 to 250 | K's and 4 B a shape and cell, 0.3 to 0.5 MB | grid built when the scene changes, 1 to 2.5 ms on Paris [I]; a scene that changes every frame must not build it | as K; rotated, the strip is a parallelogram: ask the grid for its bounding box, keep the exact test |
| T. G moves in steps (each frame, or each 64 px) | with K or S: a thin strip a step; 316 shapes enter a frame at 16 px, not 12,650 at once, if evenly spread [C]. Alone: worse, a walk a step | 20 on K | none | none | G is not the full pass's: cut shapes' keys differ, pixels equal, frames not; a cut shape is cut each step unless cut to a larger rectangle |
| L. G longer ahead of the pan, shorter behind | 12.0, half as often | 30 | none | none | a reversal makes G at once; needs the direction |
| A. The next G made ahead over several frames | near 0 when the guess holds: the walk fits the wait of 4 pan frames (2.93 ms each [M]) or a lent thread | 200 to 300; the layer needs a second frame in the making, else the commit's 2.5 to 2.9 stays | a second want list and frame, 5.3 + 2.8 MB | contends with design/031's lent thread | the same work, moved; a wrong guess keeps the hitch; G differs from the full pass's; errors arrive before they apply |
| W. A cheaper walk (design/033's loop at 30 to 60 ns a shape) | 1.5 to 3, plus the commit | design/033's | none | helps zoom frames | nothing new |

- **Order.** The frame lists kept shapes in scene order, which is paint
  order: K and S write the list by walking the table in that order.
- **Group clips** are never culled, but one cut to G gets a new key with a
  new G: K places them all again, 6 µs [M]. **Counters** (`culled`,
  `clipped`, `shortened`, the trace's `items`) are kept by difference.
- **Release:** a shape that leaves G gives its raster back in that frame,
  or held memory grows with the distance panned.
- **Exact equality.** K and S use the full pass's G and its f64 test on the
  same box and offset, so the existing pair test can assert lists, group
  clips and counters equal. T and A need a test on pixels.

## 5. Client code or the retained layer

- **Client scene code:** G's size, steps and direction (T, L), the grid
  (S), each shape's kept result, order and counters (K). A map client that
  loads tiles by level already knows what enters and leaves; a scene graph
  keeps such state on its nodes. The demo's flat list stands in for both.
- **`spinext-retain`:** a commit that keeps keys not asked for, retire by
  key (K, S, T), a second frame in the making (A). `finish` is O(held)
  whatever changed: about 2.7 of the 11.3 ms [I], in any client.

## 6. Pick

**K with the layer's keeping commit; G stays where the full pass puts it.**
It removes 11.3 to 11.7 of the 12.0 ms [C], needs no prediction, thread or
index, and a test can hold it equal to the full pass. T follows if zoomed-in
pans show a burst of entering shapes, S if a scene passes a few hundred
thousand shapes; W is design/033's and adds to all.

**Probe, its rule fixed before it runs** (a side branch; the demo and
`spinext-retain` only):

1. With no change but the block, one traced run of the `remake` frame. If
   `place_instances` plus `layer_commit` is under 8 of the 11.35 ms,
   section 2 is wrong: stop for a new reading.
2. Build K. Paris 1280 and 2048: `move`, `remake`, `remake-second`, steady
   zoom; 16 runs a side, sides alternated.
3. **Proved** if each `remake` row's whole frame is within 1.0 ms of its
   `move` row (5.1 and 8.6 ms), `move` and zoom rows are no slower than
   1.02 at the upper end of their range, and the pair test finds lists,
   group clips and counters equal to the full pass on every scene it
   covers, a zoomed-in pan where shapes enter and leave added.
4. **Ended** if a `remake` row stays over 3.0 ms above its `move` row (a
   quarter of today's excess) or equality needs the full pass's output
   changed. Between 1.0 and 3.0: to the owner with the trace.

## 7. The two strongest objections

1. **It repairs the demo, and only its easy case.** A real client keeps
   per-node state or loads tiles and has no such walk. The measured frame
   is Paris at home, where nothing enters or leaves; in a zoomed-in pan the
   strip of new shapes, a quarter to 44% of G, is still prepared in one
   frame, and per-tile trimming cuts 438 shapes again (5.3 ms). K touches
   neither. Of general worth is the layer's commit, which can stand alone.
2. **A third path that must equal the full pass.** The pan frame is already
   a second. K adds a table that goes stale on a scene, size, preparation
   or renderer change, an error half way and GPU failure recovery
   (design/030), and loosens the layer rule that release, level retirement
   and compaction rest on. Every later change to `full` pays for it, to
   save one frame in 6 to 40 that at 1280 still fits 16.7 ms.

**Not known:** the slow frame's measured split (probe step 1); the shapes
that enter and leave in a zoomed-in pan of Paris, and that frame's cost; why
the slow frame's render call and GPU time are 0.3 ms above a pan's; the
grid's build time and the kept table's entry size, both guessed.
