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
