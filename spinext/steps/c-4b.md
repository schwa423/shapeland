# c-4b: test kit, part 2: generators, sequences, corpus entries and goldens with clips

Fifth build step of the clip milestone (design/005 as amended, D-11).
Read `spinext/steps/README.md`, `design/005-spinext-path-clips.md` (the
approval list, items 3 to 6, and the testing plan), `spinext/SPEC.md`
R13, R47 item 11, R48, P5, P6, and the new check in
`spinext/crates/spinext-testkit/src/conformance/clips.rs` (check 14).
You may not change `spinext-cpu/src/**` or `spinext-core/src/**`. If
anything you add fails against `cpu`, stop and report the case: do not
change the test to fit `cpu`, nor `cpu`.

## What to do

1. **Generators** (`spinext-testkit/src/generate.rs` and what uses it):
   a setting that gives some groups a clip (a raster of the scene, a
   whole-pixel offset), off by default. With it off, every generated
   scene, sequence and pinned hash is byte for byte what it is today;
   show that with the existing pinned-hash tests unchanged. With it
   on, scenes include: clipped groups at opacity 255 and below, nested
   clipped groups, a clip raster shared with an instance, a clip whose
   offset puts it partly or wholly off the surface, and clipped groups
   with no instance.
2. **R47 item 11's last clause** (items 9 and 10 on clipped frames):
   in check 14, on generated clipped scenes, damage-only renders equal
   the full render on D_T and leave other pixels untouched; tile sizes
   4, 8 and 16 agree; and seeded frame sequences with clip changes
   (clip added, removed, moved by whole pixels, its raster released
   and re-rasterized) give the same bytes with and without raster
   reuse. Put this in `conformance/clips.rs`. Existing checks' bodies
   and tolerances do not change; if you need an existing private
   helper, a visibility change is the only edit allowed in an existing
   check's file, and you list each such line in your reply. If more
   would be needed, stop and report.
3. **The check stays tested:** at least two faulty renderers that pass
   every fixture-based case of check 14 but fail the new generated
   cases (for example: reuses a stale clip raster after its release;
   ignores a clip's offset change between frames; computes the factor
   over the damage box of the previous frame), each failing under the
   rule named. Say so if you cannot build one that passes the fixtures.
4. **Corpus:** add to the manifest resvg's `masking/clip-path` entries
   that use only plain shapes (paths, rects, circles, ellipses,
   polygons; `clipPathUnits="userSpaceOnUse"`; no text, no nested
   `clip-path` on the clip's children unless the converter maps it to
   nested groups exactly, no `mask`). The converter
   (`spinext-testkit/src/corpus.rs`) maps `clip-path` on an element or
   group to a group clip, `clip-rule` to the clip raster's fill rule,
   and returns Unsupported for what it does not map. List every
   `masking/clip-path` entry with one of: added and passing, added and
   failing, left out (with the reason). **Do not add any line to
   `corpus-exceptions.txt`, and do not change tolerances:** an entry
   that fails stays failing in your tree and you report it with its
   differing-pixel count and largest difference; the main session
   takes it to Josh. Stroked entries follow the standing policy: keep
   them, do not chase stroking fidelity.
5. **Goldens:** new entries only. Add built-in clipped scenes to the
   scene list in `goldens.rs` (the list and the imaged-names list are
   the only parts of that file you may touch; nothing in the check,
   the comparison or regeneration changes): at least a hand-built
   scene with a rounded-rectangle window clip over content that
   extends past it, a clip nested inside it, and a translucent clipped
   group on top; and two generated clipped scenes at fixed seeds. One
   of them is imaged if the imaged list has room under its limit.
   Then regenerate with the documented command. `goldens.txt` may only
   gain lines: every line present today must be byte-identical
   afterwards (show the diff has no `-` line), and the same for
   existing images.

## May change

`spinext/crates/spinext-testkit/src/generate.rs` and its tests;
`src/conformance/clips.rs`; `src/corpus.rs` (the `clip-path` mapping
only) and the corpus manifest (added lines only);
`src/goldens.rs` (scene list and imaged list only);
`goldens/goldens.txt` and `goldens/images/` (additions only);
`spinext/crates/spinext-testkit/tests/**` and
`spinext/crates/spinext-cpu/tests/conformance.rs` (new tests; an
existing test only where it asserts a count that grows, and say where).

## Must pass

- `SPINEXT_REQUIRE_CORPUS=1 scripts/presubmit.sh` (unless a corpus
  entry you added fails; then say exactly which tests fail and why,
  and run `cargo test --workspace --no-fail-fast`)
- `SPINEXT_REQUIRE_CORPUS=1 cargo test --release --no-fail-fast -p spinext-core -p spinext-cpu -p spinext-testkit`
- `spinext/scripts/check-fixtures.sh`
- `git --no-pager diff --no-ext-diff` shows: no `-` line in
  `goldens.txt` or the manifest; no change to `compare.rs`,
  `exact_area.rs`, `corpus-exceptions.txt`, fixture files, or the
  body of any existing check; in `goldens.rs` only the two lists
- the measurement data regenerates byte for byte

Reply with: files changed; the table of `masking/clip-path` entries;
the new golden names; each faulty renderer and the rule it fails
under; a mutation of your own for each new test group and the test
that caught it; every visibility-only line; test counts; anything you
stopped on or could not verify.
