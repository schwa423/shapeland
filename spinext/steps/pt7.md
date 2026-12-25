# pt7: per-tile's images and effects (design/034 step t7) - builder

Tree `../spinext-pt7`, branch `spinext-pt7` (t5 working, then the t7 tests a861764c by
another agent, brief `pt7-t.md`). You turn on the call in `tests/per_tile_images/names.rs`,
mend names there, remove `#[ignore = "t7"]`, change no assertion; a test you think wrong is
reported with evidence. Allowed edits elsewhere: in `tests/per_tile_suites.rs` the rows
`("spinext-metal/gpu_per_tile_images.rs", REST, Always)` and
`("spinext-effects/gpu_per_tile_effects.rs", REST, Always)`, and what `per_tile_suites_t7.rs`
puts at t8 instead of t7; in `gpu_per_tile_setting.rs` `images_and_paints_are_refused` goes,
its twin is in the new suite.

**Build**: image fills in `pt_blend` with composite's semantics, the paint's index clamped;
one shared source of colour functions, which `msl` takes from `composite.metal` and
`images.metal`, the `pt_*` copies gone, composite's compiled text and both source hashes as
they are, and no 64-bit integer in a per-tile kernel; `render_to_image` into a range of the
image pool; every image call on this path; tables sized by each render's own target; the
effects through them.

**Rulings**: all readings of the tests' author are accepted. Render times: `set_probe(false)`
and `take_render_times` work for renders into images at t7 if it needs no more than what
the sort-based path does; otherwise say so and leave them to t9.

**Care**: the growth's copy and the uploads go before the frame's first pass, once a frame,
not once a band; an image is marked busy by a render into it; the renderer's own picture of
the surface is not replaced by a render into an image; a refused frame has drawn nothing and
lost no upload. t4 is changing its growth (once a call) and t6 its lists at the same time in
other branches: keep your changes out of their functions where you can.

**Kernel safety**: `g3.md`; `pt0k.md`'s last section.

**Now: writing only**: other agents use the GPU and a timing run follows. No cargo, rustc,
xcrun or GPU until I say so. Commit `wip t7: ...` by path when written and read through once;
hand back: what is written, departures, names mended, worries, the order to compile and run.
Rules: `o1.md` "Rules".
