# dmg: count damaged tiles whose pixels do not change (OQ-69)

Worktree `../spinext-dmg` (branch `spinext-dmg`, an experiment). Read
`research/spinext-same-pixels-damage.md` (your charter),
`research/app-damage-swapchain.md`, SPEC R39 to R44 and R50, and how step
a0 counts damage over the recorded sessions (design/020; its tool
reproduces all 810 frames in about a second and a half).

Build one example program, beside a0's tool, that answers questions 1 to
3, using the CPU renderers for pixels. No library code changes. Check the
idea's rule against pixels on every frame: a tile it calls unchanged whose
pixels differ is a bug, in the rule or the program; report which. Plant
one such bug and see it caught. It must run in about a minute, release,
at most 4 threads. Answer 4 and 5 from the code and committed tables.

Write `research/spinext-same-pixels-damage-findings.md`: the answer first,
one table of shares, what the figures do not show; mark measured,
inferred and from memory. Under 200 lines. Nothing about other engines
unless read in a source you name. Rules: `steps/o1.md` "Rules",
`steps/night-rules.md` phase 2. No GPU, no commit. Report under 250 words.
