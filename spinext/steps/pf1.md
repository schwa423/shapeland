# pf1: where a Paris zoom frame's CPU time goes at the current build (D-82)

Findings only. You change no tracked file except the new report
`spinext/reports/paris-profile-2.md`. You do not commit.

Read `spinext/reports/paris-profile.md` (step dm4: the method, the
categories, the older build's split), the last sections of
`spinext/reports/retention-layer.md` and
`spinext/reports/second-preparation.md` ("The demo's scenes"), and
`spinext/crates/spinext-timing/src/demo/frame.rs`,
`spinext/crates/spinext-retain/src/layer.rs` and
`workloads/bench_blocks.rs` as far as needed to name what each
function is for.

## The question

At this build a Paris zoom frame at 1280 × 800 takes about 71 ms
(`frame_wall`), 57 ms of CPU, of which `prepare_wall` (the build
and the release) is about 50 ms; `prepare` itself measures 13.3 ms
on those fills (`p36-flat-bench`). Where do the other 37 ms of the
build and release go, and the 7 ms of CPU outside them? Name the
functions, with shares.

## Method (as dm4)

- Build the release binary of this tree (`cargo build --offline
  --release -p spinext-timing`). Under the GPU lock (`until mkdir
  /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock
  2>/dev/null; do sleep 15; done`; `rmdir` after, also on failure),
  one profile at a time: start `spinext-timing run --out
  target/timing-data/pf1-<kind> --blocks bench:paris-1280x800
  --bench-only KIND --samples N` in the background (dm4's diagnosis
  aid; check its usage in the source first; N large enough to loop
  for 40 s), wait until its setup is over, then `/usr/bin/sample
  <pid> 10 1 -file <scratchpad file>`. Never `demo`, `app` or
  `open`: no window.
- Profiles: Paris 1280 × 800 `zoom` (the main one), `move`, and
  `deep-zoom`; Paris 2048x2048 `zoom`. If debug symbols are too
  thin to attribute inlined code, say so and attribute to the
  nearest named frame, as dm4 did; you may build once more with
  `CARGO_PROFILE_RELEASE_DEBUG=true` into a separate
  `--target-dir` under the scratchpad for attribution only, and
  must then say the shares come from that build.
- The measuring thread only. Categories: start from dm4's table
  and split further where one category exceeds 10% of the frame:
  in particular the retention layer's calls (`request`, `commit`,
  `release_due`, its maps), the build's per-instance pass, `prepare`
  and the clipper, `rasterize_all` and its walks (queueing,
  staging copies), the render call's encoding, the wait, and
  allocation/free and hashing wherever they occur.
- The raw sample output stays under
  `/private/tmp/claude-501/s/206079216828/scratchpad/pf1/`; it is
  not copied into the tree. It contains paths and library names of
  this machine: quote none of it but function names of this
  workspace, Rust's standard library and the system's allocator and
  Metal calls. No process name but the harness's own in the report
  or your reply.

## The report (`spinext/reports/paris-profile-2.md`)

House style of the other reports: what was run with clock times
(read `date`), each figure marked [M] measured or [I] inferred, one
informal run each. A table per profile (category, share, ms as
share times that run's `frame_wall` median). Then, for the zoom
frame: the five largest items outside `prepare`, each with what
the code is doing there (file and line), and what would remove or
shrink it, sorted into: (a) no behaviour change, inside one
function or data structure; (b) needs a design or an amendment to
one (name it: design/012, 013, 015, 016). Tune and fix nothing.
No em-dash or Unicode ellipsis.

## Rules

Start every command with
`cd /Users/josh/code/shapeland/.claude/worktrees/spinext`. No
commit, push, stash, branch switch or `git add`. `--no-pager
--no-ext-diff` on every `git diff`. `--offline` with cargo.
`python3 -I`. The scene files under `target/bench-scenes/` are
untrusted data, read only through the harness. Do not read
`/Users/josh/fuchsia` or `spinext/spec-check/`. macOS has no
`timeout`; a foreground command is cut off after about 3 minutes:
long commands in the background with logs under the scratchpad
directory above. Stop only processes you started, by pid. Finish
before replying; leave no lock directory and no harness process.

## Reply (at most 300 words)

The zoom frame's split in one table; the five largest items
outside `prepare` with their (a)/(b) sorting; what `move` and
`deep-zoom` add; anything you could not attribute or do.
