# Steps q1 to q3: the demo's loop under the second preparation, three speed-ups judged

Side branch `spinext-017` (design/017 is a Draft; nothing here is on
`spinext`). The three candidates of `second-loop-profile.md` that
change no pixel and no count, each a builder step with tests of its
own (D-83 item 1), each timed against the commit before it. Tables:
`spinext/reports/data/q1-bench/`, `q2-bench/`, `q3-bench/`,
`q2-bench-repeat/`.

| step | commit | what |
|---|---|---|
| base | `6fa765d` | g7 as measured in `gpu-transform-g7.md` |
| q1 | `126a2d8` | `spinext-metal`: the flat arena's records in an id-ordered vector with a hash index, in place of a tree; a queued fill's base refreshed at the flush only after a compaction |
| q2 | `5752a95` | `demo/frame.rs`: each instance's control box resolved once (`Resolved::controls`); no per-frame box map |
| q3 | `1bd1378` | `spinext-retain`: `flat_bytes_held` a running total; a placed miss's segment count from the ref `request_flat` gave last |

## Runs

One chain, 2026-12-20 07:46:24 to 08:33:07 PST, nothing else of ours
running, one 90 s pause before q1 and one before q3: `compare A B
--runs 16 --blocks bench-second:tiger-1280x800,bench-second:paris-1280x800`
for each step, A the commit before, B the step. Then `q2-bench-repeat`
(08:33:52 to 08:39:50, Tiger's blocks only). No row withheld for
drift in any run.

## Results

Paris 1280 × 800, `frame_wall`, µs, the harness's medians and ratio
with its 95% interval; every row below is "established" [M]:

| step | zoom | ratio | rotate | fracpan | deep-zoom |
|---|---|---|---|---|---|
| q1 | 48,088 to 38,643 | 0.804 [0.799, 0.805] | 0.807 | 0.799 | 0.993, not established |
| q2 | 38,642 to 36,633 | 0.948 [0.944, 0.949] | 0.940 | 0.967 | 10,358 to 8,154, 0.787 [0.784, 0.799] |
| q3 | 36,658 to 34,063 | 0.929 [0.925, 0.933] | 0.930 | 0.927 | 1.006, not established |

A Paris zoom frame under the second preparation goes from 48.1 to
34.1 ms over the three steps (`frame_cpu` 35.3 to 21.5 ms); the first
preparation's frame measured 66.7 ms in `g7-bench-second`. Moves are
not established different in any step. Tiger's `frame_wall` is not
established different in any step; its `frame_cpu` on zoom falls 128
to 116 µs (q1) and 113 to 108 µs (q3), established.

The crossing block's two frames taken apart per run (as
`crossing_split.py` of `g7-bench-second` does), cheaper and dearer,
µs [M]: Paris 71,611 and 96,258 at the base; 59,347 and 90,073 after
q1; 56,860 and 84,791 after q2; 56,764 and 84,876 after q3. Tiger
3,401 and 6,003 at the base, 3,345 and 6,008 after q3. The harness's
own verdicts on that block are not used: its median falls on either
frame.

## The one slower verdict, and its repeat (D-66)

`q2-bench` gave two rows of Tiger's fracpan block as established
slower: `frame_cpu` 111 to 114 µs, 1.025 [1.004, 1.040], and
`prepare_wall` 45 to 47 µs, 1.053 [1.017, 1.087]; the block's
`frame_wall` was not established different. q2 removed a cache of
boxes kept across frames with one L, which a fracpan frame used [I].
The repeat on Tiger's blocks did not establish either row (`frame_cpu`
1.017 [0.997, 1.043], `prepare_wall` 1.017 [0.985, 1.080], `frame_wall`
1.004 [0.995, 1.006]): by D-66 the step stays.

## Not done

Candidate 4's second half (a hash index for the layer's flat map,
which changes the order `take_all_flats` documents) and candidate 5
(one validation a fill and an upload, which needs a trusted path
through `FlatRenderer`): both are changes to design/017.

## Privacy

Names check on each run's five exported files (`runs.tsv` and
`summary.tsv` of both sides, `compare.tsv`; no samples file is
exported): 94, 92, 107 and 100 names read from the runs'
`names.local.tsv` files (9 entries of `q3-bench` that are the
harness's own commit hash set aside), 0 occurrences in each.
