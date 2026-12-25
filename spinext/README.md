# Spinext

A vector renderer that retains the coverage of shapes from frame to frame. It draws the
same pixels on every backend: `cpu` (the simple reference), `simd` and `metal`.

- `SPEC.md`: what is drawn, rule by rule. `COUNTERS.md`: how work is counted. `TRACE.md`:
  the trace.
- `../design/`: one document for each design; `../plan/`: decisions, open questions, the
  glossary. `PROGRESS.md`: the log of the work.

## Principles

- **Strict input.** Spinext returns an error for input that its spec does not allow and
  never repairs it. The layer above is to have checked what clients send, and treats such an
  error as its own bug (`../plan/background.md`, "Where input is checked"; D-185). What a
  caller cannot check, memory and the GPU, is reported as such.
- **The reference decides.** `cpu` is written to be read; the other backends equal it byte
  for byte. Where a stage may differ, D-157 and D-158 say how.
- **Reasons are written down** where a choice could be questioned (D-164).
