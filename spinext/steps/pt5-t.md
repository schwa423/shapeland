# pt5-t: tests for per-tile's placed shapes and trimming (design/034 step t5)

You write the tests of step t5 before its builder starts (D-19). Tree `../spinext-pt5`,
branch `spinext-pt5`, cut from `spinext-pt4` (t4 written, not yet compiled: its code may
still change in detail, not in shape).

**What t5 builds** (design/034 sections 4 and 5 and the row t5 of its table, as design/037
amends it): shapes given as a held outline and a placement (design/017) go through the
per-tile chain instead of being refused; trimming of outlines to the view (design/023,
design/034: find what it is and where it is meant to happen); early units close on the same
triggers as design/019's; the block bound comes from the placement's own piece bound. Not in
t5: long lists (t6), images (t7), two frames in flight (t8), the demo and the retention
layer (t9). First settle from the designs exactly what t5 covers, and say it at the top of
your hand-back.

**The witness**: `cpu` for every byte; the CPU model of per-tile (`src/model/per_tile/`)
for slots, pieces and blocks; the model's pool for capacities.

**Tests to write**, each with the mutation it must catch named beside it:

1. **Equal to `cpu`**: every existing suite of placed shapes under the per-tile path. No
   existing test is edited: name the commands (`per_tile_suites.rs` puts them under t5), and
   write a twin where a test reads the sort-based path's own numbers.
2. **The bound holds**: for seeded outlines and placements (rotation, large and tiny scale,
   mirrored, far off, half outside, a line on a tile's edge) the blocks used never exceed
   the bound given to the pool; the bound is not needlessly loose (state its worst ratio).
3. **Stages**: placed segments, records, slots and coverage equal to the model's.
4. **Trimming**: the same pixels with and without; what lies outside is not stored; the
   edge of the view on a tile's edge and one pixel off it; a shape that surrounds the view
   (winding must survive); a pan that brings a trimmed part into view makes it again; ids
   and releases of trimmed shapes.
5. **Early units**: the same bytes with every split; the triggers of design/019 at their
   exact limits.
6. **Refusals**: an outline or placement out of range, a released outline, a full pool in
   the middle of a placed call: nothing half done, the next call right.
7. **Capacities**: the eight placed rows of design/037's table within 0.02 of the computed
   "waited" capacity, by the replay of the logged requests.
8. **Straight-lines sharing** (design/032, merged into `spinext` on 2026-12-25, not in this
   branch): it asks that the bound also be proved for a level shared by several shapes.
   Write what the test must be, against its names on `spinext`, as a file that waits
   (`tests/per_tile_placed/shared.md`, no code).

Assumed names stand in one table at the top of one file. Tests that need the builder are
`#[ignore = "t5"]`; the tree compiles without it. A set a test counts on is asserted to be
there, and the assertion is of the inputs, not of the model's output. Shapes in one test
differ from each other, so that a mix-up shows. No test allocates over 256 MiB.

**Now: writing only**, a timing run is under way: no cargo, no rustc, no GPU; `rustfmt
--check` on one file is allowed.

Rules: `o1.md` "Rules"; "Kernel safety" of `g3.md`; `pt0k.md`'s last section. No commit but
`wip t5-t: ...` on this branch, by path. Hand back: files, cases, what the designs leave
unclear (with the reading you took), the commands to run, and which cases are likeliest to
find a fault.

## After the review of the code (for the tests' author, second round)

1. `gpu_per_tile_setting.rs`: `placed_shapes_are_refused` goes, with its `match` row,
   `placed()` and what only it uses: t5 ends what it states, and the new suite holds the
   working case.
2. A fresh renderer whose only upload has no segment: placed, drawn, released.
3. The limit of 4,096 records in a slot for placed shapes, at it and one past, by outlines
   of more than 4,096 segments in all, so that the CPU counts them; the same with the
   crowded slot outside the trim (not refused); the same after a compaction in that call.
4. After a compaction the old arena's command buffer has been committed (`queued_fills()`
   counts only the new call's).
5. A shape too large by its record count P when whole, and small when trimmed: as the code
   and its docs then say (the builder chooses between code and docs).
6. The renderer's shared transform outputs: a small placed chain, a large one that makes the
   buffer grow, a small one, all held back, then `check_rasters`.
