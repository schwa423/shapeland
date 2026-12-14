# corpus-add: clip paths are mapped for every corpus file (D-22)

Read `spinext/steps/README.md` (binding) and D-22 at the end of
`plan/decisions.md`. Josh approved exactly what this brief lists; do
nothing beyond it, and if anything does not come out as stated here,
stop and report instead of adjusting.

## Change (in `spinext/crates/spinext-testkit/`)

1. `src/corpus.rs`: `clip_paths_for()` maps clip paths for every
   corpus file, not only those directly under `masking/clipPath/`.
   Remove `CLIP_PATH_DIR` if nothing else needs it; update the module
   and item docs. Rewrite the unit test
   `only_files_in_masking_clip_path_map_clip_paths` to state the new
   rule (rename it), keeping a check that would fail if mapping were
   switched off for some directory.
2. `corpus-manifest.txt`: regenerate with the crate's `make-manifest`
   binary (the corpus is present; `spinext/scripts/fetch-corpus.sh` is
   not to be run). Expected: 665 entries, the 545 existing lines
   unchanged and 120 added. A survey's result is at
   `/private/tmp/claude-501/s/206079216828/scratchpad/corpus-survey/manifest-mapped.txt`
   (read only): your file should equal it; say if it does not.
3. `corpus-exceptions.txt`: add exactly these 13 entries under
   "Group H", each with that group's existing reason text, word for
   word, and a comment line above them: `# Approved by Josh,
   2026-12-14 (D-22): marker and context strokes; with their clips
   removed these differ by as many pixels or more.` No other entry.

   painting/context/in-marker.svg
   painting/context/in-nested-marker.svg
   painting/context/in-nested-use-and-marker.svg
   painting/marker/marker-on-circle.svg
   painting/marker/marker-on-line.svg
   painting/marker/marker-on-polygon.svg
   painting/marker/orient=auto-on-M-C-C-2.svg
   painting/marker/orient=auto-on-M-C-C-4.svg
   painting/marker/orient=auto-on-M-C-C-5.svg
   painting/marker/orient=auto-on-M-C-C-with-coincident-control-points.svg
   painting/marker/orient=auto-on-M-C-L.svg
   painting/marker/orient=auto-on-M-L-C.svg
   painting/marker/orient=auto-on-M-L-Z.svg

   Check each name against the manifest's spelling. If a file outside
   this list fails the reference comparison, or one inside it passes,
   stop and report: adding or dropping an exception is Josh's.
4. `goldens/goldens.txt`: gains one line per new manifest entry (120),
   produced by the documented regeneration command (`goldens.rs` says
   how). Every existing line stays byte-identical, and no other file
   under `goldens/` changes; show both with
   `git --no-pager diff --no-ext-diff --stat HEAD` and a count of
   removed lines (zero). If regeneration would change an existing line
   or image, stop and report.

## May change

`spinext/crates/spinext-testkit/src/corpus.rs`, `corpus-manifest.txt`,
`corpus-exceptions.txt` (the 13 lines and their comment),
`goldens/goldens.txt` (added lines only). Not `goldens.rs`,
`compare.rs`, `fixtures.rs`, any fixture, any conformance check, any
other crate, nor `design/`. Another agent may be writing
`design/006-spinext-metal.md` in this worktree: leave it alone, and do
not use `git add -A`, `git stash` or `git checkout` on paths you do
not own. You commit nothing.

## Must pass

- `SPINEXT_REQUIRE_CORPUS=1 scripts/presubmit.sh` (in the background;
  the GPU tests skip without `SPINEXT_REQUIRE_METAL`). Give the
  passed, failed and ignored totals and the corpus test's own counts
  (passed, excepted).
- `cargo test -p spinext-simd --release` (its goldens and corpus use
  the same lists).
- Mutation: make `clip_paths_for()` refuse clip paths under
  `painting/marker`; read the output; name the tests that fail
  (your unit test, and the manifest check); restore with `cmp` and
  `touch`.

Reply in at most 200 words: the counts above, whether the manifest
equals the survey's, the diff summary for the four files, the
mutation's result, `Friction:` lines.
