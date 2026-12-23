# e4-t: tests and skeleton for `shapeland-effects`, step e4 of design/022 (test agent, D-19)

Design: `design/022-effects.md` (Approved, D-111, amended by D-114),
read whole; the contract is sections 1, 4 and 5, the geometry sections
3b and 3c, the step is row e4: "`shapeland-effects` as pure logic";
must pass "P5 to P7; section 5's rule against brute force at m = 0 to
5; section 4's five stale cases, each as a sequence that is stale
without the rule; shares never summing past an allowance; no graphics
dependency". Q7 is answered (A) (D-114).

Worktree `../spinext-fx` (branch `spinext-fx`). New crate
`crates/effects`, package `shapeland-effects`, no dependency on a
graphics crate, none new from outside the workspace.

Write: (1) the public types and signatures the design implies, with doc
comments and `todo!()` bodies, kept as small as the must-pass allows;
the crate must not decide what the design leaves open (list it); (2)
tests, ignored for `e4`, one a must-pass item and one a rule of the
three sections, with the brute-force reference for section 5 written
independently of the rule; the five stale cases as sequences, each with
the naive key that makes it fail; seeded random scenes for depth,
allowances and shares; the projected shadow's geometry by example and by
property; (3) mutations to try once the builder is done, as a list.
Constants marked ° in the design are parameters, in one place.

Binding: `spinext/steps/night-rules.md`. Report under 400 words: files,
the test list against the must-pass, open points with a proposal each.

## Rulings (2026-12-22 20:59 PST; under D-119, listed in `plan/walkthrough.md`)

- The five choices in the skeleton are confirmed. Choice 4 (level two has
  no scale in its key) rests on D-114's (A).
- Open points, as proposed: 1 (m from the smaller sigma; what the wider
  axis then costs is step e6's to report), 2, 3, 4, 5, 6, 7, 8, 9.
- P6 is judged on pixel averages with at most two casters a plane; its
  wording is put to the owner. A change of order beneath a backdrop is a
  miss (section 4), the safe reading of the two.
