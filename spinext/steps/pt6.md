# pt6: per-tile's long lists (design/034 step t6, design/037 part A) - builder

Tree `../spinext-pt6`, branch `spinext-pt6`: t4 and t5 as first written, then the t6 tests
(56f52ea5, brief `pt6-t.md`) by another agent. Merge `refs/heads/spinext-pt5` first (their
fixes since); its tip compiles or is being compiled. You turn on the calls in
`tests/per_tile_long/names.rs`, mend names there, remove `#[ignore = "t6"]`, change no
assertion; a test you think wrong is reported with evidence. Allowed edits elsewhere: the
row `("spinext-metal/gpu_per_tile_long.rs", REST, Always)` in `tests/per_tile_suites.rs`;
the four tests of `gpu_per_tile_render.rs` that state a refusal t6 ends, replaced by their
twins as `per_tile_suites_t6.rs` lists them (remove the refusal, keep everything else such
a test asserts).

**Build** what `pt6-t.md` lists: merges, crowded slots, split shapes, skipped keys; and take
out what stood in for them: the CPU's count of crowded slots (prepared and placed), the
refusals of long tiles and split shapes.

**Rulings** (the tests' author's other readings are accepted):

- **Merges are encoded by the count of items placed**, as the design says; zero or three.
- **What a split shape costs.** A part is a band of slot rows. It takes only the segments
  that meet its rows, those left of it for the winding included; the CPU drops the rest
  where it has the segments, the count kernel drops them where it has not. Each part is a
  chain in a command buffer of its own, so that no size of shape comes near the GPU's time
  limit. State the worst work left (parts times segments) and the shape that has it.
- **A pool that is full** refuses the whole shape before its first part is encoded, with
  t4's one wait where it can help.
- **One page** is becoming the default form (design/037's rule after this night's timing).
  The kernels of the one-page form hold no choice of a page; the eight-page form is built
  and tested too.

**Kernel safety**: `g3.md`; `pt0k.md`'s last section. The merge is where a loop could run
away: each loop is bounded by a constant or by a parameter the CPU checked, and the audit
`per_tile_loops.rs` lists it. No thread waits for another in a loop.

**Now: writing only**: two agents compile and use the GPU, and timing runs follow. No cargo,
rustc, xcrun or GPU. Commit `wip t6: ...` by path when written and read through once; hand
back; I say when to compile. Rules: `o1.md` "Rules".
