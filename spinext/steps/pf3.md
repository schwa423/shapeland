# pf3: what is left of a Paris zoom frame under the second preparation, after q1 to q3

Findings only, on the side branch `spinext-017` (worktree
`/Users/josh/code/shapeland/.claude/worktrees/spinext-017`). You
change no tracked file except the new report
`spinext/reports/second-loop-profile-2.md`. You do not commit.

**This step repeats `spinext/steps/pf2.md`** at the present build:
read it (its method, its rules, what it tells you to read), then
`spinext/reports/second-loop-profile.md` (pf2's report: the rows, the
candidates) and `spinext/reports/second-loop-speedups.md` (what q1 to
q3 changed and measured). Where pf2 says `pf2`, use `pf3` for run
directories and the scratchpad
(`/private/tmp/claude-501/s/206079216828/scratchpad/pf3/`; give every
`run` its `--out` there, not under `target/timing-data`).

## The question

Run `q3-bench` [M]: a Paris zoom frame at 1280 × 800 under
`Preparation::Second` now takes 34.1 ms (`frame_wall`), 21.5 ms of CPU
(`frame_cpu`), 16.2 ms of it in `prepare_wall`; the first
preparation's frame takes 66.7 ms. Where do the 21.5 ms go now? Use
pf2's rows so the two tables can be read side by side, and say for
each of pf2's candidates 1 to 3 how much of its row is left and why.

Then rank what is left, in three classes, each item with the function,
the ms a frame on Paris 1280 × 800 it could save [I], and what would
have to be built:
- (a) changes no pixel, count, order or documented behaviour;
- (b) needs a change to design/017 (say which sentence or contract);
- (c) inherent at this design.

Also profile the crossing's dearer frame (the frame back to the home
view, which flattens all 50,620 paths; 84.9 ms) and rank it the same
way: it is the worst frame a zoom shows.

And the GPU side, as far as tables already written show it, without
new code: the frame's wall time is 34.1 ms where its CPU is 21.5 ms
and `gpu_cb_plain` about 12 ms; say how the CPU and GPU parts overlap
in this block (the demo waits for each frame) and so how much of a
CPU saving would reach `frame_wall`.

## Method

As pf2 (binary of this tree, the lock, `sample` for 10 s, blocks told
apart as pf2 did, timing unjudged and said so, no window, no
`compare`, no process name of another program anywhere, never read or
glob over `names.local.tsv`).

## The report

`spinext/reports/second-loop-profile-2.md`, at most 900 words: the
table beside pf2's, the crossing's table, the three ranked classes,
the overlap paragraph. No em-dash, no Unicode ellipsis.

## Reply

At most 250 words: the three largest terms with ms a frame, class (a)
in one line each, class (b) in one line each, the overlap answer.
