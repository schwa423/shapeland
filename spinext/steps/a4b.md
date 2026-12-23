# a4b: design/020 a4, follow-up (builder of a4): a cheaper page generator

Branch `spinext-020`, on a4 as built. Smoke figures of a4: at 32k
glyphs `build_wall` is about 3.4 of 4.2 ms of Glyph `retained`'s
`frame_cpu`, three quarters of it in `TextPage::scene`. Per glyph and
frame, `scene` looks the fill's key up in an ordered map and inserts
the fill into another. A client that keeps its page would do neither
for a glyph it already placed.

1. **`TextPage::scene` does no ordered-map work per glyph for a fill
   already seen in the same scene.** The way is yours (for example a
   table indexed by glyph and phase, filled as the scene is built;
   vectors reserved to the page's size). Its result does not change:
   the same fills, instances, order, keys and ids. Line's path is
   treated alike where it does the same work.
2. **`SceneDesc::to_frame`** is left alone if it is used outside the
   timing harness; say what its share is after 1.
3. **`typing`'s two damages** alternate and depend only on the page:
   compute both once, at the block's set-up, so that Glyph and Line do
   the same small work before each frame. Frame 0's damage stays the
   whole surface. No row changes.

No existing test is edited. Before changing `scene`, write one test
that pins its result against the present implementation on a small page
(both placements, typed on and off, a scroll with a phase), as a
digest or as the values; keep it in `textpage`'s own test module,
marked as a4b's. No timed row is added or removed.

Must pass: a4's three checks, and one mutation of the new table (an
index that mixes two phases) caught by a named test. Report
`build_wall`, `frame_cpu` and the slope a glyph before and after from
smoke runs of the 2k and 32k units, as smoke figures, and the untimed
set-up's time for both placements.
