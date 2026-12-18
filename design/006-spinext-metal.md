# 006: Spinext's Metal renderer (S4)
Status: Approved (2026-12-14); amended 2026-12-17 (D-37 item 7)
Answers: none; plans milestone S4 of [design/003](003-spinext.md).
OQ-28 and OQ-29 stay open, to be revisited after S4.

## Summary

S4 builds `metal` as design/003 approved it in outline: option (a) of
the renderer note (place and sort the damaged tiles' keys every frame,
then throw them away), ported one stage at a time from the last
(composite, then sort, then place, then rasterize), each stage fed by
the CPU for the stages before it and compared with it byte for byte.
This doc turns that outline into buffers, layouts and steps. Its main
choices, each a question for Josh at the end:

- Every stage boundary is a fixed binary layout, and a plain-Rust
  *staged model* of the whole pipeline produces those bytes on the
  CPU. The model is checked against `cpu` (identical pixels, key counts
  equal to `COUNTERS.md`'s), and each Metal stage is checked against
  the model (Q1).
- A raster is stored untiled, as its entries in row-major order with a
  running cover sum, so one stored raster serves every tile size and
  every offset (Q2).
- Keys and their records are written at positions fixed by a count and
  a scan, not by atomic appends, so every stage's output is
  deterministic and is compared byte for byte, with no canonical form
  (Q3).
- The sort is `spinext-sort`'s ranking scatter with the threadgroup
  count, direct write, blocks of 1024 keys, read through
  `sort_indirect` (Q5). The crate's interface is tidied first in one
  step (Q6).
- `metal`'s GPU tests follow D-21, as the sort's do: they run only
  when `SPINEXT_REQUIRE_METAL=1` is set, which presubmit and CI leave
  unset.

Nothing here changes design/003's scope or non-goals. In particular
there is no render-time translation and no persistent key index.

## Context

design/003 approved S4 in its layout row for `spinext-metal`, its S4
milestone row, "Protecting the machine during S4", and the amendment
"the stop before S4". The pre-S4 re-evaluation in
`spinext/reports/s2.md` kept that plan and added three inputs: take
the tile stack's depth from the measured range and keep its element
type a parameter (OQ-28), build against a SPEC with path clips, and
take the sort from its side track. Since then:

- [design/004](004-spinext-sort.md) built `spinext-sort`
  (`spinext/crates/spinext-sort/README.md`, measured in
  `spinext/reports/sort.md`, and compared with Fuchsia's sort in
  [research/radix-sort-comparison.md](../research/radix-sort-comparison.md)).
  Its review left seven items about the public interface for this
  doc (sort review items D1, D6, D7, D8, D9, E1 and E2); they are
  answered under "The sort".
- [design/005](005-spinext-path-clips.md) added path clips on groups
  (SPEC R48, `COUNTERS.md` "Group clips"). Its last amendment expects
  S4 to hold a clip's span keys as intervals of a tile row; Q4 takes
  that up.
- S3 built `simd` (`spinext/reports/s3.md`). Its "What comes next"
  hands S4 three questions: rasterizing more than one fill per call
  (Q7), how partly clipped groups are closed, and culling clipped
  groups per tile row (both under "Clips, groups and the tile stack").

The trait every renderer implements says per-stage interfaces are yet
to be designed (`spinext/crates/spinext-core/src/renderer.rs:26`);
this doc designs them.

## Terms

SPEC's terms (raster, raster value, instance, group, factor f_g, T,
D_T) and `COUNTERS.md`'s (entry, key, edge key, span key, clip key)
are used as defined there. New here:

- **Stage**: one of rasterize, place, sort, composite. *Ported* means
  run on the GPU.
- **Staged model** (the *model*): plain Rust, in `spinext-metal`,
  built on every host, that runs the four stages on the CPU and writes
  exactly the bytes the kernels must write at every stage boundary.
- **Entry list**: a raster's stored form (Q2): its entries in
  row-major order, each with its running cover sum, and a row table.
- **Record**: the data a key points to, written by place: for each of
  the tile's T rows, where that row's entries start in the entry list,
  how many lie in the tile, and the cover carried in from the left.
- **Layer**: the sorted field of a key that orders a tile's keys in
  z-order: an instance index and one bit that puts a group's clip key
  before the group's instances.
- **Capacity**: the most keys one render pass can hold. **Band**: a
  range of tile rows rendered as its own pass when a frame's keys
  exceed the capacity.
- **Level**: one entry of a pixel's stack (R40): the background, or
  the buffer of a group that is not passed through at that pixel.

## Goals / Non-goals

Goals, all from design/003's S4 row:

1. `metal` (crate `spinext-metal`, macOS only for its GPU part)
   implements `Renderer` and produces the bytes `cpu` produces on
   everything S3 passed.
2. Each stage, when ported, produces the bytes the model produces for
   that stage from the same inputs.
3. 200 repeated runs of the generated sequences give no difference.
4. A timing report that says where a frame's GPU time goes.

Non-goals, beyond design/003's (which stand unchanged, among them
render-time translation, the persistent key index, flattening on the
GPU, and performance tuning, which is S5):

- Reading a stored raster tile at a non-tile-aligned offset when
  compositing. Place re-bins; composite reads only its own tile's
  records.
- Handing the result to wgpu or a texture (OQ-24). The target stays a
  CPU `Target`.
- Changing the blend arithmetic (OQ-28) or the colour space (OQ-29).
  S4 keeps the level's element type a parameter only.

## Design

### The pipeline, and what stays on the CPU

**Conclusion: the GPU runs rasterize (after preparation), place, sort,
a small segmenting kernel, and composite; the CPU keeps everything that
decides errors, sizes or allocation.**

| Stage | Runs | Input | Output |
|---|---|---|---|
| prepare | CPU, shared (R17 to R22) | fill | segments |
| rasterize | GPU, per new fill | segments | entry list, row table, raster header |
| place | GPU, per render | frame tables, rasters, damage | keys, records, key count |
| sort | GPU (`spinext-sort`) | keys, key count | sorted keys |
| segment | GPU | sorted keys | per-tile key ranges |
| composite | GPU | sorted keys, ranges, records, rasters, frame tables | target pixels of D_T |

What stays on the CPU, and why:

- **Preparation** (SPEC section 3): shared by all three
  implementations by design, and flattening on the GPU is a non-goal.
- **Validation** (`validate_render`, `validate_prepared_fill`, R7):
  an error must leave the target unchanged and produce nothing, which
  is simplest when nothing has been encoded.
- **Damage growth and the damaged-tile list and bitmask** (R43): a
  few rectangles, and the GPU kernels need the result as data.
- **Frame tables**: instances, groups and each group's first instance
  (below) are written into shared buffers each render. This is
  O(instances) and is the frame's description, not its work.
- **Allocation and sizes**: a bound on each fill's pieces, the raster
  pool, the key capacity, and the decision to grow or split into
  bands after a pass reports overflow.
- **Readback**: `raster_value()` (R47 item 2 compares it with `cpu`'s)
  and the written pixels of D_T, copied from a shared buffer into the
  caller's `Target`.

`render()` waits for its command buffer, since its result is a CPU
`Target`; so does `rasterize()`, which reads back the raster's header.

**Transforms above the renderer.** A fill carries a 2×2 linear
transform and no translation (R10); an instance carries a whole-pixel
offset (R12). A caller with a transform hierarchy computes each node's
global matrix, gives preparation the 2×2 part with the fractional part
of the translation folded into the path's coordinates, and gives the
instance the whole-pixel part. A raster can then be kept under the key
(path, fill rule, 2×2 part, fractional translation): a move by whole
pixels changes only the instance's offset and rasterize does not run,
while a change of scale, rotation or fractional position is a new
fill. Rasterize runs once per new fill, not once per frame; the
per-frame stages are place, sort, segment and composite. That cache is
the caller's and is not built here: integration with Shapeland's
`Renderer` trait and reuse at a fractional offset are non-goals of
design/003 (OQ-24).

### Layouts: one source

**Conclusion: every buffer that crosses a stage boundary is a
`#[repr(C)]` type or a packed integer defined once in Rust, in a new
`spinext-core` module `layout`, and the MSL declarations are generated
from it.** design/003's layout table already puts "data layouts" in
`spinext-core`, and its portability note wants them backend-neutral.
`spinext-metal` prepends the generated header to its kernel source when
it creates its pipelines, as `spinext-sort` prepends its defines
(`kernel_source` in `spinext/crates/spinext-sort/src/metal.rs`), and a
test compares every size and field offset on both sides. The module is
data only, so core's rule that it holds no rasterizing or compositing
code still holds.

All integers are little-endian. Sizes below are per element.

| Buffer | Element | Size | Count | Allocated by |
|---|---|---|---|---|
| segments | `x0, y0, x1, y1: i32` | 16 B | segments of the fill | renderer, per rasterize |
| piece keys A, B | `u64`, below | 8 B | piece bound of the fill | renderer, reused, grown |
| raster pool: entries | `i, cover, area, prefix: i32` | 16 B | entries of every held raster | renderer, suballocated |
| raster pool: row starts | `u32`, relative to the raster's first entry | 4 B | rows + 1 per raster | renderer, suballocated |
| raster headers | below | 32 B | held rasters | renderer |
| instance table | below | 48 B | instances | renderer, per render |
| group table | below | 32 B | groups + 1 | renderer, per render |
| damage bitmask | `u32` words | 4 B | tiles of D_T's box / 32 | renderer, per render |
| damaged tiles | `u32` (ty << 16 \| tx) | 4 B | tiles of D_T | renderer, per render |
| place items | below | 32 B | instances + clipped groups | renderer, per render |
| keys A, B | `u64`, below | 8 B | capacity | renderer, grown |
| records | below | 4 + 12·T B | capacity | renderer, grown |
| counts | `u32` words | 4 B | 2 + tile rows of the box | renderer |
| tile ranges | `start, end: u32` | 8 B | tiles of D_T's box | renderer |
| target | RGBA8 (R6) | 4 B | W × H | renderer, shared storage |

The sort's own table, status and control buffers are the sorter's, as
design/004 says.

A **raster header** is `entry_base: u32` (the raster's first entry in
the pool), `row_base: u32`, `j0: i32` (first row), `rows: u32`,
`i0, i1: i32` (the columns of its entries, inclusive), `rule: u32`, and
`open: u32`, which is 1 when some row's covers do not sum to zero, so
that the coverage right of its last entry is not zero (a hand-built
prepared fill can do this; `cpu` tests it in
`spinext/crates/spinext-cpu/src/lib.rs:854`).

An **instance** row is the raster's header index, `dx, dy`, colour as
four bytes, opacity, the clip rectangle as four `i32` (R7 bounds them
by 2^30), and the group. A **group** row is its parent, opacity, depth,
first instance (below), and its clip's header index (or none) and
offset; row 0 is the root.

A **place item** is one instance, or one clipped group with at least
one instance, with the rectangle of surface tiles where it may have
keys (its raster's box moved by its offset, extended to the surface's
right edge when the raster is `open`, cut by its clip rectangle for an
instance, by the surface, and by D_T's box) and the exclusive prefix
of those rectangles' tile counts. The CPU builds it from the headers
in O(items).

### Stage 1, ported first: composite

**Conclusion: one threadgroup composites one damaged tile, one thread
per pixel, walking the tile's sorted keys in order and running R40 on
its own stack; its output is the target, which must equal `cpu`'s byte
for byte.**

Inputs: the sorted keys (`sort`'s result buffer), the key count, the
tile ranges, the records, the raster pool and headers, the instance and
group tables, the damaged-tile list, the background colour, and the
target buffer. Before composite, a **segment** kernel clears the tile
ranges of D_T's box and writes, for each run of sorted keys with the
same tile, its start and end; it reads only the sorted keys and the
count. A damaged tile with no keys gets the background (R44).

For a key, composite reads its record. A record is `who: u32` (bit 31
set for a clip key, bit 30 set for an edge key, the instance or group
index below) and T rows of `first: u32` (an index into the raster
pool), `n: u32` (entries of that row inside the tile) and
`carry: i32` (the raster's covers left of the tile in that row). For
the pixel at raster column x of that row, R31 gives
V = 64·(carry + covers of the row's entries in the tile at or left of
x) − area(x), and the fill rule gives coverage (R32, R33). The stored
`prefix` of each entry is its running cover sum in the row, so this is
a read of at most one entry per pixel after a walk of at most T
entries per row. Then R37 (clip rectangle), R38, R39 and R40 as SPEC
states them, with R48 for factors.

**What equals `cpu` means here:** the target's bytes on D_T, and every
other byte unchanged, exactly as for `simd`. The model's composite
must give the same bytes from the same inputs, and the pipeline with
the model in front of the kernel must equal `cpu` on everything S3
passed.

**Fed by the CPU:** the model runs rasterize, place, sort and segment,
and its buffers are copied into the kernel's inputs. Segment is
ported with composite, since composite cannot run without it.

### Stage 2: sort

**Conclusion: the place stage's keys are sorted by
`MetalSorter::sort_indirect` on bits 21 to 63, with the count read on
the GPU; the output must equal `sort_reference` on the same keys, byte
for byte.**

Amended by design/010, step sp1: the frame's sort covers only the tile
row and column fields (the bits from the key's `tile_lo` up). Place
writes each tile's keys in (instance, slot) order (Stage 3's item
order), so a stable sort on the tile fields gives the bytes of the
sort on every sorted field.

A **key** is, from the top:

| Bits | Field | Range |
|---|---|---|
| 63 to 53 | tile row ty | < 2048 (8192 / 4) |
| 52 to 42 | tile column tx | < 2048 |
| 41 to 22 | instance index k | < 2^20 (R7) |
| 21 | slot: 0 for a clip key, 1 for an instance key | |
| 20 to 0 | record index (not sorted) | < 2^21 |

So `lo` is 21 and the sort takes 6 passes, which puts the result in
`A` (design/004: `A` when the pass count is even). A clip key of group
g carries in k the group's *first instance*, the lowest instance index
whose chain contains g. Sorting by (ty, tx, k, slot) therefore orders a
tile's keys in z-order with each group's clip key before any of its
instances. Two clip keys can tie: nested groups that start at the same
instance. Place writes clip keys in group index order, and R13's
p(g) < g makes that outermost first, so the stable sort keeps them
outermost first. No two keys tie otherwise.

Because place's output order is fixed (Q3) and the sort is stable,
the sorted buffer is fully determined. "Equals" is byte equality with
`sort_reference(keys, 21)` on the model's keys, with no canonical
form.

**Fed by the CPU:** the model's keys and key count are written into
the key buffer `A` and the count buffer, then sorted on the GPU, then
the ported composite runs. How the sort is configured and called is
under "The sort".

### Stage 3: place

**Conclusion: place writes, for every place item and every damaged
tile of its rectangle that the raster contributes to, one key and one
record, at positions fixed by a count and a scan; its output (keys,
records, count) must equal the model's byte for byte, and its key
counts must equal `cpu`'s counters on closed fills.**

One thread takes one (item, tile) candidate: the items' prefix maps a
thread to its item and tile, tiles in row-major order within the item.
For each of the tile's T rows it finds, in the raster's row, the first
entry at or right of the tile's left column moved back by the offset
(binary search in a row of the entry list), the number inside the
tile, and the carry (the `prefix` of the entry before it in the row,
or 0). The tile has a key when some row has an entry in it (an edge
key) or a nonzero carry (a span key), and when the tile is in D_T
(one bit of the damage bitmask). These are `COUNTERS.md`'s definitions
except one: `COUNTERS.md` asks a span tile's row to have an entry to
its right, while place keys any nonzero carry, so that an open row's
coverage right of its last entry is drawn (R31). The two agree on
every closed fill, which is every fill `prepare` makes (R20).

Three dispatches give fixed positions: *count* writes 0 or 1 per
candidate, a *scan* turns those into positions and writes the total to
the count buffer, and *write* recomputes the candidate and writes its
key and record at its position. Items are in a fixed order
(instances by index, each clipped group's item just before the item
of its first instance, groups with the same first instance by index;
amended by design/010, step sp1), so position follows from the frame
alone. Each kernel's loops are bounded by T and by the
binary search's log of the row length. Place also adds each key to
its tile row's count, which bands use (below).

The scan is a reduce-then-scan of three dispatches with no wait on
another threadgroup, the structure of the sort's own scan. It is new
code in `spinext-metal`; the sort does not export its scan.

**Fed by the CPU:** the model rasterizes; its entry lists, row tables
and headers are written into the raster pool; then place, sort,
segment and composite run on the GPU.

### Stage 4, ported last: rasterize

**Conclusion: rasterize turns a fill's segments into pieces, sorts
the pieces by pixel with the same sorter, and sums each pixel's run
into an entry; its output (entry list, row table, header) must equal
the model's byte for byte, and `raster_value()` built from it must
equal `cpu`'s.**

1. *Count*: each segment's pieces (R24, R25). The CPU bounds a fill's
   pieces by, per segment, the pixel rows plus pixel columns it
   crosses plus one, and sizes the piece buffers by that bound.
2. *Scan*, then *emit*: each segment writes its pieces at its
   positions, in order of parameter. A piece key is
   `py + 2^15` in bits 63 to 47, `px + 2^15` in bits 46 to 30 (17 bits
   each: R7 bounds vertices by 2^20 subpixels, so px is at most 2^15),
   `cover + 32` in bits 18 to 12 and `area + 2016` in bits 11 to 0
   (R26 bounds them by 32 and 2016), the rest zero.
3. *Sort* the pieces on bits 30 to 63: 5 passes, result in `B`.
4. *Reduce*: each run of equal (py, px) is summed into an entry,
   entries summing to (0, 0) are dropped, each row's covers are summed
   into `prefix`, and the row table and the header (rows, columns,
   `open`) are written.

A fill whose piece bound exceeds the piece buffers' capacity is
rasterized in chunks of segments, and the chunks' entries are merged by
the same sort, keyed by pixel with an index to the partial sums in the
low bits. The CPU reads the header back, copies the raster into the
pool at its final size, and frees the scratch.

The piece buffer after emit is also fixed by the fill (segments in
order, pieces in parameter order), so it too is compared with the
model's byte for byte. P1 makes the raster value independent of that
order; the fixed order is for comparison only.

**Fed by the CPU:** nothing before it except preparation. When this
stage is ported, the whole pipeline is on the GPU.

### Why a raster is an entry list

**Conclusion: untiled, so that one stored raster serves tile sizes 4,
8 and 16 and every offset, and a placed raster never changes (P2).**
design/003's Design section says a raster stores its contributions
per tile in its own grid; R30 leaves storage open, and the tile size is
a parameter of each render (R42), not of the raster. Per-tile storage
would mean either one raster per tile size or a fixed raster tile that
place must read up to four of for each surface tile at a misaligned
offset. The entry list needs one binary search per row instead, and its
stored running sum is the cover prefix that `spinext/reports/s2.md`
found any binned form would need. `cpu` stores rasters untiled too
(design/003, clarification 2). Q2 asks Josh to confirm the departure
from the per-tile wording.

### Clips, groups and the tile stack

**Conclusion: a clip key is placed like an instance key and sorts just
before its group's first instance in the tile; composite opens groups
lazily as R40 does, computing each pixel's factor from the clip's
record; each pixel's stack has 33 levels, which R7 guarantees is
enough, and a frame that would need more is rejected before any GPU
work.**

**Clips.** A clipped group with at least one instance is a place item
whose raster is its clip raster at its clip offset, with no clip
rectangle (R48). Its keys have slot 0 and its first instance in k. A
group without instances has no effect (R15) and no keys.

**Opening and closing.** Composite keeps the tile's open groups as R40
does: the list is the same for every pixel of the tile, since it
depends only on the instances with keys there (R41 allows skipping the
others: a group no instance covers at a pixel leaves it unchanged).
When a clip key arrives, composite remembers its record for that
group's depth. When an instance key needs group g opened (R40 step
2b), each pixel computes c_g from the remembered record if it is g's,
and c_g = 0 if g has no clip key in this tile: the clip raster then
contributes nothing there, which place's span rule guarantees even for
open rows. Then f_g = div255(c_g·o_g) (R48); at f_g = 255 the pixel
passes g through, otherwise it pushes a transparent level. On close
(R40 step 4) a pixel that pushed pops, scales by its stored f_g and
composites; one that passed through does nothing. A clipped group's
instances in a tile where it has no clip key are skipped whole (R41,
f_g = 0 throughout the tile).

**Partly clipped groups** (S3's follow-up D2) cost nothing extra on
the GPU: each pixel decides alone, and a pixel with f_g of 0 or 255
does no closing work. Divergence within a SIMD-group at a clip's edge
is the cost, and the timing step reports clipped scenes beside plain
ones.

**Culling clipped groups per tile at place** (S3's B6, `COUNTERS.md`'s
`keys_skipped`) is not built in S4: place would need to know, for each
instance key, whether every clipped ancestor has a key in that tile.
Composite's skip gives the same pixels. The timing step reports
`keys_skipped` so that S5 can price it.

**The stack.** Per pixel: up to 33 levels (the background and one per
group that is not passed through; R7 limits nesting to 32, so a chain
has at most 32 groups), a factor per open group, and a bit per open
group saying whether it pushed. The levels live in thread memory, not
threadgroup memory: 33 levels of 4 bytes for 256 threads is 33 KB,
above the 32 KB a threadgroup has. Thread memory may spill to the
GPU's stack; whether that costs time is a timing question.

**At the bound.** `validate_frame` rejects a chain longer than 32 with
`GroupTooDeep` (`spinext/crates/spinext-core/src/frame.rs:276`), so
no frame that reaches the GPU needs more than 33 levels. The kernel
still bounds its push: a push at 33 levels sets an error word and the
render panics as an internal error, the trait's rule for failures
SPEC does not define. Conformance check 8 nests groups to depth 32, so
the bound is reached in tests.

**The element type** of a level is one type alias in the kernel and a
type parameter of the model's composite, with the blend, scale and
store operations beside it. Today it is four bytes, as SPEC requires.
OQ-28's option (B) would change it and those operations, not the
pipeline.

### Capacity, overflow and bands

**Conclusion: the key capacity starts small and doubles when a pass
overflows, up to 2^21 keys (the record index's width); a frame that
needs more renders in bands of tile rows, which always fit because one
tile holds at most 2^20 + 2^16 keys.**

Place writes the true total to the count buffer and writes no key or
record at or beyond the capacity. `sort_indirect` clamps the count to
the capacity (design/004), and segment and composite read a flag
derived from the true total and write nothing when it is over. So an
overflowing pass changes no target byte. The CPU sees the flag after
the command buffer completes, grows the capacity (keys, records, the
sorter's maximum) up to 2^21, and renders again; past 2^21 it reads
the per-tile-row counts and renders bands of tile rows that fit, and a
single tile row too large for one pass is split into column ranges.
Since a tile's keys number at most one per instance and one per group
(R7: 2^20 + 2^16), any single tile fits. A test-only setting forces a
small capacity so that the grow and band paths run on ordinary scenes.

Records at the full capacity take 2^21 × (4 + 12·T) bytes, about 410
MB at T = 16. The multi-app scenes need about 2^16 keys at T = 8
(`spinext/reports/s2-measurements.md`, table 4a: 54,801 over the
whole surface), so the full capacity is for adversarial frames only.

### Feeding stages from the model during bring-up

**Conclusion: `MetalRenderer` takes a test-only stage selection, and
for the stages not selected the model writes their output into the same
Metal buffers.** The selections are the four suffixes of the pipeline:
composite; sort and composite; place, sort and composite; all. Each
step ports one more stage and runs every check at its selection and at
every shorter one, so a later step cannot break an earlier stage. The
selection stays after S4, in a `testing` module (the lesson of sort
review item D7), for diagnosing a stage later.

### The sort

**Conclusion: the ranking scatter with the threadgroup count, direct
write, blocks of 1024 keys, called through `sort_indirect`, in the
render's one command buffer, with distinct, tracked key buffers.**

**Which path, and why.** After the scan fix (`spinext/reports/sort.md`,
"After the review"), that path at blocks of 1024 sorts 2^16 keys in
0.386 ms (`lo` 0, uniform) and 0.238 ms (`lo` 28, Spinel-like), 2^18 in
0.642 and 0.404, 2^20 in 1.38 and 0.833. Look-back at blocks of 2048,
the other candidate, took 0.398 and 0.260, 0.772 and 0.481, 1.93 and
1.18 in the same runs; it wins only at 2^24 on uniform keys. The
threadgroup-count path also depends on no progress between
threadgroups, which design/004 put first. Blocks of 256 took 0.410
and 0.248 at 2^16, the same within noise.

**What was not measured**, and the timing step measures: S4's sizes
(about 2^10 to 2^19 keys per render, and pieces per fill mostly below
2^14), all below or at the bottom of the measured range of 2^16 to
2^24, where fixed costs dominated; `lo` 21 (6 passes) and 30 (5
passes on pieces); keys shaped like S4's (clustered tiles, increasing
instance index); and a sort sharing a command buffer with other
kernels. The timing step times the chosen path, look-back at 2048 and
blocks of 256 at the counts the scenes produce, on this design's
unpacked keys (report item 4); Q5 says what data revisits the path.

**The count.** Place's scan writes the total to word 0 of the count
buffer; `sort_indirect` reads it there with the capacity as its
maximum. The CPU never reads it on the way.

**The two-buffer rule.** `A` and `B` are two separate `MTLBuffer`s of
the capacity, never suballocations of one heap, so they cannot
overlap; the count buffer is a third. The result is in `A` for keys
(6 passes) and `B` for pieces (5 passes), and the code takes the
buffer from the sorter's return value, not from this paragraph.

**Command buffers and hazards.** One command buffer per render, with
retained references, holds place, the sort's encoder, segment and
composite. Every buffer is created with default hazard tracking, so
Metal orders the sort after place's writes and composite after the
sort's, across encoders. Nothing comes from an `MTLHeap`. Rasterize
uses its own command buffer the same way.

**The review's interface questions, answered.**

- *Choosing a path through five constructors that refuse some
  combinations at run time* (D6). S4 needs one path, and its timing
  step sweeps several, so the shape matters now: replace the
  constructors with one `MetalSorter::new(device, block, maximum,
  path)` taking a `Path` value whose variants carry only valid
  combinations (ranking scatter with its count and write-out;
  look-back with its options). Refusals then come only from device
  and block-size limits.
- *Creation errors mixing caller mistakes with device limits* (D8).
  After D6 there are no option-combination refusals left. The renderer
  targets Apple GPU family 7 and does not fall back to another path, so
  it does not match on the error: a creation failure is a panic, as
  device loss is under the `Renderer` trait. No change to the error
  type.
- *Smaller shape inconsistencies* (D9): `sort_indirect`'s seven
  arguments become `(command_buffer, a, b, count: IndirectCount, lo)`
  with `IndirectCount { buffer, offset, max_count }`; the stage-count
  helper takes `lo`; accessors are named after what they return.
- *The default path being the slowest* (E1): the renderer names its
  path and never relies on a default. After D6 `Path` has no default;
  the first version stays available as the reference path.
- *Command buffers that do not retain references are refused* (E2):
  the renderer uses retained command buffers. A render binds about a
  dozen buffers, so the retain cost is negligible. Keep the refusal.
- *Test and measurement hooks in the public surface* (D7): move them
  into a `metal::testing` module documented as not a stable interface,
  and move the fault switches out of the look-back options into a
  test-only options value. The renderer then sees creation, `sort`,
  `sort_indirect`, the result buffer and the errors.
- *What the caller must provide* (D1, the part left for design/004):
  approving this doc adds to design/004's list that `A`, `B` and the
  count buffer must be distinct, non-overlapping buffers, and that
  they must be hazard-tracked or the caller must order the sort with
  fences or events. The code already checks the first part where it
  can (`SortError::SameBuffer`) and documents both.

These changes are step s4-1, before any S4 kernel. They change no
kernel and no sorted byte, and the crate's existing suite and GPU
tests, with call sites updated, are their check.

### Crates touched

- `spinext-core`: new module `layout` (data only); a provided
  `Renderer` method for several fills at once if Q7 is taken.
- `spinext-sort`: the interface changes above.
- `spinext-metal` (new): `model` (every host), `msl` (generated
  header), the kernels and `MetalRenderer` (macOS), `testing`,
  `examples/timing.rs`.
- `spinext-testkit`: no change for `metal`, which is tested through
  the same checks as `simd`, from its own tests. Under D-22 the
  corpus loader maps clip paths on every file, which adds corpus
  entries to its manifest and goldens and exceptions to
  `corpus-exceptions.txt`; check 12 runs that corpus on `metal` as on
  the other renderers.

## Steps

Each step is one builder, briefed and checked as design/003 says.
Tests come first, from a different agent, committed with
`#[ignore = "<step>"]` (design/003, clarification 4). GPU steps follow
"Protecting the machine" below.

| Step | Builds | Tests that exist before it | Passes when |
|---|---|---|---|
| s4-1 | `spinext-sort` interface (D6, D7, D9 as above) | the crate's suite and GPU tests | every sort test passes with call sites updated; the preprocessed kernel source is unchanged for every configuration the measurement program builds; the measurement program builds |
| s4-2 | `layout` in core; `spinext-metal` crate skeleton; the GPU child-process harness (from `spinext-sort/tests/metal.rs`) with D-21's gate; a device report test; one trivial kernel | none (harness tests are this step's own, clarification 7) | layout sizes and offsets match the generated MSL; the harness kills a bounded kernel that outlasts its timeout, fails on a shader-validation error and on a command-buffer error; the first two shown by a deliberately faulty kernel, the third by a failed status fed to the harness's status check through a test seam, with no GPU fault (Josh, 2026-12-16) |
| s4-3 | tests for the model, by a test agent: a `ModelRenderer` run through `run_all`, goldens, the equals-`cpu` cases `simd` uses, key counts against `cpu`'s counters, stage invariants | | committed, ignored, each failing at `unimplemented` |
| s4-4 | the staged model | s4-3 | s4-3's tests pass on macOS and Linux |
| s4-5 | tests for `metal`, by a test agent: per-stage equality at every selection, the whole-pipeline checks, the forced-capacity cases, the repeated-run test, faulty-model cases | | committed, ignored |
| s4-6 | segment and composite kernels | s4-5 | composite selection: stage equality on small surfaces, then every whole-pipeline check |
| s4-7 | the sort stage (wiring only) | s4-5 | sort selection, and the composite selection again |
| s4-8 | place: count, scan, write; overflow, growth and bands | s4-5 | place selection and the shorter ones; forced-capacity cases |
| s4-9 | rasterize: count, scan, emit, piece sort, reduce, chunks | s4-5 | all-GPU selection and the shorter ones; raster values equal `cpu`'s |
| s4-10 | the batched rasterize method (if Q7) | its own tests first, in s4-5 or a step before | default method equals one-at-a-time on `cpu` and `simd`; `metal`'s override equals its own one-at-a-time |
| s4-11 | 200 repeated runs (the test from s4-5, un-ignored) | s4-5 | 200 runs of every generated sequence, every frame identical to run 1 and to `cpu` |
| s4-12 | timing program and data, including composite's two timing-only level types (report item 9) | | the data is produced and committed; every timed configuration was first checked against `cpu` in the same child, the two timing-only level types excepted |
| review | panel review as design/003, fixes | | as design/003 |
| report | `spinext/reports/s4.md` | | as design/003, with the content below |

A stage step that cannot reach byte equality stops partway as
clarification 5 says; the stage before it stays ported and checked.

**What S4's report must show,** from the timing step, on the M1 Max,
validation off in the timed children, a pause before each run (the
sort's runs drifted without one), load recorded:

1. Per-stage GPU time (one compute pass per stage, sampled at stage
   boundaries as `spinext-sort` does), command-buffer time, and
   `render()`'s wall time including encoding and copy-back, for the
   multi-app scenes (per glyph, line and paragraph; plain and rounded)
   whole and at 640 × 400 damage, and for steps of the S2 recordings
   (typing, scroll, drag), at T = 8 and 16; `cpu` and `simd` rerun
   beside them.
2. Whether composite is where the time goes. If it is not,
   `spinext/reports/s2.md` says that is a change of plan and the run
   stops for Josh.
3. Place and sort as a share of a damage-sized frame, against that
   report's threshold of about a fifth for reconsidering option (e).
4. The sort at the counts the scenes produce, for the chosen path,
   look-back at 2048 and blocks of 256, on this design's unpacked
   keys and pieces (6 and 5 passes). Under design/007 the frame sorts
   packed keys and pieces in fewer passes (`KeyLog` records the
   frame's sorted bits and sort passes), so this item compares the
   three configurations and does not time the frame's sort; Q5 is
   revisited from a timing on the packed keys (Q5 below).
5. Clip keys' share of keys and of place and sort time
   (design/005: corner pieces are reconsidered above a few percent).
6. Rasterize: every fill of a scene by one `rasterize()` call per
   fill and by one `rasterize_all()` call (Q7), each followed by the
   flush that rasterizes the queue. Under design/007 the call only
   validates and queues the fill, and the queue is rasterized as one
   batch by the next frame or flush, so for `metal` both rows time
   the queueing and that flush together.
7. Key counts beside `cpu`'s counters for the same frames, including
   `keys_skipped`.
8. How many keys of D_T lie beneath an instance key that is opaque
   over its whole tile and composites onto the root level, as a share
   of keys: what stopping below opaque content (R41) could save.
   Counted by the model; S4 skips nothing on that account (OQ-30).
9. Composite's time with two other level types, for timing only
   (Josh, 2026-12-16, D-27; OQ-28): 16-bit integer intermediates and
   float16, each a compile-time variant of the composite kernel's
   level type and its blend functions, reached only through the
   `testing` module. They are not renderers: no correctness test
   runs them, their pixels are not compared with `cpu`'s, and the
   rule that a timed configuration is first checked against `cpu`
   does not apply to them. For each timed frame the step also
   reports how many pixels of the damage each variant changes from
   the exact mode and the largest difference in a channel (Josh,
   2026-12-16): the first data for OQ-28's two-mode idea, and a sign
   that a timed variant draws a plausible frame. The exact mode's
   source and bytes do not change.
10. What was not measured.

## Portability notes

`spinext-metal`'s GPU part is macOS-only and prototype-only, as
design/003 places it. `layout` is backend-neutral data in
`spinext-core`, which builds for Fuchsia; a Vulkan backend would
reuse it and the model unchanged. Nothing touches Shapeland's crates,
the renderer abstraction or Forma.

## Testing plan

### Existing checks, run against `metal` unchanged

From `spinext-metal`'s own tests, as `spinext-simd/tests/` runs them,
at every stage selection a step has reached:

- the conformance suite, `conformance::run_all` (checks 1 to 12 and
  14; check 12 with the corpus required in milestone checks);
- the goldens check (13) at tile sizes 4, 8 and 16;
- the equals-`cpu` cases of `spinext-simd/tests/common/mod.rs`: the
  six generated sequences (half with group clips) and the three
  multi-app scenes with and without rounded windows, each played with
  retained rasters and minimal damage and with rebuilt rasters and
  full damage, at every tile size; and raster values of every fill
  they use. These are copied into `spinext-metal/tests/` (or moved to
  the test kit, which is Josh's call under design/003's rules for
  check inputs; copying changes no check). Where `simd` varies its
  thread count, `metal` varies its stage selection and a forced small
  capacity.

### New checks

- **Model against `cpu`** (s4-3): everything above, run on
  `ModelRenderer`, on every host including CI's Linux; the model's
  placed key counts equal `cpu`'s `keys_damage` and `clip_keys_damage`
  on frames whose fills are closed and whose clipped groups have
  instances, and its rasterize pieces equal `cpu`'s `pieces`.
- **Per-stage equality** (s4-5): for each stage, small scenes (at most
  64 × 64, a few instances, clipped and nested groups, open rows, each
  tile size) run through the model up to the stage's input, then the
  stage on the GPU, then a byte comparison of every output buffer with
  the model's, naming the first differing element and field.
- **The harness tests itself**: deliberately faulty models (an
  unstable piece order, a wrong carry, a clip key after its group's
  instances, a dropped last band) must each fail the stage check that
  names their fault, as `spinext-sort/tests/faulty.rs` does for the
  sort. These run on the model, with no GPU
  (`spinext-metal/tests/stage_checks.rs`); the dropped band is the
  model's banded render of each banded play with its last band's pass
  left out, which must fail the comparison of the target at a pixel
  of that band.
- **Capacity**: a forced capacity of a few keys makes every scene grow
  and band, and must change no byte.
- **Repeated runs**: 200 runs of `SEQUENCE_SEEDS`' sequences
  (`spinext/crates/spinext-testkit/src/conformance/sequences.rs:15`)
  and the six generated cases, all-GPU selection, retained and minimal
  damage, each frame compared with run 1 and with `cpu`. Each run is a
  new renderer, so allocation order differs between runs.
- **Fault and timeout cases**, from s4-2: a kernel that runs past its
  timeout is killed and the test fails with the case named; an
  out-of-bounds write is reported by shader validation; a
  command-buffer error fails the case. The last is shown without a
  GPU fault: on the M1 Max the only kernel fault that reaches the
  command buffer's status makes the GPU recover, which "Protecting
  the machine" rules out as a routine test.
- **Stack bound**: a model unit test that 33 levels suffice for every
  depth-32 chain and that the kernel's error word is set by a test-only
  frame that skips validation.

### What runs under validation

Every GPU correctness test runs with API and shader validation on,
reporting to standard error and stopping at the first error, as the
sort's tests do. Shader validation about doubles a pipeline's
threadgroup memory (`spinext/crates/spinext-sort/README.md`, "Staged
write-out"), so no S4 kernel may use more than 16 KB of threadgroup
memory, or it could not be tested this way. The 200 repeated runs are
the exception (Q9): each sequence first passes once under full
validation, then 20 runs under full validation, then 200 with API
validation only, in release. Timing runs have validation off.

### Protecting the machine

design/003's rules, unchanged: every GPU test in a child process with
a timeout and killed when it expires; bounded loops in every kernel;
API and shader validation on; GPU tests one at a time, on small
surfaces until a stage passes; the branch committed before a new
kernel first runs. From the sort work:

- GPU tests are run by name, one at a time, in debug while a step is
  developing (`cargo test -p spinext-metal --test gpu <name>`); the
  whole GPU file runs at the step's end.
- The builder commits a work-in-progress commit before a new kernel
  first runs, so a hang loses nothing.
- Two timeouts on one kernel stop the run (design/003's stop list).
- No S4 kernel waits on another threadgroup: there is no look-back,
  every scan is reduce-then-scan, and the sort path chosen has none.
  So no S4 kernel reads another threadgroup's writes within a
  dispatch, and the stale-read behaviour the look-back work found
  does not arise.

## Presubmit and CI

**Conclusion: D-21 settles the gate, and `metal` follows it. GPU cases
run only when `SPINEXT_REQUIRE_METAL=1` is set, and then fail if there
is no Metal device; `scripts/presubmit.sh` and CI leave it unset, so
each GPU case prints a skip line and passes. Every S4 step that
touches `spinext-sort` or `spinext-metal`, and S4's closing check, sets
it.** Everything that needs no device (the layouts, the model, the
sort's suite on its CPU sorters, the harness's argument checks) runs
everywhere, including CI's Linux runner, so the model is checked
against `cpu` on every push.

What a step runs with the variable set: named GPU tests one at a time
in debug while it develops, then the whole GPU file of the crate it
touched in release, validation on in both (the sort's whole GPU file
takes about 7 minutes in release and 37 in debug on the M1 Max). The
closing check runs both crates' GPU files in release. The other
options that were weighed before D-21 (leaving the GPU files in every
presubmit, running them in release in presubmit, or a Cargo feature
that keeps them from compiling) are recorded there.

Whether GitHub's macOS runner exposes a Metal device is still unknown,
and under D-21 it does not affect correctness. s4-2 adds a device
report test that only asks for the default device and prints its name
and limits, or that there is none. It does no GPU work, so it runs
without the variable, and the next CI run answers the question in its
log.

## Alternatives considered

- **Render-time translation** (composite reads a raster's own tiles at
  the instance's offset): a non-goal of design/003. `simd` does the
  equivalent on the CPU with precomputed coverage per raster tile, and
  the timing step's data, not S4, decides whether a later design adds
  it.
- **Spinel's form: rasters binned per tile with keys pointing into a
  block pool.** Needs a block allocator on the GPU, block order that
  varies between runs (so canonical forms everywhere), and one stored
  raster per tile size.
- **Coverage bytes stored with the raster**, as `simd` does: fast to
  composite, but `raster_value()` would need the cover and area kept
  too (S3's follow-up D3 found 88% of `simd`'s tile memory unread), and
  place would still re-bin.
- **Atomic appends in place, compared in canonical form** (Q3): one
  fewer pass, but every stage comparison and the 200 runs would need a
  canonical form, and a race in a kernel would be indistinguishable
  from legal reordering.
- **Reading the key count back on the CPU before sorting** (Q8):
  simpler sizing, a CPU round trip per frame, against design/004's goal
  of a GPU-side count.
- **Extending `cpu` with stage outputs** (Q1): `cpu` is the reference
  and is untiled by design; giving it keys and records would change the
  reference to serve one implementation.
- **The tile stack in threadgroup memory**: does not fit 33 levels at
  T = 16 (33 KB), and would not fit at all under shader validation.
- **One `MTLBuffer` per raster, reached by GPU address**: avoids
  suballocation, but every render must make thousands of buffers
  resident; one pool with offsets is one binding.
- **Look-back as the sort path** (Q5): faster only at 2^24 uniform
  keys, far above S4's sizes, and it is the path that depends on
  scheduling.

## Choices made at approval

Each changes what is built. Josh approved the pick in each
(2026-12-14). Where the alternative is a direction to come back to,
"Revisit" says when; the others are settled for S4.

1. **What "fed by `cpu`" means.** `cpu` has no keys or records.
   (a) The staged model produces every stage's input; it is checked
   against `cpu` end to end and against `cpu`'s counters. (b) Extend
   `cpu` to produce stage outputs.
   Pick (a).
2. **A raster's stored form.** design/003's Design says per tile.
   (a) An untiled entry list with running cover sums, one per raster
   for every tile size. (b) Fixed 16 × 16 raster tiles of entries, as
   `simd` tiles coverage; place reads up to four per surface tile.
   (c) Per tile of the render's T, re-tiled when T changes.
   Pick (a).
   Revisit: (b), a tiled raster carrying its cover prefix as Spinel's
   do, is what render-time translation (option (d) of the renderer
   note) needs. S5 takes it up if S4's timings show place is a large
   share of a frame in which content only moves.
3. **Fixed output positions** in place and rasterize. (a) Count, scan,
   write: byte-identical stage outputs and runs. (b) Atomic appends,
   compared in canonical form.
   Pick (a).
   Revisit: (b) saves a pass over the work in place and in rasterize.
   S5 prices it from the timing step's per-stage times; taking it
   means comparing those stages in a canonical order from then on.
4. **Span keys.** design/005's last amendment expects a clip's span
   keys to be held as intervals of a tile row. (a) One key per tile in
   S4, for instances and clips alike, with clip keys' cost reported;
   intervals are S5's if the data calls for them. (b) Intervals for
   clip span keys in S4. (c) Intervals for all span keys in S4.
   Pick (a): intervals change place, sort and composite at once, and a
   tile would then have to find intervals that start to its left.
   Revisit: (b) or (c) in S5 if the report's item 5 shows span keys,
   clip or instance, are a large share of keys or of place and sort
   time. design/005's expectation of intervals stands as that
   direction.
5. **The sort path.** (a) Ranking scatter, threadgroup count, direct,
   blocks of 1024. (b) Look-back, blocks of 2048. (c) Choose after the
   timing step measures both at S4's counts, building (a) first.
   Pick (a), with the timing step reporting (b) beside it.
   Revisit: when the three paths are timed on the packed keys and
   pieces `metal` sorts under design/007, at the `lo` each frame
   uses; the timing step's item 4 times them on this design's
   unpacked layout only and does not decide it
   (`spinext/reports/s4.md`, follow-up F2). Look-back is also
   where the leads in `research/radix-sort-comparison.md` apply
   (staging keys in halves, a lighter walk), so a faster look-back
   would reopen this.
6. **The sort's interface before S4** (step s4-1). (a) D6's single
   path value, D7's `testing` module, D9's shapes, D8 unchanged, as
   answered above. (b) Leave the interface as it is and call the
   existing constructors.
   Pick (a).
7. **Several fills per `rasterize` call** (S3's follow-up). (a) Add a
   provided `Renderer` method that takes a slice of fills, defaulting
   to one call per fill, overridden by `metal` to use one command
   buffer (step s4-10). (b) Leave the trait alone in S4; rasterize
   timings then include one command buffer and wait per fill.
   Pick (a): the trait change is additive and `cpu` and `simd` keep
   the default.
   After S4 (Josh, 2026-12-14, D-26): `simd` overrides the method to
   rasterize fills in parallel, timed against `vello_cpu`. Approved,
   and deferred so that S4 stays on `metal`.
8. **Keys beyond the capacity.** (a) Capacity grows on overflow, then
   bands, all with the count on the GPU. (b) Read the count back
   before writing keys, two command buffers per render.
   Pick (a).
   Revisit: only if bands prove hard to get byte-identical in step
   s4-8; (b) is the simpler fallback.
9. **Shader validation for the 200 runs.** design/003 says validation
   is on for GPU tests. (a) Full validation for the first pass and 20
   runs, API validation only for the 200, in release. (b) Full
   validation for all 200.
   Pick (a): shader validation slows kernels and changes scheduling,
   and the repeated runs are there to catch order-dependent results
   under real scheduling. (b) costs time not yet known.

## Open questions introduced

OQ-30: whether composite should stop below opaque content, or
composite front to back as Spinel does, and what that costs in
identical bytes. S4 composites in painter's order and only counts
what could be skipped (the report's item 8). OQ-28 and OQ-29 are
revisited after S4, with the level's element type a parameter as they
ask.

## Not known, and which step finds out

- The M1 Max's maximum buffer length and thread-memory limits, and
  whether a 33-level stack in thread memory spills: s4-2 prints the
  limits; s4-12 times composite.
- Whether GitHub's macOS runner has a Metal device: s4-2's report test
  on the next CI run.
- The sort below 2^16 keys, at `lo` 21 and 30, and on S4's key shapes:
  s4-12.
- How long a GPU test of each stage takes under validation, and so
  how long the milestone checks take: s4-6 to s4-11 record it.
- How many pieces a fill's bound overestimates, and so how much
  scratch rasterize allocates: s4-9 records it.
- Whether composite dominates on Metal, which the plan assumes:
  s4-12, with the stop rule above.
