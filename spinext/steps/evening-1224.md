# Evening of 2026-12-24: compiling is allowed again

The timing runs ended 18:20:14. For every agent resumed now, in its own tree:

- Set `CARGO_BUILD_JOBS=2`, `SPINEXT_CORPUS` and `SPINEXT_BENCH_SCENES` as before
  (they point into the main worktree). `--offline` always. Long commands in the
  background with a log in your own scratch folder; nothing longer than about ten
  minutes in one command.
- Every GPU or timing command alone under the lock directory `gpu.lock` in the
  scratchpad: `until mkdir LOCK; do sleep 5; done`, `rmdir` right after, also on
  failure. Hold it for one command, never while compiling (`cargo test --no-run`
  first): a full check shares it. A GPU test that times out twice on one kernel
  stops the work: hand back.
- Never open a window, never `open`, never `demo` with a scene.
- Compile, fix what the compiler and your tests find, then your mutations. A test
  another agent wrote is changed only if it contradicts the approved design; say
  which and why. No golden, fixture or exception is touched beyond what the design
  names. A step's stop rule stops you.
- No figure from now is a timing: the machine is busy.
- Commit by path as `wip`; no push. Hand back once, in short: what passes (counts),
  what was wrong and is fixed, mutations missed, what is left.
