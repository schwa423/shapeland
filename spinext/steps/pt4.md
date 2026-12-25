# pt4: per-tile's pool and chains (design/034 step t4, design/037 part A) - builder

Tree `../spinext-pt4`, branch `spinext-pt4`. First merge `refs/heads/spinext-pt3` into it
(`--no-ff`, "wip t4: join t3's fixes"). Tests by another agent: 15c6754f, brief
`pt4-t.md`; you turn on the real `calls` in `per_tile_pool/names.rs`, mend names there,
remove the `#[ignore = "t4"]` lines, change no assertion; a test you think wrong is
reported, with evidence. Allowed edit: in `tests/per_tile_suites.rs` (written for these
steps) add the row `("spinext-metal/gpu_per_tile_pool.rs", REST, Always)` and set
`gpu_failure.rs` to `Never`, its twins stand in the new suite.

**Build** what `pt4-t.md` lists under "What t4 builds". The books are the model's
`SlotPool`, used as they are; what is new is when the renderer calls them, the early
commits, growth by a page or by a copy, moved slot words, timeline values, errors, the
spare as an argument, recovery.

**Rulings on what the tests' author found open:** all readings taken are accepted:

1. Coverage grows by what is missing while a page can be added, then by whole sixteenths of
   the pool; only slot words grow by a quarter.
2. Totals are read when the renderer next needs them; low, high and the free count are
   compared after both sides have read.
3. A frame is still waited for (two in flight is t8); its chains and a growth's copy may be
   on the queue when it is committed.
4. A chain's error is told by the next call that reads, never by the call that made it.
5. While chains are held back, more scratch buffers are made; no wait.
6. Chains of single `rasterize` calls are not committed one by one.
7. `recover()` keeps form, limits, stock and spare; the counter starts at 0. Design/030's
   `recover` on `spinext` is joined to it here, if the merge base has it.
8. A spare moves growths earlier; it saves some only where a ramp ends. The setting's docs
   say so.

**Kernel safety**: a new or changed kernel or a copy past a buffer's end is read against
`g3.md` and `pt0k.md`; the chain's own limit test stays in the kernel.

**Now: writing only** while a timing run is under way: no cargo, rustc, xcrun or GPU.
Commit `wip t4: ...` by path when written and read through once; hand back; I say when to
compile. Rules: `o1.md` "Rules".
