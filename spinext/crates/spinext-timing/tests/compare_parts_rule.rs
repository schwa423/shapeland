// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Judging a block by parts, read from the rule alone: D-166 in
//! `plan/decisions.md` and "The pick, stated" in
//! `research/spinext-drift-guard.md`. Every host.
//!
//! `compare_parts.rs` gives every run of a build one value, so its
//! intervals are points and its GPU time only rises. These tests take what
//! that leaves: an interval with a width, GPU time that falls, a GPU row
//! that one build lacks, a CPU loop that moved on the other side of the
//! block, the earlier guards on rows the list knows, and tables older than
//! the last format. Expected verdicts are worked out beside each case, not
//! with the functions under test.

use std::fs;
use std::path::{Path, PathBuf};

use spinext_timing::compare::{
    BuildData, COMPARE_COLUMNS, CompareFile, REJUDGED, ROW_CLOCKS, RowClock, Verdict, compare_file,
    rejudge_dir, report_lines, row_clock, summarize_dir,
};
use spinext_timing::tsv::{RunRecord, RunsFile, SampleRecord, SamplesFile};

/// Both builds' samples and runs, 16 runs each.
struct Pair {
    runs: [Vec<RunRecord>; 2],
    samples: [Vec<SampleRecord>; 2],
}

impl Pair {
    fn new() -> Pair {
        let runs = || {
            (1..=16)
                .map(|run| RunRecord {
                    run,
                    build: "made-up".into(),
                    flags: "command-line".into(),
                    items: Default::default(),
                })
                .collect()
        };
        Pair {
            runs: [runs(), runs()],
            samples: [Vec::new(), Vec::new()],
        }
    }

    /// `row` of `block` in one build (0 is A), run i + 1 given `values[i]`.
    fn one(&mut self, side: usize, block: &str, row: &str, values: &[f64]) {
        self.samples[side].extend((1..).zip(values).map(|(run, &v)| SampleRecord {
            run,
            block: block.into(),
            row: row.into(),
            value_us: Some(v),
            ..SampleRecord::default()
        }));
    }

    /// `row` of `block`, `a` in every run of A and `b` in every run of B:
    /// the interval is the point `b / a`.
    fn flat(&mut self, block: &str, row: &str, a: f64, b: f64) {
        self.one(0, block, row, &[a; 16]);
        self.one(1, block, row, &[b; 16]);
    }

    /// A GPU probe that moved (342 over 256, two of the clock's levels)
    /// beside a CPU loop that did not: the case judged by parts.
    fn gpu_moved(&mut self, block: &str) {
        self.flat(block, "probe_after_gpu_us", 256.0, 342.0);
        self.flat(block, "probe_after_cpu_loop_us", 94.0, 94.0);
    }

    fn file(&self) -> CompareFile {
        let side = |k: usize| BuildData {
            runs: &self.runs[k],
            samples: &self.samples[k],
        };
        compare_file(side(0), side(1))
    }
}

/// The verdict of `block`'s `row` and that of the rule before D-166.
fn verdicts(file: &CompareFile, block: &str, row: &str) -> (Verdict, Verdict) {
    let r = file
        .rows
        .iter()
        .find(|r| r.block == block && r.row == row)
        .unwrap_or_else(|| panic!("no row {block} :: {row}"));
    (r.verdict, r.verdict_d45)
}

/// The clock of each row as the workloads measure it, looked up in the
/// code that makes the row and not in the list: `profile::thread_cpu_ns`
/// differences are CPU time, `Instant` spans wall time, and command
/// buffers' `GPUStartTime`/`GPUEndTime` or stage markers GPU time.
///
/// A row that is none of these (counts), or that nobody has put in the
/// list, must not be a judged class; `compaction` is a GPU time, so it may
/// be listed as one.
///
/// Catches: `early_cpu` (the wall time of `flush_queue`) or
/// `heavy_prepare` classed by its name.
#[test]
fn the_clocks_are_those_measured() {
    for (clock, rows) in [
        (
            RowClock::ThreadCpu,
            &["frame_cpu", "prepare_cpu", "heavy_cpu"][..],
        ),
        (
            RowClock::Wall,
            &[
                "frame_wall",
                "prepare_wall",
                "rasterize_wall",
                "render_wall",
                "wait_wall",
                "release_wall",
                "build_wall",
                "encode_wall",
                "blit_wall",
                "strips_wall",
                "heavy_wall",
                "heavy_prepare",
                "early_cpu",
                "early_bubble",
                "early_window",
            ][..],
        ),
        (
            RowClock::Gpu,
            &[
                "gpu_frame",
                "gpu_cb",
                "gpu_cb_plain",
                "gpu_flush",
                "gpu_fragments",
                "gpu_effects",
                "gpu_gap",
                "place",
                "sort",
                "segment",
                "composite",
                "span",
                "cb_outside_span",
                "tick_ratio",
                "heavy_gpu",
            ][..],
        ),
    ] {
        for row in rows {
            assert_eq!(row_clock(row), Some(clock), "{row}");
        }
    }
    for row in ["waits", "in_flight_at_release", "a_row_of_tomorrow_cpu"] {
        assert_eq!(row_clock(row), None, "{row}");
    }
    assert!(matches!(
        row_clock("compaction"),
        None | Some(RowClock::Gpu)
    ));
    // The rule's CPU rows are the only ones judged with no bound, so a name
    // added to them needs its own look.
    let cpu: usize = ROW_CLOCKS
        .iter()
        .filter(|(c, _)| *c == RowClock::ThreadCpu)
        .map(|(_, rows)| rows.len())
        .sum();
    assert_eq!(cpu, 3);
}

/// `gpu_frame` in one build only: the block's GPU time a frame is not known
/// in both, and `gpu_cb_plain`, which both have, leaves out the flushes, so
/// it bounds too little. The wall row stays `drift`; CPU time is judged.
///
/// It happens when the two builds straddle the change that added the row
/// (`f4-straddle` and `019-bench`, which hold 26 of the study's 32 repeat
/// events). In `019-bench`'s Paris-30k 2048 deep zoom with markers the
/// command buffer changed by 51 µs and the GPU time a frame by 1,182.
///
/// `only-b`: B flushes 300 µs apart from an unchanged render. By the render
/// the wall row's 1.2 is widened by 0 and clears; by the frame it is
/// widened by 300 / 1500 and reaches 1.0. `only-a` is the same turned
/// round: 1500 / 1800 = 0.83, widened by 300 / 1800, reaches 1.0.
///
/// Catches: the first GPU row taken among the rows both builds have.
#[test]
fn a_gpu_frame_row_in_one_build_bounds_nothing() {
    let mut p = Pair::new();
    for (block, with, wall) in [
        ("only-b", 1, [1500.0, 1800.0]),
        ("only-a", 0, [1800.0, 1500.0]),
    ] {
        p.gpu_moved(block);
        p.flat(block, "frame_wall", wall[0], wall[1]);
        p.flat(block, "frame_cpu", 500.0, 550.0);
        p.flat(block, "gpu_cb_plain", 1000.0, 1000.0);
        p.one(with, block, "gpu_flush", &[300.0; 16]);
        p.one(with, block, "gpu_frame", &[1300.0; 16]);
    }
    let file = p.file();
    for block in ["only-b", "only-a"] {
        assert_eq!(
            verdicts(&file, block, "frame_cpu"),
            (Verdict::Established, Verdict::Drift),
            "{block}"
        );
        assert_eq!(
            verdicts(&file, block, "frame_wall"),
            (Verdict::Drift, Verdict::Drift),
            "{block}"
        );
    }
}

/// The interval is what is widened, not the ratio, at the end that faces
/// the band, whichever way the GPU's time went.
///
/// `slower`: B's 16 runs are 8 of 1040 and 8 of 1100 against 1000. The
/// upper median is 1100, the ratio 1.10; about 40% of resamples have the
/// median 1040, so the interval is [1.04, 1.10]. `faster`: 9 runs of 900
/// and 7 of 960, the ratio 0.90, the interval [0.90, 0.96]. A GPU change of
/// 30 µs is 0.03: 1.01 and 0.99, inside the band, though the ratios less
/// 0.03 are outside. A change of 10 µs is 0.01: 1.03 and 0.97 clear. Each
/// with the GPU's time rising and falling by as much.
///
/// Catches: the ratio widened in place of the interval; the far end of the
/// interval widened; the change's sign kept.
#[test]
fn the_near_end_of_the_interval_is_widened() {
    let two = |n: usize, x: f64, y: f64| [vec![x; n], vec![y; 16 - n]].concat();
    let mut p = Pair::new();
    let mut want = Vec::new();
    for (way, runs, ends) in [
        ("slower", two(8, 1040.0, 1100.0), (1.04, 1.10)),
        ("faster", two(9, 900.0, 960.0), (0.90, 0.96)),
    ] {
        for (from, to, verdict) in [
            (100.0, 130.0, Verdict::Drift),
            (130.0, 100.0, Verdict::Drift),
            (100.0, 110.0, Verdict::Established),
            (110.0, 100.0, Verdict::Established),
        ] {
            let block = format!("{way} {from} {to}");
            p.gpu_moved(&block);
            p.one(0, &block, "frame_wall", &[1000.0; 16]);
            p.one(1, &block, "frame_wall", &runs);
            p.flat(&block, "gpu_frame", from, to);
            want.push((block, ends, verdict));
        }
    }
    let file = p.file();
    for (block, (lo, hi), verdict) in want {
        let r = file
            .rows
            .iter()
            .find(|r| r.block == block && r.row == "frame_wall")
            .unwrap();
        assert!((r.ci_lo.unwrap() - lo).abs() < 1e-12, "{block}: {r:?}");
        assert!((r.ci_hi.unwrap() - hi).abs() < 1e-12, "{block}: {r:?}");
        assert_eq!(
            (r.verdict, r.verdict_d45),
            (verdict, Verdict::Drift),
            "{block}"
        );
    }
}

/// A row of CPU time takes the ordinary rule, whole: no widening (1.04
/// beside a GPU change of 0.6 of its median is established), the band
/// (1.01 is not) and the interval ([1.00, 1.10] holds 1, so the ratio 1.10
/// is not).
#[test]
fn cpu_time_takes_the_ordinary_rule() {
    let mut p = Pair::new();
    p.gpu_moved("b");
    p.flat("b", "gpu_frame", 100.0, 400.0);
    p.flat("b", "frame_cpu", 500.0, 520.0);
    p.flat("b", "prepare_cpu", 500.0, 505.0);
    p.one(0, "b", "heavy_cpu", &[500.0; 16]);
    p.one(1, "b", "heavy_cpu", &[[500.0; 8], [550.0; 8]].concat());
    let file = p.file();
    for (row, want) in [
        ("frame_cpu", Verdict::Established),
        ("prepare_cpu", Verdict::NotEstablished),
        ("heavy_cpu", Verdict::NotEstablished),
    ] {
        assert_eq!(verdicts(&file, "b", row), (want, Verdict::Drift), "{row}");
    }
}

/// All of a block's probe rows decide, not those of one side of it: the
/// CPU loop moved before the block and the GPU's probe after it withhold
/// every row. A CPU loop 1% apart, whose interval excludes 1, has not moved
/// by the rule, and the block is judged by parts.
#[test]
fn the_cpu_loop_on_either_side() {
    let mut p = Pair::new();
    for (block, loop_b) in [("moved", 103.4), ("nudged", 94.94)] {
        p.gpu_moved(block);
        p.flat(block, "probe_before_cpu_loop_us", 94.0, loop_b);
        p.flat(block, "frame_cpu", 500.0, 550.0);
        p.flat(block, "frame_wall", 1000.0, 1100.0);
        p.flat(block, "gpu_frame", 100.0, 100.0);
    }
    let file = p.file();
    for row in ["frame_cpu", "frame_wall"] {
        assert_eq!(
            verdicts(&file, "moved", row),
            (Verdict::Drift, Verdict::Drift),
            "{row}"
        );
        assert_eq!(
            verdicts(&file, "nudged", row),
            (Verdict::Established, Verdict::Drift),
            "{row}"
        );
    }
}

/// The guards before drift come first on rows the list knows, in the block
/// judged by parts too: a row of a paced block, of 15 runs, or near zero is
/// called so by both rules; and with one traced run every row is `traced`.
/// Each would be established by parts otherwise.
#[test]
fn the_earlier_guards_come_first() {
    let mut p = Pair::new();
    for block in ["b2b", "paced"] {
        p.gpu_moved(block);
        p.flat(block, "frame_cpu", 500.0, 550.0);
        p.flat(block, "gpu_frame", 100.0, 100.0);
    }
    p.one(0, "b2b", "frame_wall", &[1000.0; 16]);
    p.one(1, "b2b", "frame_wall", &[1100.0; 15]);
    p.flat("b2b", "prepare_cpu", 0.5, 0.6);
    // In one build's runs only: enough to make the block paced.
    p.runs[0][0]
        .items
        .insert("paced::period_ns".into(), "8333333".into());
    let file = p.file();
    for (block, row, want) in [
        ("paced", "frame_cpu", Verdict::Paced),
        ("b2b", "frame_wall", Verdict::NotEnoughRuns),
        ("b2b", "prepare_cpu", Verdict::NearZero),
    ] {
        assert_eq!(
            verdicts(&file, block, row),
            (want, want),
            "{block} :: {row}"
        );
    }
    assert_eq!(
        verdicts(&file, "b2b", "frame_cpu"),
        (Verdict::Established, Verdict::Drift)
    );

    p.runs[1][15].flags = "command-line traced".into();
    let file = p.file();
    assert!(
        file.rows
            .iter()
            .all(|r| (r.verdict, r.verdict_d45) == (Verdict::Traced, Verdict::Traced))
    );
}

/// `gpu_cb` bounds a wall row where neither of the other two is, and a GPU
/// row under the near-zero floor bounds nothing (its median is no measure
/// of the GPU's part).
#[test]
fn the_last_gpu_row_and_one_near_zero() {
    let mut p = Pair::new();
    for (block, row, to) in [
        ("inside", "gpu_cb", 130.0),
        ("clear", "gpu_cb", 110.0),
        ("tiny", "gpu_frame", 0.2),
    ] {
        p.gpu_moved(block);
        p.flat(block, "frame_wall", 1000.0, 1040.0);
        p.flat(block, row, if to < 1.0 { to } else { 100.0 }, to);
    }
    let file = p.file();
    for (block, want) in [
        // 1.04 less 0.03 is inside the band; less 0.01 it is not.
        ("inside", Verdict::Drift),
        ("clear", Verdict::Established),
        ("tiny", Verdict::Drift),
    ] {
        assert_eq!(
            verdicts(&file, block, "frame_wall"),
            (want, Verdict::Drift),
            "{block}"
        );
    }
}

/// The header alone tells which rule and which list a table was judged by:
/// it names D-166 and every row of the list.
#[test]
fn the_header_names_the_rule_and_the_list() {
    let file = Pair::new().file();
    let text = &file
        .header
        .iter()
        .find(|(k, _)| k == "judged_by_parts")
        .expect("the header item")
        .1;
    assert!(text.contains("D-166"), "{text}");
    let words: Vec<&str> = text
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .collect();
    for row in ROW_CLOCKS.iter().flat_map(|(_, rows)| rows.iter()) {
        assert!(words.contains(row), "{row}");
    }
}

/// A directory under the system's, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let p = std::env::temp_dir().join(format!(
            "spinext-timing-parts-rule-test-{}-{tag}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_runs(dir: &Path, p: &Pair) {
    for (k, side) in ["a", "b"].iter().enumerate() {
        let d = dir.join(side);
        fs::create_dir_all(&d).unwrap();
        RunsFile {
            header: Vec::new(),
            runs: p.runs[k].clone(),
        }
        .write(fs::File::create(d.join("runs.tsv")).unwrap())
        .unwrap();
        SamplesFile {
            header: Vec::new(),
            samples: p.samples[k].clone(),
        }
        .write(fs::File::create(d.join("samples.tsv")).unwrap())
        .unwrap();
    }
}

/// `table` without the columns `drop`.
fn without(table: &str, drop: &[&str]) -> String {
    let kept: Vec<usize> = (0..COMPARE_COLUMNS.len())
        .filter(|&i| !drop.contains(&COMPARE_COLUMNS[i]))
        .collect();
    let mut out = String::new();
    for l in table.lines() {
        if l.starts_with('#') {
            out.push_str(l);
        } else {
            let f: Vec<&str> = l.split('\t').collect();
            out.push_str(&kept.iter().map(|&i| f[i]).collect::<Vec<_>>().join("\t"));
        }
        out.push('\n');
    }
    out
}

/// `--summarize` replaces no verdict given before D-166, in either of the
/// formats such a table has: without `verdict_d45`, and without
/// `interval_hi_over_lo` too, the format before that (the sets `t5-aa` and
/// `t5-busy05-warmup-sized` have it). Judging again still works beside it.
///
/// Catches: only the last of the older formats known, any other table
/// written over.
#[test]
fn no_older_table_is_written_over() {
    let mut p = Pair::new();
    p.gpu_moved("b");
    p.flat("b", "frame_cpu", 500.0, 550.0);
    for (tag, drop) in [
        ("one", &["verdict_d45"][..]),
        ("two", &["verdict_d45", "interval_hi_over_lo"][..]),
    ] {
        let t = TempDir::new(tag);
        let dir = t.0.as_path();
        write_runs(dir, &p);
        let table = dir.join("compare.tsv");
        summarize_dir(dir).unwrap();
        let old = without(&fs::read_to_string(&table).unwrap(), drop);
        fs::write(&table, &old).unwrap();

        assert!(summarize_dir(dir).is_err(), "{tag}: not refused");
        assert_eq!(fs::read_to_string(&table).unwrap(), old, "{tag}");

        let again = rejudge_dir(dir).unwrap();
        assert_eq!(
            verdicts(&again, "b", "frame_cpu"),
            (Verdict::Established, Verdict::Drift)
        );
        assert!(dir.join(REJUDGED).is_file());
        assert_eq!(fs::read_to_string(&table).unwrap(), old, "{tag}");
    }
}

/// Every committed table reads; one from before D-166 keeps its verdicts,
/// prints no section on judging by parts, and lists as established exactly
/// the rows it calls so.
#[test]
fn the_committed_tables_read_as_they_were() {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reports/data");
    let mut old = 0;
    for entry in fs::read_dir(data).unwrap() {
        let path = entry.unwrap().path().join("compare.tsv");
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let name = path.parent().unwrap().file_name().unwrap();
        let file = CompareFile::read(text.as_bytes()).unwrap_or_else(|e| panic!("{name:?}: {e}"));
        let mut lines = text.lines().filter(|l| !l.starts_with('#'));
        if lines.next().unwrap().ends_with("\tverdict_d45") {
            continue;
        }
        old += 1;
        let recorded: Vec<&str> = lines.map(|l| l.split('\t').nth(14).unwrap()).collect();
        let read: Vec<&str> = file.rows.iter().map(|r| r.verdict.name()).collect();
        assert_eq!(read, recorded, "{name:?}");
        assert!(file.rows.iter().all(|r| r.verdict == r.verdict_d45));
        let printed = report_lines(&file);
        assert!(
            printed.iter().all(|l| !l.starts_with("judged by parts")),
            "{name:?}"
        );
        let n = recorded.iter().filter(|v| **v == "established").count();
        let line = format!("established: {n} rows");
        assert!(printed.contains(&line), "{name:?}: {line}");
    }
    assert!(old > 0, "no committed table from before D-166 found");
}
