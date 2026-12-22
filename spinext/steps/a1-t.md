# a1-t: tests and skeletons for design/020 step a1 (damage counts)

You are the test agent (D-19): tests and skeletons only; a different
agent builds. Branch `spinext-020` (a0 is committed there). Design:
`design/020-spinext-application-blocks.md` (Approved, D-98): the Steps
table's row a1, section 1 (the `tile-copy` group, `app-counts`, the
feature `app-blocks`), section 2's damage part (`app-counts damage`:
its rows, `window_rects`, the `--s2` self-check, the rule "in time",
`tile-copy`), section 7 (what is committed) and section 8 (the test
cycle: unit tests in the module, no new test executable, a1's
allotment of test time). Read `research/app-damage-swapchain.md`
proposals 1, 3 and 5 for what the counts are for, and
`spinext/reports/s2-data/frames.tsv` for the recordings the self-check
is against.

Write:
- Skeletons, behind `#[cfg(feature = "app-blocks")]` as section 1
  says: the `app-counts` command with its `damage` subcommand, the
  `tile-copy` unit and group, `MultiApp::window_rects` in the testkit,
  each with the names and types the design gives and bodies of
  `todo!()` (or a value that makes the tests fail for the right
  reason). Where the design leaves a name or a type open that a test
  needs, stop and report it; do not invent an interface.
- Tests, marked `#[ignore = "a1"]` where they cannot pass yet: the
  Steps table's Must pass (hand-made frames whose own, inherited and
  leftover tile sets and keys are worked by hand in the test's
  comments; the table's columns and header; `window_rects` against the
  recordings' window geometry; the `tile-copy` rows and that the unit
  is in no default set and is refused without the feature), and
  whatever else of section 2's damage part can be pinned without a
  GPU. The `--s2` check over all 27 recordings is a recorded run for
  the builder, not a test.
- Each test should fail under a plausible wrong implementation; say
  which, per test.

No existing test, protected file, renderer crate, default set, check
script or corpus file changes. Test time added: within a1's allotment
in section 8.

## Must pass

`spinext/scripts/check.sh fast OUT spinext-testkit spinext-timing` with
`FEATURES=baselines,app-blocks` and the environment the prompt gives:
every stage 0 with the new tests ignored where marked; and with
`IGNORED` set for the crates you touched, the ignored tests fail at a
skeleton or at their assertion, not from a compile error.

## Report

Files added or changed; the tests, what each pins and which wrong
implementation it catches; both check runs' status lines and totals;
seconds the new tests take; names or types you had to stop on; what
the builder needs to know.

## Rulings on the names the design leaves open (main session, 2026-12-21)

The design names commands, tables, columns and block names; these
code-level names are internal to the feature-gated module and are
fixed here so tests can be written. None changes a column, a block
name or a count of the design.

- **What is gated**: as the design's section 8 says, not as this
  brief's first paragraph said: the `Unit` variants, names and
  `--blocks` arms are always compiled, with the test that no default
  set names them; the workload modules, `app-counts` and the binary's
  dispatch are behind `app-blocks`.
- **Damage**, in `workloads::app_counts`:
  `pub fn tiles_of(damage: &[Rect], size: SurfaceSize) -> BTreeSet<(u32, u32)>`
  (16 × 16 tiles);
  `pub struct DamageRow` with one field a column of `damage.tsv`,
  named as the column (`recording` and `granularity` as the caller's
  strings or left to the writer, `frame: u32`, `startup: bool`, the
  counts `u64`);
  `pub fn damage_rows(scenes: &[SceneDesc]) -> Result<Vec<DamageRow>, String>`,
  a recording's frames in order, each scene's `frame.damage` its O_f,
  keys a tile from the staged model as section 2 says, K = 2 and 3
  both computed for every frame (the `inh2`, `left2`, `inh3`, `left3`
  fields); `DAMAGE_COLUMNS`, `DEPTH_COLUMNS`, `SUMMARY_COLUMNS` as
  `&[&str]` in the design's order. If `SceneDesc` cannot carry what
  the staged model needs, take the type the staged model's entry
  point takes and say so.
- **`_skip` means after the skip, everywhere**: `keys_own` is the
  keys of the frame's own tiles before the skip (`segment_packed`),
  `keys_own_skip` the keys of the same tiles after it
  (`segment_solid`); what the skip saves inside damage is their
  difference, read from the pair. `keys_left{K}_skip` and
  `depth.tsv`'s `keys_skip` are after the skip likewise. Mark it
  `READING` where the column is written.
- **`tile-copy`**: `pub const TILE_COPY_TILES: [usize; 4] = [8, 64, 512, 4000]`;
  `pub fn tile_copy_block(t: usize) -> String` giving exactly
  `tile-copy/{T} tiles; cpu; b2b warm` (two segments, as the design
  writes it); `pub fn tile_order(seed: u64, tiles: usize) -> Vec<(u32, u32)>`
  (a seeded order of distinct tiles of the 1280 × 800 surface) and
  `pub fn copy_tiles(src: &Target, dst: &mut Target, order: &[(u32, u32)])`
  (16 rows of 64 bytes a tile). Tests of these are CPU-only: the
  order is a permutation prefix (distinct, in range, the same for a
  seed), a copy changes exactly the listed tiles' bytes. The host's
  rows (`copy_wall`) are the builder's smoke run, not a test.
