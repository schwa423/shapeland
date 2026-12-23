# pt1: design/023's CPU study of the integer coverage rule, rule I (builder)

Design: `design/023-spinext-per-tile.md` (Approved for pt0a to pt2,
D-112): section 1 in full with its proofs, section 2, **the Steps
table's row pt1**, predictions 4 and 8, "What ends the rule". Basis:
`research/spinext-gpu-scaling-followup.md`; `spinext/SPEC.md` R17 to
R36; `spinext/reports/review-023.md`.

Branch `spinext-pt1`, off `spinext`, **never merged**; CPU only, no GPU
and no lock. One agent for code and checks. Nothing existing changes:
no rule, golden, fixture, test or default. Rule I lives beside today's
in new modules, reached by the study's own tests and commands.

Build and show:
1. Rule I in Rust beside `cpu`'s rasterizer, as section 1 states it,
   and in `simd`'s form as far as its time can be told fairly.
2. Section 1's properties by test, at R7's extremes and on generated
   shapes: no crack at a shared edge, order of records, reversal,
   closed polygons cut at tile and band edges, 32 bits enough
   throughout, the bound of R36. A property that fails is the result:
   report it, do not repair the rule.
3. Slot-and-carry evaluation (the per-tile path's) equal to the
   sort-based path's sums under rule I, cell runs with R26's q
   included: whether one rule serves both paths, shown and not argued.
4. The record bound.
5. **Time**: `cpu` and `simd` rasterizing the corpus, Tiger and Paris
   under each rule, one thread, in alternation, about a minute in all;
   smoke figures, with the command for a judged run.
6. **What would change**: goldens that differ, how many pixels, and by
   how many levels at most and on average; the distance of each rule
   from exact area coverage, so that "closer to the true shape" has a
   number; tests that pin piece values; the rules of `SPEC.md` that
   would need new text. Lists complete against a grep.

## Must pass

Every property holds, or is reported as failed with its smallest case;
`spinext/scripts/check.sh fast OUT spinext-cpu spinext-simd` every stage
0; `git status` shows new files and module lines only.

## Report

The properties, one line each with what was run; both error figures;
the time table against prediction 8, called smoke; the lists' counts;
every departure; what a decision on the rule still lacks.
