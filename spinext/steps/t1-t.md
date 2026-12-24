# t1-t: second reader and tests for per-tile's CPU model (design/034, t1)

Tree: worktree `spinext-pt-model`, from `b8c7ae8a` (model written, never
compiled). While a timing run is on: reading and writing only.

1. From design/023 and design/034 alone, before reading the model, write down
   what each stage must give (records, slots, kinds, blocks, keys, ranges,
   blending), then compare with `src/model/per_tile*`. List departures.
2. Rulings of the main session on what the builder raised, to check:
   - a long tile starts at the first key of its topmost full opaque key's own
     `k0`, clip keys included, as a short list does;
   - the parts of a split shape share one pool range, so a fill row carries its
     own word base and stride;
   - a chain is split by slots as well as by records (2^20 of each).
   Say if one of them breaks a bound or a rule of the design.
3. Tests of your own, from the design and not from the builder's: lists at
   2,047, 2,048 and 2,049 keys with clips and groups in them and opaque keys at
   each run's edge; a split shape whose parts meet inside a tile; a slot with
   the most records; the pool full, growing, and compacted with live ranges;
   panning in and out; an evaluator of your own for a frame's keys. Frames
   against `cpu` at tile sizes 4, 8, 16.
4. Mutations to run later, listed by file and line.

Rules: "Rules" of `spinext/steps/o1.md`; `wip` commits by path; the builder's
files are not edited.
