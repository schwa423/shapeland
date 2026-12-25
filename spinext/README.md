# Spinext

A vector renderer that retains the coverage of shapes from frame to frame. It draws the
same pixels on every backend: `cpu` (the simple reference), `simd` and `metal`.

- `SPEC.md`: what is drawn, rule by rule. `COUNTERS.md`: how work is counted. `TRACE.md`:
  the trace.
- `TESTING.md`: how the pixels are tested, and why coverage is compared by itself.
- `../design/`: one document for each design; `../plan/`: decisions, open questions, the
  glossary. `PROGRESS.md`: the log of the work.

## For the layer above

- **Give frosted glass something beyond the screen.** Glass near the edge blurs what lies
  beyond the edge too, as far as the blur reaches. Spinext renders whatever the scene has
  there. In a game that scrolls sideways, keep the hills and trees just past the window in
  the scene: a tree then tints the glass before it comes into the window. Dropped as soon as
  they leave the window, they would pop in the glass. The same holds for lists that scroll
  and for a wallpaper: one exactly as large as the screen ends at the edge, and the glass
  mixes in what is behind it. (The frame's own background colour never ends.) So let content
  reach past the screen by the blur's reach (`shapeland_effects::reach`).
  Not yet: a blur or a soft shadow beneath the glass is still cut at the edge (OQ-118).
- **Shapes without curves are cheaper to zoom.** A path of straight edges only is prepared
  once for every zoom level (`spinext-retain`); a single curve in it means that the whole path
  is prepared again at each new level. Where a picture joins separate pieces in one path,
  some straight and some curved, two paths can be cheaper. Split only pieces that do not
  touch, overlap or lie inside one another: a hole is part of its shape, and two shapes that
  share an edge show a seam.

## Principles

- **Strict input.** Spinext returns an error for input that its spec does not allow and
  never repairs it. The layer above is to have checked what clients send, and treats such an
  error as its own bug (`../plan/background.md`, "Where input is checked"; D-185). What a
  caller cannot check, memory and the GPU, is reported as such.
- **The reference decides.** `cpu` is written to be read; the other backends equal it byte
  for byte. Where a stage may differ, D-157 and D-158 say how.
- **Reasons are written down** where a choice could be questioned (D-164).
