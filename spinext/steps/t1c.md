# t1c: the per-tile CPU model on chunks (builder)

design/037's part A, on branch `spinext-chunks` (from `spinext-pt-model`), under D-83
item 3: the draft has passed its review, Josh has not approved it, so nothing of this
is merged before he does. Only the CPU model; no kernel.

Read `design/037-spinext-coverage-chunks.md` whole, `spinext/reports/review-037.md`, and
the bookkeeping model `scratchpad/keep/ra1/books.py`. Build what "Steps" names for t1c:
the counter, `low` and `high`, the ring with wrapping arithmetic, the free list, pages
and enlarging the smallest in place, slot words as ranges in their own buffer, refusal
before encoding, `ERR_SHORT` apart from a wrong bound. The page form is a constant or a
parameter, so that the one-page form runs through the same tests.

Must pass: the model equals `cpu` on everything t1 did, 0 bytes; the random histories of
the review as a Rust test, with the four wrong readings as mutations, each caught; the
counter started 1,000 blocks below 2^32; the capacities of the eight rows as in the
design's table, by replay; both page forms.

Rules: `spinext/steps/evening-1224.md`. When the main session says that timing starts:
no compiling, writing only. Wip commits by path. Where the design is unclear, take the
smaller reading and say so in the hand-back.
