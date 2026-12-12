# Spinext progress

Plan: [design/003](../design/003-spinext.md). Rules for builders:
[steps/README.md](steps/README.md). Review settings: [REVIEW.md](REVIEW.md).

To resume: read this file top to bottom, then the brief of the first
step whose state is not `done`. States: `todo`, `building`, `checking`,
`done`, `failed (n)`. Only the main session edits this file.

## S0: specification and test kit

| Step | What | Builder | State | Commit |
|---|---|---|---|---|
| s0-1 | `SPEC.md` | opus | building | |
| s0-2 | test kit crate with the exact-area oracle | opus | done | 32e34ef |
| s0-3 | resvg corpus: fetch script, loader, manifest | opus | done | 0998725 |
| s0-4 | `spinext-core`: scene and frame types, shared preparation | | todo | |
| s0-5 | scene generators and comparison tools | | todo | |
| s0-review | panel review, fixes, report, tag `spinext-s0` | | todo | |

## Log

- 2026-12-12: design/003 approved (D-8). Run started.
- 2026-12-12: s0-2 done (14 tests; checks rerun by the main session).
- 2026-12-12: s0-3 done (517 of 1,821 corpus tests in scope; checks rerun by the main session). Accepted deviations: the non-blank check applies only when some fill overlaps the surface; SVGs containing any `text` element are refused by scanning the XML; extra refusal reasons (non-antialiased shape-rendering, miter-clip joins, unreadable files). Watch in S1: kurbo and tiny-skia may dash closed paths differently.
