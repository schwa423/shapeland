# pf2: where a Paris zoom frame's CPU time goes under the second preparation

Findings only, on the side branch `spinext-017` (worktree
`/Users/josh/code/shapeland/.claude/worktrees/spinext-017`; design/017
is a Draft built there, g0 to g7). You change no tracked file except
the new report `spinext/reports/second-loop-profile.md`. You do not
commit.

Read `spinext/steps/pf1.md` (the method this step repeats, and its
rules) and `spinext/reports/paris-profile-2.md` (pf1's report: the
categories and the first preparation's split), then
`spinext/reports/gpu-transform-g7.md` and `gpu-transform-g5.md`, the
part "The demo under the second preparation (g7)" of
`design/017-spinext-gpu-transform.md`, and
`spinext/crates/spinext-timing/src/demo/frame.rs`
(`build_frame_second` and what it shares with `build_frame`),
`spinext/crates/spinext-retain/src/layer.rs`,
`spinext/crates/spinext-metal/src/renderer.rs` (`rasterize_placed_all`,
`plan_flat`, the flush's flat tables) as far as needed to name what
each function is for.

## The question

Run `g7-bench-second` [M]: a Paris zoom frame at 1280 × 800 under
`Preparation::Second` takes 48.3 ms (`frame_wall`), 35.5 ms of CPU
(`frame_cpu`), 25.9 ms of it in `prepare_wall`: 511 ns a fill over
50,620 fills. g5's frame on the same fills without the demo's culling
or layer spent 2.7 ms placing (`place_figures` with `validate_placed`,
53 ns a fill) and 7.2 ms queueing (`rasterize_placed_all`, 143 ns a
fill), and 7.7 ms in the render call. Where do the 25.9 ms go, and the
9.6 ms of CPU outside them? Name the functions, with shares, and for
each of the larger ones say what it does per fill and whether that
work is needed every frame (a candidate that changes no pixel and no
count) or is inherent.

Two side questions, answered only if the profiles or the tables
already in `spinext/reports/data/g7-bench-second/` show it without new
code: why Paris's `gpu_cb_plain` falls under `Second` in the demo
(16.4 to 11.9 ms) where g5's rose 2%; why Tiger 2048²'s move frame is
4.6% slower under `Second` (all in `gpu_cb_plain`, 1,646 to 1,742 µs)
when a move makes no layer call.

## Method (as pf1)

- Build the release binary of the side tree (`cargo build --offline
  --release -p spinext-timing`, the cargo workspace root being the
  worktree root). Set `SPINEXT_CORPUS=/Users/josh/code/shapeland/.claude/worktrees/spinext/spinext/corpus`
  and `SPINEXT_BENCH_SCENES=/Users/josh/code/shapeland/.claude/worktrees/spinext/target/bench-scenes`
  and `SPINEXT_REQUIRE_METAL=1` for every run.
- Under the GPU lock (as pf1), one profile at a time: start
  `spinext-timing run --out target/timing-data/pf2-<name> --blocks
  bench-second:paris-1280x800 --samples N` in the background, wait
  until the block you want is looping, then `/usr/bin/sample <pid> 10
  1 -file <scratchpad file>`. `--bench-only` does not apply to
  `bench-second` (design/017): the unit's seven blocks run in order
  (read `workloads/bench.rs` and `bench_second.rs` for the order and
  how to tell which block is in flight, for example from the run's
  output or elapsed time with N chosen so each block loops for 40 s
  or more). If you cannot tell reliably which block a sample belongs
  to, say so and say how you decided. Never `demo` with a scene, `app`
  or `open`: no window. Never `compare`.
- Profiles: Paris 1280 × 800 `zoom` under `Second` (the main one),
  the same unit's `crossing`, and for the baseline of the shared code
  `bench:paris-1280x800 --bench-only zoom` (the first preparation, as
  pf1). If time allows, `deep-zoom` under `Second`.
- Attribute as pf1 did: inclusive and self time by named frame, the
  demo's loop split by what the source says each part is (the cull and
  its boxes, the key and the cache lookup, the layer's `request_flat`
  and `request_with`, `place_figures`, `validate_placed`, `commit_flat`
  and its parts, `rasterize_placed_all`, the release, the instance
  loop, the render call's flush and its flat tables). Give shares of
  the sampled main thread and ms a frame scaled from the judged
  `frame_cpu`, and mark each figure [M] sampled or [I] inferred.
- Timing here is unjudged: say so in the report. No process name of
  another program in the report, your reply or any tracked file.

## The report

`spinext/reports/second-loop-profile.md`, at most 900 words: the
question, the method in four lines, one table of where the frame's CPU
goes under `Second` beside the first preparation's, the crossing's
table, then a ranked list of candidates: each with the function, the
ms a frame it could save on Paris 1280 × 800 [I], why it changes no
pixel and no count, and what would have to be built. No em-dash, no
Unicode ellipsis.

## Reply

At most 250 words: the three largest terms with ms a frame, the ranked
candidates in one line each, the side questions' answers or "not
shown", anything that contradicts g7's report.
