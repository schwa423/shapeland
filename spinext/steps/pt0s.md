# pt0s: a slot stage for per-tile that does not grow with a raster's box (study, reading only)

The per-tile zoom step met its stop lines
(`spinext/reports/per-tile-zoom.md`). No building goes on there until the
owner says so (design/023). This study gives him what he needs to
decide: is the loss a fault of this form of the slot stage, or of the
approach?

Read: the report and its tables; design/023; `scratchpad/pt0b/REPORT.md`
(`/private/tmp/claude-501/s/206079216828/scratchpad/pt0b/`), its stage
tables above all; the code in `../spinext-pt0` (read only,
`spinext-metal/src/per_tile*.metal`, `renderer/per_tile/`); for
comparison `research/spinext-gpu-scaling-followup.md` (sections 7 to 11).

Settle, with figures and their sources marked measured, counted or
inferred:
1. **What the records stage does per slot, per record and per dispatch**,
   and which of these the 15.5 ms on Paris 2048 `crossing-back-in`
   follows (against 4.7 ms on `bench-second` and 0.38 on Tiger's). What
   one cheap measurement would confirm it?
2. **Forms that visit only tiles that hold something**: at least (a) rows
   of tiles with a start and end per row instead of a box; (b) counting
   touched tiles and a compact list by prefix sum over records; (c) a hash
   or a per-chain bitmap; (d) clipping the box to the surface or the
   instance's clip before slots are made (does it now? on a crossing much
   of a box may be off the surface); (e) a two-level grid (Josh's idea of
   64 × 64 over 16 × 16). For each: interior tiles, which have cover but
   no record (Josh's idea of one shared full tile applies here); passes
   and dispatches (nothing may grow with the number of items); memory;
   atomics; subgroup needs (none wider than 16 for the Pixel 9).
3. **Chains.** A chain ends at 2^20 slots; the frame needs 9 against the
   present 5, five in the closing command buffer. What does the better
   form do to that?
4. **What would then remain of the loss**, row by row for the 12 rows,
   under rule I and under today's rule, as ranges. In particular Paris
   2048 `bench-second`, which only ties: is the slot stage its cause too?
5. **Memory**: prediction 6 failed (1.42, 1.65, 3.02 of the pool's).
6. Is there a cheaper experiment than building the best form that would
   show whether per-tile can beat the present pipeline on zooms?

End with a recommendation in one paragraph: go on with form X as step
pt0e (what it must reach to go on, at what cost), keep per-tile for pans
and one-shot content only, or end it. Fair to both sides; the owner leans
towards per-tile for Android and wants the present pipeline improved
first where that is cheap.

Rules: section "Rules" of `steps/d025.md`: reading and writing only; no
cargo, no GPU. Write `research/spinext-per-tile-slots.md` (main worktree,
under 250 lines). Do not edit design/023. Report under 350 words.
