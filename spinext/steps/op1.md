# op1: "opaque" moves from the image to its use (D-130)

Worktree `../spinext-opaque` (branch `spinext-opaque`). Read D-130 and
OQ-65 in `plan/`, `spinext/SPEC.md` R14, R37, R46, R49, R50 and the
reasons that name the mark (the ones around "marked opaque"), and
design/024 sections 1 and 5 and Appendix A.

- `ImageDesc` loses `opaque`; `Paint` gains it. For a colour image the
  paint's value has alpha 255 when the *paint* says opaque; on a coverage
  image it has no effect. One image may be painted opaque by one instance
  and not by the next in the same frame.
- `spinext/SPEC.md` and design/024 say so wherever they speak of an image
  marked opaque; R46's two paints draw alike when, for colour, both are
  opaque or neither. Plain words: a reader has not met "mark" or "kind"
  (D-126). design/024 is edited as if it had always said this, with one
  line in its header naming D-130.
- All renderers: `cpu`, `simd`, `metal`, its staged model, and the kernels
  where the flag travels in the image row (it moves to the paint row; keep
  both rows' sizes, or stop and say why not). The opaque skip of a painted
  instance reads the paint's flag.
- Everything that sets or reads it: test kits, conformance check 15, image
  scenes, generators, examples, the effects crate, tools. An edit to a
  test changes where the flag is set and nothing it checks.

**No pixel changes.** `goldens*.txt` are not touched and must pass as they
are; if one would change, stop and report. Add no new behaviour tests: a
second agent writes them after you (one image both ways in a frame; the
flag on a coverage image without effect; the skip following the paint).

Must pass: `check.sh fast` with the crates touched, on CPU and GPU, and
the image goldens on all four. Rules: `steps/o1.md` "Rules",
`steps/night-rules.md` phase 2, "Kernel safety" of `steps/g3.md`, the last
section of `steps/pt0k.md`. No commit but `wip` before a changed kernel's
first run. Report under 250 words, with the list of files by kind of edit.
