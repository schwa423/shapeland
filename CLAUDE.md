# Shapeland

A prototype vector scene graph shaped like Fuchsia's Flatland2, on
Rust/macOS with toy versions of Fuchsia platform primitives. Start with
[plan/background.md](plan/background.md); it links to everything else.

## Collaboration rules

- **No implementation before an approved design.** Every subsystem gets a
  design doc in `design/`, explicitly approved by the user first. Use
  the `design-doc` skill for the workflow and template. (Decision D-1.)
- The `plan/` directory is the shared working memory:
  - `background.md` — vision and architecture (living doc; wins over
    `initial-prompt.md`, which is the frozen historical record).
  - `roadmap.md` — milestone sequencing; keep checkboxes current.
  - `decisions.md` — append-only decision log; record decisions when the
    user agrees to them, not before.
  - `open-questions.md` — stable-numbered OQ list; mark resolved with a
    pointer to the decision instead of deleting.
- `//private/` (gitignored; its own repo, schwa423/shapeland-private,
  nested in this checkout) holds Josh's private material:
  - `//private/diary/` — dated, verbatim reflections on how the project
    should be built. Distill actionable content into `plan/` and link
    back, never paraphrase away the original.
  - `//private/understanding.md` — Josh's per-crate understanding ledger
    (context vs. implementation axes); ask him to re-rate crates touched
    by a review round, and add a `—` row when a crate is created.
  - Nothing under `//private/` may be committed or quoted verbatim into
    this repo's tracked files without asking (D-7). Commit private/
    changes in the nested repo as part of normal doc upkeep.
- The `design/` directory holds one doc per design, numbered `NNN-name.md`.
- The `research/` directory holds deeper investigations (renderer
  characterization, etc.): a charter doc first, findings doc when run.
- When a conversation resolves an open question or makes a decision, update
  these files in the same session — don't let chat outrun the docs.
- After a long stretch of work without Josh (a milestone of an unattended
  run, for example), report the choices made along the way as well as the
  results, filtered by the criteria of D-34 in `plan/decisions.md`; the
  milestone report carries the same list.

## Workflow (provisional — D-3, revisit at OQ-13)

- Direct commits to `master`; no PRs while the repo is effectively solo.
- CI (GitHub Actions) runs fmt/clippy/tests on push; run
  `scripts/presubmit.sh` before committing.
- Commit only when the user asks, or when a task explicitly includes landing.

## Engineering conventions

- Renderer access goes through a narrow abstraction; nothing outside the
  renderer crate may depend on Vello types. Forma (in the Fuchsia tree, via
  Carnelian) must remain a plausible drop-in — and must never require
  modification (no lighting/shadow logic inside the renderer boundary;
  the copy in `third_party/fuchsia/`, there to be timed, changes only
  Cargo manifests, D-20).
  Timing baselines in Spinext are outside this rule: a Spinext crate may
  name a baseline renderer and what it needs to run (`vello_cpu`,
  `vello_hybrid`, `vello_common`, `vello`, `wgpu`, `pollster`) as
  dev-dependencies, or as optional dependencies of the timing harness
  behind its `baselines` feature, to time it (D-18, design/003,
  design/007 Q1, D-37, design/009).
- Keep the core-portable subset (scene graph, sessions, linking, damage
  rects) modular and free of prototype-only features (2.5D lighting,
  effects), per plan/background.md "Portability to Fuchsia".
- Check input where it enters. The layer that talks to clients refuses what is
  illegal, with a reason, before queuing it. Layers below are strict: Spinext
  returns an error and never repairs its input, and Shapeland treats that error
  as our own bug. Lower layers report only what couldn't be checked earlier, such
  as running out of memory or losing the GPU. (D-185)
- Sub-crates are testable and orthogonal; pure-logic crates (toy kernel,
  scene graph) must not depend on graphics crates.
- Code-comment style: no em-dashes (—) or Unicode ellipsis (…); ASCII `...`
  is fine, as are commas, colons, semicolons, parentheses. Math notation
  (superscripts like O(n²), ≤, ×) is welcome — it reads better than ASCII
  spelling.
