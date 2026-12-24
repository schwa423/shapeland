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

## Second round (the first brief was wrong)

The scripts are test frames, a few shots each; shown for half a second they
look like a slide show in a corner of the window. In the demo each stop is
**smooth motion at the display's rate over the whole window**: the same kinds
of change (fade, whole-pixel slide, slide under a clip, fractional slide,
radius), each a function of time with a period of about four seconds, eased at
the ends, with the panel and its travel sized from the window. The test
scripts stay as they are and are not played.

- Stops: own play (today's, still the start), still, then the five; `a` steps.
- The title names the stop and what was made in the last drawn frame, but
  changes at most four times a second, so it can be read.
- `still` presents nothing. A motion presents every update, and never sleeps
  on the main thread.
- Whole-pixel slide rounds its position to pixels, so its blur is kept;
  fractional slide does not, so its blur is remade.
- Tests, without a window: position at given times, the ends, rounding, the
  order of stops, the title's text and its rate.
