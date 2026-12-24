# fc: build design/033's first item, S (steps fc1-t to fc2), on a side branch

design/033 is reviewed and not approved: under D-83 item 3 it may be built on
`spinext-fc`, never merged before Josh approves it. M (fc4) is not built now.

The branch starts from an **uncompiled** merge of `spinext`, `spinext-cpu1`,
`spinext-tr5` and the three cpu2 patches; it is made again from the checked
commits later, so hand over patches, not commits.

**Phase 1, while a timing run holds the machine: write only.** No cargo,
rustc, GPU, app or window; `rustfmt --edition 2024 --config skip_children=true
--check` on single files is fine.

- **Tests (one agent), worktree `../spinext-fc-t`:** fc1-t and fc2-t as the
  design's testing plan and steps say, new files, every test ignored with the
  step's name; the two edits of existing trace tests the design lists for fc2,
  in a patch of their own. Name every existing test that pins a log or an id
  on a frame with prepared misses (deep views), with file and line, or say
  that there is none. For each test, the one mutation of the code it catches.
  Patches: `fc-t/fc1-t.patch`, `fc-t/fc2-t.patch`, `fc-t/edits.patch`.
- **Code (another agent), worktree `../spinext-fc`:** fc1 (core, metal,
  retain) and fc2 (demo, `TRACE.md`). Patches: `fc/fc1.patch`, `fc/fc2.patch`,
  each passing `git apply --check` after the one before it. Do not write or
  edit tests except unit tests beside new private functions.

Both work from the design's signatures, not from each other. Where the design
leaves a detail open, choose the smallest thing that keeps today's behaviour,
and list the choice in the report. Where it contradicts itself or the code,
say so with the line; do not work around it silently.

**Phase 2, when the main session says so:** compile, `fast` tier, GPU under
the lock, mutations; then the judged timing by S's rule.

Rules: `o1.md` ("Rules (also for steps o2 and o3)"), `night-rules.md`; the
scratch directory is the session's, given in your prompt.

## Rulings after phase 1's code (for phase 2 and the design's next revision)

1. **A failed frame closes the group also when it only deferred** (`made` 0,
   `deferred` true): otherwise the next frame makes no early flush. The
   deferral is counted before the group is closed. A test for it.
2. `release_obtained` polls, learns and folds once a call, as written: the
   design's "as `release` does" becomes "with the result of n releases".
3. Retirees of a failed frame go two ways: rasters with `release_obtained`,
   flats with `release_due_flat`. A flat retired just before the failing frame
   is released then: the design says so.
4. A flush under `place_groups` gets its rows in `TRACE.md` like those under
   `place_instances`, and the site test accepts both parents.
5. In `gpu_trace_renderer.rs` the assertion at 242-247 is part of the listed
   edit of `the_renderers_slices_in_a_run`.
6. The counter of rebuilds is `Hooks::tracker_rebuilds()`; where the tests
   chose another name, the tests' patch is changed to this one.
7. An empty failing call may close a group whose queues are already empty:
   allowed.
8. Tiger at 1280 × 800 makes no early flush (design/019), so the edited trace
   test accepts a `flush` under `place_instances` there and does not require
   it; the new trace test requires it on a forced capacity.
9. Both new trait methods have defaults.
10. New GPU test files in place of additions to `gpu_early.rs`: right.
11. A failed frame's leftovers are released in `build_second`, as the code has
    it, so direct callers of `build_frame_second` are covered and its doc stays
    true; the mutation of `a_failed_streamed_frame_leaves_the_stage` is made
    there and not in `Stage::build`.

## Review by reading (between the phases)

A third agent reads `fc/fc1.patch` and `fc/fc2.patch` against design/033 and
the rulings, in `../spinext-fc`, and runs every test of `../spinext-fc-t`
against the code by hand: which would fail to compile, which would fail, and
whether the code or the test is wrong. Report: `fc/REVIEW.md` in the scratch
directory. It changes nothing in either worktree.
