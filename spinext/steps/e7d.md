# e7d: the blurred panel's animations in the demo (writer; D-137 pick)

Step e7 plays five scripts of the blurred panel in tests only
(`src/cards/scripts.rs` in `spinext-timing`). Josh likes to look at the demo,
so let `demo --scene cards` play them: one key steps through still, fade,
slide, slide under a clip, fractional slide and radius, looping back and
forth, and the title names the script and whether this frame's blur was kept,
made in part or made whole. The scene starts still, as today. No new
dependency, no change to what a script draws, no kernel, no timing block, and
nothing drawn while the scene is still and unchanged, as today.

**Write only:** a timing run holds the machine. No cargo, rustc, GPU, app or
window. Work in a copy of `spinext/crates` in the scratch directory `e7d/`,
hand over one patch for the code and one for tests of the key, the order, the
loop's ends and the title's text. `rustfmt --check` on single files is fine.
