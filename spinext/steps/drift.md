# drift: judging builds that change the GPU's clock (study; reading only)

design/009 (D-45) calls a row "drift", and does not judge it, when the
calibration probes beside it moved between the builds: the machine is then
taken to have changed. Twice now the build itself seems to move the GPU probe:

- `shared-levels:paris-1280x800` `out-seen`: frame 0.593 and 0.578, the GPU
  probe before the block 434 to 259 µs, then 513 to 428; the CPU probe still.
- `research/spinext-shared-levels-gpu.md`: the GPU's clock level follows when
  a frame's first commit falls.
- `research/spinext-per-tile-open-points.md`: a cheaper rule reads slower,
  since the GPU lowers its clock when it has less to do.

**Questions.** (1) Over all committed `compare.tsv` files with probes, how
often does "drift" come with a GPU probe that moves the same way in repeats,
and how often with one that does not? (2) Which part of the probe is the
machine and which is left over from the block before it? (3) What rule would
tell them apart without letting a real change of the machine through: probes
run after a fixed settling load, the order of builds alternated, rows judged
by the share of the frame the moved probe can explain, times at an equal
clock? (4) For each: false alarms and misses on the data we have, and what it
costs in time. (5) What must stay: no row becomes judged after the fact by a
rule chosen because of that row.

Output: `research/spinext-drift-guard.md`, under 200 lines, charter first,
first page for a reader who does not know our code; a pick, and the question
for the owner. design/009 is approved: nothing in it changes without him.
