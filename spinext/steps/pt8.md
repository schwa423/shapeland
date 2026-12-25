# pt8: per-tile with two frames in flight (design/034 step t8) - builder

Tree `../spinext-pt8`, branch `spinext-pt8` (t5 working, then the t8 tests b98c3da7 by
another agent, brief `pt8-t.md`). You fill in the three hooks in
`tests/per_tile_flight/names.rs`, mend names there, remove `#[ignore = "t8"]`, change no
assertion; a test you think wrong is reported with evidence. Allowed edits elsewhere: in
`tests/per_tile_suites.rs` the row `("spinext-metal/gpu_per_tile_flight.rs", REST, Always)`,
`gpu_frame_cost::in_place_returns_early` to `Never` (it asserts the sort-based path's four
passes; its twins are listed), `gpu_release::release_after_an_unwaited_frame_makes_no_wait`
to run from t8, and the rows that also need t7 (glass, panel) marked so.

**Build**: `render_in_place` on this path returns without waiting; two frames may be in
flight and a third waits for the oldest only; one set of every buffer the CPU writes for a
frame, never reused before its frame has run; the raster table right in both sets; own
timeline value, `earlier` list and failure for each frame; recovery with two in flight; the
docs that become untrue (`Path::PerTile`, `render_in_place`, `per_tile_frame.rs`'s head,
`write_rasters`).

**Rulings**: the readings of the tests' author are accepted. Chunk reuse follows design/037
item 6 (approved; my brief was wrong): a chunk is free without a wait, because the chain that
takes it stands behind the frame on the queue. Check that argument in the code for every
path that commits (held-back chains, recovery, a refused frame) and say so.

**Care**: no wait on the CPU before held frames may run; an event's wait is encoded only
into a command buffer without an encoder; counts and the error word are read only after
their frame has run; `MOST_HELD` counts frames too. t4 is changing its growth (once a call),
t6 its lists and t7 images at the same time in other branches: keep your changes small where
they meet, and list the functions you touched so that the merge is easy.

**Kernel safety**: `g3.md`; `pt0k.md`'s last section.

**Now: writing only**: no cargo, rustc, xcrun or GPU until I say so. Commit `wip t8: ...` by
path when written and read through once; hand back: what is written, departures, names
mended, worries, functions touched, the order to compile and run. Rules: `o1.md` "Rules".
