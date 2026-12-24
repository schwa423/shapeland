# cpu1: three small CPU savings that change no behaviour

D-83 item 1; `research/spinext-cpu-frame-cost-findings.md`, section 2 items
1, 8 and 9 and section 4. Branch `spinext-cpu1` (worktree `../spinext-cpu1`,
off `spinext`). Rules: "Rules (also for steps o2 and o3)" of `o1.md`.

## Builds, each a separate patch that stands alone

- **A. Held paths in last frame's order** (`spinext-retain`, about 60
  lines): the entry after the one asked for last is tried first; the search
  from the root only when it is not the one wanted. No order, count or
  error that a caller can see changes.
- **B. The address and length of a table's buffer read once a batch, not
  once a row** (`spinext-metal/src/batch.rs` and its callers). Every write
  stays bounds-checked.
- **C. Each curve's segment count computed once in `flatten`**, kept from
  the sizing pass for the filling pass, as `prepare` does. Output bit for
  bit the same.

## Must pass

Own tests for each (A: against a plain model over random request orders,
insertions and drops; B: a write past the end is still refused; C: equal
output on the corpus and on random curves), and every existing test.

## Judged later, each alone against its base

`bench-second`, 16 runs a side. A is dropped under 1 ms on Paris's steady
zoom, C under 1 ms on its cold crossing, B if no row is established faster;
any of them if a row is established slower twice (D-66).

## Now: written, not compiled

A timing run holds the machine: **no cargo, no rustc, no GPU, no app.**
