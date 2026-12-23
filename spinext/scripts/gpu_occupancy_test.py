#!/usr/bin/env python3
# Copyright 2026 the Shapeland Authors
# SPDX-License-Identifier: Apache-2.0 OR MIT
"""Tests of gpu_occupancy.py on a small made-up export.

Run: python3 -I spinext/scripts/gpu_occupancy_test.py

testdata/gpu-occupancy/ has a launched program, "mine", and a second
process whose name and labels hold "hidden", which must never be printed.
"""

import importlib.util
import io
import pathlib
import subprocess
import sys
import tempfile
import unittest

HERE = pathlib.Path(__file__).resolve().parent
DATA = HERE / "testdata" / "gpu-occupancy"
READER = HERE / "gpu_occupancy.py"

sys.dont_write_bytecode = True
_spec = importlib.util.spec_from_file_location("gpu_occupancy", READER)
occ = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(occ)


class Export(unittest.TestCase):
    def run_reader(self, *flags, **changed):
        """The reader's exit status and all it printed. `changed` maps a
        table to a function of its text."""
        with tempfile.TemporaryDirectory() as d:
            args = [sys.executable, "-I", str(READER), *flags]
            for name in ("toc", "info", "intervals", "counters"):
                text = (DATA / f"{name}.xml").read_text()
                path = pathlib.Path(d) / name
                path.write_text(changed.get(name, lambda t: t)(text))
                args += [f"--{name}", str(path)]
            r = subprocess.run(args, capture_output=True, text=True)
        out = r.stdout + r.stderr
        self.assertNotIn("hidden", out)
        self.assertNotIn("Traceback", out)
        return r.returncode, out

    def cells(self, out):
        return [line.split() for line in out.splitlines()]

    def test_table_of_labels(self):
        status, out = self.run_reader()
        self.assertEqual(status, 0, out)
        cells = self.cells(out)
        # Two buffers of 4 us; the second in two pieces, the samples
        # between them (99%) not counted: (10+20+30+40+50+50+70+70)/8.
        self.assertIn("frame:Compute Command 0 2 0.01 4.0 42.5% 8".split(), cells)
        # Three samples in the first, none in the second.
        self.assertIn("upload:Compute Command 0 2 0.00 1.6 6.0% 3".split(), cells)
        self.assertIn("command buffers that no sample fell in: 1", out)
        self.assertIn("outside compute, left out: 1", out)

    def test_encoders_of_one_buffer(self):
        """Two encoders that overlap from 53 to 53.5 us: a sample there is
        in both rows and once in the whole."""
        _, out = self.run_reader()
        want = [
            "a command buffer of 2 encoders 1 0.01 5.0 42.8% 4",
            "two:Prepare 1 0.00 2.5 45.0% 2",
            "two:Draw 1 0.00 3.0 47.0% 3",
        ]
        cells = self.cells(out)
        at = cells.index(want[0].split())
        self.assertEqual(cells[at : at + 3], [w.split() for w in want])

    def test_buffers_outside_the_samples_are_left_out(self):
        """Without the last samples the counter ends before the last two
        buffers start."""
        shorter = lambda t: "\n<row>".join(t.split("\n<row>")[:-5]) + "\n</trace-query-result>"
        status, out = self.run_reader(counters=shorter)
        self.assertEqual(status, 0, out)
        self.assertIn("upload:Compute Command 0 1 0.00 3.0 6.0% 3".split(), self.cells(out))
        self.assertIn("after the last sample, left out: 2", out)

    def test_no_samples_at_all(self):
        head = lambda t: t[: t.index("<row>")] + "\n</trace-query-result>"
        status, out = self.run_reader(counters=head)
        self.assertEqual(status, 1)
        self.assertIn("no samples", out)

    def test_other_processes_are_dropped_and_counted(self):
        _, out = self.run_reader("--each")
        self.assertIn("GPU intervals of other processes, dropped: 4", out)
        self.assertNotIn("unknown", out)
        # 1 us of 16.1 us; the other's work between two pieces is not
        # during the program's.
        self.assertIn("another process computed too: 6.2%", out)

    def test_a_program_without_gpu_work(self):
        status, out = self.run_reader(toc=lambda t: t.replace('pid="100"', 'pid="300"'))
        self.assertEqual(status, 1)
        self.assertIn("no compute work", out)
        self.assertIn("dropped: 12", out)

    def test_each(self):
        _, out = self.run_reader("--each")
        rows = [c for c in self.cells(out) if len(c) == 7 and c[1:3] == ["Command", "0"]]
        rows = [[c[0].split(":")[0], *c[3:]] for c in rows]
        self.assertEqual(
            rows[:4],
            [
                ["frame", "0.010", "4.0", "25.0%", "4"],
                ["frame", "0.020", "4.0", "60.0%", "4"],
                ["upload", "0.040", "3.0", "6.0%", "3"],
                ["upload", "0.050", "0.1", "-", "0"],
            ],
        )

    def test_broken_exports_are_refused(self):
        cut = lambda t: t[: len(t) * 2 // 3]
        for name in ("toc", "info", "intervals", "counters"):
            status, out = self.run_reader(**{name: cut})
            self.assertEqual(status, 1, name)
            self.assertIn("gpu-occupancy: ", out)
        whole_rows = lambda t: t[: t.rindex("<row>")]
        status, out = self.run_reader(counters=whole_rows)
        self.assertEqual(status, 1)
        self.assertIn("ends early", out)
        for old, new in (
            ('ref="1"', 'ref="999"'),
            (">10500<", ">hidden<"),
            ("<event-time ", "<Event "),
        ):
            status, out = self.run_reader(counters=lambda t: t.replace(old, new, 1))
            self.assertEqual(status, 1, old)
        status, out = self.run_reader(
            intervals=lambda t: t.replace(">10000<", ">hidden<", 1)
        )
        self.assertEqual(status, 1)
        status, _ = self.run_reader(info=lambda t: t.replace("Compute Occ", "Other Occ"))
        self.assertEqual(status, 1)


class Parts(unittest.TestCase):
    def test_samples_picks_one_counter_and_sorts(self):
        with open(DATA / "counters.xml", encoding="utf-8") as f:
            times, values = occ.samples(f, 24)
        self.assertEqual(len(times), 18)
        self.assertEqual(list(times), sorted(times))
        self.assertEqual((times[0], values[0]), (10500, 10))
        self.assertEqual((times[-1], values[-1]), (55000, 0))

    def test_samples_of_an_empty_table(self):
        with self.assertRaises(occ.Bad):
            occ.samples(io.StringIO(""), 24)

    def test_label_loses_the_program_name(self):
        self.assertEqual(occ.label_of("a (b):c   (mine (7))", "mine"), "a (b):c")
        self.assertEqual(occ.label_of("a\x1b[1m\nb", ""), "a [1m b")

    def test_union_and_overlap(self):
        u = occ.union([(5, 6), (0, 2), (1, 3)])
        self.assertEqual(u, [[0, 3], [5, 6]])
        self.assertEqual(occ.overlap(u, [[2, 10]]), 2)
        self.assertEqual(occ.overlap(u, []), 0)


if __name__ == "__main__":
    unittest.main()
