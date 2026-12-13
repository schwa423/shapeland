# c-4c: test kit, part 3: clips in scene descriptions, corpus entries, goldens

Sixth build step of the clip milestone. It finishes what c-4b stopped
on. Read `spinext/steps/README.md`, `spinext/steps/c-4b.md` (items 4
and 5 are yours, as changed below), `design/005-spinext-path-clips.md`
(approval list items 3 to 6), `spinext/SPEC.md` R13, R15, R48, and the
c-4b code: `src/generate.rs` (`Options::clips`), the generated cases in
`src/conformance/clips.rs`, and the scene types in `src/scene.rs`.
You may not change `spinext-cpu/src/**` or `spinext-core/src/**`. If
anything you add fails against `cpu`, stop and report the case; do not
change a test to fit `cpu`, nor `cpu`.

## What to do

1. **Scene descriptions carry clips properly** (`src/scene.rs`). Today
   a clip in a `FrameDesc` stores its fill id in a `RasterId`, and only
   `generate::to_frame` and `scene_fills` know. Make
   `FrameDesc::to_frame`, `SceneDesc::to_frame` and `used_fills`
   honour group clips, so every consumer of a description sees them.
   Prefer a typed field for the clip's fill over reusing `RasterId`
   for a fill id, if that stays within `scene.rs`, `generate.rs`,
   `conformance/clips.rs`, `play.rs`, `corpus.rs` and tests; if it
   would ripple into protected files, keep the convention, document it
   on the field, and say so. Then remove the duplicated handling from
   `generate.rs`. With no clips in a description, every result is byte
   for byte what it is today (the pinned-hash tests are unchanged and
   pass).
2. **One sequence player.** `src/play.rs` learns the clip step kinds,
   and the clip-aware player in `conformance/clips.rs` goes. Existing
   sequences play exactly as before (`tests/play.rs` unchanged).
3. **Check 14 takes the prepare function** like the other checks:
   `check_clipped_frames(prepare, renderer)`, and the one line in
   `run_all` that calls it. No other line of `conformance.rs` changes.
4. **Corpus.** `corpus.rs` maps a `clip-path` to a group clip where the
   mapping is exact, and `scene.rs`'s `from_corpus` carries it into
   the scene:
   - exact means: the clip's content reduces to one fill (one path
     after usvg's resolution, or several that can be one raster with
     one fill rule and the same coverage at every pixel as their
     union; if you cannot show that, it is not exact), with its
     `clip-rule` as the raster's rule and its transforms applied; a
     `clip-path` on the `clipPath` element itself maps to a nested
     clipped group; anything else returns Unsupported with a reason;
   - the clip's raster is placed at offset (0, 0); a clipped element or
     group becomes a group of opacity 255 with that clip, around its
     content;
   - **scope:** only files under resvg's `masking/clipPath/` enter the
     manifest through this. Files elsewhere in the corpus that use
     `clip-path` stay out of scope under the reason they have today.
     Say how you enforce that (it must not depend on the file's
     content), and report, without adding them, how many of those
     other files would load with the new mapping;
   - regenerate the manifest with `make-manifest`. Its entry lines may
     only gain lines; its generated count comments change as the
     counts do, and you show the comment diff;
   - **no line is added to `corpus-exceptions.txt` and no tolerance
     changes.** An added entry that fails stays failing in your tree:
     report it with its differing-pixel count, largest difference and,
     if you can tell from the picture or the numbers, the likely cause
     (for example resvg's isolated mask rounding, which design/005
     expects to agree only up to rounding). Stroked entries follow the
     standing policy: keep them, do not chase stroking fidelity.
   - give the table of all 62 files (`masking/clipPath`, `masking/clip`,
     `masking/clip-rule`): in the manifest before; added and passing;
     added and failing; left out, with the reason.
5. **Goldens: hand-built scenes only.** Generated scenes are not
   goldens (the generators call `sin` and `cos`, as `goldens.rs` says),
   so c-4b's "two generated clipped scenes" is withdrawn. Add to the
   built-in scene list one or two hand-built clipped scenes whose
   geometry is literal path commands (lines and cubic curves with
   literal coordinates; no trigonometric or other platform-dependent
   float function): a rounded-rectangle window clip over content that
   extends past it, a clip nested inside it, a translucent clipped
   group on top, and a clip with a fractional-pixel edge. One is
   imaged if the imaged list has room. In `goldens.rs` only the scene
   list and the imaged-names list change; `fixtures.rs` does not
   change. If a clipped scene cannot be rendered by the goldens check
   without another change to a protected file, stop and say which
   line. Regenerate with the documented command: `goldens.txt` and the
   images directory only gain entries (the corpus entries you added in
   item 4, if passing or failing alike render, and the new built-in
   scenes); every existing line and image is byte-identical.

## May change

`spinext/crates/spinext-testkit/src/{scene.rs,generate.rs,play.rs,corpus.rs}`,
`src/conformance/clips.rs`, the one call line in `src/conformance.rs`,
`src/bin/` (make-manifest, for the scope rule), `src/goldens.rs` (scene
list and imaged list only), `corpus-manifest.txt`,
`goldens/goldens.txt`, `goldens/images/` (additions only),
`spinext/crates/spinext-testkit/tests/**` and
`spinext/crates/spinext-cpu/tests/**` except `counters.rs` and
`compare.rs` (new tests; an existing test only where it asserts a
count that grows or calls a function whose signature you changed, and
say where).

## Must pass

- `SPINEXT_REQUIRE_CORPUS=1 scripts/presubmit.sh` (if an added corpus
  entry fails, say exactly which tests fail and why, and run
  `cargo test --workspace --no-fail-fast`)
- `SPINEXT_REQUIRE_CORPUS=1 cargo test --release --no-fail-fast -p spinext-core -p spinext-cpu -p spinext-testkit`
- `spinext/scripts/check-fixtures.sh`
- `git --no-pager diff --no-ext-diff` shows: no `-` line among the
  manifest's entry lines or in `goldens.txt`; no change to
  `compare.rs`, `exact_area.rs`, `fixtures.rs`, fixture files,
  `corpus-exceptions.txt`, or any existing check's body; in
  `goldens.rs` only the two lists
- the measurement data regenerates byte for byte

Reply with: files changed; how clips are typed in descriptions; the
table of the 62 files; the manifest's comment diff; the count of
other corpus files that would load; the new golden names and which is
imaged; a mutation of your own for each new group of tests and the
test that caught it; test counts; anything you stopped on or could
not verify.

## One more item, found when c-4b was checked

6. **A test gap in c-4b's generator tests.** With `new_group` never
   giving a clip (`choices.options.clips && false`), every test in
   `tests/generate.rs` still passes: windows and the empty clipped
   subgroups supply every category that
   `clipped_scenes_are_seeded_valid_and_varied` counts. Add an
   assertion that fails under that mutation, for example that over the
   300 seeds the share of groups made by `new_group` that carry a clip
   lies in a stated range around the half its doc comment promises,
   or a count of clipped groups that hold instances and are not
   windows. Show the mutation failing and restore it.
