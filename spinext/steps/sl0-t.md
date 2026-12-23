# sl0-t: tests for step s0 of design/027, paths without curves held across levels (test agent, D-19)

Design: `design/027-spinext-shared-levels.md` (**In review, not
approved**; built ahead on a side branch under D-83 item 3, never merged
before the owner approves it), row s0 and the sections it rests on; both
passes of `spinext/reports/review-027.md`. Lent threads (h3c) are not in
this branch and will not be merged for now (`spinext/PROGRESS.md`,
2026-12-22, 21:30).

Worktree `../spinext-sl` (branch `spinext-sl`, off `spinext`). Write in
`spinext-retain` only: `tests/flat_layer_shared.rs`, every item of the
must-pass, ignored for `sl0`, and the skeleton (the setting, the two
maps, `request_flat_shared`, the third sum, the cap, `flats_shared`)
that lets it compile, `todo!()` bodies, no existing line changed. Above
all:
- a path's shared flat equals the flat made at the frame's own level,
  field by field, for every level and at the extremes of R19b (this is
  the claim the design stands on; seeded paths, not only by hand);
- G2's refusal is still the caller's, at the frame's level;
- with the setting off nothing is counted, held or removed that is not
  today (the review's P1);
- the cap: a client that mints paths; a commit that fails; `clear`; the
  setting going off with flats held; a path asked for both ways;
- handles are freed once, and never while a frame can still use them.

No existing test is edited. Binding: `spinext/steps/night-rules.md`.
Where the design is open, list it with a proposal. Mutations for the
builder as a list. Report under 350 words.

## Rulings (2026-12-22 21:41 PST; design/027 is in review)

Open points 1 to 6 as proposed. The changed name of a refusal where
several checks fail is accepted: no caller tells them apart; the doc of
`request_flat_shared` says so. Point 2 costs at most a flattening again
at a later level change and never pixels; the report of s3 counts how
often it happens on Paris (expected never, under the 16 MB cap).
