# t3-t: tests for step t3 of design/021, the GPU tracks (test agent, D-19)

Design: `design/021-spinext-frame-tracing.md` (Approved, D-104, amended
by D-110), read whole; the step is row t3: "the GPU tracks, the stage
placement, the flows", with its must-pass; section 3 for places and
names. State of the branch: t2 is committed (`a488645`, D-115); read
`spinext/steps/tr2.md`, `tr2-t.md` with its rulings, `tr2-sites.md` and
`spinext/TRACE.md`. The replay of t2's record and the judged comparison
are still to come; if one of them stops the design, this work waits on
its branch.

Worktree `../spinext-trace` (branch `spinext-trace`). Write the tests of
every must-pass item, ignored for `t3`, in new files, with whatever
skeleton they need to compile; the rows `TRACE.md` would gain, as a
proposal in your report, not as an edit; the part of the must-pass that
needs Q5 (a)'s external tool stated for the main session, with what is
already on this machine for it (**no download**). List every place where
the design gives no name or no figure.

Binding: `spinext/steps/night-rules.md`, and `tr2-t.md`'s protected list
(no kernel is edited or run in a changed form). Report under 400 words.

## Rulings on the test agent's points (2026-12-22 20:45 PST)

1. `frames` in `tests/gpu_trace_renderer.rs` ("the measuring thread
   alone"): asked of the owner; until he answers, not edited, and t3's
   work goes on without it.
2. GPU tracks come from `timed_frame` only, as the design says.
3. **A clamped stage is cut, not moved:** its end stays where section 3
   places it and its start is `gpu_start`, so stages never overlap (the
   row on overlapping slices forbids it). `clamped` is the time cut off,
   in microseconds, so slice plus `clamped` is the row's duration;
   absent when nothing is cut. Section 3's "the duration its row has"
   and the must-pass contradict each other only here; reported to the
   owner.
4. Lanes are `tid` 102 to 110. A tenth flush at once ends the write of
   the trace with an error that says so.
5. Confirmed as pinned: the flow's name `commit`, the id from the
   block's `pid`, `early` as 0 or 1, category `timing`, equal lane
   names and reuse, the rounded difference for durations, no flow for a
   `submit` no GPU slice carries, the separate table in `TRACE.md`
   (the builder adds it).
6. A stage that lies wholly before `gpu_start` is written at `gpu_start`
   with no duration, `clamped` its whole duration. Pin it in phase 2.
7. (2026-12-23, D-119) **A flow starts at the earlier of the `submit`
   slice's midpoint and the GPU slice's start, never before the `submit`
   slice's own start**; it ends at the GPU slice's midpoint, as the
   design says. With both ends at midpoints Perfetto dropped 7 of 604
   arrows, and the must-pass wants the external check clean. Pin it in
   phase 2, with ruling 6.
