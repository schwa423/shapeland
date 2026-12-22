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
- `frame`'s self time holds what no slice covers: `flush_no_wait` of the
  `apart` blocks, and the host's reads.
- Counters are recorded once a frame. The two of flats are 0 under the
  first preparation.

An event (a slice or a counter's value) takes 248 bytes in memory, so a
thread's buffer of 65,536 events, the default of `--trace-events`, takes
about 16 MB.
