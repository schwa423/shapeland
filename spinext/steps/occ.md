# occ: how full the GPU is, from the command line (D-132)

Start only after the judged per-tile run. A script,
`spinext/scripts/gpu-occupancy.sh`, and its reader, in Python's standard
library. It records one short run of a given program with `xctrace`
(template Metal System Trace, instrument Metal GPU Counters), exports the
counter "Compute Occupancy" and the program's own GPU intervals, and
prints for each command buffer label or each stage: GPU time, mean
occupancy, samples. The trial: `spinext/reports/independent-dispatches.md`.

- **Privacy (D-41).** The trace holds every process that used the GPU.
  Keep only the launched program's rows; never print, log or commit
  another process's name, only a count. Traces and exports go to the
  scratch directory given, and are deleted at the end unless kept by a
  flag; none is ever committed.
- **Size.** 3.4 s gave 201 MB of trace and 1.6 GB of exported counters.
  Bound the recording by default to about a second; read the export as a
  stream; find out whether one counter can be exported alone.
- **Reach.** First establish whether stages inside one command buffer can
  be told apart (shader profiler intervals, encoder list); if not, say so
  and report whole command buffers. Do not change the renderer.
- Recording slows the program: its times are never quoted as timings.
- No window, no foreground, the GPU lock for every run, tests of the
  reader on a small synthetic export, no `--no-prompt`.
