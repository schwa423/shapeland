# Steps q1 to q5: the demo's loop under the second preparation, speed-ups judged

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

## Steps q4 and q5 (from `second-loop-profile-2.md`'s class (a))

| step | commit | what | outcome |
|---|---|---|---|
| q4 | `3bf8d0d` | `spinext-retain`: the flat map and the segment counts in hash maps (`FlatTable`) | reverted (`02e197f`) |
| q5, item 1 | `60bfa45` | `spinext-metal`: a path's words written straight into the arena | reverted (`4a8b8f6`) |
| q5, item 2 | `60bfa45`, alone as `daa8c4d` | `spinext-metal`: the pool's `learn` reads each buffer's length and contents once (`Mapped`) | kept |

Runs, 2026-12-20 PST, each `--runs 16`, nothing else of ours running:
`q4-bench` (`1bd1378` against `3bf8d0d`) and `q5-bench` (`3bf8d0d`
against `60bfa45`) 10:06:02 to 10:53:16; `q4-bench-repeat` and
`q5-bench-repeat` 10:53:59 to 11:29:35; `q5a-bench` (`1bd1378` against
`b6a1c4f`, item 1 alone) 11:46:08 to 12:19:03; `q5b-bench` (`1bd1378`
against `daa8c4d`, item 2 alone) 12:33:26 to 13:04:47. The crossing
block is read only through its two frames taken apart per run.

- **q4** made Paris's steady frames slower in both runs: zoom
  `frame_wall` 34,101 to 39,002 µs, 1.144 [1.141, 1.146]; repeat 34,152
  to 38,994, 1.142 [1.121, 1.147]. Its crossing frames moved by about
  1 ms (cheaper and dearer 56,641 and 84,999 to 55,144 and 84,211).
  The profile's 4.6 ms for the tree's search was not there to save:
  the hash map's lookups cost more than the tree's [M]; why is not
  determined (the tree is searched in nearly its own order [I]).
- **q5, item 1** alone: Paris zoom 34,166 to 34,110 (0.998, not
  established); Paris's crossing frames 57,117 and 84,647 to 56,363
  and 85,309; Tiger's crossing frames 3,343 and 6,006 to 3,444 and
  6,149, slower in both runs that had it. No gain: reverted.
- **q5, item 2** alone: Paris zoom under the second preparation 34,227
  to 33,150 µs, 0.969 [0.964, 0.972], rotate and fracpan the same,
  established; Tiger's `frame_wall` not established different; Paris's
  crossing frames 57,150 and 84,651 to 56,111 and 85,495. Under the
  first preparation (`bench:paris-1280x800`) `frame_wall` is unchanged
  (zoom 66,710 to 66,646, 0.999 [0.998, 1.001]) while `frame_cpu` falls
  1.1 ms (0.978) and `gpu_cb_plain` rises 1.1 ms (15,632 to 16,744,
  1.071 [1.042, 1.080]), as in the two runs of q5 as a whole: the
  command buffer takes longer by what the CPU saves, cause not known.
  No frame is slower, one kind is 3% faster: kept.

A caution on small verdicts: `q5a-bench` gave the first preparation's
deep-zoom frame as established slower (12,109 to 12,472 µs, 1.030
[1.017, 1.045]) for a change that frame never runs, and `q5b-bench`
did not (1.002). A difference of a few percent between two binaries
can be established without a cause in the change.

After q1, q2, q3 and q5's second item a Paris 1280 × 800 zoom frame
under the second preparation takes 33.2 ms; the first preparation's
takes 66.7 ms.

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
harness's own commit hash set aside), 0 occurrences in each. The six
later runs the same way: 96, 92, 104, 103, 100 and 96 names, 0
occurrences in each.
