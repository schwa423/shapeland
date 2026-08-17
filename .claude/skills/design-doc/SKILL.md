---
name: design-doc
description: Draft a Shapeland design doc for a subsystem and shepherd it through explicit user approval before any implementation begins. Use when starting a milestone, designing a subsystem, or when the user asks to "write up a design".
---

# Design-doc workflow

Every subsystem design is written down and approved by the user before
implementation (decision D-1 in plan/decisions.md). This skill defines the
lifecycle and template.

## Lifecycle

1. **Scope.** Confirm with the user what the doc covers and which open
   questions (plan/open-questions.md) it is expected to answer.
2. **Draft** `design/NNN-short-name.md` (next free number), using the
   template below. Keep it short enough to review in one sitting; link out
   rather than restating background.
3. **Review in chat.** Present a summary and the doc; the user comments;
   revise in place. Surface trade-offs honestly — the user wants options
   with a recommendation, not a fait accompli.
4. **Approval.** Only an explicit user statement of approval counts. Then:
   - set the doc's header `Status: Approved (YYYY-MM-DD)`;
   - append any decisions to plan/decisions.md;
   - mark answered OQs resolved in plan/open-questions.md;
   - tick/adjust plan/roadmap.md.
5. **Implementation** may begin only after step 4. If implementation reveals
   the design was wrong, stop, amend the doc, and get re-approval for the
   changed part — don't silently diverge.

## Template

```markdown
# NNN — Title
Status: Draft | In review | Approved (date) | Superseded by NNN
Answers: OQ-x, OQ-y

## Context
Why now; links to background.md sections and prior designs.

## Goals / Non-goals

## Design
The substance. Diagrams welcome. Name the crates/modules touched.

## Portability notes
What is core-portable vs. prototype-only; any impact on the
Forma-unmodified constraint.

## Testing plan
How this is tested, including any new test tooling required.

## Alternatives considered
Each with the reason it lost.

## Open questions introduced
New OQs to add to plan/open-questions.md, if any.
```

## Revision coherence

A doc is not its own history — git is. When new information arrives during
drafting or review (research findings, user corrections), fold it in as
though it had been known when the doc was first written. Never narrate the
editing process ("this turned out to be wrong", "the earlier draft
assumed…") or argue with statements that will never exist in any commit —
each commit should read as one coherent viewpoint. This rule is absolute
for anything not yet committed, including successive staging sub-rounds
within a review round; that coherence is much of the point of polishing
before committing. Citing real artifacts (research docs, upstream PRs,
code) as *sources* is good and encouraged; citing the doc's own drafting
history is not.

Revising already-*committed* text is a judgment call: default to the same
coherent rewrite, but if the old statement is load-bearing — other docs or
decisions cite it — an explicit revision note (and updates to the citing
docs) may be warranted.

## Responding to review comments

Not every inline comment maps to a text edit. Some are questions or
discussion-openers, and the right response is to engage in chat: sometimes
the answer alone resolves it, sometimes the conversation's outcome then
informs the edit. Don't force a premature "fix" into the doc just to clear
a comment — carry the question into chat, and leave a neutral placeholder
in the doc only if the pending decision affects surrounding text.

## Notes

- One doc per coherent design; split rather than bloat.
- Docs are living until approved, frozen after — subsequent changes go in a
  new doc that supersedes or amends the old one.
