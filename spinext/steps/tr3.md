# tr3: build step t3 of design/021, the GPU tracks (builder)

Design: `design/021-spinext-frame-tracing.md` (Approved, D-104, D-110),
row t3 and sections 3 to 5. Branch `spinext-trace`, worktree
`../spinext-trace`. The tests and the skeleton are the test agent's
(`spinext/steps/t3-t.md`, whose six rulings bind you); do not read its
scratch folder.

Build `trace::gpu::slices` and what feeds it from `timed_frame`, the
writer's tracks, lanes and flows, the separate table in `TRACE.md` as
the test agent proposed it. No kernel, no renderer change beyond what
the row needs (say so first if one is needed), no work while recording
is off. In test files you only remove `#[ignore]` lines; the edit of
`frames` (D-118) is already in the tree.

After the build: a traced `bench:tiger-1280x800` and
`bench-second:tiger-1280x800`, smoke, and the external check of Q5 (a)
with the program already on this machine (path and queries in the
prompt; it only reads the trace file; no download).

Binding: `spinext/steps/night-rules.md` and `tr2-t.md`'s protected list.
Report under 350 words: what was built, departures, the slices a frame,
`symbol-diff` against `a488645`'s build, the external check's rows.
