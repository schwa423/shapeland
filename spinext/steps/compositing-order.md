# compositing-order: what Spinel, Forma and Vello do (OQ-30)

You are a researcher. You read source and write one prose note; you
change no code and run no builds or GPU work.

## The question (Josh's)

design/006's composite walks each tile's keys in painter's order
(bottom to top) and never stops early. Josh recalls that Spinel does
not: that it composites front to back and chooses its blend modes so
that it can stop when a tile is opaque, accepting results that are not
bit-identical to painter's order if the visual difference is minimal.
Is that right, and is it a direction for Spinext to explore? Also:
what do Forma and Vello do?

Read first: `plan/open-questions.md` OQ-30 and OQ-28; `spinext/SPEC.md`
R38 to R41 and R48 (blend, the per-pixel procedure with its stack of
levels for groups, the allowed shortcuts); `design/006-spinext-metal.md`
"Stage 1, ported first: composite" and "Clips, groups and the tile
stack".

## Sources, read only

- **Spinel**, in the Fuchsia checkout at `/Users/josh/fuchsia`, under
  `src/graphics/lib/compute/spinel/` (the render kernel and its
  styling opcodes, the styling and composition APIs, any docs in that
  directory or `src/graphics/lib/compute/docs`). If the directory is
  not in the working tree, find the last commit that had it with
  `git -C /Users/josh/fuchsia log -1 --format=%H -- src/graphics/lib/compute/spinel`
  and read with `git show <commit>^:<path>` and `git ls-tree`. Read
  nothing else in that repository except `src/graphics/lib/compute/`.
  Do not check anything out or modify it. Record the commit you read.
- **Forma**: the copy in this repository, `third_party/fuchsia/forma/`
  and `third_party/fuchsia/surpass/` (its README names the revision).
- **Vello**: the git checkout this workspace already depends on,
  under `~/.cargo/git/checkouts/vello-348d5f1672e79ca5/` (one
  directory per revision; `Cargo.lock` names the one in use): the
  sparse-strip renderers (`vello_cpu`, `vello_hybrid`,
  `vello_common`) and the GPU compute renderer (`vello`,
  `vello_encoding`, `vello_shaders`). Say which revision you read. No
  downloads.

## Write

`research/compositing-order.md`, for Josh (a Fuchsia graphics expert
who worked with Spinel; summaries first). Lead with the answer to his
question. Prose only: no code beyond identifiers and short
expressions. Cite `path:line` (for Fuchsia, at the commit). Mark each
statement as verified in the source or inferred. It must cover:

1. **Spinel:** the order in which a tile's keys or layers are
   processed, in the caller's terms (which layer id is on top) and the
   kernel's; which operation accumulates colour and what it computes
   (the formulas, in words and short expressions, and the precision of
   the accumulators); how and when it stops early (the opcode or test,
   per pixel or per tile or per subgroup, what "opaque" means there);
   how groups, their opacity and clips or masks interact with that
   (enter and leave, nested groups, what state is saved); whether the
   front-to-back result equals back-to-front source-over exactly, and
   if not, where the difference comes from and how large it can be.
2. **Forma** and **Vello** (CPU and GPU paths separately where they
   differ): the same points, briefly: order, any occlusion or
   early-out (per tile, per layer, solid-tile shortcuts), precision.
3. **What it would mean for Spinext.** Take SPEC's model as given
   (8-bit premultiplied levels, div255 rounding, groups as a stack of
   levels with a factor, clips on groups). For each of these say what
   it needs, whether bytes stay identical to SPEC, and if not what
   bounds the difference: (a) R41's exact shortcut, per tile (start a
   tile's key range at its topmost opaque full-tile key on the root
   level) and per pixel; (b) front-to-back accumulation with an
   early-out at 8 bits; (c) the same with wider accumulators (compare
   OQ-28's options); how each interacts with groups that are not
   passed through and with clips. Say what measurement would show
   whether it is worth it (S4's report will count keys beneath opaque
   full-tile content). Give a recommendation on whether and when to
   explore, and say plainly what you could not establish.

Do not design the change; this note is for a later decision.

## Rules

- May change: `research/compositing-order.md` only (new file). Do not
  commit, stash, switch branches or push in either repository.
- Every `git diff` carries `--no-ext-diff`; Python as `python3 -I`.
- No em-dashes or Unicode ellipsis; wrap prose at 72 columns; do not
  aim at a length.
- Other agents may be changing files in this worktree: leave them.

Reply in at most 250 words: the answer to Josh's question, the one or
two things that matter most for Spinext, what you could not establish,
`Friction:` lines.
