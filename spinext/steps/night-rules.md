# Rules for the parallel night of 2026-12-22 (every agent named in a brief that cites this file)

A timing run is in progress until the main session says it has ended.

- **Phase 1, now: write without compiling.** No cargo, no rustc, no
  xcrun, no tests, no GPU, no program over a few seconds, no search over
  large trees outside the repo. Read, design, write the code, the tests
  and the checks in your worktree; `rustfmt --check` on single files is
  fine. When everything that can be written is written, hand back with
  "ready to build", the files, and each open point.
- **Phase 2, when you are resumed with "build now".** Several agents
  build at once: put `CARGO_BUILD_JOBS=3` before every cargo command and
  in the environment of `check.sh`; `--offline`; build and test only the
  crates you touch, by name filter while you iterate (check that the
  filter matched something), the fast tier once at the end.
- GPU work only under the lock directory your prompt names, one command
  at a time, the lock taken just before and released just after; never
  hold it while compiling: build with `--no-run` first. Commands that
  wait for the lock run in the background with a log. All times are
  smoke figures; no timing-quality run.
- `spinext/steps/o1.md`, "Rules (also for steps o2 and o3)", and
  `spinext/steps/g3.md`, "Kernel safety", bind, with your worktree's path.
  A GPU case that times out twice on one kernel stops the work.
- No commit, push, stash or branch switch. No edit of an existing test,
  a protected file or an approved design beyond what the brief names.
  Where the design is open or contradicts the code, stop that part and
  report it; go on with the rest.
- No window, no `spinext-timing demo` or `app`, no `open`. Temporary
  files in the scratch folder your prompt names.
