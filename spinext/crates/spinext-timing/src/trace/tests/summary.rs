// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `trace-summary` (design/021 section 8) on hand-made traces.

use super::*;
use crate::checksum::Checksum;
use crate::trace::cost::Cost;
use crate::trace::summary::{SUMMARY_COLUMNS, SummaryRow, lines, summarize, table};

/// Three frames of one block, times in nanoseconds. A frame of length L
/// at t holds `build` (from t + 1000, length B) with `loop` twice, each
/// of length P with `n` items, and `wait` directly after `build`, 500
/// long (absent from the third). Frames (L, B, P, n): (100k, 60k, 10k,
/// 5), (120k, 80k, 30k, 15), (90k, 50k, 20k, 10).
fn three_frames() -> Vec<Slice> {
    let mut v = Vec::new();
    for (i, (l, b, p, n)) in [
        (100_000, 60_000, 10_000, 5),
        (120_000, 80_000, 30_000, 15),
        (90_000, 50_000, 20_000, 10),
    ]
    .into_iter()
    .enumerate()
    {
        let t = 1_000_000 * i as u64;
        v.push(slice("frame", t, l, &[("sample", Arg::U64(i as u64))]));
        v.push(slice("build", t + 1_000, b, &[]));
        v.push(slice("loop", t + 2_000, p, &items(n)));
        v.push(slice("loop", t + 2_000 + p, p, &items(n)));
        if i < 2 {
            v.push(slice("wait", t + 1_000 + b, 500, &[]));
        }
    }
    v
}

fn row<'a>(rows: &'a [SummaryRow], block: &str, path: &str) -> &'a SummaryRow {
    let mut of = rows.iter().filter(|r| r.block == block && r.path == path);
    let r = of.next().unwrap_or_else(|| panic!("no row {block} {path}"));
    assert!(of.next().is_none(), "two rows {block} {path}");
    r
}

/// A row per path, in the trace's order; a slice starting where another
/// ends is its sibling, not its child; times are medians over frames of
/// the frame's sums; self time is the duration less the children's; a
/// path absent from a frame counts 0 there; items a frame, and the
/// inclusive time an item.
#[test]
#[ignore = "t1"]
fn paths_and_medians_over_frames() {
    let rows = summarize(&[trace(vec![("b", three_frames())])]);
    let paths: Vec<_> = rows.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(
        paths,
        ["frame", "frame/build", "frame/build/loop", "frame/wait"]
    );
    assert!(rows.iter().all(|r| r.track == "measure" && r.frames == 3));
    let frame = row(&rows, "b", "frame");
    near(frame.slices_a_frame, 1.0);
    near(frame.inclusive_us, 100.0);
    // 100 - 60 - 0.5, 120 - 80 - 0.5, 90 - 50: the median 39.5.
    near(frame.self_us, 39.5);
    assert_eq!((frame.items, frame.ns_an_item), (None, None));
    let build = row(&rows, "b", "frame/build");
    near(build.inclusive_us, 60.0);
    // 60 - 20, 80 - 60, 50 - 40: the median 20.
    near(build.self_us, 20.0);
    let inner = row(&rows, "b", "frame/build/loop");
    near(inner.slices_a_frame, 2.0);
    // 20, 60, 40 over 10, 30, 20 items.
    near(inner.inclusive_us, 40.0);
    near(inner.self_us, 40.0);
    near(inner.items.unwrap(), 20.0);
    near(inner.ns_an_item.unwrap(), 2_000.0);
    let wait = row(&rows, "b", "frame/wait");
    near(wait.slices_a_frame, 2.0 / 3.0);
    near(wait.inclusive_us, 0.5);
}

/// A path in one of three frames has the median 0, not that frame's time;
/// 0 items give no time an item.
#[test]
#[ignore = "t1"]
fn an_absent_path_counts_as_zero() {
    let rows = summarize(&[trace(vec![(
        "b",
        vec![
            slice("frame", 0, 100, &[]),
            slice("rare", 10, 50, &items(4)),
            slice("frame", 200, 100, &[]),
            slice("frame", 400, 100, &[]),
        ],
    )])]);
    let rare = row(&rows, "b", "frame/rare");
    near(rare.slices_a_frame, 1.0 / 3.0);
    assert_eq!((rare.inclusive_us, rare.self_us), (0.0, 0.0));
    assert_eq!((rare.items, rare.ns_an_item), (Some(0.0), None));
}

/// Blocks and tracks are apart: the same path in two blocks and on a
/// second thread's track gives a row each; a second thread's slices
/// belong to the frame they start in, and one outside every frame to no
/// row.
#[test]
#[ignore = "t1"]
fn a_row_a_block_and_track() {
    let frames = |scale: u64| {
        vec![
            slice("frame", 0, 100 * scale, &[]),
            slice("work", 0, 10 * scale, &[]),
        ]
    };
    let mut t = trace(vec![("one", frames(1_000)), ("two", frames(3_000))]);
    t.blocks[0].tracks.push(track(
        2,
        "lane",
        vec![
            slice("work", 5_000, 7_000, &[]),
            slice("late", 100_000, 1_000, &[]),
        ],
    ));
    let rows = summarize(&[t]);
    let got: Vec<_> = rows
        .iter()
        .map(|r| (&r.block[..], &r.track[..], &r.path[..], r.inclusive_us))
        .collect();
    assert_eq!(
        got,
        [
            ("one", "measure", "frame", 100.0),
            ("one", "measure", "frame/work", 10.0),
            ("one", "lane", "work", 7.0),
            ("two", "measure", "frame", 300.0),
            ("two", "measure", "frame/work", 30.0),
        ]
    );
}

/// Several runs: the median of the runs' medians, not of the pooled
/// frames; frames and slices summed over the runs.
#[test]
#[ignore = "t1"]
fn several_runs_are_medians_of_run_medians() {
    let run = |durations: &[u64]| {
        let v = durations.iter().enumerate();
        trace(vec![(
            "b",
            v.map(|(i, &d)| slice("frame", i as u64 * 1_000_000, d, &[]))
                .collect(),
        )])
    };
    // Medians 10, 20 and 90 µs: 20; pooled (seven 10s of twelve): 10.
    let rows = summarize(&[run(&[10_000; 7]), run(&[20_000; 2]), run(&[90_000; 3])]);
    let r = row(&rows, "b", "frame");
    assert_eq!(r.frames, 12);
    near(r.inclusive_us, 20.0);
    near(r.slices_a_frame, 1.0);
}

fn sums() -> [Checksum; 2] {
    [("ab12", 3), ("cd34", 456)].map(|(s, bytes)| Checksum {
        sha256: Some(s.into()),
        bytes,
    })
}

/// The table: the columns and a row a path, an absent figure `-`; the
/// header records each trace's SHA-256 and size and nothing else but its
/// first line: no path.
#[test]
#[ignore = "t1"]
fn the_table_and_its_header() {
    let rows = summarize(&[trace(vec![("b", three_frames())])]);
    let text = table(&rows, &sums(), None);
    let t = crate::tsv::read_table(text.as_bytes()).unwrap();
    assert_eq!(t.columns, SUMMARY_COLUMNS);
    assert_eq!(t.rows.len(), 4);
    let r = &t.rows[2];
    assert_eq!(r[..4], ["b", "measure", "frame/build/loop", "3"]);
    let numbers: Vec<f64> = r[4..].iter().map(|f| f.parse().unwrap()).collect();
    assert_eq!(numbers, [2.0, 40.0, 40.0, 20.0, 2_000.0]);
    assert_eq!(t.rows[0][7..], ["-", "-"]);
    let want = [
        ("trace_1_sha256", "ab12"),
        ("trace_1_bytes", "3"),
        ("trace_2_sha256", "cd34"),
        ("trace_2_bytes", "456"),
    ]
    .map(|(k, v)| (k.to_string(), v.to_string()));
    assert_eq!(t.header[0].0, "");
    assert_eq!(t.header[1..], want);
}

/// The header carries `trace-cost`'s two figures.
#[test]
#[ignore = "t1b"]
fn the_header_carries_the_costs() {
    let cost = Cost {
        slice_ns: 61.5,
        site_ns: 0.75,
    };
    let text = table(&[], &sums(), Some(cost));
    let t = crate::tsv::read_table(text.as_bytes()).unwrap();
    let get = |k: &str| {
        let v = &t.header.iter().find(|(key, _)| key == k).expect(k).1;
        v.parse::<f64>().unwrap()
    };
    assert_eq!((get("slice_ns"), get("site_ns")), (61.5, 0.75));
}

/// What is printed names every block with its frames and its slices a
/// frame, the figure the budget of section 6 is read from.
#[test]
#[ignore = "t1"]
fn the_lines_give_slices_a_frame() {
    let t = trace(vec![
        ("b", three_frames()),
        ("c", vec![slice("frame", 0, 10, &[])]),
    ]);
    let lines = lines(&summarize(&[t]));
    // 3 frames, 3 builds, 6 loops, 2 waits over 3 frames.
    let head = "b: 3 frames, 4.67 slices a frame";
    assert!(lines.iter().any(|l| l == head), "{lines:?}");
    let head = "c: 1 frames, 1.00 slices a frame";
    assert!(lines.iter().any(|l| l == head), "{lines:?}");
    assert_eq!(lines.len(), 2 + 5);
}
