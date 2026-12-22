# pt0a: design/023's first probe step, the pan frame of the per-tile path (builder)

Design: `design/023-spinext-per-tile.md` (Approved for pt0a to pt2,
D-112): sections 2 to 6, **the Steps table's row pt0a**, "How a row is
judged", "Predictions and stop figures". Background:
`research/spinext-gpu-scaling-followup.md` with the probe's code under
`research/spinext-gpu-scaling-probe/`, from which kernels may be taken.

Branch `spinext-pt0`, off `spinext`, **never merged**: a probe, so one
agent writes code and checks together. Existing behaviour stays the
default: the probe is reached only through its own blocks, and no
existing block, row, test, kernel or protected file changes. The
shared rules in `spinext/steps/o1.md` and "Kernel safety" in
`spinext/steps/g3.md` bind: every loop bounded, every index clamped,
an overflow sets the error word and never writes past a buffer.

Build what the row lists: slots a raster, bytes by need, the solid
mark, the keys stage (per instance, tiles found on the GPU as the
design has it, **nothing prepared on the CPU that the design puts on
the GPU**) with the opaque start, the damage mask, the blend with its
clip and even-odd branches in, today's-rule kernel. Blocks, each
beside the present path in the same command: `bench`'s move frame, and
a pan in both axes by amounts that are no multiple of 16; Tiger and
Paris; both sizes. Rows: `frame_wall`, `frame_cpu`, GPU by stage; items:
key count beside today's, bytes by content and by capacity.

**Honest frames.** What the frame's span covers on each side is the
same work from the same inputs; say what each side's covers, line by
line. No counter or readback runs on one side only. Do not tune one
side while the other stays: anything found that would also help the
present path is reported, not built.

## Must pass

1. 0 pixels differ from the present frame on every block's scene and
   offsets, over at least 32 frames; hashes equal over three runs.
2. `spinext/scripts/check.sh fast OUT spinext-metal spinext-timing`
   with the prompt's environment: every stage 0.
3. One smoke run of all the blocks, ending 0, with its seconds. The
   judged run is the main session's, at a gate: give its exact command
   and its expected minutes at 16 runs a side.

If the design cannot be followed somewhere, stop and report it.

## Report

What was built, with files and lines; the two spans' tables; the
checks; the smoke figures, called that; where the figures stand
against prediction 1 and the stops, **without a verdict**; every
departure from the design; what pt0d and pt0b need next.
