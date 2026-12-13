# c-5b: a multi-app scene with rounded window clips, measured

Eighth build step of the clip milestone (design/005 step 5, second
half, and decision 2 of that doc: this step measures what rasterizing
clips costs). Read `spinext/steps/README.md`,
`design/005-spinext-path-clips.md`, `spinext/COUNTERS.md` (whole;
"Group clips" above all), `spinext/reports/s2-measurements.md` and
`s2-timing.md` with `spinext/reports/s2-data/` (README, `tables.py`),
`spinext-testkit/src/{multiapp.rs,multiapp/,workload.rs,scene.rs}` and
`spinext-cpu/examples/{measure.rs,measure/harness.rs,timing.rs}`.
You may not change `spinext-cpu/src/**`, `spinext-core/src/**`,
`COUNTERS.md`, or any existing report text or data file.

## What to do

1. **`multiapp::Config` gains rounded windows, off by default.** With
   a corner radius set, each window's group (R13) carries a clip: a
   rounded rectangle of the window's size, as a fill made of literal
   lines and cubics, placed at the window's position by the clip's
   whole-pixel offset. Windows of the same size share one clip fill.
   Window content is unchanged and already extends to the window's
   rectangle, so the clip alone makes the corners. Moving a window
   changes the clip's offset and makes no new fill; resizing one (if a
   recording does) makes a new clip fill; a window fading keeps its
   clip. With the setting off, every scene, recording and pinned hash
   is byte for byte what it is today.
2. **`workload.rs` knows clips:** a clip fill that is new in a step is
   counted with that step's new fills (rasterization counts), and a
   step's damage includes the union of a clip's old and new bounds
   when a group's clip is added, removed, moved or replaced, as
   design/005 says. With no clips, every result is unchanged.
3. **The harness writes a new data set for the clipped variant** and
   leaves the two existing files alone (`frames.tsv` and `summary.tsv`
   regenerate byte for byte): the same recordings, sizes, tile sizes
   and text granularities as S2 measured, with rounded windows on at
   one stated radius, in new files under `spinext/reports/s2-data/`
   (say their names in the README there). Each row has every column
   the existing file has, plus the ten counters of "Group clips", plus
   the rasterization counts of clip fills alone (segments, pieces,
   entries, keys at shift (0, 0)) per step. The motion classes are
   reported as today (a clip has no class).
4. **Timing** (`examples/timing.rs`, new rows printed after the
   existing ones, existing rows unchanged in form): `cpu`'s time to
   prepare and rasterize one window-sized rounded-rectangle clip
   against a plain rectangle fill of the same size; full-frame render
   of the clipped multi-app scene against the unclipped one at T4, T8
   and T16; and a window-sized damage render of each. State the
   machine was busy if it was.
5. **`tables.py`** gains the tables the report section needs, from the
   new files, without changing the output it gives for the existing
   ones (show that its existing output is byte-identical).
6. **Tests:** the pinned-hash tests for the unclipped multi-app scenes
   pass unchanged; new tests for the clipped variant (seeded and
   reproducible; every window group has a clip; same-size windows
   share a fill; a window move changes only offsets and makes no new
   fill; the clipped scene's frames validate and render the same at
   T4, T8 and T16); `workload` tests for a clip added, moved and
   replaced (new-fill counts and damage, hand-computed); a harness
   test that the new counters in the data rows equal `frame_counts`
   called directly.
7. **Do not write the report section.** Reply with the numbers and the
   new files; the main session writes the section.

## May change

`spinext/crates/spinext-testkit/src/{multiapp.rs,multiapp/**,workload.rs}`
and their tests; `spinext/crates/spinext-cpu/examples/**`;
`spinext/crates/spinext-cpu/tests/measure.rs` (new tests; existing
ones unchanged); `spinext/reports/s2-data/{tables.py,README.md}` and
new data files there. Nothing else; not `scene.rs` unless a helper is
missing, in which case say which.

## Must pass

- `SPINEXT_REQUIRE_CORPUS=1 scripts/presubmit.sh`
- `SPINEXT_REQUIRE_CORPUS=1 cargo test --release --no-fail-fast -p spinext-core -p spinext-cpu -p spinext-testkit`
- `cargo run --release -p spinext-cpu --example measure` leaves
  `frames.tsv` and `summary.tsv` byte-identical and writes the new
  files; a second run writes the new files byte-identically
- `python3 -I spinext/reports/s2-data/tables.py` exits 0
- goldens and conformance pass unchanged (the clipped multi-app scene
  is not a golden in this step)
- a mutation for each new group of tests, restored byte for byte

Reply with: files changed; the radius and why; for each recording at
8-pixel tiles and per-line text, clipped against unclipped:
`keys_damage`, `clip_keys_damage`, `keys_skipped`, the three
group-tile counts, `max_levels`, blends, and new-fill segments for
clip fills against all new fills; the timing rows; the mutations;
test counts; anything you stopped on or could not verify.
