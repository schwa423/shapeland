# Probe and gathering notes of the GPU scaling research

Charter: [../spinext-gpu-scaling.md](../spinext-gpu-scaling.md).

- `notes/`: the three gathering notes, written by agents on cheaper
  models on 2026-12-21. They are working material: each claim carries
  its source, but the notes were not checked line by line. The findings
  document checks what it uses.
  - `spinext-pipeline.md`: Spinext's `metal` frame as dispatches,
    marks, elements and counts.
  - `vello-pipeline.md`: the compute Vello's stages at revision
    `9f56470`.
  - `spinel-subgroups-web.md`: this repository's notes on Spinel and
    subgroup operations, and web sources.
- The probe's patch and scripts are added here when it has run.
