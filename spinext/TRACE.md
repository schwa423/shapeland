# What a Spinext trace holds

The slices and counters that `spinext-timing run --trace` records
(design/021, section 5): one row per path. A renamed, added or removed
slice is a diff of this file; a test holds the sites to it both ways
(`spinext-timing`, `src/trace/tests/names.rs`).

- **Crate**: the slice's `cat`, its crate's name less `spinext-`.
- **Track**: the thread's name; `counter` for a counter.
- **Path**: the names from the track's root, joined by `/`; a counter's
  name.
- **Arguments**: the names on the slice; `-` for none. `items` is the
  count of the slice's loop.

| Crate | Track | Path | Arguments |
|---|---|---|---|
| `timing` | `measure` | `frame` | `sample`, `host_wall_us`, `host_cpu_us` |
| `timing` | `measure` | `frame/build` | - |
| `timing` | `measure` | `frame/build/shift` | `items` |
| `timing` | `measure` | `frame/build/full` | `instances`, `culled`, `clipped` |
| `timing` | `measure` | `frame/build/full/resolve` | - |
| `timing` | `measure` | `frame/build/full/place_instances` | `items` |
| `timing` | `measure` | `frame/build/full/place_groups` | `items` |
| `timing` | `measure` | `frame/build/full/commit` | `prepared`, `segments`, `placed`, `uploaded` |
| `timing` | `measure` | `frame/build/full/commit/layer_commit` | - |
| `timing` | `measure` | `frame/build/full/commit/release_due` | - |
| `timing` | `measure` | `frame/build/full/assemble` | `items` |
| `timing` | `measure` | `frame/render_call` | - |
| `timing` | `measure` | `frame/wait` | - |
| `timing` | `measure` | `frame/release` | `items` |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_all` | - |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_all/flush` | `fills`, `chains`, `early`, `items` |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_all/flush/settle` | - |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_all/flush/plan` | - |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_all/flush/write_tables` | `bytes` |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_all/flush/encode` | - |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_all/flush/encode/chain` | `fills` |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_all/flush/submit` | `value` |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_all/flush/clear` | - |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_placed_all` | - |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_placed_all/flush` | `fills`, `chains`, `early`, `items` |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_placed_all/flush/settle` | - |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_placed_all/flush/plan` | - |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_placed_all/flush/write_tables` | `bytes` |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_placed_all/flush/encode` | - |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_placed_all/flush/encode/chain` | `fills` |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_placed_all/flush/submit` | `value` |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_placed_all/flush/clear` | - |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_checked_all` | - |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_checked_all/flush` | `fills`, `chains`, `early`, `items` |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_checked_all/flush/settle` | - |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_checked_all/flush/plan` | - |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_checked_all/flush/write_tables` | `bytes` |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_checked_all/flush/encode` | - |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_checked_all/flush/encode/chain` | `fills` |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_checked_all/flush/submit` | `value` |
| `metal` | `measure` | `frame/build/full/commit/layer_commit/rasterize_checked_all/flush/clear` | - |
| `metal` | `measure` | `frame/rasterize_all` | - |
| `metal` | `measure` | `frame/rasterize_all/flush` | `fills`, `chains`, `early`, `items` |
| `metal` | `measure` | `frame/rasterize_all/flush/settle` | - |
| `metal` | `measure` | `frame/rasterize_all/flush/plan` | - |
| `metal` | `measure` | `frame/rasterize_all/flush/write_tables` | `bytes` |
| `metal` | `measure` | `frame/rasterize_all/flush/encode` | - |
| `metal` | `measure` | `frame/rasterize_all/flush/encode/chain` | `fills` |
| `metal` | `measure` | `frame/rasterize_all/flush/submit` | `value` |
| `metal` | `measure` | `frame/rasterize_all/flush/clear` | - |
| `metal` | `measure` | `frame/rasterize_placed_all` | - |
| `metal` | `measure` | `frame/rasterize_placed_all/flush` | `fills`, `chains`, `early`, `items` |
| `metal` | `measure` | `frame/rasterize_placed_all/flush/settle` | - |
| `metal` | `measure` | `frame/rasterize_placed_all/flush/plan` | - |
| `metal` | `measure` | `frame/rasterize_placed_all/flush/write_tables` | `bytes` |
| `metal` | `measure` | `frame/rasterize_placed_all/flush/encode` | - |
| `metal` | `measure` | `frame/rasterize_placed_all/flush/encode/chain` | `fills` |
| `metal` | `measure` | `frame/rasterize_placed_all/flush/submit` | `value` |
| `metal` | `measure` | `frame/rasterize_placed_all/flush/clear` | - |
| `metal` | `measure` | `frame/render_call/validate` | - |
| `metal` | `measure` | `frame/render_call/flush` | `fills`, `chains`, `early`, `items` |
| `metal` | `measure` | `frame/render_call/flush/settle` | - |
| `metal` | `measure` | `frame/render_call/flush/plan` | - |
| `metal` | `measure` | `frame/render_call/flush/write_tables` | `bytes` |
| `metal` | `measure` | `frame/render_call/flush/encode` | - |
| `metal` | `measure` | `frame/render_call/flush/encode/chain` | `fills` |
| `metal` | `measure` | `frame/render_call/flush/submit` | `value` |
| `metal` | `measure` | `frame/render_call/flush/clear` | - |
| `metal` | `measure` | `frame/render_call/frame_tables` | - |
| `metal` | `measure` | `frame/render_call/place_items` | - |
| `metal` | `measure` | `frame/render_call/encode` | `passes` |
| `metal` | `measure` | `frame/render_call/encode/pass` | - |
| `metal` | `measure` | `frame/render_call/submit` | `value` |
| `metal` | `measure` | `frame/validate` | - |
| `metal` | `measure` | `frame/flush` | `fills`, `chains`, `early`, `items` |
| `metal` | `measure` | `frame/flush/settle` | - |
| `metal` | `measure` | `frame/flush/plan` | - |
| `metal` | `measure` | `frame/flush/write_tables` | `bytes` |
| `metal` | `measure` | `frame/flush/encode` | - |
| `metal` | `measure` | `frame/flush/encode/chain` | `fills` |
| `metal` | `measure` | `frame/flush/submit` | `value` |
| `metal` | `measure` | `frame/flush/clear` | - |
| `metal` | `measure` | `frame/frame_tables` | - |
| `metal` | `measure` | `frame/place_items` | - |
| `metal` | `measure` | `frame/encode` | `passes` |
| `metal` | `measure` | `frame/encode/pass` | - |
| `metal` | `measure` | `frame/submit` | `value` |
| `simd` | `measure` | `frame/simd_rasterize_all` | `items`, `shared` |
| `simd` | `measure` | `frame/simd_rasterize_placed_all` | `items` |
| `simd` | `measure` | `frame/simd_render` | - |
| `simd` | `measure` | `frame/simd_render/validate` | - |
| `simd` | `measure` | `frame/simd_render/tables` | `items` |
| `simd` | `measure` | `frame/simd_render/bin` | `items` |
| `simd` | `measure` | `frame/simd_render/composite` | `items` |
| `simd` | `measure` | `frame/simd_render/composite/range` | `first`, `items` |
| `simd` | `simd worker` | `range` | `first`, `items` |
| `timing` | `counter` | `rasters_held` | - |
| `timing` | `counter` | `flats_held` | - |
| `timing` | `counter` | `flat_bytes_held` | - |

- `frame`: `sample` is the timed frame's index in its block;
  `host_wall_us` and `host_cpu_us` are the host's reads, which span more
  than the rows `frame_wall` and `frame_cpu`.
- A build is a `shift` (the frame moved the last one: `items` is its
  instances) or a `full`; both, only when a move's offset leaves its
  range and the full pass runs after all.
- `full`: `instances` is the instances the frame draws, `culled` those
  it left out, `clipped` its distinct clipped rasters.
- `place_instances` counts the scene's instances, `place_groups` its
  groups, `assemble` the instances drawn, `release` the stale rasters
  released.
- `commit`: `prepared` and `segments` are the fills prepared for the
  frame and their segments; `placed` and `uploaded` are 0 under the first
  preparation, which has no `release_due` either.
- The renderer's slices lie under the call that runs them: the batch calls
  under `layer_commit`, a render under `render_call`, and both directly
  under `frame` in the blocks without those two (`render:glyph`,
  `churn:glyph`), as is the `flush` of the `apart` blocks
  (`flush_no_wait`).
- `flush` is made by a flush that finds something to do. `fills`,
  `chains` and `items` (cell runs) are its log's; `items` is 0 on a flush
  of flat chains alone and counts the prepared chains' otherwise; `early`
  is 1 for an early flush, else 0.
- Under `flush`: `settle`, only with a compaction due, settles the pool,
  which may wait for the GPU; `write_tables` writes the prepared and the
  flat chains' tables, `bytes` their sum; `encode` has a `chain` a chain
  with its `fills`; `submit` is the commit of the flush's own command
  buffer, `value` its timeline value; `clear` empties the queues. A flush
  that joins a render's command buffer has no `submit`, and a chunked
  fill has neither `chain` nor `submit`. No block of the harness reaches
  `frame/render_call/flush/submit`: it takes a stage selection below
  `Place`.
- A render's: `validate` the frame, `flush` if something is queued,
  `frame_tables`, `place_items` (the place items and their candidates, of
  every band), `encode` with a `pass` a pass (`passes`), and `submit`,
  `value` the render's. Without a damaged tile only `validate`, the
  `flush` and the `submit` of its command buffer.
- `simd`'s batch calls count their fills in `items`; `shared` is those
  large enough to be rasterized on the renderer's worker threads, 0
  without workers. They have no slices of their own, on any track.
- `simd_render`: `validate` the frame; `tables`, the damaged tile rows and
  the frame's tables; `bin`, the instances listed by tile row (`items` of
  both is the frame's instances); `composite`, the damaged tile rows
  (`items`) composited. Without a damaged tile it ends with `tables`.
- `range` is a run of consecutive damaged tile rows that one thread took:
  `first` is the first one's place among the damaged ones, `items` their
  number. The ranges of a render lie within the time of its `composite`
  and hold each of its rows once. With worker threads they are on the
  workers' tracks, all named `simd worker`, as many as the thread pool
  chose: a few a thread, more as idle threads take work from others, often
  nearly one a row, never more. With one thread there is one, under
  `composite`.
- The harness has the workers' buffers made before the warm-up of a block
  that times `simd` (`SimdRenderer::make_trace_buffers`), so no traced
  frame holds that time. Renderers it does not time, such as those of the
  pixel checks, get none. A worker nobody asked makes its buffer before its
  first `range` of the session, without a slice of its own: that
  `composite` is longer by it.
- `frame`'s self time holds what no slice covers: the host's reads and, in
  the blocks without `render_call` and `wait`, the waits and the calls'
  parts outside the renderer's slices.
- Counters are recorded once a frame. The two of flats are 0 under the
  first preparation.

The GPU's work of a timed frame of the `bench` and `bench-second` blocks,
and of the blocks that share their frame, on tracks that are no threads.
The slices are the harness's (`timing`), written at the block's end from
the command buffers' times, and `names.rs` does not scan them: the
constants of `src/trace/gpu.rs` name them, and its test holds them to this
table.

| Track | Slice | Arguments |
|---|---|---|
| `gpu frame cb` | `frame_cb` | `value`, `keys`, `passes` |
| `gpu flush cb` | `flush_cb` | `value`, `early` |
| `gpu stages` | `place` | `cb_outside_span_us`, `clamped` |
| `gpu stages` | `sort` | `cb_outside_span_us`, `clamped` |
| `gpu stages` | `segment` | `cb_outside_span_us`, `clamped` |
| `gpu stages` | `composite` | `cb_outside_span_us`, `clamped` |

- `frame_cb` (`tid` 101) is a render's command buffer, GPU start to GPU
  end, with a flush that joined it; `keys` and `passes` are the render's.
- `flush_cb` is a flush's own command buffer; `early` as on `flush`. One
  that overlaps the one before it is on the next `tid` of 102 to 110, all
  named `gpu flush cb`; with a tenth at once the write of the trace is an
  error.
- The stages (`tid` 111) are in the blocks with stage markers alone, and
  only of a render of one pass. A stage runs from the end of one marker to
  the start of the next. The markers have GPU ticks and no host time, so
  the harness reads the CPU's and the GPU's clocks together
  (`sampleTimestamps:gpuTimestamp:`, the tightest of eight readings) before
  the run's first block and after each block's last frame, and the line
  through the first reading and the block's own places its markers.
  `cb_outside_span_us` is the command buffer's time that the markers' span
  leaves over. What of a stage would lie before the command buffer or after
  it is cut off; `clamped`, only then, is the time cut off in microseconds.
- The file's metadata has `gpu_clock_error_ns`, how far a stage's place may
  be off by those readings: the time between the two reads of the host's
  clock around a reading and one tick of that clock more, of the worse of a
  block's two readings, the largest over the blocks. `clock_slack_ns`, the
  host's clock against the recorder's, moves the command buffers and the
  stages alike.
- A block whose readings are of no use (a device that does not answer, or
  whose CPU time is not between the two reads) has its stages placed as if
  the last marker ended with the command buffer and a tick were a
  nanosecond: their durations and distances are measured, their place is
  not, and they can be off by `cb_outside_span_us`. The metadata of a file
  with such a block has no `gpu_clock_error_ns`.
- A flow (`commit`) joins the `submit` and the GPU slice of one `value`.
  It starts at the earlier of the `submit`'s middle and the GPU slice's
  start, but never before the `submit` starts, and ends at the GPU
  slice's middle. A GPU slice that starts before its `submit` is a fault
  of the clocks' mapping and is left to be seen: its flow starts at the
  `submit`'s very start, and when the GPU slice's middle is earlier still,
  Perfetto shows no arrow and counts a `flow_end_without_start`.

An event (a slice or a counter's value) takes 248 bytes in memory, so a
thread's buffer of 65,536 events, the default of `--trace-events`, takes
about 16 MB.
