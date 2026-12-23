# op1-t: tests for "opaque" at each use of an image (D-130)

Worktree `../spinext-opaque` (branch `spinext-opaque`), after op1. A
different agent wrote the change; you write the behaviour tests it left
out. Read D-130 in `plan/decisions.md`, `spinext/steps/op1.md`, and
`spinext/SPEC.md` R14, R41, R46, R49, R50. Write from the text, not from
the implementation.

Tests, on `cpu`, `simd`, `metal` and its staged model where each applies:

1. One colour image painted opaque by one instance and not opaque by the
   next in the same frame, both orders, with pixels of alpha below 255:
   the first reads alpha 255, the second the stored alpha.
2. The flag on a coverage image changes no pixel (R49's promise).
3. The skip of what lies below an opaque paint follows the paint, not the
   image: with the flag on, nothing below shows and the work counters say
   it was skipped; with it off, over the same image, everything below is
   drawn.
4. R46: two paints of one image that differ only in the flag draw alike
   when every pixel's alpha is 255, and differ when one pixel's is not.
5. The same frame twice in a row with the flag changed between: the second
   frame shows the change (nothing kept from the first is stale).

New test files, or new tests in unprotected files. No edit of an existing
check, golden or protected file. If a test fails, do not fix the renderer:
report the case. Show that each test can fail: mutate, see it fail,
restore with `cp`, compare with `cmp`.

`gpu_items`'s `item_stage_hand_made_batches` was stopped once by macOS and
then passed ten times of ten. A second stop of that case ends the work.

Must pass: `check.sh fast` with the crates touched. Rules: `steps/o1.md`
"Rules", `steps/night-rules.md` phase 2, the last section of
`steps/pt0k.md`. Also correct the leftover wording that calls the flag the
image's in `research/spinext-gradients-findings.md`. No commit. Report
under 250 words.
