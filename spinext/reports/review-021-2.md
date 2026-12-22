# Review of design/021, second pass

Reviewed: `design/021-spinext-frame-tracing.md` at `3a9ceee` (Status: Draft, 747 lines),
whole, against the first review (`spinext/reports/review-021.md`), D-103, and the code it
newly cites at `f92bef3` and at `cd5aab8` on `spinext-019`. Read only: no cargo, no test,
no GPU. Marks as before: [R] read, [I] inferred here, [W] fetched, [mem] from memory.

## (a) Verdict

**Ready after listed fixes: 3 must-fix (N1 to N3), each one or two sentences; 9
should-fix.** Every first-pass must-fix is settled in the text. The three new items come
from the revision's own changes: the split of t1 leaves the judged comparison able to
miss the sites it is meant to judge (N1); `spinext-simd` became a third crate with
always-compiled sites while section 1 still says two and t5 has no guard (N2); and the
new pick of Q4, the sampler and `symbol-diff`, is exercised by no step (N3). No third
pass is needed if they are taken as written.

## (b) M1 to M10: settled or not

- **M1 settled** (Context, first bullet; section 8 "Reading a result"; Q12). Residue: R4.
- **M2 settled** (Steps, "The replay"; Predictions, two rows). It can fail: both rows
  have a refuting figure and a consequence. Residue: N3, R2.
- **M3 settled** (`symbol-diff` in t1a; bases stated in Steps and in approval; Q3's
  text; Q11). Residue: R3.
- **M4 settled** (section 4, flows made by the writer; section 5, a GPU slice's
  `value`; t3's Must pass and its `stats` rows). The importer facts are the ones
  verified. No new fault found.
- **M5 settled** (section 3, "The stages": placement by marker ticks, one pass only,
  the bound as an argument, the clamp; t3 asserts each start). `renderer.rs` 5078-5082
  holds [R].
- **M6 settled** (section 8: rows from the traced runs' own `summary.tsv`, three runs a
  side, checksums in the header). `host.rs` 264-268 and `bench_blocks.rs` 512, 531
  hold [R].
- **M7 settled as to how a budget is read** (section 6's third column). As to when,
  the fix introduced N1.
- **M8 settled** (Steps, bases; "Where the inputs disagree"). The nine line numbers at
  `cd5aab8` all hold [R]. Residue: R1.
- **M9 settled** (header; section 7; approval). `compare.rs` 1990 and 2220 hold [R].
- **M10 settled** (Q4's pick is now the sampler; section 5 says what the item level
  would add and what stands against it). Residue: N3.

## (c) Must fix

### N1. The judged comparison can miss t1a's sites

Evidence. The always-compiled sites of `spinext-timing` (`frame`, `timed_frame`'s
stages, the builder's) are built in t1a, whose Run is `symbol-diff` only. The judged
comparison is t1b's Run, read in section 6 as "`spinext`'s tip against the branch's ...
before t1b's merge". Each step is "on a branch off `spinext`". If t1a is merged before
t1b is built, `spinext`'s tip already holds the sites and the comparison is of sites
against sites: the one judged check of t1's risk to hot code compares nothing. t1b
itself adds no site.

Fix. One sentence in Steps and section 6: t1a and t1b are one branch, merged together,
and the comparison is of `spinext` before t1a against that branch after t1b (or: the
judged comparison is t1a's Run).

### N2. `spinext-simd` is a third crate with always-compiled sites; section 1 says two, and t5 has no guard

Evidence. Section 1's conclusion and Q3 (a) name two crates, "neither core-portable nor
pure logic". The table under it gives `spinext-simd` a plain `dependency`, and "What
approval covers" lists "a dependency on it in `spinext-timing`, `spinext-metal` and
`spinext-simd`". `spinext-simd` is the CPU renderer that builds for Android today
(`check.sh` 79) and so, under D-103, the most portable renderer there is; OQ-20's rule
is that core-portable crates take the facade only by feature. Whether it is such a
crate is not argued. t5's Run has no `symbol-diff` and no judged comparison, though its
sites are always compiled into a renderer whose rows are compared (`simd` is the
reference and a baseline of the bench blocks).

Fix. Either say three crates and why `spinext-simd` is not core-portable in OQ-20's
sense (a std-only dependency that builds for Android, held there by Q9 (a)), or keep
its sites behind a feature. Give t5 the same Run as t2: `symbol-diff`, then the judged
comparison on the blocks that time `simd`. Q3 (a) names the crates as section 1 does.

### N3. No step exercises Q4's pick: the replay stops at the stage level

Evidence. Q4 (a) rests on "a function of its own collects its own samples and an
inlined one has none [I]" (Context) and on `symbol-diff` naming it. `symbol-diff` is
tested on hand-made lists and run on tip against branch; the sampler is run by no step.
The replay's predictions (both rows) are about slices only, and "the minutes from two
binaries to the answer" does not say what the answer is. The two replay binaries differ
in exactly one symbol, so the whole chain can be checked on them at no risk.

Fix. The replay after t2 ends with the chain of section 8: `symbol-diff` of its two
binaries (prediction: it lists the key's `hash` and no other function of the frame
path) and one `/usr/bin/sample` of each on the block `trace-diff` names (prediction:
that function holds samples in one and is absent in the other; the output is read and
not committed). "The answer" is the function's name, and the minutes run to it. False
at either link: Q4 returns to the owner.

## (d) Should fix

- **R1. Which of design/019's steps the base means.** Steps says "after design/019's f0
  is in `spinext`"; the sites are cited "as f0 leaves them" at `cd5aab8`, which holds
  f0 to f3 (`early_flush`, 1806, is f2's; `git log spinext..spinext-019`) [R]. If f0
  merges alone and f2, f3 later, the flush moves again under t2's sites. Say "the steps
  of design/019 that are merged", and that a later merge that moves a site reruns
  `symbol-diff` and updates `TRACE.md`, by the rule of section 2.
- **R2. The replay's `wait` and wall time.** Slices are wall time. On a tree with early
  flushes on (the default at the default capacity, `early_guard` at `cd5aab8` 1824) the
  GPU works while `finish` runs, so the half of the planted cost under `commit` can
  show as a shorter `wait` [I]: about −1.2 ms, more than "a tenth" in magnitude.
  State the prediction signed ("no rise over a tenth"), and add to "Reading a result"
  that with early flushes a CPU rise can be paid back in `wait`, so CPU-side paths are
  read against `frame_cpu`, not `frame_wall`.
- **R3. `symbol-diff`'s scope.** "The functions of the workspace's crates" and "any
  function of the frame path stopping the step" are not defined, and the recorder's own
  functions are new by design. Say: every symbol whose demangled name contains a
  workspace crate's name (so that a `hashbrown` or `core` generic instantiated with a
  workspace type counts: the map lookups themselves are such), less `spinext_trace::`;
  any difference left stops the step. Say that it prints names only, so a report may
  quote it.
- **R4. `commit`'s self time is not only the layer's.** The builder's closure also calls
  `take_retired`, `release_due_flat` and `flat_bytes_held` (`demo/frame.rs` 696-707),
  and `commit_flat` calls `upload_checked` a path on a frame that changes level
  (`layer.rs` 643-653) [R]: renderer calls with no slice. True on the plain zoom the
  replay uses (a step of 1.01 keeps the level), not on the crossing kinds. Give the
  closure two slices in t1a (`commit_flat`, `release_due`), both in `spinext-timing`,
  and say that uploads stay in the first's self time.
- **R5. `--trace-discard`.** Say that it drains at each block as `--trace` does and that
  an overhead comparison counts only if every run's `dropped` is 0: at 100 slices a
  frame, 31 frames and 80 blocks a run records about 248,000 events against a buffer of
  262,144, and a full buffer takes the cheaper path. Say what the item `trace` holds
  when there is no file.
- **R6. `HostClock`.** `Session::start(clock: HostClock, ...)` is left from before the
  clock went behind `clock::now`; with "no platform code" in the recorder, say what it
  is (the epoch and its host time, made by the harness) or drop it.
- **R7. Fifteen questions are too many for what they decide.** Five have no live
  alternative by the document's own argument, or follow precedent, and are the main
  session's to rule and report: Q6 (a harness detail; t1a and t1b already do both), Q9
  (one word in `check.sh`, which D-97 leaves to the main session), Q11 and Q12 ((b) is
  strictly worse in each, as the text says), Q15 (about t4, which is outside approval,
  and D-98's practice). Q8 can be a line under Non-goals. That leaves nine for the
  owner: Q1, Q2, Q3, Q4, Q5, Q7, Q10, Q13, Q14, each answerable from the document
  alone, each option with its cost, each pick defensible. Q10 (b) then says "t1a, t1b
  and t2" in words.
- **R8. Q2 under D-103.** On Android the system's own trace is Perfetto's protobuf
  [mem]; one timeline with it is what the second writer would buy. One clause in Q2
  (b), marked as memory.
- **R9. Predictions.** No row for a traced frame under 2 ms (the 30 µs budget, which
  section 6 states readably: `median_b` less `median_a`, on the three named units). The
  replay's time is "under 20 minutes°" and "over an hour: no gain"; say what 20 to 60
  minutes means (the prediction is false, the tool is kept).

## (e) The changes beyond the review

- **Q4's pick, t4 outside approval.** Sound. Nothing in the approved part depends on
  t4: no prediction, budget, step or approval item needs it; `level` in the metadata
  and the item is harmless; Q15 is conditional (and R7). The untested link is N3.
- **The replay as acceptance.** Able to fail (M2 above); placed after t2, on bases that
  make its tree hold `ab24a2c`. See N3, R2.
- **`--trace` without a file name.** Consistent in sections 7 and 8, t1a and the
  directory refusal; it removes the suffix rule and the path from every interface.
- **`--trace-discard`.** Sound, with R5.
- **The 30 µs budget.** Readable as stated (section 6, last row; Q7). R9 for its
  missing prediction.
- **D-103 in Portability notes.** Sound: the Apple parts are named and all lie outside
  the recorder. With N2.
- **Approval list.** Matches the steps, less N2. "About 4 hours alone on the GPU" now
  also holds t5's comparison if N2 is taken; say so.

## (f) Declining S12 (raw Mach ticks)

Right. S12 asked for two things, and both are done: the bracket is the tightest of
eight with a tested bound on `clock_slack_ns`, and the alternative is listed with its
reason. Keeping the recorder free of platform code is what D-103 asks, and `Instant`
serves Android as it is: there it reads `CLOCK_MONOTONIC` (the same `unix.rs`, the
non-Apple branch [R]), a clock Vulkan's calibrated timestamps can be read against
[mem]. What declining costs is a mapping within half of `clock_slack_ns` and a clock
read whose cost is not known. Add one clause: if `trace-cost` misses 100 ns on the
clock read, `clock::now` is where a per-platform read would go, and that is a stop for
the owner, not a step's choice.

## (g) House form

- No sentence narrates the drafting or mentions a review ("a reviewed draft" in Steps
  and Q10 is D-83's rule). No local path: the prebuilt is "on this machine in the
  cache that Perfetto's wrapper script fills"; `/usr/bin/sample` is the system's.
- One viewpoint, with two slips: section 1's "two crates" (N2), and "as f0 leaves
  them" (R1).
- Length: 747 lines against 609 and 629. About 80 can go with no decision lost: the
  questions of R7 (35); the item level reduced to one paragraph in section 5, with the
  t4 row, section 6's paragraph on it, Q15 and the "always compiled" alternative
  folded into it (25); "Where the inputs disagree", first two bullets, which Steps now
  states (6); section 4's paragraph on crates, which Q1 and the option table already
  carry (7); the Summary table's rows for Code generation and First unit, which go
  with Q11 and Q12 (2); "Testing plan" is already four lines.

## Could not verify, and why

- Whether early flushes change the replay's `wait` as R2 infers: nothing was run.
- That a sample shows the out-of-line hash and not the inlined one (N3): the same.
- The Android facts in (f) and R8 beyond `unix.rs`: from memory; nothing fetched in
  this pass.
