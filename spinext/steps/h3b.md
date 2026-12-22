# h3b: lent threads only where much is to be flattened (D-96, amending design/018 2 (b))

Branch `spinext-h3` (h3 is committed there as `468993b`). Read D-96 in
`plan/decisions.md`, design/018 section 2 (b), `spinext/steps/h3.md`
and `h3-t.md`.

## Why

The judged run `h3-bench` (`target/timing-data/h3-bench/compare.tsv`)
found Paris's crossings faster but every steady full pass 3.3 ms slower
(`prepare_wall` 15.7 to 19.0 ms): h3 runs two loops and one
`Layer::flat_held` lookup per unclipped instance in every full pass.

## The rule (D-96)

The demo takes the two-loop, threaded path only in a frame where it
expects at least 256 paths to be flattened, by an estimate that costs
nothing per instance:

- the frame's level is fresh: neither the layer's current level nor its
  kept level (every requested path then misses); or
- the previous frame of this `Stage` flattened 256 paths or more (on
  any thread).

Every other frame runs the single loop exactly as before h3 (the code
of `c1ceb3b`'s full pass: same decisions, same requests, same order;
misses flatten on the render thread inside `make`). Inside the
threaded path nothing changes (the 256 threshold on the collected
count, the ranges, the order of uploads). `set_flatten_threads(1)`
still forces one thread everywhere. Output bytes, `FlatId`s and
`SecondBuilt` are those of h3 and of one thread in every case.

If the layer offers no way to tell a fresh level without a lookup per
path (read `spinext-retain/src/layer.rs`: `level()`, the kept level,
`set_frame_level` or its present name), stop and report what accessor
is missing rather than add one unasked.

## Part 1: tests (test agent; new file only)

`spinext-timing/tests/demo_second_threads_estimate.rs`, cases marked
`#[ignore = "h3b"]` where they cannot pass on `468993b`:
- a steady frame (same level as the last, nothing missing) starts no
  thread and calls `Layer::flat_held` zero times: if no counter exists,
  add a `#[doc(hidden)]` read-only count to the demo's `Stage` beside
  `threads_started` (name it `held_lookups`), skeleton first;
- a frame at a fresh level with 256 or more paths starts n - 1 threads
  (as h3's test pins) and its bytes equal one thread's;
- a frame back at the kept level starts none and makes no lookup;
- a frame at an unchanged level that follows a frame which flattened
  256 or more takes the threaded path; one that follows a frame which
  flattened fewer does not;
- frames, flat-store hashes and `SecondBuilt` equal across thread
  settings 1, 2, 3 over a sequence that mixes all of the above.
Existing tests are not edited; `threads_frames_as_recorded` must still
pass untouched after the builder.

## Part 2: the change (builder)

In `spinext-timing/src/demo/frame.rs` only (plus the counter). Only
`#[ignore = "h3b"]` lines leave the test files. One mutation of your
own (for example the estimate always true: the steady-frame test must
fail), restored exactly.

## Must pass

`spinext/scripts/check.sh fast OUT spinext-retain spinext-timing` with
`GPU_LOCK`, `SPINEXT_CORPUS`, `SPINEXT_BENCH_SCENES` as the prompt
gives; test agent adds `IGNORED="-p spinext-timing"`.

## Timing (main session)

`compare c1ceb3b <h3b> --blocks bench-second --runs 16`: the steady
Paris blocks (zoom, rotate, fracpan, crossing-back-in, crossing-back-out)
must show no established slower `frame_wall`; `crossing-in` and
`crossing-out` keep an established faster one.

## Rulings after the test step's first report (2026-12-21)

1. **The kept level.** `spinext-retain` exposed no way to read it
   (`kept_level` is a private field). The builder gets a read-only
   accessor `Layer::kept_level(&self) -> Option<f64>` beside `level()`;
   the demo does not track the layer's state itself. Its skeleton and
   tests (`spinext-retain/tests/flat_layer_kept_level.rs`) come from
   the test agent. A frame's level is fresh when `begin_frame`'s
   result is neither `level()` nor `kept_level()` as read before it.
2. **Move frames.** "The previous frame of this `Stage`" is whatever
   frame came before, of any kind; a move frame flattened 0 paths.
3. `held_lookups` is reset for each full pass, as `threads_started` is.
   On a fresh frame the builder may skip the lookups altogether (every
   requested path misses): no test pins lookups there.
