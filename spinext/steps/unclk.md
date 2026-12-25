# unclk: take the paired clock reading out of the tracer (Josh, 2026-12-25, D-180)

Tree `../spinext-unclk`, branch `spinext-unclk`, cut from `spinext`. The GPU's stages were
placed in a trace by reading the CPU's and the GPU's clock together (OQ-48, D-129's step t7;
commits f6b7efa0 and 07cfa8d7, with whatever later commits touched the same code). On this
Mac the placing before it was right to about 42 ns, so the pairing goes and that placing
("Without a GPU clock" in `src/trace/gpu.rs`) becomes the only one.

**Out**: `src/trace/clocks.rs` and its tests; `src/workloads/trace_clock.rs` and its command;
`ClockPair` and `sample_clocks` in `spinext-metal/src/renderer.rs`; the clock in
`session.rs`, `mapping.rs`, `file.rs`, `workloads/host.rs`; the header's error field and the
line that names it in `src/trace/tests/file.rs`; what `spinext/TRACE.md` says of them.
Files written with the field stay readable, if the reader needs no code of its own for it.
**Stays**: everything else of the tracer, the stages' tests of the placing that stays, and
`clamped`. Say in `gpu.rs`'s head why the placing may take a tick for a nanosecond and its
last marker's end for the command buffer's (right to about 42 ns here), what would show it
false on another machine, and that the paired reading is in the history at 07cfa8d7.

**Must pass**: every trace test that is left; clippy, fmt, doc of `spinext-timing` and
`spinext-metal`; no kernel or renderer behaviour changes. No existing test but those named
here is edited: a test that would need it is reported by its line. A test of the old placing
that f6b7efa0 or 07cfa8d7 removed or changed comes back as it was.

Rules: `o1.md` "Rules"; no GPU run (the main session runs the trace tests that need it).
Commit "wip unclk: ..." by path. Hand back: lines out, what stayed and why, commands.
