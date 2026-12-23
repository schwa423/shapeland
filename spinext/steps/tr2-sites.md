# tr2: the renderer's trace sites, from the test step (D-110)

R is `spinext/crates/spinext-metal/src/renderer.rs` at `df7ceea`.

## Site list, with the rulings applied (all in R)

| Path | Function | Encloses | Arguments and source |
|---|---|---|---|
| rasterize_all | rasterize_all 3572 | whole body | - |
| rasterize_placed_all | rasterize_placed_all 3704 | whole body | - |
| rasterize_checked_all | rasterize_checked_all 3732 | whole body | - |
| flush | flush_queue_as 1899 | after the early `return None` (1907) to the return | fills, chains, items: the returned `log`; early: 1 if `early.is_some()`, else 0 |
| flush/settle | flush_queue_as | settle_for_compaction() 1914, only with a compaction due | - |
| flush/plan | flush_queue_as | plan_flush 1935 and plan_flat 1940 | - |
| flush/write_tables | flush_queue_as | write_tables 1973 and write_flat_tables 1975 | bytes: the sum of the two returns |
| flush/encode | encode_and_commit 2223 | 2236 to the end of the encode_flat_chains block (2368) | - |
| flush/encode/chain | loops at 2317 and 2488 | loop body | fills: chain.fill_count() |
| flush/submit | encode_and_commit | 2373 to 2377; only with a command buffer of its own | value: committed()'s return |
| flush/clear | flush_queue_as | self.queue.clear() to self.queue_cell_runs.clear() (after 1984) | - |
| validate | render_in_place 1457; Renderer::render 3664 | validate_frame; validate_render | - |
| frame_tables | render_stages | statement 2929 | - |
| place_items | render_stages | 2934 to the end of `let plans = match ..`, the per-band calls (2952) too: once a render | - |
| encode | issue 3015 | 3089 to the end of the pass loop | passes: plans.len() |
| encode/pass | issue | loop body 3097 | - |
| submit | issue 3294 to 3297; render_stages 2918 to 2920 (no damaged tile, flush joined) | as given | value: the render's |

Order by start: settle?, plan, write_tables, encode (chain*), submit?, clear;
validate, flush?, frame_tables, place_items, encode (pass*), submit.

## TRACE.md rows the test asks for: 73, crate `metal`, track `measure`
- `frame/build/full/commit/layer_commit/`: the 3 batch calls, each with the 8 flush rows: 27.
- `frame/render_call/`: 8 flush rows and 6 render rows: 14.
- `frame/`: rasterize_all and rasterize_placed_all with 8 flush rows each, 8 flush rows, 6 render rows: 32.
Arguments in the order of the table above, in backquotes, separated by commas; `-` for none.

## Readings to confirm
1. `validate` also at R 3664 (render()): D-110 says "validating the frame"; the ruling names validate_frame.
   `the_slices_of_each_call` pins it.
2. `place_items` once a render, bands included; pinned by the bands part of the same test.
3. `frame/rasterize_checked_all` has no row: no block calls it outside the layer (grep).
4. `render_call/flush/submit` has a row, by the design and ruling 1, but cannot occur in the harness
   (it needs stages below Place).
5. `trace-diff --judged` refusal: status 1, "traced" in the message, nothing on standard output, no table written.

## Limits of the tests
- `recording_changes_nothing` and `nothing_is_recorded_unless_recording` pass today because there are no sites;
  they bind once the sites exist. Both pass on the reference with sites.
- In `recording_changes_nothing` the flat fills are flushed by their render, not early:
  `bytes_read_back` counts the overflow words of the staging sets a call finds complete (R 4081), a race
  after an early flush. The first version had this flake; since the change 25 of 25 runs passed on the reference.
- The bench block of `the_renderers_slices_in_a_run` is left out, with a SKIPPED line, without its scene file.

