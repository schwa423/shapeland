# corpus-survey: what happens to the corpus if clip paths map everywhere

Read `spinext/steps/README.md` (binding), then
`spinext/crates/spinext-testkit/src/corpus.rs` (its module doc,
`ClipPaths`, `clip_paths_for`, `manifest_text`), the binary
`src/bin/make-manifest.rs`, `corpus-manifest.txt`,
`corpus-exceptions.txt`, and how check 12 (the corpus check,
`spinext-testkit/src/conformance/`) compares `cpu` with resvg's
reference and decides pass or fail.

## Why

A `clip-path` maps to a group clip only for files directly under
`masking/clipPath/`. When that limit was set, 119 other corpus files
were counted as loading if the mapping applied everywhere (markers,
nested `svg` viewports and the like). Josh decided (2026-12-13):
survey them first, then add the ones that pass. This step is the
survey. It decides nothing and leaves the repository as it found it.

## Do

1. Make `clip_paths_for()` return `ClipPaths::Map` for every path, as
   a temporary edit (keep a copy; restore it with `cmp` and `touch` at
   the end).
2. With that edit, produce the manifest text into a file in your
   scratch directory; do not overwrite `corpus-manifest.txt`. The new
   entries are those not in the committed manifest. Say how many there
   are (119 is the number from before; report what you find), and
   whether any committed entry disappeared (none should).
3. Run check 12's comparison with `cpu` on every new entry, by the
   check's own pass rule, using a scratch test or example that you
   delete afterwards (or a temporary edit you restore). Record per
   file: pass or fail, the bad pixel count and largest difference the
   check reports, and for a failure its cause as far as you can tell
   in a few minutes per cause (look at groups of files, not each one):
   a clip mapped wrongly, a feature unrelated to clips (stroking, text
   left out, an image), resvg behaviour we do not follow, or unknown.
4. Count the files that still do not load with the edit and now give
   `ClipPathNotExact`, per directory.
5. Confirm the committed entries are unaffected: with the edit in
   place, the corpus check on the committed manifest and the goldens
   tests of `spinext-cpu` pass as they do without it.
6. Restore every file. `git status --short` must be empty at the end.

## Write

`corpus-survey.tsv` in your scratch directory
(`/private/tmp/claude-501/s/206079216828/scratchpad/corpus-survey/`,
create it): one line per new entry: path, pass or fail, bad pixels,
largest difference, cause. Nothing in the repository.

## Constraints

- No file in the repository differs at the end; nothing is committed.
- No entry is added to `corpus-exceptions.txt`, even temporarily.
- The corpus is in `spinext/corpus/resvg` (fetched already; no
  downloads).
- Do not read `spinext/spec-check/` or anything under
  `/Users/josh/fuchsia` or `third_party/`.

## Must pass

- `git status --short` prints nothing.
- `SPINEXT_REQUIRE_CORPUS=1 cargo test -p spinext-cpu --test conformance`
  passes on the restored tree.

## Reply (at most 350 words; overrides the README's limit)

- Counts: new entries; pass; fail; by top-level directory and, where a
  directory has more than five, by second-level directory.
- Failures grouped by cause, each with its count, two example paths
  and the typical bad-pixel count.
- Files still refused as `ClipPathNotExact`, per directory.
- Whether the committed entries and goldens were unaffected.
- What enabling the mapping everywhere would need beyond the manifest
  (goldens lines, comments, tests that pin the 545 count, timing of
  the corpus check before and after).
- `Friction:` lines.
