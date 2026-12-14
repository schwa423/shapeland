# s4-design: draft design/006, the Metal renderer (S4)

You are a writer. You draft one design doc for Josh to review; you
write no code and change no other file. Nothing is built from it until
he approves it (D-1 in `plan/decisions.md`).

## What the doc is for

design/003 approved S4 in outline: its layout row for `spinext-metal`,
its milestone row for S4 (one stage at a time from the last stage
backwards, each fed by `cpu` for the stages before it, with the checks
named there), "Protecting the machine during S4", and the amendment
"the stop before S4". `spinext/reports/s2.md` section "Pre-S4
re-evaluation" kept that plan. Since then the GPU sort was built
(design/004, crate `spinext-sort`), path clips were added (design/005),
and S3 built `spinext-simd`. design/006 turns the outline into a plan
that step briefs can be cut from, and folds in what those taught. It
must not change design/003's scope or non-goals; where you think the
outline should change, say so as a question for Josh with options and
a pick, not as a decision.

## Read

- `.claude/skills/design-doc/SKILL.md`: the template and the rules
  (no drafting history in the doc; options with a recommendation).
- `design/003-spinext.md` whole; `design/004-spinext-sort.md`;
  `design/005-spinext-path-clips.md`.
- `spinext/SPEC.md` and `spinext/COUNTERS.md`: what every renderer
  must produce and count. The pipeline stages S4 ports are described
  there and built in `spinext/crates/spinext-cpu/src/`; read that
  crate's module docs and its `Renderer` implementation, and
  `spinext/crates/spinext-core/src/` for the trait and types.
- `spinext/reports/s2.md` (the re-evaluation and the measurements it
  cites), `spinext/reports/s3.md` (summary and "What comes next"),
  `spinext/reports/sort.md` (summary, then its last two sections).
- `spinext/crates/spinext-sort/README.md` and `src/lib.rs`: the sort's
  interface as built, its limits, its test and measurement hooks.
- `research/radix-sort-comparison.md` (Result and section 3),
  `research/metal-profiling.md`, `research/spinel-like-renderer.md`.
- `spinext/crates/spinext-testkit/src/`: the conformance checks,
  goldens, corpus and generated sequences a renderer is run against,
  and how `spinext-simd`'s tests use them.
- From the private review ledger
  `/Users/josh/code/shapeland/private/reviews/spinext-sort/ledger.md`
  read only items D6, D8, D9, E1, E2, D7 and D1. They are questions
  about the sort's public interface that were left for this doc. State
  each in your own words and answer it; quote nothing from that file
  (private material is not quoted into tracked files) and do not cite
  its path.
- `plan/open-questions.md` OQ-28 and OQ-29 (revisited after S4, not in
  it; S4 keeps the tile stack's element type a parameter), and
  `CLAUDE.md`.

Do not read anything under `/Users/josh/fuchsia`, nor any renderer or
sort implementation from outside this repository.

## Write

`design/006-spinext-metal.md`, `Status: Draft`, by the skill's
template. It must give:

1. **The stages and their data.** For each stage S4 ports (composite,
   sort, place, rasterize): its inputs and outputs as buffers (element
   layout, sizes, who allocates), what "equals `cpu`" means for it
   (byte-identical, or a named canonical form where order may vary),
   and how `cpu` feeds it during bring-up. Say what stays on the CPU
   in S4 and why.
2. **How the sort is used:** which variant and block size is the
   default and why (from the report's data; say what was not
   measured), key layout and `lo`, how the key count reaches the GPU,
   the two-buffer rule, command buffer and hazard-tracking use, and
   the answers to the interface questions above. If the sort crate
   needs changes first, list them as their own step.
3. **Clips, groups and the tile stack on the GPU**, to the depth
   SPEC.md requires for identical bytes, including the stack's bound
   and what happens at it.
4. **The steps**, in order, each small enough for one builder: what it
   builds, which tests exist before it (tests come from a different
   agent than the implementation, per design/003), and its pass
   condition. Include the timing step and what S4's report must show.
5. **Testing plan:** which existing checks run against `metal`
   unchanged, what new ones are needed (per-stage equality harness,
   the 200 repeated runs, fault and timeout cases), what runs under
   shader validation, and how the machine is protected (design/003's
   rules, plus what the sort work added: a commit before a new kernel
   first runs, named tests one at a time, a stop after two timeouts on
   one kernel).
6. **Presubmit and CI.** After the sort's merge, presubmit runs that
   crate's GPU tests in a debug build with shader validation: about 37
   minutes on the M1 Max on every run. CI's macOS runner may or may
   not expose a Metal device; the tests print and pass without one.
   Give options for how `metal` and the sort's GPU tests are gated
   (for example an environment variable that presubmit leaves unset
   and milestone checks set), with a pick.
7. **Alternatives considered** and **questions for Josh**: every place
   where he must choose, each with options and your pick, numbered so
   he can answer by number. Keep the list to choices that change what
   is built.

Write for Josh: he is a Fuchsia graphics expert who knows Spinel and
Flatland, reads summaries first, and wants options with a
recommendation. Lead each section with its conclusion. Define each
term of ours on first use. Cite files as `path` or `path:line`. Plain
prose, no em-dashes or Unicode ellipsis, wrapped at 72 columns. Do not
aim at a length; link out instead of restating background. Where you
do not know something (a Metal limit, a measurement nobody made), say
so and say which step finds out.

## Rules

- May change: `design/006-spinext-metal.md` only (new file). Do not
  commit, stash, switch branches or push. No builds, tests or GPU runs.
- Every `git diff` carries `--no-ext-diff`; Python as `python3 -I`.

Reply in at most 300 words: the plan's shape in five lines, the
questions for Josh by number with your picks, what you could not
establish, and `Friction:` lines.
