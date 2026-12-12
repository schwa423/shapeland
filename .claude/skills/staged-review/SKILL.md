---
name: staged-review
description: After a major round of revisions, stage the results as a review baseline so the user can annotate files inline and review via git diff --staged. Use at the end of any substantial doc/code revision round, and when the user says they're ready for their inline notes to be processed.
status: Tentative — trial run started 2026-08-16; revisit after a few rounds
---

# Staged-review workflow

The index is used as a review handshake between Claude and the user:

- **Staged** = the snapshot of Claude's latest revision round (the baseline).
- **Unstaged working-tree delta** = the user's inline notes, questions, and
  zany misplaced ideas, written directly into the files.
- The user reviews with `git diff --staged`; Claude reads the notes with
  `git diff`.

## After finishing a revision round (Claude)

1. Run `git status`. **If anything is already staged, stop — do not stage.**
   A review may be in flight: staging now would either move the user's review
   baseline or sweep their in-progress notes into it. Say so and leave the
   index alone.
2. If nothing is staged, stage the round (`git add -A`) and tell the user
   it's ready for review.
3. Untracked files never appear in `git diff`, so brand-new files must be
   staged (step 2) to become reviewable at all — another reason step 1's
   guard matters.

## While the user is annotating

- Do **not** react to their file edits, even if change notifications appear.
  They will explicitly say in chat when they're ready for a response.
- Do not modify tracked files during this window (it would tangle Claude's
  edits into the diff the user is treating as their own notes). Untracked
  additions are OK.

## When the user says they're ready (Claude)

1. Read the notes: `git --no-pager diff --no-ext-diff` (working tree vs.
   index). The flags matter: Josh has git configured with an external diff
   tool, so a bare `git diff` produces no terminal output.
2. Interpret, reorganize, and follow up: answer questions in chat; promote
   ideas into the proper homes (open-questions.md, roadmap.md, decisions.md,
   design docs); fix what's fixable immediately.
3. Clean as you go: the raw note text should be either integrated or removed,
   so the docs end the round publishable — notes are commentary, not content.
4. Anything ambiguous or contradictory: ask, don't guess.
5. Note: the user's raw note text lives only in the working tree — editing
   over it destroys it. That's by design (notes are ephemeral commentary),
   but quote anything worth preserving verbatim in chat before rewriting it.

## Where answers belong (comment vs. chat)

Not every review question is answered by adding a code comment. Classify
first:

- **Language/tooling education** ("what does `debug_assert!` do in release
  mode?"): answer in chat. An experienced practitioner of the language would
  already know, even knowing nothing about this problem domain, so a comment
  would be noise to the code's real audience. Ask whether to also record it
  in a comment; the default answer is no.
- **Domain/algorithm intent** (why this criterion, what invariant holds,
  what a step accomplishes): comments are welcome — this is what comments
  are for. Write them as though the code was always that way (revision
  coherence).
- **Design policy**: belongs in design docs / open-questions / decisions,
  with at most a pointer from the code.

For any review question, even ones that deserve modification of the code/docs,
feel free to ask questions to e.g. clarify the source of confusion, if you
deem it helpful.

## Closing a round

After processing, **leave the integration edits unstaged** and summarize what
went where. The index still holds the pre-notes baseline, so `git diff` now
shows the round's net change (baseline → integrated) for the user to inspect.
The user closes the round explicitly — typically by asking to stage (making
the processed state the next baseline) or to commit (which also makes review
diffs meaningful once history exists). Commit only when the user asks.

## Understanding ratings (at round close)

When a round that touched crate code closes, ask Josh to (re)rate the
crates the round covered, and record the answers in
`private/understanding.md` (the nested private repo; commit there). Two
independent axes, vibes not audits (scale in that file's header):

- **Context** — how the crate functions in the broader system (interface,
  performance characteristics).
- **Implementation** — depth of grokking the code itself.

Keep it lightweight: one question, all touched crates at once, skippable
("later" is a fine answer — don't nag within a session). Doc-only rounds
don't trigger this. Purpose (see OQ-21): the ledger aims the human-polish
budget and makes any un-reviewed landings visible rather than silent.
