#!/usr/bin/env python3
# Copyright 2026 the Shapeland Authors
# SPDX-License-Identifier: Apache-2.0 OR MIT
"""Every table and derived number of spinext/reports/s2-measurements.md.

Reads frames.tsv and summary.tsv from this script's directory and prints
labelled tables; then, from clipped-frames.tsv and clipped-summary.tsv
(the same recordings with rounded window clips), the tables labelled 8,
printed after every other so that the output for the first two files is
unchanged. Python 3 standard library only. Run from the worktree root as

    python3 -I spinext/reports/s2-data/tables.py

Conventions:

- A "step" is a frame k >= 1; frame 0 is the starting state, counted with
  whole-surface damage and every fill new, and is left out of every
  per-step figure. "mean/step" is the sum over steps 1 to 29 divided by
  29.
- static_3840x2160 has frame 0 only and appears only where named.
- Ratios are of sums (sum of numerators over sum of denominators), not
  means of per-frame ratios.
"""

import csv
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))

RECORDINGS = [
    "idle",
    "typing",
    "scroll",
    "scroll_eased",
    "scroll_fractional",
    "drag",
    "fade",
    "highlight",
    "mixed",
]
STATIC = "static_3840x2160"
GRANS = ["glyph", "line", "paragraph"]
TILES = [4, 8, 16]
CLASSES = ["aligned2", "aligned1", "aligned0"]
MOTION = ["rest", "moved_window", "moved_inside", "new"]
MOTION_FIELDS = [
    "instances_damage",
    "keys_damage",
    "entries_read",
    "blends",
    "source_reads",
    "source_entries_read",
    "carry_reads",
]


def load(name):
    with open(os.path.join(HERE, name), newline="") as f:
        rows = list(csv.DictReader(f, delimiter="\t"))
    for r in rows:
        for k, v in r.items():
            if k in ("recording", "granularity", "d_keys_per_tile", "w_keys_per_tile"):
                continue
            r[k] = int(v)
    return rows


FRAMES = load("frames.tsv")
SUMMARY = load("summary.tsv")

BY_KEY = {}
for _r in FRAMES:
    BY_KEY.setdefault((_r["recording"], _r["granularity"], _r["tile"]), []).append(_r)


def frames(rec, gran, tile):
    return BY_KEY[(rec, gran, tile)]


def steps(rec, gran, tile):
    return [r for r in frames(rec, gran, tile) if r["frame"] >= 1]


def frame0(rec, gran, tile):
    return frames(rec, gran, tile)[0]


def total(rows, col):
    return sum(r[col] for r in rows)


def mean(rows, col):
    return total(rows, col) / len(rows)


def ratio(a, b):
    return a / b if b else float("nan")


def summary_row(rec, gran, tile):
    for r in SUMMARY:
        if (r["recording"], r["granularity"], r["tile"]) == (rec, gran, tile):
            return r
    raise KeyError((rec, gran, tile))


def histogram(text):
    """An `n:count` histogram string as a list indexed by n."""
    out = []
    if text == "-":
        return out
    for part in text.split(","):
        n, c = part.split(":")
        n, c = int(n), int(c)
        if len(out) <= n:
            out.extend([0] * (n + 1 - len(out)))
        out[n] = c
    return out


def percentile(hist, p):
    """The smallest n such that at least p percent of tiles have <= n keys.

    None for an empty histogram (every bucket 0), which has no percentile.
    """
    count = sum(hist)
    if count == 0:
        return None
    acc = 0
    for n, c in enumerate(hist):
        acc += c
        if acc * 100 >= p * count:
            return n
    return len(hist) - 1


def f1(x):
    return f"{x:.1f}"


def f2(x):
    return f"{x:.2f}"


def pct(x):
    return f"{100 * x:.1f}%"


def table(title, header, rows):
    print()
    print(f"## {title}")
    print()
    print("| " + " | ".join(header) + " |")
    print("|" + "---|" * len(header))
    for row in rows:
        print("| " + " | ".join(str(c) for c in row) + " |")


def note(text):
    print(f"- {text}")


# --------------------------------------------------------------- checks


def check_inputs():
    """Fails loudly if the files are not what this script assumes."""
    for (rec, gran, tile), rows in BY_KEY.items():
        want = 1 if rec == STATIC else 30
        assert len(rows) == want, (rec, gran, tile, len(rows))
        assert [r["frame"] for r in rows] == list(range(want))
    for r in FRAMES:
        for p in ("d", "w"):
            assert r[f"{p}_sorted_all"] == r[f"{p}_keys_all"]
            assert r[f"{p}_sorted_damage"] == r[f"{p}_keys_damage"]
        assert sum(r[f"d_keys_damage_{c}"] for c in CLASSES) == r["d_keys_damage"]
        assert sum(r[f"d_source_reads_{c}"] for c in CLASSES) == r["d_source_reads"]
        assert sum(r[f"d_carry_reads_{c}"] for c in CLASSES) == r["d_carry_reads"]
        for f in MOTION_FIELDS:
            assert sum(r[f"d_{f}_{c}"] for c in MOTION) == r[f"d_{f}"], (f, r["frame"])
        assert sum(r[f"instances_{c}"] for c in MOTION) == r["instances"]


# --------------------------------------------------------------- sections


def section1():
    t = 8
    print()
    print("# 1. Work by stage, T = 8, mean per step (frames 1 to 29)")
    rows = []
    for rec in RECORDINGS:
        for g in GRANS:
            s = steps(rec, g, t)
            rows.append(
                [
                    rec,
                    g,
                    f2(mean(s, "new_fills")),
                    f1(mean(s, "raster_segments")),
                    f1(mean(s, "raster_pieces")),
                    f1(mean(s, "raster_entries")),
                    f1(mean(s, "raster_keys")),
                ]
            )
    table(
        "1a. Rasterization of new fills, mean per step, T = 8",
        ["recording", "gran", "new fills", "segments", "pieces", "entries", "keys"],
        rows,
    )
    rows = []
    for rec in RECORDINGS:
        for g in GRANS:
            s = steps(rec, g, t)
            rows.append(
                [
                    rec,
                    g,
                    f1(mean(s, "d_keys_all")),
                    f1(mean(s, "d_keys_damage")),
                    f1(mean(s, "d_tiles")),
                    f1(mean(s, "d_entries_read")),
                    f1(mean(s, "d_blends")),
                    f2(ratio(total(s, "d_keys_all"), total(s, "d_keys_damage"))),
                ]
            )
    table(
        "1b. Place/sort and composite, mean per step, T = 8 "
        "(keys_all/keys_damage is a ratio of sums)",
        [
            "recording",
            "gran",
            "keys_all",
            "keys_damage",
            "tiles",
            "entries_read",
            "blends",
            "keys_all/keys_damage",
        ],
        rows,
    )
    rows = []
    for rec in RECORDINGS:
        for g in GRANS:
            s = steps(rec, g, t)
            kd = total(s, "d_keys_damage")
            rows.append(
                [
                    rec,
                    g,
                    pct(ratio(total(s, "d_span_keys"), kd)),
                    f2(ratio(total(s, "d_entries_read"), kd)),
                    f1(ratio(total(s, "d_blends"), kd)),
                    f2(ratio(total(s, "d_keys_damage"), total(s, "d_tiles_touched"))),
                    f2(ratio(total(s, "raster_keys"), kd)),
                ]
            )
    table(
        "1c. Ratios over steps 1 to 29, T = 8",
        [
            "recording",
            "gran",
            "span share of keys_damage",
            "entries_read/keys_damage",
            "blends/keys_damage",
            "keys_damage/tiles_touched",
            "raster_keys/keys_damage",
        ],
        rows,
    )
    # Pooled over the nine 1280x800 recordings, by granularity.
    rows = []
    for g in GRANS:
        s = [r for rec in RECORDINGS for r in steps(rec, g, t)]
        rows.append(
            [
                g,
                f1(ratio(total(s, "d_blends"), total(s, "d_keys_damage"))),
                f2(ratio(total(s, "d_entries_read"), total(s, "d_keys_damage"))),
                f2(ratio(total(s, "d_keys_all"), total(s, "d_keys_damage"))),
            ]
        )
    table(
        "1d. Pooled over every step of the nine 1280x800 recordings, T = 8",
        ["gran", "blends/keys_damage", "entries_read/keys_damage", "keys_all/keys_damage"],
        rows,
    )
    print()
    note("1e. typing: the largest step, by damaged_pixels, T = 8")
    for g in GRANS:
        s = steps("typing", g, t)
        big = max(s, key=lambda r: r["damaged_pixels"])
        rest = [r for r in s if r is not big]
        note(
            f"typing {g}: frame {big['frame']}: damaged_pixels {big['damaged_pixels']}, "
            f"moved_whole {big['moved_whole']}, moved_tile at T = 4 "
            f"{frames('typing', g, 4)[big['frame']]['moved_tile']}, removed {big['removed']}, "
            f"keys_damage {big['d_keys_damage']}; mean keys_damage of the other "
            f"28 steps {f1(mean(rest, 'd_keys_damage'))}"
        )
        note(
            f"typing {g}: frame {big['frame']} classes (instances): rest "
            f"{big['instances_rest']}, moved_window {big['instances_moved_window']}, "
            f"moved_inside {big['instances_moved_inside']}, new {big['instances_new']}; "
            f"added {big['added']}, new_fill_content {big['new_fill_content']}; "
            f"moved_tile at T = 8 {frames('typing', g, 8)[big['frame']]['moved_tile']}, "
            f"at T = 16 {frames('typing', g, 16)[big['frame']]['moved_tile']}"
        )


def section1_static_geometry():
    print()
    note("1f. recordings with no geometry change, sums over steps 1 to 29, T = 8, line")
    for rec in ("fade", "highlight"):
        s = steps(rec, "line", 8)
        note(
            f"{rec}: moved_whole {total(s, 'moved_whole')}, added {total(s, 'added')}, "
            f"removed {total(s, 'removed')}, new_fills {total(s, 'new_fills')}, "
            f"new_fill_fractional {total(s, 'new_fill_fractional')}, restyled "
            f"{total(s, 'restyled')}, keys_damage {total(s, 'd_keys_damage')}"
        )


def moved_only_reads(rows):
    """Reads under "translate only what moved this step": one read per key
    of rest and new instances, source reads for moved instances."""
    return (
        total(rows, "d_keys_damage_rest")
        + total(rows, "d_keys_damage_new")
        + total(rows, "d_source_reads_moved_window")
        + total(rows, "d_source_reads_moved_inside")
    )


def moved_only_entries(rows):
    """Entries read under the same model."""
    return (
        total(rows, "d_entries_read_rest")
        + total(rows, "d_entries_read_new")
        + total(rows, "d_source_entries_read_moved_window")
        + total(rows, "d_source_entries_read_moved_inside")
    )


def moved_only_carry(rows):
    """Carry reads under the same model: those of moved instances only, as
    rest and new instances are read once per placed key."""
    return total(rows, "d_carry_reads_moved_window") + total(
        rows, "d_carry_reads_moved_inside"
    )


def section1_motion():
    print()
    print("# 1g. Damaged work by motion class, steps 1 to 29")
    rows = []
    for rec in RECORDINGS:
        for g in GRANS:
            s = steps(rec, g, 8)
            kd = total(s, "d_keys_damage")
            rows.append(
                [
                    rec,
                    g,
                    kd,
                    f"{ratio(total(s, 'd_keys_damage_rest'), kd):.3f}",
                    f"{ratio(total(s, 'd_blends_rest'), total(s, 'd_blends')):.3f}",
                    f"{ratio(total(s, 'd_entries_read_rest'), total(s, 'd_entries_read')):.3f}",
                    f"{ratio(total(s, 'd_keys_damage_moved_window') + total(s, 'd_keys_damage_moved_inside'), kd):.3f}",
                    f"{ratio(total(s, 'd_keys_damage_new'), kd):.3f}",
                ]
            )
    table(
        "1g. T = 8: keys_damage summed, and the share on rest instances of keys, "
        "blends and entries_read; share of keys on moved and on new instances",
        ["recording", "gran", "keys_damage", "rest keys", "rest blends",
         "rest entries", "moved keys", "new keys"],
        rows,
    )
    rows = []
    for rec in RECORDINGS:
        for g in GRANS:
            row = [rec, g]
            for t in TILES:
                s = steps(rec, g, t)
                row.append(
                    f"{ratio(total(s, 'd_keys_damage_rest'), total(s, 'd_keys_damage')):.3f}"
                )
            rows.append(row)
    table(
        "1h. Share of keys_damage on rest instances by T",
        ["recording", "gran", "T4", "T8", "T16"],
        rows,
    )
    rows = []
    for t in TILES:
        for g in GRANS:
            s = [r for rec in RECORDINGS for r in steps(rec, g, t)]
            mov = [r for rec in RECORDINGS if rec not in ("idle", "fade", "highlight")
                   for r in steps(rec, g, t)]
            rows.append(
                [
                    t,
                    g,
                    f"{ratio(total(s, 'd_keys_damage_rest'), total(s, 'd_keys_damage')):.3f}",
                    f"{ratio(total(mov, 'd_keys_damage_rest'), total(mov, 'd_keys_damage')):.3f}",
                    f"{ratio(total(mov, 'd_blends_rest'), total(mov, 'd_blends')):.3f}",
                ]
            )
    table(
        "1i. Rest share of keys_damage pooled over the nine recordings, and over the "
        "six with moving or new content (typing, scroll, scroll_eased, "
        "scroll_fractional, drag, mixed), with that six's rest share of blends",
        ["T", "gran", "rest keys, nine", "rest keys, six", "rest blends, six"],
        rows,
    )


def section2():
    print()
    print("# 2. Translations, sums over steps 1 to 29")
    rows = []
    for rec in RECORDINGS:
        for g in GRANS:
            s4, s8, s16 = (steps(rec, g, t) for t in TILES)
            rows.append(
                [
                    rec,
                    g,
                    total(s8, "moved_whole"),
                    total(s4, "moved_tile"),
                    total(s8, "moved_tile"),
                    total(s16, "moved_tile"),
                    total(s8, "new_fill_fractional"),
                    f"{total(s8, 'moved_at_window')}/{total(s8, 'moved_inside')}",
                ]
            )
    table(
        "2a. Instance moves (instance counts summed over steps)",
        [
            "recording",
            "gran",
            "moved_whole",
            "moved_tile T4",
            "moved_tile T8",
            "moved_tile T16",
            "new_fill_fractional",
            "at window/inside",
        ],
        rows,
    )
    rows = []
    for rec in ["idle", STATIC]:
        for g in GRANS:
            for t in TILES:
                r = frame0(rec, g, t)
                kd = r["d_keys_damage"]
                rows.append(
                    [
                        rec,
                        g,
                        t,
                        kd,
                        pct(ratio(r["d_keys_damage_aligned2"], kd)),
                        pct(ratio(r["d_keys_damage_aligned1"], kd)),
                        pct(ratio(r["d_keys_damage_aligned0"], kd)),
                    ]
                )
    table(
        "2b. Alignment of the static layout: frame 0 (whole surface), share of keys "
        "by the instance's offset alignment",
        ["recording", "gran", "T", "keys", "aligned2", "aligned1", "aligned0"],
        rows,
    )
    rows = []
    for t in TILES:
        for g in GRANS:
            s = [r for rec in RECORDINGS for r in steps(rec, g, t)]
            kd = total(s, "d_keys_damage")
            rows.append(
                [
                    t,
                    g,
                    kd,
                    pct(ratio(total(s, "d_keys_damage_aligned2"), kd)),
                    pct(ratio(total(s, "d_keys_damage_aligned1"), kd)),
                    pct(ratio(total(s, "d_keys_damage_aligned0"), kd)),
                ]
            )
    table(
        "2c. Share of keys_damage by alignment class, pooled over every step of the "
        "nine 1280x800 recordings",
        ["T", "gran", "keys_damage", "aligned2", "aligned1", "aligned0"],
        rows,
    )
    rows = []
    for rec in RECORDINGS:
        g = "line"
        row = [rec]
        for t in TILES:
            s = steps(rec, g, t)
            kd = total(s, "d_keys_damage")
            row.append(pct(ratio(total(s, "d_keys_damage_aligned2"), kd)))
        rows.append(row)
    table(
        "2d. aligned2 share of keys_damage per recording, line, steps 1 to 29",
        ["recording", "T4", "T8", "T16"],
        rows,
    )
    print()
    for g in GRANS:
        s = steps("scroll_fractional", g, 8)
        note(
            f"2e. scroll_fractional {g}, new_fills by step 1 to 29: "
            + " ".join(str(r["new_fills"]) for r in s)
        )


def section3():
    print()
    print("# 3. Render-time translation, ratios of sums over steps 1 to 29")
    rows = []
    for t in TILES:
        for g in GRANS:
            s = [r for rec in RECORDINGS for r in steps(rec, g, t)]
            kd = total(s, "d_keys_damage")
            row = [t, g]
            row.append(f2(ratio(total(s, "d_source_reads"), kd)))
            row.append(f2(ratio(total(s, "d_source_entries_read"), total(s, "d_entries_read"))))
            row.append(f2(ratio(total(s, "d_carry_reads"), kd)))
            for c in ("aligned1", "aligned0"):
                row.append(
                    f2(
                        ratio(
                            total(s, f"d_source_reads_{c}"),
                            total(s, f"d_keys_damage_{c}"),
                        )
                    )
                )
            rows.append(row)
    table(
        "3a. Pooled over every step of the nine 1280x800 recordings",
        [
            "T",
            "gran",
            "source_reads/keys_damage",
            "source_entries_read/entries_read",
            "carry_reads/keys_damage",
            "aligned1 source_reads/keys",
            "aligned0 source_reads/keys",
        ],
        rows,
    )
    rows = []
    for rec in RECORDINGS:
        for g in ("glyph", "line"):
            row = [rec, g]
            for t in TILES:
                s = steps(rec, g, t)
                row.append(f2(ratio(total(s, "d_source_reads"), total(s, "d_keys_damage"))))
            s = steps(rec, g, 8)
            row.append(
                f2(ratio(total(s, "d_source_entries_read"), total(s, "d_entries_read")))
            )
            row.append(f2(ratio(total(s, "d_carry_reads"), total(s, "d_keys_damage"))))
            rows.append(row)
    table(
        "3b. Per recording (glyph and line; paragraph is within a few percent of line)",
        [
            "recording",
            "gran",
            "reads/key T4",
            "reads/key T8",
            "reads/key T16",
            "entries ratio T8",
            "carry/key T8",
        ],
        rows,
    )
    rows = []
    for t in TILES:
        for c in CLASSES:
            s = [r for rec in RECORDINGS for g in GRANS for r in steps(rec, g, t)]
            kd = total(s, f"d_keys_damage_{c}")
            sr = total(s, f"d_source_reads_{c}")
            se = total(s, f"d_source_entries_read_{c}")
            worst = max(
                (ratio(r[f"d_source_reads_{c}"], r[f"d_keys_damage_{c}"]) for r in s
                 if r[f"d_keys_damage_{c}"]),
                default=float("nan"),
            )
            rows.append([t, c, kd, sr, f2(ratio(sr, kd)), se, f2(worst)])
    table(
        "3c. By alignment class, every granularity and step of the nine 1280x800 "
        "recordings (largest per-frame ratio in the last column)",
        [
            "T",
            "class",
            "keys_damage",
            "source_reads",
            "reads/key",
            "source_entries_read",
            "max per-frame reads/key",
        ],
        rows,
    )
    over = [
        r
        for rec in RECORDINGS
        for g in GRANS
        for t in TILES
        for r in steps(rec, g, t)
        if r["d_source_reads"] > 4 * r["d_keys_damage"]
    ]
    print()
    note(
        "3d. steps with source_reads > 4 * keys_damage: "
        f"{len(over)}, all in: "
        + ", ".join(sorted({f"{r['recording']} {r['granularity']} T{r['tile']}" for r in over}))
    )
    over1 = sum(
        1
        for rec in RECORDINGS
        for g in GRANS
        for t in TILES
        for r in steps(rec, g, t)
        if r["d_source_reads_aligned1"] > 2 * r["d_keys_damage_aligned1"]
    )
    note(f"3e. steps with aligned1 source_reads > 2 * aligned1 keys_damage: {over1}")


def section3_models():
    print()
    print("# 3f. Two models of render-time translation, steps 1 to 29")
    rows = []
    for rec in RECORDINGS:
        for g in GRANS:
            s = steps(rec, g, 8)
            kd = total(s, "d_keys_damage")
            kw = total(s, "d_keys_damage_moved_window")
            ki = total(s, "d_keys_damage_moved_inside")
            rows.append(
                [
                    rec,
                    g,
                    f"{ratio(total(s, 'd_source_reads'), kd):.3f}",
                    f"{ratio(moved_only_reads(s), kd):.3f}",
                    f"{ratio(kw, kd):.3f}",
                    f2(ratio(total(s, "d_source_reads_moved_window"), kw)) if kw else "-",
                    f"{ratio(ki, kd):.3f}",
                    f2(ratio(total(s, "d_source_reads_moved_inside"), ki)) if ki else "-",
                ]
            )
    table(
        "3f. T = 8, reads per damaged key: translate everything (all) and translate "
        "only what moved this step (moved-only); share of keys and source reads per "
        "key for moved_window and moved_inside instances",
        ["recording", "gran", "all", "moved-only", "window keys", "window reads/key",
         "inside keys", "inside reads/key"],
        rows,
    )
    rows = []
    for rec in RECORDINGS:
        for g in GRANS:
            row = [rec, g]
            for t in TILES:
                row.append(f"{ratio(moved_only_reads(steps(rec, g, t)), total(steps(rec, g, t), 'd_keys_damage')):.3f}")
            rows.append(row)
    table(
        "3g. Moved-only reads per damaged key by T",
        ["recording", "gran", "T4", "T8", "T16"],
        rows,
    )
    rows = []
    for t in TILES:
        for g in GRANS:
            s = [r for rec in RECORDINGS for r in steps(rec, g, t)]
            kd = total(s, "d_keys_damage")
            er = total(s, "d_entries_read")
            rows.append(
                [
                    t,
                    g,
                    f"{ratio(total(s, 'd_source_reads'), kd):.3f}",
                    f"{ratio(moved_only_reads(s), kd):.3f}",
                    f"{ratio(total(s, 'd_source_entries_read'), er):.3f}",
                    f"{ratio(moved_only_entries(s), er):.3f}",
                ]
            )
    table(
        "3h. Pooled over every step of the nine recordings: reads per damaged key "
        "and entries read over entries_read, both models",
        ["T", "gran", "reads all", "reads moved-only", "entries all",
         "entries moved-only"],
        rows,
    )
    rows = []
    for t in TILES:
        for c in ("moved_window", "moved_inside"):
            s = [r for rec in RECORDINGS for g in GRANS for r in steps(rec, g, t)]
            k = total(s, f"d_keys_damage_{c}")
            rows.append(
                [
                    t,
                    c,
                    k,
                    total(s, f"d_source_reads_{c}"),
                    f2(ratio(total(s, f"d_source_reads_{c}"), k)),
                    f2(ratio(total(s, f"d_source_entries_read_{c}"),
                             total(s, f"d_entries_read_{c}"))),
                ]
            )
    table(
        "3i. Moved classes pooled over every granularity and step of the nine recordings",
        ["T", "class", "keys_damage", "source_reads", "reads/key", "entries ratio"],
        rows,
    )


def section3_carry():
    print()
    print("# 3j. Carry reads under both models, steps 1 to 29")
    rows = []
    for t in TILES:
        for g in GRANS:
            s = [r for rec in RECORDINGS for r in steps(rec, g, t)]
            kd = total(s, "d_keys_damage")
            row = [
                t,
                g,
                f2(ratio(total(s, "d_carry_reads"), kd)),
                f2(ratio(moved_only_carry(s), kd)),
            ]
            for c in CLASSES + ["moved_window", "moved_inside"]:
                k = total(s, f"d_keys_damage_{c}")
                row.append(f2(ratio(total(s, f"d_carry_reads_{c}"), k)) if k else "-")
            rows.append(row)
    table(
        "3j. Pooled over every step of the nine 1280x800 recordings: carry reads per "
        "damaged key, translate everything (all) and moved-only; carry reads per key "
        "of each alignment class and of the moved classes",
        ["T", "gran", "carry/key all", "carry/key moved-only", "aligned2", "aligned1",
         "aligned0", "moved_window", "moved_inside"],
        rows,
    )
    rows = []
    for rec in RECORDINGS:
        for g in GRANS:
            s = steps(rec, g, 8)
            kd = total(s, "d_keys_damage")
            row = [
                rec,
                g,
                f2(ratio(total(s, "d_carry_reads"), kd)),
                f2(ratio(moved_only_carry(s), kd)),
            ]
            for c in ("moved_window", "moved_inside"):
                k = total(s, f"d_keys_damage_{c}")
                row.append(f2(ratio(total(s, f"d_carry_reads_{c}"), k)) if k else "-")
            rows.append(row)
    table(
        "3k. T = 8, carry reads per damaged key under both models, and per key of "
        "the moved classes",
        ["recording", "gran", "carry/key all", "carry/key moved-only",
         "window carry/key", "inside carry/key"],
        rows,
    )


def section4():
    print()
    print("# 4. Tile size")
    rows = []
    for rec in ("idle", STATIC):
        for g in ("glyph", "line"):
            for t in TILES:
                r = frame0(rec, g, t)
                rows.append(
                    [
                        rec,
                        g,
                        t,
                        r["w_keys_all"],
                        r["w_edge_keys"],
                        r["w_span_keys"],
                        r["w_entries_read"],
                        r["w_max_keys_per_tile"],
                    ]
                )
    table(
        "4a. Whole surface, frame 0",
        ["recording", "gran", "T", "keys_all", "edge_keys", "span_keys", "entries_read",
         "max_keys_per_tile"],
        rows,
    )
    rows = []
    for rec in ("idle", STATIC):
        for g in ("glyph", "line"):
            for t in TILES:
                h = histogram(summary_row(rec, g, t)["w_keys_per_tile"])
                n = sum(h)
                if n == 0:
                    # No tile counted: "-" rather than a share or percentile.
                    rows.append([rec, g, t, "-", "-", "-", "-", "-"])
                    continue
                rows.append(
                    [
                        rec,
                        g,
                        t,
                        pct(ratio(h[0], n)),
                        percentile(h, 50),
                        percentile(h, 90),
                        percentile(h, 99),
                        len(h) - 1,
                    ]
                )
    table(
        "4b. Keys per tile over the whole surface (w_keys_per_tile; idle sums its 30 "
        "frames, static has one)",
        ["recording", "gran", "T", "tiles with 0 keys", "median", "p90", "p99", "max"],
        rows,
    )
    rows = []
    for rec in ("idle", STATIC):
        for g in ("glyph", "line"):
            a = [frame0(rec, g, t) for t in TILES]
            rows.append(
                [
                    rec,
                    g,
                    f2(ratio(a[0]["w_keys_all"], a[1]["w_keys_all"])),
                    f2(ratio(a[1]["w_keys_all"], a[2]["w_keys_all"])),
                    f2(ratio(a[0]["w_edge_keys"], a[1]["w_edge_keys"])),
                    f2(ratio(a[1]["w_edge_keys"], a[2]["w_edge_keys"])),
                    f2(ratio(a[0]["w_span_keys"], a[1]["w_span_keys"])),
                    f2(ratio(a[1]["w_span_keys"], a[2]["w_span_keys"])),
                ]
            )
    table(
        "4c. Whole surface, frame 0: factor by which keys fall when T doubles",
        ["recording", "gran", "keys 4->8", "keys 8->16", "edge 4->8", "edge 8->16",
         "span 4->8", "span 8->16"],
        rows,
    )
    rows = []
    for rec in ("typing", "scroll", "drag", "highlight"):
        g = "line"
        for t in TILES:
            s = steps(rec, g, t)
            rows.append(
                [
                    rec,
                    t,
                    f1(mean(s, "damaged_pixels")),
                    f1(mean(s, "d_tiles") * t * t),
                    f1(mean(s, "d_keys_damage")),
                    f1(mean(s, "d_entries_read")),
                    f1(mean(s, "d_blends")),
                    max(r["d_max_keys_per_tile"] for r in s),
                ]
            )
    table(
        "4d. Step damage by T, line, mean per step (D_T pixels = tiles * T^2, exact "
        "here since T divides 1280 and 800)",
        ["recording", "T", "damaged_pixels", "D_T pixels", "keys_damage", "entries_read",
         "blends", "max keys/tile"],
        rows,
    )


def section5():
    print()
    print("# 5. Text granularity")
    rows = []
    for rec in ("idle", STATIC):
        for g in GRANS:
            r = frame0(rec, g, 8)
            rows.append(
                [
                    rec,
                    g,
                    r["instances"],
                    r["fills_in_use"],
                    r["segments_in_use"],
                    r["w_keys_all"],
                    r["w_edge_keys"],
                    r["w_entries_read"],
                ]
            )
    table(
        "5a. Frame 0, T = 8: what is held and placed",
        ["recording", "gran", "instances", "fills_in_use", "segments_in_use", "keys_all",
         "edge_keys", "entries_read"],
        rows,
    )
    rows = []
    for rec in ("idle", STATIC):
        g0, l0 = frame0(rec, "glyph", 8), frame0(rec, "line", 8)
        rows.append(
            [
                rec,
                g0["w_blends"] - l0["w_blends"],
                g0["w_entries_read"] - l0["w_entries_read"],
                g0["w_edge_keys"] - l0["w_edge_keys"],
                f2(ratio(g0["w_keys_all"], l0["w_keys_all"])),
                g0["glyph_line_diff_pixels"],
                g0["glyph_line_diff_max"],
            ]
        )
    table(
        "5b. Frame 0, T = 8, glyph minus line",
        ["recording", "blends", "entries_read", "edge_keys", "keys_all glyph/line",
         "diff pixels", "diff max"],
        rows,
    )
    rows = []
    for rec in ("idle", STATIC):
        g0, l0 = frame0(rec, "glyph", 8), frame0(rec, "line", 8)
        rows.append(
            [rec]
            + [
                f2(ratio(g0[c], l0[c]))
                for c in ("instances", "fills_in_use", "segments_in_use", "w_keys_all",
                          "w_edge_keys")
            ]
        )
    table(
        "5b2. Frame 0, T = 8, glyph over line",
        ["recording", "instances", "fills_in_use", "segments_in_use", "keys_all",
         "edge_keys"],
        rows,
    )
    rows = []
    for rec in ("typing", "scroll", "scroll_eased", "scroll_fractional", "mixed"):
        for g in GRANS:
            s = steps(rec, g, 8)
            rows.append(
                [
                    rec,
                    g,
                    f1(mean(s, "raster_segments")),
                    max(r["raster_segments"] for r in s),
                    f1(mean(s, "raster_keys")),
                    f1(mean(s, "damaged_pixels")),
                    f1(mean(s, "d_keys_damage")),
                    f1(mean(s, "d_instances_damage")),
                ]
            )
    table(
        "5c. What typing and scrolling re-rasterize and place, T = 8, mean per step "
        "(max segments over steps)",
        ["recording", "gran", "raster_segments", "max segments", "raster_keys",
         "damaged_pixels", "keys_damage", "instances_damage"],
        rows,
    )
    rows = []
    for rec in RECORDINGS + [STATIC]:
        f = frames(rec, "glyph", 8)
        rows.append(
            [
                rec,
                len(f),
                sum(1 for r in f if r["glyph_line_diff_pixels"]),
                min(r["glyph_line_diff_pixels"] for r in f),
                max(r["glyph_line_diff_pixels"] for r in f),
                max(r["glyph_line_diff_max"] for r in f),
                f"{100 * max(r['glyph_line_diff_pixels'] / r['surface_pixels'] for r in f):.4f}%",
            ]
        )
    table(
        "5d. Glyph against line renders, whole surface, every frame",
        ["recording", "frames", "frames differing", "min pixels", "max pixels",
         "max level", "max share of surface"],
        rows,
    )
    nonzero = [
        r for r in FRAMES if r["granularity"] != "glyph"
        and (r["glyph_line_diff_pixels"] or r["glyph_line_diff_max"])
    ]
    print()
    note(f"5e. line or paragraph rows with a nonzero diff column: {len(nonzero)}")
    pairs = []
    for rec in RECORDINGS + [STATIC]:
        for k, (g, l) in enumerate(zip(frames(rec, "glyph", 8), frames(rec, "line", 8))):
            pairs.append((g["w_blends"] - l["w_blends"], g["glyph_line_diff_pixels"]))
    note(
        "5f. frames (all recordings, T = 8) where glyph w_blends exceed line w_blends: "
        f"{sum(1 for b, _ in pairs if b > 0)} of {len(pairs)}; frames where diff pixels "
        f"exceed that excess: {sum(1 for b, d in pairs if d > max(b, 0))}; range of the "
        f"excess: {min(b for b, _ in pairs)} to {max(b for b, _ in pairs)}"
    )


def section6():
    print()
    print("# 6. 3840 x 2160 against 1280 x 800, frame 0, whole surface")
    small = frame0("idle", "line", 8)
    big = frame0(STATIC, "line", 8)
    note(
        f"area ratio: {f2(ratio(big['surface_pixels'], small['surface_pixels']))} "
        f"({big['surface_pixels']} / {small['surface_pixels']})"
    )
    cols = [
        "instances",
        "fills_in_use",
        "segments_in_use",
        "w_keys_all",
        "w_edge_keys",
        "w_span_keys",
        "w_entries_read",
        "w_blends",
        "w_tiles_touched",
        "w_max_keys_per_tile",
    ]
    rows = []
    for c in cols:
        row = [c]
        for g in ("glyph", "line"):
            for t in (8,):
                a, b = frame0("idle", g, t), frame0(STATIC, g, t)
                row.extend([a[c], b[c], f2(ratio(b[c], a[c]))])
        rows.append(row)
    table(
        "6a. T = 8: idle frame 0 (1280x800) against static_3840x2160",
        ["counter", "glyph 1280", "glyph 3840", "glyph ratio", "line 1280", "line 3840",
         "line ratio"],
        rows,
    )
    rows = []
    for t in TILES:
        row = [t]
        for g in ("glyph", "line"):
            a, b = frame0("idle", g, t), frame0(STATIC, g, t)
            row.append(f2(ratio(b["w_keys_all"], a["w_keys_all"])))
            row.append(f2(ratio(b["w_edge_keys"], a["w_edge_keys"])))
        rows.append(row)
    table(
        "6b. keys_all and edge_keys ratio, 3840x2160 over 1280x800, by T",
        ["T", "glyph keys", "glyph edge", "line keys", "line edge"],
        rows,
    )


def section7():
    print()
    print("# 7. Depth")
    note(
        "largest d_max_depth over every row: "
        f"{max(r['d_max_depth'] for r in FRAMES)}; largest w_max_depth: "
        f"{max(r['w_max_depth'] for r in FRAMES)}; smallest w_max_depth: "
        f"{min(r['w_max_depth'] for r in FRAMES)}"
    )


# --------------------------------------------------- rounded window clips

CLIPPED_FRAMES = load("clipped-frames.tsv")
CLIPPED_SUMMARY = load("clipped-summary.tsv")
CLIP_COUNTERS = [
    "clip_keys_all",
    "clip_keys_damage",
    "clip_edge_keys",
    "clip_span_keys",
    "clip_entries_read",
    "group_tiles_skipped",
    "group_tiles_passed",
    "group_tiles_isolated",
    "group_tiles_partial",
    "keys_skipped",
    "max_levels",
]
CLIP_RASTER = [
    "clip_raster_segments",
    "clip_raster_pieces",
    "clip_raster_entries",
    "clip_raster_keys",
]

CLIPPED_BY_KEY = {}
for _r in CLIPPED_FRAMES:
    CLIPPED_BY_KEY.setdefault((_r["recording"], _r["granularity"], _r["tile"]), []).append(_r)


def csteps(rec, gran, tile):
    return [r for r in CLIPPED_BY_KEY[(rec, gran, tile)] if r["frame"] >= 1]


def cframe0(rec, gran, tile):
    return CLIPPED_BY_KEY[(rec, gran, tile)][0]


def check_clipped_inputs():
    """Fails loudly if the clipped files are not what section 8 assumes."""
    assert set(CLIPPED_BY_KEY) == set(BY_KEY)
    plain_cols = list(FRAMES[0].keys())
    clipped_cols = list(CLIPPED_FRAMES[0].keys())
    extra = [f"{p}_{c}" for p in ("d", "w") for c in CLIP_COUNTERS] + CLIP_RASTER
    # Every column of frames.tsv, in order, then the clip columns before the
    # two histograms.
    assert clipped_cols == plain_cols[:-2] + extra + plain_cols[-2:], clipped_cols
    for key, rows in CLIPPED_BY_KEY.items():
        plain = BY_KEY[key]
        assert [r["frame"] for r in rows] == [r["frame"] for r in plain]
        for a, b in zip(plain, rows):
            # Clips change no instance.
            assert a["instances"] == b["instances"], key
    for r in CLIPPED_FRAMES:
        for p in ("d", "w"):
            assert r[f"{p}_clip_edge_keys"] + r[f"{p}_clip_span_keys"] == r[f"{p}_clip_keys_damage"]
            assert r[f"{p}_keys_skipped"] <= r[f"{p}_keys_damage"]
            assert r[f"{p}_group_tiles_partial"] <= r[f"{p}_group_tiles_isolated"]
        for c in ("segments", "pieces", "entries", "keys"):
            assert r[f"clip_raster_{c}"] <= r[f"raster_{c}"]


def section8():
    print()
    print("# 8. Rounded window clips (clipped-frames.tsv against frames.tsv), radius 12")
    t, g = 8, "line"
    rows = []
    for rec in RECORDINGS:
        p, c = steps(rec, g, t), csteps(rec, g, t)
        rows.append(
            [
                rec,
                total(p, "d_keys_damage"),
                total(c, "d_keys_damage"),
                total(c, "d_clip_keys_damage"),
                total(c, "d_keys_skipped"),
                total(c, "d_group_tiles_skipped"),
                total(c, "d_group_tiles_passed"),
                total(c, "d_group_tiles_isolated"),
                total(c, "d_group_tiles_partial"),
                max(r["d_max_levels"] for r in c),
                total(p, "d_blends"),
                total(c, "d_blends"),
                total(c, "clip_raster_segments"),
                total(c, "raster_segments"),
            ]
        )
    table(
        "8a. T = 8, line, sums over steps 1 to 29 (max_levels the largest): "
        "unclipped against clipped",
        ["recording", "keys_damage plain", "keys_damage clipped", "clip_keys_damage",
         "keys_skipped", "skipped", "passed", "isolated", "partial", "max_levels",
         "blends plain", "blends clipped", "clip segments", "all new segments"],
        rows,
    )
    rows = []
    for rec in RECORDINGS:
        for g2 in GRANS:
            for t2 in TILES:
                p, c = steps(rec, g2, t2), csteps(rec, g2, t2)
                kd = total(c, "d_keys_damage")
                wanted = sum(
                    total(c, f"d_group_tiles_{k}") for k in ("skipped", "passed", "isolated")
                )
                rows.append(
                    [
                        rec,
                        g2,
                        t2,
                        total(p, "d_keys_damage"),
                        kd,
                        total(c, "d_clip_keys_damage"),
                        f"{ratio(total(c, 'd_clip_keys_damage'), kd):.3f}",
                        total(c, "d_keys_skipped"),
                        wanted,
                        f"{ratio(total(c, 'd_group_tiles_isolated'), wanted):.3f}",
                        f"{ratio(total(c, 'd_group_tiles_partial'), wanted):.3f}",
                        max(r["d_max_levels"] for r in c),
                        total(p, "d_blends"),
                        total(c, "d_blends"),
                        total(c, "damaged_pixels") - total(p, "damaged_pixels"),
                    ]
                )
    table(
        "8b. Every recording, granularity and T, sums over steps 1 to 29: "
        "keys_damage plain and clipped, clip keys and their share of clipped "
        "keys_damage, keys_skipped, wanted group-tiles and the isolated and partial shares, "
        "max_levels, blends, and damaged pixels added by the clips",
        ["recording", "gran", "T", "keys_damage plain", "keys_damage clipped",
         "clip_keys_damage", "clip/keys", "keys_skipped", "wanted", "isolated share",
         "partial share", "max_levels", "blends plain", "blends clipped", "extra damaged pixels"],
        rows,
    )
    rows = []
    for rec in RECORDINGS:
        for g2 in GRANS:
            c = csteps(rec, g2, t)
            z = cframe0(rec, g2, t)
            rows.append(
                [
                    rec,
                    g2,
                    z["clip_raster_segments"],
                    z["raster_segments"],
                    total(c, "clip_raster_segments"),
                    total(c, "raster_segments"),
                    z["clip_raster_pieces"],
                    z["clip_raster_entries"],
                    z["clip_raster_keys"],
                    total(c, "new_fills") - total(steps(rec, g2, t), "new_fills"),
                ]
            )
    table(
        "8c. Rasterization of clip fills, T = 8: frame 0 and the sum over steps "
        "1 to 29, against every new fill; frame 0's clip pieces, entries and keys; "
        "new fills over the steps beyond the unclipped desktop's",
        ["recording", "gran", "clip segments f0", "all segments f0", "clip segments steps",
         "all segments steps", "clip pieces f0", "clip entries f0", "clip keys f0",
         "extra new fills steps"],
        rows,
    )
    rows = []
    for rec in ("idle", STATIC):
        for g2 in ("glyph", "line"):
            for t2 in TILES:
                a, b = frame0(rec, g2, t2), cframe0(rec, g2, t2)
                rows.append(
                    [
                        rec,
                        g2,
                        t2,
                        a["w_keys_all"],
                        b["w_keys_all"],
                        b["w_clip_keys_all"],
                        b["w_clip_edge_keys"],
                        b["w_clip_span_keys"],
                        b["w_clip_entries_read"],
                        b["w_keys_skipped"],
                        b["w_group_tiles_skipped"],
                        b["w_group_tiles_passed"],
                        b["w_group_tiles_isolated"],
                        b["w_group_tiles_partial"],
                        b["w_max_levels"],
                        a["w_blends"],
                        b["w_blends"],
                    ]
                )
    table(
        "8d. Frame 0, whole surface: unclipped against clipped",
        ["recording", "gran", "T", "keys_all plain", "keys_all clipped", "clip_keys_all",
         "clip edge", "clip span", "clip entries", "keys_skipped", "skipped", "passed",
         "isolated", "partial", "max_levels", "blends plain", "blends clipped"],
        rows,
    )
    rows = []
    for t2 in TILES:
        for g2 in GRANS:
            p = [r for rec in RECORDINGS for r in steps(rec, g2, t2)]
            c = [r for rec in RECORDINGS for r in csteps(rec, g2, t2)]
            kd = total(c, "d_keys_damage")
            rows.append(
                [
                    t2,
                    g2,
                    f"{ratio(total(c, 'd_clip_keys_damage'), kd):.4f}",
                    f"{ratio(total(c, 'd_keys_skipped'), kd):.4f}",
                    f"{ratio(total(c, 'd_group_tiles_isolated') * t2 * t2, total(c, 'damaged_pixels')):.4f}",
                    f"{ratio(total(c, 'd_group_tiles_partial') * t2 * t2, total(c, 'damaged_pixels')):.4f}",
                    f"{ratio(total(c, 'd_blends'), total(p, 'd_blends')):.4f}",
                    f"{ratio(total(c, 'd_keys_damage'), total(p, 'd_keys_damage')):.4f}",
                ]
            )
    table(
        "8e. Pooled over every step of the nine 1280x800 recordings: clip keys and "
        "keys_skipped per clipped keys_damage, isolated and partial group-tile pixels "
        "(isolated or partial times T squared) per damaged pixel, and clipped over plain blends "
        "and keys_damage",
        ["T", "gran", "clip keys/keys", "skipped/keys", "isolated px/damaged px",
         "partial px/damaged px", "blends clipped/plain", "keys clipped/plain"],
        rows,
    )
    diff = sum(
        1
        for key, rows in CLIPPED_BY_KEY.items()
        for a, b in zip(BY_KEY[key], rows)
        if a["damaged_pixels"] != b["damaged_pixels"]
    )
    by_rec = sorted({
        key[0]
        for key, rows in CLIPPED_BY_KEY.items()
        for a, b in zip(BY_KEY[key], rows)
        if a["damaged_pixels"] != b["damaged_pixels"]
    })
    print()
    note(f"8f. frame rows whose damaged_pixels differ from the unclipped row: {diff}, "
         f"in {', '.join(by_rec) if by_rec else 'none'}")
    note(
        "8f. largest d_max_levels and w_max_levels over the clipped rows: "
        f"{max(r['d_max_levels'] for r in CLIPPED_FRAMES)}, "
        f"{max(r['w_max_levels'] for r in CLIPPED_FRAMES)}"
    )


def main():
    check_inputs()
    print("# s2 tables: derived from frames.tsv and summary.tsv")
    print(f"# {len(FRAMES)} frame rows, {len(SUMMARY)} summary rows")
    section1()
    section1_static_geometry()
    section1_motion()
    section2()
    section3()
    section3_models()
    section3_carry()
    section4()
    section5()
    section6()
    section7()
    check_clipped_inputs()
    section8()
    return 0


if __name__ == "__main__":
    sys.exit(main())
