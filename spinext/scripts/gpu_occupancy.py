#!/usr/bin/env python3
# Copyright 2026 the Shapeland Authors
# SPDX-License-Identifier: Apache-2.0 OR MIT
"""Reads what gpu-occupancy.sh exported from an xctrace recording.

Prints, for each kind of compute command buffer of the launched program and
for each encoder in it, the GPU time, the mean of the counter "Compute
Occupancy" and the number of samples. A recording holds every process that
used the GPU: rows of others are counted and dropped, and nothing of them is
ever printed, in errors neither. `gpu-occupancy.sh --help` says what the
numbers mean.
"""

import argparse
import array
import bisect
import math
import re
import statistics
import sys
import xml.etree.ElementTree as ET

COUNTER = "Compute Occupancy"
CHANNEL = "Compute"


class Bad(Exception):
    """An export that cannot be read. Its text names no process."""


def launched(path):
    """The launched program's (pid, name, how it ended, why the recording
    ended), from the table of contents."""
    root = ET.parse(path).getroot()
    found = [
        p
        for p in root.iterfind("run/info/target/process")
        if p.get("type") == "launched" and (p.get("pid") or "").isdigit()
    ]
    if len(found) != 1:
        raise Bad("the recording names no launched program")
    end = root.findtext("run/info/summary/end-reason") or "not said"
    p = found[0]
    return int(p.get("pid")), p.get("name") or "", p.get("termination-reason") or "", end


def rows(path):
    """Each row of an exported table as {column: (text, formatted text)};
    a process is (pid, name). An element with a `ref` stands for the
    earlier one with that `id`."""
    ids, columns = {}, []

    def value(e):
        if e.get("ref") is not None:
            if e.get("ref") not in ids:
                raise Bad("a reference to nothing")
            return ids[e.get("ref")]
        if e.tag == "process":
            pid = e.find("pid")
            return (value(pid)[0] if pid is not None else "", e.get("fmt") or "")
        return ((e.text or "").strip(), e.get("fmt") or "")

    for _, e in ET.iterparse(path, events=("end",)):
        if e.get("id") is not None:
            ids[e.get("id")] = value(e)
        if e.tag == "schema":
            columns = [m.text for m in e.iter("mnemonic")]
        elif e.tag == "row":
            if len(e) != len(columns):
                raise Bad("a row that does not fit its table's columns")
            yield {c: value(x) for c, x in zip(columns, e)}
            e.clear()


def counter_id(path):
    """The number the recording gave the counter `COUNTER`."""
    found = {r["counter-id"][0] for r in rows(path) if COUNTER in r["name"]}
    if len(found) != 1:
        raise Bad(f'the recording does not have one counter "{COUNTER}"')
    return int(found.pop())


def label_of(text, name):
    """A label without the program's name, which Apple appends in
    parentheses, and on one line."""
    cut = text.find("(" + name) if name else -1
    text = text[:cut] if cut >= 0 else text
    return " ".join("".join(c if c.isprintable() else " " for c in text).split())


def union(spans):
    """`spans`, sorted, with overlapping ones joined."""
    out = []
    for a, b in sorted(spans):
        if out and a <= out[-1][1]:
            out[-1][1] = max(out[-1][1], b)
        else:
            out.append([a, b])
    return out


def overlap(xs, ys):
    """The length two lists from `union` have in common."""
    total = i = j = 0
    while i < len(xs) and j < len(ys):
        total += max(0, min(xs[i][1], ys[j][1]) - max(xs[i][0], ys[j][0]))
        if xs[i][1] < ys[j][1]:
            i += 1
        else:
            j += 1
    return total


def intervals(path, pid, name):
    """The program's compute command buffers in order of start, each as
    {label of an encoder: its spans in ns}; the others' compute spans; the
    number of the others' rows and of the program's rows on other
    channels. The GPU reports each encoder apart, in one piece or several,
    under a label that names the command buffer too."""
    buffers, foreign, others, elsewhere = {}, [], 0, 0
    for r in rows(path):
        span = (int(r["start"][0]), int(r["start"][0]) + int(r["duration"][0]))
        compute = r["channel-name"][1] == CHANNEL
        if r["process"][0] != str(pid):
            others += 1
            if compute:
                foreign.append(span)
        elif not compute:
            elsewhere += 1
        else:
            label = label_of(r["event-label"][1], name) or "(no label)"
            buffers.setdefault(r["cmdbuffer-id"][0], {}).setdefault(label, []).append(span)
    own = [
        dict(sorted(((l, union(s)) for l, s in b.items()), key=lambda e: e[1][0]))
        for b in buffers.values()
    ]
    own.sort(key=whole)
    return own, union(foreign), others, elsewhere


def whole(buffer):
    """The spans of a whole command buffer."""
    return union([s for spans in buffer.values() for s in spans])


ELEMENT = re.compile(r'<([a-z0-9-]+)(?: id="(\d+)"[^>]*>([^<]*)</\1>| ref="(\d+)"/>|/>)')


def samples(stream, counter):
    """Times (ns) and values of one counter, in order of time.

    The export is hundreds of megabytes and holds every counter, one row a
    line, so it is read as a stream. An element's `id` counts up from 1 and
    any later row may refer to it, so all numbers are kept, in one array
    indexed by `id`."""
    numbers = array.array("d", [math.nan])
    columns, got, ended = [], [], False
    for line in stream:
        if "<schema" in line:
            columns = re.findall(r"<mnemonic>([^<]*)</mnemonic>", line)
            try:
                at = [columns.index(c) for c in ("timestamp", "counter-id", "value")]
            except ValueError:
                raise Bad("the counter table lacks a column") from None
        ended = ended or "</trace-query-result>" in line
        for row in line.split("<row>")[1:]:
            row, end, _ = row.partition("</row>")
            values = []
            for _, new, text, ref in ELEMENT.findall(row):
                if new:
                    if int(new) != len(numbers):
                        raise Bad("the counter table's ids do not count up")
                    try:
                        numbers.append(float(text))
                    except ValueError:
                        raise Bad("a counter value that is no number") from None
                    values.append(numbers[-1])
                elif ref:
                    if int(ref) >= len(numbers):
                        raise Bad("a reference to nothing")
                    values.append(numbers[int(ref)])
                else:
                    values.append(math.nan)
            if not end or len(values) != len(columns):
                raise Bad("a counter row that cannot be read")
            if values[at[1]] == counter:
                t, v = values[at[0]], values[at[2]]
                if math.isnan(t) or math.isnan(v):
                    raise Bad("a sample without a time or a value")
                got.append((t, v))
    if not ended:
        raise Bad("the counter export ends early")
    got.sort()
    return array.array("d", (t for t, _ in got)), array.array("d", (v for _, v in got))


def measure(own, times, values):
    """For each command buffer its rows (label, start ns, GPU ns, samples):
    one for each encoder and, before them if there are several, one for
    the whole."""

    def row(label, spans):
        inside = []
        for a, b in spans:
            inside += values[bisect.bisect_left(times, a) : bisect.bisect_right(times, b)]
        return label, spans[0][0], sum(b - a for a, b in spans), inside

    out = []
    for buffer in own:
        if len(buffer) == 1:
            out.append([row(*e) for e in buffer.items()])
        else:
            head = row(f"a command buffer of {len(buffer)} encoders", whole(buffer))
            out.append([head] + [row("  " + l, s) for l, s in buffer.items()])
    return out


def mean(xs):
    return f"{statistics.fmean(xs):.1f}%" if xs else "-"


def table(head, body):
    """Lines of `body` under `head`: the first column to the left, the
    others to the right."""
    lines = [head, *body]
    widths = [max(len(l[i]) for l in lines) for i in range(len(head))]
    for l in lines:
        cells = [l[0].ljust(widths[0])] + [c.rjust(w) for c, w in zip(l[1:], widths[1:])]
        print("  ".join(cells).rstrip())


def report(args):
    pid, name, ended, why = launched(args.toc)
    own, foreign, others, elsewhere = intervals(args.intervals, pid, name)
    dropped = f"GPU intervals of other processes, dropped: {others}"
    if not own:
        # The program's name is the caller's own; its end says most.
        raise Bad(
            "the program ran no compute work on the GPU in this recording\n"
            f"the program ended: {ended or 'not said'}; the recording ended: {why}\n{dropped}"
        )
    counter = counter_id(args.info)
    if args.counters == "-":
        times, values = samples(sys.stdin, counter)
    else:
        with open(args.counters, encoding="utf-8") as f:
            times, values = samples(f, counter)
    # The counter's samples start and stop within the recording; a command
    # buffer wholly outside them says nothing.
    everything = len(own)
    if times:
        spans = [(b, whole(b)) for b in own]
        own = [b for b, w in spans if w[-1][1] >= times[0] and w[0][0] <= times[-1]]
    if not times or not own:
        raise Bad(
            "no samples of the counter during the program's compute work; "
            "now and then its samples stop early: record again"
        )
    measured = measure(own, times, values)

    if args.each:
        table(
            ("in order of start", "start ms", "GPU us", "occupancy", "samples"),
            [
                (label, f"{a / 1e6:.3f}", f"{ns / 1e3:.1f}", mean(v), str(len(v)))
                for rows_of_one in measured
                for label, a, ns, v in rows_of_one
            ],
        )
        print()
    # Command buffers with the same encoders are one kind.
    kinds = {}
    for rows_of_one in measured:
        kind = kinds.setdefault(tuple(sorted(l for l, *_ in rows_of_one)), {})
        for label, _, ns, v in rows_of_one:
            g = kind.setdefault(label, ([], []))
            g[0].append(ns)
            g[1].extend(v)
    table(
        ("label", "buffers", "GPU ms, all", "GPU us, median", "occupancy", "samples"),
        [
            (
                label,
                str(len(ns)),
                f"{sum(ns) / 1e6:.2f}",
                f"{statistics.median(ns) / 1e3:.1f}",
                mean(v),
                str(len(v)),
            )
            for kind in kinds.values()
            for label, (ns, v) in kind.items()
        ],
    )

    print()
    print("GPU times are of a program slowed by the recording: not timings.")
    total = sum(b[0][2] for b in measured)
    taken = sum(len(b[0][3]) for b in measured)
    if taken:
        print(f"one sample for every {total / taken / 1e3:.1f} us of GPU time")
    empty = sum(not b[0][3] for b in measured)
    if empty:
        print(f"command buffers that no sample fell in: {empty}")
    if everything > len(own):
        print(
            "command buffers before the first or after the last sample, left out: "
            f"{everything - len(own)}"
        )
    if elsewhere:
        print(f"the program's intervals outside compute, left out: {elsewhere}")
    print(f"the program ended: {ended or 'not said'}; the recording ended: {why}")
    print(dropped)
    shared = overlap(union([s for b in own for s in whole(b)]), foreign)
    print(
        "the program's GPU time during which another process computed too: "
        f"{100 * shared / total if total else 0:.1f}%"
    )


def main():
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("--toc", required=True, help="the table of contents")
    p.add_argument("--info", required=True, help="table gpu-counter-info")
    p.add_argument("--intervals", required=True, help="table metal-gpu-intervals")
    p.add_argument("--counters", required=True, help="table gpu-counter-value, - for stdin")
    p.add_argument("--each", action="store_true", help="list every command buffer too")
    try:
        report(p.parse_args())
    except Bad as e:
        sys.exit(f"gpu-occupancy: {e}")
    except (OSError, ET.ParseError, KeyError, ValueError) as e:
        # Such an error can quote the export, so only its kind is told.
        sys.exit(f"gpu-occupancy: an export cannot be read ({type(e).__name__})")


if __name__ == "__main__":
    main()
