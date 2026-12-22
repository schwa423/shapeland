// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `trace-diff` (design/021 section 8) on hand-made traces and tables.

use super::*;
use crate::checksum::Checksum;
use crate::compare::{BuildData, CompareFile, compare_file};
use crate::trace::diff::{
    DIFF_COLUMNS, DiffRow, Reproduction, TracedDir, diff, pointers, reproduction,
    reproduction_line, table,
};
use crate::tsv::{RunRecord, SampleRecord, SummaryFile, SummaryRecord};

/// One frame at 0 of 1 ms: `build` of `build` ns holding `loop` of
/// `inner` ns with `n` items, then `wait` of `wait` ns.
fn frame(build: u64, inner: u64, n: u64, wait: u64) -> Vec<Slice> {
    vec![
        slice("frame", 0, 1_000_000, &[]),
        slice("build", 0, build, &[]),
        slice("loop", 0, inner, &items(n)),
        slice("wait", 600_000, wait, &[]),
    ]
}

fn row<'a>(rows: &'a [DiffRow], block: &str, path: &str) -> &'a DiffRow {
    rows.iter()
        .find(|r| r.block == block && r.path == path)
        .unwrap_or_else(|| panic!("no row {block} {path}"))
}

/// Rows joined by block, track and path: each side's self time, not
/// inclusive (`build`'s is unchanged though its child doubled), B less A,
/// B over A, and the difference an item.
#[test]
#[ignore = "t1b"]
fn the_rows_of_both_sides() {
    let a = trace(vec![("x", frame(150_000, 100_000, 500, 40_000))]);
    let b = trace(vec![("x", frame(250_000, 200_000, 500, 10_000))]);
    let rows = diff(&[a], &[b]);
    assert_eq!(rows.len(), 4);
    let r = row(&rows, "x", "frame/build/loop");
    assert_eq!(r.track, "measure");
    near(r.self_a_us, 100.0);
    near(r.self_b_us, 200.0);
    near(r.diff_us, 100.0);
    near(r.ratio.unwrap(), 2.0);
    near(r.items.unwrap(), 500.0);
    near(r.diff_ns_an_item.unwrap(), 200.0);
    let r = row(&rows, "x", "frame/build");
    near(r.self_a_us, 50.0);
    near(r.diff_us, 0.0);
    let r = row(&rows, "x", "frame/wait");
    near(r.diff_us, -30.0);
    near(r.ratio.unwrap(), 0.25);
    assert_eq!((r.items, r.diff_ns_an_item), (None, None));
    // frame: 1000 - 150 - 40 = 810 and 1000 - 250 - 10 = 740.
    near(row(&rows, "x", "frame").diff_us, -70.0);
}

/// Largest difference first, by magnitude: a drop of 70 before a drop of
/// 30 before 0.
#[test]
#[ignore = "t1b"]
fn the_largest_difference_is_first() {
    let a = trace(vec![("x", frame(150_000, 100_000, 500, 40_000))]);
    let b = trace(vec![("x", frame(250_000, 200_000, 500, 10_000))]);
    let rows = diff(&[a], &[b]);
    let order: Vec<_> = rows
        .iter()
        .map(|r| (r.path.as_str(), r.diff_us.round() as i64))
        .collect();
    assert_eq!(
        order,
        [
            ("frame/build/loop", 100),
            ("frame", -70),
            ("frame/wait", -30),
            ("frame/build", 0)
        ]
    );
}

/// A side's figure over several runs is the median of its runs' medians.
#[test]
#[ignore = "t1b"]
fn several_runs_a_side() {
    let side = |waits: [u64; 3]| waits.map(|w| trace(vec![("x", frame(100_000, 50_000, 10, w))]));
    let rows = diff(
        &side([10_000, 90_000, 20_000]),
        &side([40_000, 50_000, 1_000]),
    );
    let r = row(&rows, "x", "frame/wait");
    near(r.self_a_us, 20.0);
    near(r.self_b_us, 40.0);
}

/// A path one side lacks counts 0 there, with no ratio when that side is
/// A; a block one side lacks has no row.
#[test]
#[ignore = "t1b"]
fn a_path_or_block_of_one_side() {
    let root = || slice("frame", 0, 100_000, &[]);
    let a = trace(vec![
        ("x", vec![root(), slice("old", 0, 30_000, &[])]),
        ("only_a", vec![root()]),
    ]);
    let b = trace(vec![
        ("only_b", vec![root()]),
        ("x", vec![root(), slice("new", 0, 20_000, &items(4))]),
    ]);
    let rows = diff(&[a], &[b]);
    assert!(rows.iter().all(|r| r.block == "x"));
    assert_eq!(rows.len(), 3);
    let old = row(&rows, "x", "frame/old");
    near(old.diff_us, -30.0);
    near(old.ratio.unwrap(), 0.0);
    let new = row(&rows, "x", "frame/new");
    assert_eq!((new.self_a_us, new.ratio), (0.0, None));
    near(new.diff_us, 20.0);
    near(new.diff_ns_an_item.unwrap(), 5_000.0);
}

/// The leading difference in a slice with `items`: the block to sample
/// and the `symbol-diff` command; in one without: neither.
#[test]
#[ignore = "t1b"]
fn a_leading_loop_points_below_itself() {
    let a = trace(vec![("the/block", frame(150_000, 100_000, 500, 40_000))]);
    let mut slower = frame(250_000, 200_000, 500, 40_000);
    slower[0].dur_ns += 100_000;
    let b = trace(vec![("the/block", slower)]);
    let rows = diff(std::slice::from_ref(&a), &[b]);
    let lines = pointers(&rows);
    let has = |s: &str| lines.iter().any(|l| l.contains(s));
    assert!(has("the/block") && has("/usr/bin/sample"), "{lines:?}");
    assert!(has("spinext-timing symbol-diff BIN_A BIN_B"), "{lines:?}");
    // The wait grew: the frame's own time fell by as much and leads or
    // follows; neither has items.
    let b = trace(vec![("the/block", frame(150_000, 100_000, 500, 400_000))]);
    assert_eq!(pointers(&diff(&[a], &[b])), Vec::<String>::new());
    assert_eq!(pointers(&[]), Vec::<String>::new());
}

fn sample(run: u32, block: &str, row: &str, v: f64) -> SampleRecord {
    SampleRecord {
        run,
        block: block.into(),
        row: row.into(),
        value_us: Some(v),
        ..SampleRecord::default()
    }
}

/// A directory of traced runs of block `x`: a run for each of `medians`,
/// three samples of `frame_cpu` a run whose median it is; the summary's
/// `median_us` is `summary`, given apart so that a test sees which file a
/// figure came from; beside them rows that must not be taken.
fn dir(summary: f64, medians: &[f64]) -> TracedDir {
    let row = |block: &str, row: &str, median_us| SummaryRecord {
        block: block.into(),
        row: row.into(),
        runs: medians.len() as u32,
        median_us,
        q1_us: -1.0,
        q3_us: 1e6,
        ..SummaryRecord::default()
    };
    let mut samples = Vec::new();
    for (i, m) in medians.iter().enumerate() {
        let run = i as u32 + 1;
        // Smaller and larger samples than any run's median.
        for v in [m - 500.0, *m, m + 700.0] {
            samples.push(sample(run, "x", "frame_cpu", v));
        }
        samples.push(sample(run, "x", "host_cpu_us", 9_999.0));
        samples.push(sample(run, "y", "frame_cpu", 9_999.0));
    }
    TracedDir {
        summary: SummaryFile {
            header: vec![],
            rows: vec![
                row("x", "frame_wall", 77_777.0),
                row("x", "frame_cpu", summary),
                row("x", "host_cpu_us", 88_888.0),
            ],
        },
        samples: Some(samples),
    }
}

/// The judged table of two builds, 16 runs a side, block `x`'s
/// `frame_cpu` at `a` and `b` in every run, and a row and a block that
/// the traced runs do not have.
fn judged(a: f64, b: f64) -> CompareFile {
    let side = |v: f64| -> (Vec<RunRecord>, Vec<SampleRecord>) {
        (1..=16)
            .map(|run| {
                let r = RunRecord {
                    run,
                    build: "made-up".into(),
                    flags: String::new(),
                    items: Default::default(),
                };
                (r, run)
            })
            .map(|(r, run)| {
                let s = ["x", "z"].map(|block| sample(run, block, "frame_cpu", v));
                let w = sample(run, "x", "frame_wall", 3.0 * v);
                (r, [s[0].clone(), s[1].clone(), w])
            })
            .fold(Default::default(), |(mut rs, mut ss), (r, s)| {
                rs.push(r);
                ss.extend(s);
                (rs, ss)
            })
    };
    let ((ra, sa), (rb, sb)) = (side(a), side(b));
    compare_file(
        BuildData {
            runs: &ra,
            samples: &sa,
        },
        BuildData {
            runs: &rb,
            samples: &sb,
        },
    )
}

/// Three traced runs a side: the difference is the summaries' `median_us`
/// row `frame_cpu`, the range the smallest to the largest run median from
/// the samples (not quartiles, not single samples), the judged difference
/// the table's; one line for the one block both have, whatever the root
/// slice's `host_cpu_us` says.
#[test]
#[ignore = "t1b"]
fn a_reproduction_of_three_runs_a_side() {
    let a = [dir(20_000.0, &[20_100.0, 19_900.0, 20_050.0])];
    let b = [dir(22_000.0, &[21_800.0, 22_400.0, 22_100.0])];
    let got = reproduction(&a, &b, &judged(20_000.0, 22_500.0));
    assert_eq!(
        got,
        [Reproduction {
            block: "x".into(),
            traced_us: 2_000.0,
            range_a: Some((19_900.0, 20_100.0)),
            range_b: Some((21_800.0, 22_400.0)),
            judged_us: 2_500.0,
            reproduced: true,
        }]
    );
}

/// `reproduced` from half the judged difference on, in its direction,
/// for a drop too; never for a judged difference of 0.
#[test]
#[ignore = "t1b"]
fn reproduced_from_half_the_judged_difference() {
    let runs = [1_000.0; 3];
    for (traced, judged_us, want) in [
        (125.0, 250.0, true),
        (124.0, 250.0, false),
        (600.0, 250.0, true),
        (-250.0, 250.0, false),
        (-125.0, -250.0, true),
        (-124.0, -250.0, false),
        (0.0, 0.0, false),
    ] {
        let got = reproduction(
            &[dir(1_000.0, &runs)],
            &[dir(1_000.0 + traced, &runs)],
            &judged(1_000.0, 1_000.0 + judged_us),
        );
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].reproduced, want, "{traced} of {judged_us}");
    }
}

/// Under three traced runs of the block on either side: no line. Three
/// directories of one run each are three runs: the side's figure is the
/// median of their medians, its range over them all.
#[test]
#[ignore = "t1b"]
fn three_runs_a_side_or_no_line() {
    let j = judged(1_000.0, 2_000.0);
    let two = || dir(1_000.0, &[1_000.0, 1_000.0]);
    let three = || dir(2_000.0, &[2_000.0; 3]);
    assert_eq!(reproduction(&[two()], &[three()], &j), []);
    assert_eq!(reproduction(&[three()], &[two()], &j), []);
    assert_eq!(reproduction(&[], &[three()], &j), []);
    let apart = [1_500.0, 1_100.0, 1_200.0].map(|m| dir(m, &[m]));
    let got = reproduction(&apart, &[three()], &j);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].traced_us, 800.0);
    assert_eq!(got[0].range_a, Some((1_100.0, 1_500.0)));
}

/// Without a side's samples file the difference still stands and that
/// side's range is not available.
#[test]
#[ignore = "t1b"]
fn a_missing_samples_file_leaves_no_range() {
    let mut a = dir(1_000.0, &[1_000.0; 3]);
    a.samples = None;
    let got = reproduction(&[a], &[dir(2_000.0, &[2_000.0; 3])], &judged(1e3, 2e3));
    assert_eq!((got[0].range_a, got[0].traced_us), (None, 1_000.0));
    assert_eq!(got[0].range_b, Some((2_000.0, 2_000.0)));
    let line = reproduction_line(&got[0]);
    assert!(line.contains("A range not available"), "{line}");
}

/// The line, whole, with the signs.
#[test]
#[ignore = "t1b"]
fn the_reproduction_line() {
    let mut r = Reproduction {
        block: "bench/x".into(),
        traced_us: 2_000.04,
        range_a: Some((19_900.0, 20_100.25)),
        range_b: Some((21_800.0, 22_400.0)),
        judged_us: 2_500.0,
        reproduced: true,
    };
    assert_eq!(
        reproduction_line(&r),
        "bench/x: frame_cpu traced +2000.0 us (A 19900.0 to 20100.2, B 21800.0 to 22400.0), \
         judged +2500.0 us: reproduced"
    );
    r.traced_us = -3.0;
    r.judged_us = -40.0;
    r.reproduced = false;
    let line = reproduction_line(&r);
    assert!(line.contains("traced -3.0 us"), "{line}");
    assert!(line.ends_with("judged -40.0 us: not reproduced"), "{line}");
}

/// The table: every row, the columns, and in the header the SHA-256 and
/// size of each side's traces and of the judged table, and no path.
#[test]
#[ignore = "t1b"]
fn the_table_and_its_header() {
    let a = trace(vec![("x", frame(150_000, 100_000, 500, 40_000))]);
    let b = trace(vec![("x", frame(250_000, 200_000, 500, 10_000))]);
    let rows = diff(&[a], &[b]);
    let sum = |s: &str, bytes| Checksum {
        sha256: Some(s.into()),
        bytes,
    };
    let text = table(
        &rows,
        [&[sum("a1", 1), sum("a2", 2)], &[sum("b1", 3)]],
        Some(&sum("cc", 4)),
    );
    let t = crate::tsv::read_table(text.as_bytes()).unwrap();
    assert_eq!(t.columns, DIFF_COLUMNS);
    assert_eq!(t.rows.len(), 4);
    assert_eq!(t.rows[0][..3], ["x", "measure", "frame/build/loop"]);
    let numbers: Vec<f64> = t.rows[0][3..].iter().map(|f| f.parse().unwrap()).collect();
    assert_eq!(numbers, [100.0, 200.0, 100.0, 2.0, 500.0, 200.0]);
    let want = [
        ("a_trace_1_sha256", "a1"),
        ("a_trace_1_bytes", "1"),
        ("a_trace_2_sha256", "a2"),
        ("a_trace_2_bytes", "2"),
        ("b_trace_1_sha256", "b1"),
        ("b_trace_1_bytes", "3"),
        ("judged_sha256", "cc"),
        ("judged_bytes", "4"),
    ]
    .map(|(k, v)| (k.to_string(), v.to_string()));
    assert_eq!(t.header[0].0, "");
    assert_eq!(t.header[1..], want);
}
