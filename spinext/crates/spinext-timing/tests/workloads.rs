// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the pure parts of `spinext_timing::workloads` and
//! `spinext_timing::run`, from design/009 ("Terms", "Measurement method")
//! and the documented contracts: the functions that turn observations
//! into rows of `samples.tsv` and `summary.tsv` (and those rows' round
//! trip through `tsv`'s readers), the summary's figures against
//! hand-computed values, the rotation of block order, the GPU probe's work
//! factors, and `write_run`'s appending of a second run. No GPU; every
//! host (the work factors: macOS, where the probe module exists).
//!
//! The paced grid's decisions are pure functions of numbers in
//! `workloads::grid` (the host only feeds them the clock's readings), so
//! they are driven here with made-up times: the rule's probe after a
//! probe, the guarantee and the bound over seeded frame lengths, and the
//! slot arithmetic. A real run's samples check the host's use of them in
//! `gpu_run.rs`.
//!
//! Mutations, each run and restored:
//! - `frame_records` writing GPU start and end swapped: caught by
//!   `frame_records_fields`.
//! - `summarize` taking its median over the pooled samples in place of
//!   the run medians: caught by `summary_two_runs_by_hand`,
//!   `summary_three_runs_by_hand` and `write_run_appends_second_run`.
//! - `write_run` writing only the new run's samples (the second run
//!   overwriting the first): caught by `write_run_appends_second_run`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use spinext_timing::profile::{CoreMap, CoreType, ProcessCpuTime, Timebase};
use spinext_timing::run::{block_items, write_run};
use spinext_timing::stats::SlowThresholds;
use spinext_timing::tsv::{
    RunRecord, RunsFile, SampleRecord, SamplesFile, SummaryFile, SummaryRecord, parse_method_params,
};
use spinext_timing::workloads::{
    BlockResult, FrameObs, PACED_UNITS, ProbeObs, ProbeWhen, STAGE_UNITS, Unit, frame_records,
    gpu_within_wall, probe_records, rotated, summarize, ticks_to_seconds,
};

/// The M1's timebase: 125/3 ns per tick.
const TB: Timebase = Timebase {
    numer: 125,
    denom: 3,
};

fn core_map() -> CoreMap {
    let mut cpus = BTreeMap::new();
    cpus.insert(0, CoreType::E);
    cpus.insert(1, CoreType::E);
    cpus.insert(2, CoreType::P);
    cpus.insert(3, CoreType::P);
    CoreMap { cpus }
}

fn pct(user_ns: u64, user_p_ns: u64) -> ProcessCpuTime {
    ProcessCpuTime {
        user_ns,
        system_ns: 0,
        user_p_ns,
        system_p_ns: 0,
    }
}

/// Two frames of two rows each: the first with every item, the second
/// with no GPU times, one process time only and no CPUs.
fn frames() -> Vec<FrameObs> {
    vec![
        FrameObs {
            sample: 0,
            rows: vec![("frame_wall".into(), 100.5), ("gpu_cb".into(), 40.25)],
            wall_start: 1_000,
            wall_end: 3_400,
            thread_cpu_ns: Some(90_000),
            cpu_start: Some(0),
            cpu_end: Some(3),
            process_start: Some(ProcessCpuTime {
                user_ns: 1_000,
                system_ns: 500,
                user_p_ns: 700,
                system_p_ns: 100,
            }),
            process_end: Some(ProcessCpuTime {
                user_ns: 101_000,
                system_ns: 10_500,
                user_p_ns: 80_700,
                system_p_ns: 5_100,
            }),
            gpu: Some((1.25, 1.5)),
        },
        FrameObs {
            sample: 1,
            rows: vec![("frame_wall".into(), 80.0), ("gpu_cb".into(), 30.0)],
            wall_start: 5_000,
            wall_end: 6_000,
            thread_cpu_ns: None,
            cpu_start: None,
            cpu_end: Some(9),
            process_start: Some(pct(1, 1)),
            process_end: None,
            gpu: None,
        },
    ]
}

/// `frame_records`: one record per frame and row, in frame order; each
/// carries the run, block, row, sample, value and the frame's items; the
/// core types come from the map; the process times are the differences
/// when both ends are present; GPU start and end as observed, in order.
#[test]
fn frame_records_fields() {
    let map = core_map();
    let r = frame_records(7, "paced:line", &frames(), Some(&map));
    let keys: Vec<(u32, &str)> = r.iter().map(|r| (r.sample, r.row.as_str())).collect();
    assert_eq!(
        keys,
        [
            (0, "frame_wall"),
            (0, "gpu_cb"),
            (1, "frame_wall"),
            (1, "gpu_cb")
        ]
    );
    for x in &r {
        assert_eq!(x.run, 7);
        assert_eq!(x.block, "paced:line");
    }
    let a = &r[1];
    assert_eq!(a.value_us, Some(40.25));
    assert_eq!((a.wall_start, a.wall_end), (Some(1_000), Some(3_400)));
    assert_eq!(a.thread_cpu_ns, Some(90_000));
    assert_eq!((a.cpu_start, a.cpu_end), (Some(0), Some(3)));
    assert_eq!(
        (a.core_start, a.core_end),
        (Some(CoreType::E), Some(CoreType::P))
    );
    // total: 111,500 - 1,500; on P: 85,800 - 800.
    assert_eq!(a.process_cpu_ns, Some(110_000));
    assert_eq!(a.process_p_cpu_ns, Some(85_000));
    assert_eq!(a.gpu_start_s, Some(1.25), "GPU start");
    assert_eq!(a.gpu_end_s, Some(1.5), "GPU end");
    assert_eq!(r[0].gpu_start_s, r[1].gpu_start_s);

    let b = &r[2];
    assert_eq!(b.value_us, Some(80.0));
    assert_eq!(b.thread_cpu_ns, None);
    assert_eq!((b.cpu_start, b.cpu_end), (None, Some(9)));
    // CPU 9 is not in the map.
    assert_eq!((b.core_start, b.core_end), (None, None));
    assert_eq!((b.process_cpu_ns, b.process_p_cpu_ns), (None, None));
    assert_eq!((b.gpu_start_s, b.gpu_end_s), (None, None));

    // Without a map, no core types.
    let r = frame_records(7, "paced:line", &frames(), None);
    assert!(
        r.iter()
            .all(|x| x.core_start.is_none() && x.core_end.is_none())
    );
}

/// `probe_records`: per probe the rows `probe_{when}_cpu_loop_us`,
/// `probe_{when}_gpu_us` and `probe_{when}_wall_us`, the sample index the
/// probe's index; the loop's row carries its thread CPU time, the
/// kernel's its GPU start and end, the wall row the whole probe's ticks
/// converted; a missing measurement gives no row.
#[test]
fn probe_records_fields() {
    let probes = [
        ProbeObs {
            when: ProbeWhen::Before,
            index: 0,
            cpu_loop_ns: Some(45_000),
            gpu: Some((2.0, 2.000_5)),
            wall_start: 240_000,
            wall_end: 264_000,
        },
        ProbeObs {
            when: ProbeWhen::Cadence,
            index: 3,
            cpu_loop_ns: None,
            gpu: Some((3.0, 3.25)),
            wall_start: 0,
            wall_end: 48,
        },
        ProbeObs {
            when: ProbeWhen::After,
            index: 1,
            cpu_loop_ns: Some(7),
            gpu: None,
            wall_start: 10,
            wall_end: 10,
        },
    ];
    let r = probe_records(4, "flush", &probes, TB);
    let rows: Vec<(&str, u32)> = r.iter().map(|r| (r.row.as_str(), r.sample)).collect();
    assert_eq!(
        rows,
        [
            ("probe_before_cpu_loop_us", 0),
            ("probe_before_gpu_us", 0),
            ("probe_before_wall_us", 0),
            ("probe_cadence_gpu_us", 3),
            ("probe_cadence_wall_us", 3),
            ("probe_after_cpu_loop_us", 1),
            ("probe_after_wall_us", 1),
        ]
    );
    assert!(r.iter().all(|x| x.run == 4 && x.block == "flush"));
    assert_eq!(r[0].value_us, Some(45.0));
    assert_eq!(r[0].thread_cpu_ns, Some(45_000));
    let gpu = r[1].value_us.unwrap();
    assert!((gpu - 500.0).abs() < 1e-6, "{gpu}");
    assert_eq!(
        (r[1].gpu_start_s, r[1].gpu_end_s),
        (Some(2.0), Some(2.000_5))
    );
    // 24,000 ticks at 125/3 ns: 1,000,000 ns.
    assert_eq!(r[2].value_us, Some(1_000.0));
    assert_eq!(
        (r[2].wall_start, r[2].wall_end),
        (Some(240_000), Some(264_000))
    );
    assert_eq!(r[3].value_us, Some(250_000.0));
    assert_eq!(r[4].value_us, Some(2.0));
    assert_eq!(r[6].value_us, Some(0.0));
}

/// `ticks_to_seconds` on the M1's timebase, and `gpu_within_wall`: `None`
/// without either time, else `wall_start <= gpu_start <= gpu_end <=
/// wall_end`, bounds included.
#[test]
fn gpu_within_wall_bounds() {
    assert_eq!(ticks_to_seconds(TB, 24_000_000), 1.0);
    assert_eq!(ticks_to_seconds(TB, 0), 0.0);
    // Wall span 1 s to 2 s.
    let rec = |gs: Option<f64>, ge: Option<f64>| SampleRecord {
        wall_start: Some(24_000_000),
        wall_end: Some(48_000_000),
        gpu_start_s: gs,
        gpu_end_s: ge,
        ..SampleRecord::default()
    };
    assert_eq!(gpu_within_wall(&rec(Some(1.1), Some(1.9)), TB), Some(true));
    assert_eq!(gpu_within_wall(&rec(Some(1.0), Some(2.0)), TB), Some(true));
    assert_eq!(gpu_within_wall(&rec(Some(0.9), Some(1.9)), TB), Some(false));
    assert_eq!(gpu_within_wall(&rec(Some(1.1), Some(2.1)), TB), Some(false));
    assert_eq!(gpu_within_wall(&rec(Some(1.8), Some(1.2)), TB), Some(false));
    assert_eq!(gpu_within_wall(&rec(None, Some(1.5)), TB), None);
    assert_eq!(gpu_within_wall(&rec(Some(1.5), None), TB), None);
    let mut no_wall = rec(Some(1.1), Some(1.9));
    no_wall.wall_end = None;
    assert_eq!(gpu_within_wall(&no_wall, TB), None);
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

fn samples_of(block: &str, row: &str, runs: &[&[f64]]) -> Vec<SampleRecord> {
    let mut out = Vec::new();
    for (i, vs) in runs.iter().enumerate() {
        for (j, v) in vs.iter().enumerate() {
            let mut s = sample(i as u32 + 1, block, row, *v);
            s.sample = j as u32;
            out.push(s);
        }
    }
    out
}

fn row<'a>(rows: &'a [SummaryRecord], block: &str, r: &str) -> &'a SummaryRecord {
    rows.iter()
        .find(|x| x.block == block && x.row == r)
        .unwrap_or_else(|| panic!("no summary row {block} {r}"))
}

/// Two runs. Run 1: 1, 2, 3 (median 2); run 2: 10, 20 (upper median 20).
/// Run medians 2, 20: median (rank 1) 20, Q1 (rank 0) 2, Q3 (rank 1) 20.
/// Pooled 1, 2, 3, 10, 20: rank 2, 3. Reference 20, slow above 25: none.
#[test]
fn summary_two_runs_by_hand() {
    let s = samples_of("b", "r", &[&[3.0, 1.0, 2.0], &[20.0, 10.0]]);
    let rows = summarize(&s, &SlowThresholds::default());
    assert_eq!(rows.len(), 1);
    let x = &rows[0];
    assert_eq!(x.runs, 2);
    assert_eq!(x.median_us, 20.0, "median of run medians");
    assert_eq!((x.q1_us, x.q3_us), (2.0, 20.0));
    assert_eq!(x.pooled_median_us, 3.0);
    assert_eq!(x.slow_share, Some(0.0));
    // Not a paced row: no core or P-core shares.
    assert_eq!((x.e_start_share, x.p_cpu_share), (None, None));
}

/// Three runs. Run 1: 1, 2, 3, 4 (upper median 3); run 2: 6; run 3: 30,
/// 40, 50, 60, 70 (50). Run medians 3, 6, 50: median 6, Q1 (rank 0) 3,
/// Q3 (rank 2) 50. Pooled, ten values: rank 5 of 1 2 3 4 6 30 40 50 60
/// 70, 30. Reference 6, slow above 7.5: run 3, a share of 1/3.
#[test]
fn summary_three_runs_by_hand() {
    let s = samples_of(
        "b",
        "r",
        &[
            &[4.0, 3.0, 2.0, 1.0],
            &[6.0],
            &[70.0, 30.0, 50.0, 60.0, 40.0],
        ],
    );
    let rows = summarize(&s, &SlowThresholds::default());
    assert_eq!(rows.len(), 1);
    let x = &rows[0];
    assert_eq!(x.runs, 3);
    assert_eq!(x.median_us, 6.0, "median of run medians");
    assert_eq!((x.q1_us, x.q3_us), (3.0, 50.0));
    assert_eq!(x.pooled_median_us, 30.0);
    let share = x.slow_share.unwrap();
    assert!((share - 1.0 / 3.0).abs() < 1e-12, "{share}");

    // With a row threshold of 0.9 a run is slow above 5.4: runs 2 and 3.
    let rows = summarize(
        &s,
        &SlowThresholds {
            row: 0.9,
            ..SlowThresholds::default()
        },
    );
    let share = rows[0].slow_share.unwrap();
    assert!((share - 2.0 / 3.0).abs() < 1e-12, "{share}");
}

/// A row seen in one run only has `runs` 1, the docs' mark of a single
/// run's value, and its median is that run's median.
#[test]
fn summary_single_run_marked() {
    let s = samples_of("b", "r", &[&[5.0, 1.0, 3.0]]);
    let rows = summarize(&s, &SlowThresholds::default());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].runs, 1);
    assert_eq!(rows[0].median_us, 3.0);
    assert_eq!(rows[0].pooled_median_us, 3.0);
}

/// One summary row per (block, row) in the order first seen; a row of a
/// paced block (its samples carry the process's CPU times) has the share
/// of E-core starts among samples with a core type and the P-core share
/// of the process's CPU time over its samples.
#[test]
fn summary_rows_order_and_paced_shares() {
    let mut s = vec![
        sample(1, "b", "r", 1.0),
        sample(1, "b", "s", 2.0),
        sample(1, "a", "r", 3.0),
        sample(2, "b", "s", 4.0),
        sample(2, "b", "r", 5.0),
    ];
    // A paced row: four samples, core starts E, P, P, unknown; process
    // CPU 100 ns each, of which 50, 100, 100, 50 on P cores.
    for (i, (core, p)) in [
        (Some(CoreType::E), 50),
        (Some(CoreType::P), 100),
        (Some(CoreType::P), 100),
        (None, 50),
    ]
    .into_iter()
    .enumerate()
    {
        let mut x = sample(1, "paced", "frame_wall", 10.0 + i as f64);
        x.sample = i as u32;
        x.core_start = core;
        x.process_cpu_ns = Some(100);
        x.process_p_cpu_ns = Some(p);
        s.push(x);
    }
    let rows = summarize(&s, &SlowThresholds::default());
    let keys: Vec<(&str, &str)> = rows
        .iter()
        .map(|r| (r.block.as_str(), r.row.as_str()))
        .collect();
    assert_eq!(
        keys,
        [("b", "r"), ("b", "s"), ("a", "r"), ("paced", "frame_wall")]
    );
    assert_eq!(row(&rows, "b", "r").runs, 2);
    assert_eq!(row(&rows, "a", "r").runs, 1);
    let p = row(&rows, "paced", "frame_wall");
    let e = p.e_start_share.expect("E-start share of a paced row");
    assert!((e - 1.0 / 3.0).abs() < 1e-12, "{e}");
    let pc = p.p_cpu_share.expect("P-core share of a paced row");
    assert!((pc - 0.75).abs() < 1e-12, "{pc}");
}

/// The samples of two runs (frame and probe rows) round-trip through
/// `samples.tsv`, their summary through `summary.tsv` (whose header holds
/// the method's parameters and the number of runs), and a run's record
/// with block items through `runs.tsv`.
#[test]
fn rows_round_trip_through_tsv() {
    let map = core_map();
    let probes = [ProbeObs {
        when: ProbeWhen::Before,
        index: 0,
        cpu_loop_ns: Some(45_000),
        gpu: Some((2.0, 2.000_5)),
        wall_start: 240_000,
        wall_end: 264_000,
    }];
    let mut samples = Vec::new();
    for run in [1, 2] {
        samples.extend(frame_records(run, "paced:line", &frames(), Some(&map)));
        samples.extend(probe_records(run, "paced:line", &probes, TB));
    }
    let file = SamplesFile {
        header: vec![("timebase".into(), "125/3".into())],
        samples: samples.clone(),
    };
    let mut bytes = Vec::new();
    file.write(&mut bytes).unwrap();
    assert_eq!(SamplesFile::read(&bytes[..]).unwrap(), file);

    let summary = spinext_timing::run::summary_file(&samples, 2);
    assert_eq!(
        summary.rows,
        summarize(&samples, &SlowThresholds::default())
    );
    assert!(parse_method_params(&summary.header).is_some());
    assert!(
        summary
            .header
            .iter()
            .any(|(k, v)| k.contains("run") && v == "2"),
        "no header pair giving the number of runs"
    );
    let mut bytes = Vec::new();
    summary.write(&mut bytes).unwrap();
    assert_eq!(SummaryFile::read(&bytes[..]).unwrap(), summary);

    let block = BlockResult {
        name: "paced:line".into(),
        items: vec![
            ("missed".into(), "3".into()),
            ("pixels".into(), "ok".into()),
        ],
        ..BlockResult::default()
    };
    let items = block_items(&block);
    assert_eq!(
        items,
        [
            ("paced:line::missed".to_string(), "3".to_string()),
            ("paced:line::pixels".to_string(), "ok".to_string())
        ]
    );
    let runs = RunsFile {
        header: vec![],
        runs: vec![RunRecord {
            run: 1,
            build: "b".into(),
            flags: "command-line".into(),
            items: items.into_iter().collect(),
        }],
    };
    let mut bytes = Vec::new();
    runs.write(&mut bytes).unwrap();
    assert_eq!(RunsFile::read(&bytes[..]).unwrap(), runs);
}

/// A temporary directory under the system's, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let p =
            std::env::temp_dir().join(format!("spinext-timing-test-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn read_samples(dir: &std::path::Path) -> SamplesFile {
    SamplesFile::read(std::io::BufReader::new(
        std::fs::File::open(dir.join("samples.tsv")).unwrap(),
    ))
    .unwrap()
}

/// `write_run` twice into one directory: the second run is appended to
/// `runs.tsv`, `samples.tsv` and `names.local.tsv`, the first run's rows
/// kept as they were; `samples.tsv`'s header keeps the first timebase;
/// `summary.tsv` is rewritten from both runs (`runs` 2).
#[test]
fn write_run_appends_second_run() {
    let dir = TempDir::new("write-run");
    let record = |run| RunRecord {
        run,
        build: "b".into(),
        flags: String::new(),
        items: [("x".to_string(), run.to_string())].into_iter().collect(),
    };
    let s1 = samples_of("b", "r", &[&[1.0, 2.0, 3.0]]);
    let s2: Vec<SampleRecord> = samples_of("b", "r", &[&[], &[10.0, 20.0]]);
    let name_row = |run: u32| vec![run.to_string(), "start".into(), "item".into(), "v".into()];
    write_run(
        &dir.0,
        record(1),
        s1.clone(),
        vec![name_row(1)],
        "125/3".into(),
    )
    .unwrap();
    for f in ["runs.tsv", "samples.tsv", "summary.tsv", "names.local.tsv"] {
        assert!(dir.0.join(f).is_file(), "{f} after the first run");
    }
    assert_eq!(read_samples(&dir.0).samples, s1);
    write_run(
        &dir.0,
        record(2),
        s2.clone(),
        vec![name_row(2)],
        "1/1".into(),
    )
    .unwrap();

    let runs = RunsFile::read(std::io::BufReader::new(
        std::fs::File::open(dir.0.join("runs.tsv")).unwrap(),
    ))
    .unwrap();
    assert_eq!(runs.runs, vec![record(1), record(2)]);

    let samples = read_samples(&dir.0);
    let mut both = s1.clone();
    both.extend(s2);
    assert_eq!(samples.samples, both);
    assert!(
        samples
            .header
            .iter()
            .any(|(k, v)| k == "timebase" && v == "125/3"),
        "samples.tsv's header keeps the first run's timebase"
    );

    let summary = SummaryFile::read(std::io::BufReader::new(
        std::fs::File::open(dir.0.join("summary.tsv")).unwrap(),
    ))
    .unwrap();
    assert_eq!(summary.rows.len(), 1);
    assert_eq!(summary.rows[0].runs, 2);
    assert_eq!(summary.rows[0].median_us, 20.0);

    let names = spinext_timing::tsv::read_table(std::io::BufReader::new(
        std::fs::File::open(dir.0.join("names.local.tsv")).unwrap(),
    ))
    .unwrap();
    assert_eq!(names.columns, spinext_timing::run::NAME_COLUMNS);
    assert_eq!(names.rows, vec![name_row(1), name_row(2)]);
}

/// `rotated(units, r)` is `units` rotated left by `r` modulo their number:
/// entry `i` is `units[(i + r) % n]`; rotation 0 and multiples of `n`
/// leave the order unchanged; no units give none.
#[test]
fn rotation_of_block_order() {
    let mut all: Vec<Unit> = STAGE_UNITS.to_vec();
    all.extend(PACED_UNITS);
    for n in 1..=all.len() {
        let u = &all[..n];
        for r in 0..3 * n {
            let got = rotated(u, r);
            let want: Vec<Unit> = (0..n).map(|i| u[(i + r) % n]).collect();
            assert_eq!(got, want, "{n} units rotated by {r}");
        }
        assert_eq!(rotated(u, 0), u.to_vec());
        assert_eq!(rotated(u, n), u.to_vec());
    }
    assert_eq!(rotated(&[], 3), Vec::<Unit>::new());
}

/// The GPU probe's factors: 1, 2 and 4, smallest first; each dispatches
/// `factor * PROBE_THREADS / 4` threads, at most `PROBE_THREADS` and a
/// multiple of `THREADS_PER_GROUP`; factor 4 is exactly `PROBE_THREADS`.
#[cfg(target_os = "macos")]
#[test]
fn work_factor_threads() {
    use spinext_timing::workloads::gpu_probe::{PROBE_THREADS, THREADS_PER_GROUP, WorkFactor};
    let factors: Vec<usize> = WorkFactor::ALL.iter().map(|f| f.factor()).collect();
    assert_eq!(factors, [1, 2, 4]);
    for f in WorkFactor::ALL {
        let t = f.threads();
        assert_eq!(t, f.factor() * PROBE_THREADS / 4);
        assert!(t > 0 && t <= PROBE_THREADS);
        assert_eq!(t % THREADS_PER_GROUP, 0);
    }
    assert_eq!(WorkFactor::One.threads() * 2, WorkFactor::Two.threads());
    assert_eq!(WorkFactor::Four.threads(), PROBE_THREADS);
}

/// The run's parameters: design/009's defaults (one probe slot in every
/// 30, probe factor 1), `--probe-factor` taking 1, 2 or 4 only.
#[test]
fn probe_parameters() {
    use spinext_timing::run::parse_run_args;
    let args = |extra: &[&str]| {
        let mut v: Vec<String> = vec!["--out".into(), "d".into()];
        v.extend(extra.iter().map(|s| s.to_string()));
        parse_run_args(&v)
    };
    let a = args(&[]).unwrap();
    assert_eq!((a.params.probe_every, a.params.probe_factor), (30, 1));
    for f in ["1", "2", "4"] {
        let a = args(&["--probe-factor", f]).unwrap();
        assert_eq!(a.params.probe_factor.to_string(), f);
    }
    for f in ["0", "3", "8", "x"] {
        assert!(args(&["--probe-factor", f]).is_err(), "--probe-factor {f}");
    }
}

mod grid {
    use spinext_timing::stats::SplitMix64;
    use spinext_timing::workloads::grid::{
        Action, Grid, GridState, after, is_probe_slot, missed_slot, next_action, probe_slots_in,
        slot_at,
    };

    /// Rule 2: a probe slot right after a probe is skipped, even on time,
    /// and owes nothing, so that two probes never run back to back.
    #[test]
    fn probe_slot_after_a_probe_is_skipped() {
        let g = Grid {
            start: 0,
            period: 10,
            every: 2,
        };
        // Slot 1 a probe slot; the last action a probe (a deferred one in
        // slot 0); now well before slot 1's start.
        let s = GridState {
            next: 1,
            last_was_probe: true,
            owed: false,
        };
        assert!(is_probe_slot(1, 2));
        assert_eq!(next_action(&g, &s, 3), (1, Action::Skip));
        let s2 = after(&s, 1, Action::Skip, 2);
        assert_eq!((s2.next, s2.owed), (2, false));
        // After a frame, the same slot on time is a probe.
        let s = GridState {
            last_was_probe: false,
            ..s
        };
        assert_eq!(
            next_action(&g, &s, 3),
            (1, Action::Probe { deferred: false })
        );
    }

    /// The host's loop, driven with made-up times (seeds 1 to 40 of
    /// SplitMix64): `frames` frames of 1 to 40 ticks on a grid of period
    /// 10, one probe slot in every 5, probes of 3 ticks. Each action
    /// starts at its slot's start, or at once when the slot is a deferred
    /// probe's (it runs in a slot not started yet, so at the slot's start
    /// too). The docs' guarantee and bound hold: no frame in a probe slot,
    /// never two probes in a row, at most `2 * frames + 1` actions, and
    /// the probes run `R >= ceil(P / (L + 1))`, `P` the probe slots
    /// elapsed, `L` the longest run of skipped slots; the loop ends with
    /// nothing owed.
    #[test]
    fn guarantee_and_bound_over_seeded_lengths() {
        let g = Grid {
            start: 1000,
            period: 10,
            every: 5,
        };
        for seed in 1..=40u64 {
            let mut rng = SplitMix64::new(seed);
            let frames = 40;
            let mut s = GridState::START;
            let mut now = g.start;
            let (mut done, mut probes, mut actions) = (0, 0u64, 0);
            let (mut skips, mut longest) = (0u64, 0u64);
            let mut last: Option<Action> = None;
            let mut guard = 0;
            while done < frames || s.owed {
                guard += 1;
                assert!(guard < 10_000, "seed {seed}: the loop does not end");
                let (k, a) = next_action(&g, &s, now);
                assert_eq!(k, s.next, "seed {seed}");
                match a {
                    Action::Skip => {
                        skips += 1;
                        longest = longest.max(skips);
                    }
                    Action::Frame => {
                        skips = 0;
                        assert!(
                            !is_probe_slot(k, g.every),
                            "seed {seed}: frame in probe slot {k}"
                        );
                        let begin = g.slot_start(k).max(now);
                        now = begin + 1 + rng.below(40) as u64;
                        done += 1;
                        actions += 1;
                    }
                    Action::Probe { .. } => {
                        skips = 0;
                        assert!(
                            !matches!(last, Some(Action::Probe { .. })),
                            "seed {seed}: two probes in a row at slot {k}"
                        );
                        let begin = g.slot_start(k).max(now);
                        now = begin + 3;
                        probes += 1;
                        actions += 1;
                    }
                }
                if !matches!(a, Action::Skip) {
                    last = Some(a);
                }
                s = after(&s, k, a, g.every);
            }
            assert!(actions <= 2 * frames + 1, "seed {seed}: {actions} actions");
            let p = probe_slots_in(s.next, g.every);
            assert!(
                probes * (longest + 1) >= p,
                "seed {seed}: {probes} probes, {p} probe slots, longest skip run {longest}"
            );
            assert!(s.next >= g.every, "seed {seed}: the block spans few slots");
            assert!(probes >= 1, "seed {seed}");
        }
    }

    /// `slot_at` and `slot_start` agree, and a frame missed its slot just
    /// when it ended past the next slot's start.
    #[test]
    fn slot_arithmetic() {
        let g = Grid {
            start: 7,
            period: 13,
            every: 30,
        };
        for k in 0..100 {
            let s = g.slot_start(k);
            assert_eq!(s, 7 + 13 * k);
            assert_eq!(slot_at(&g, s), k);
            assert_eq!(slot_at(&g, s + 12), k);
            assert!(!missed_slot(&g, k, g.slot_start(k + 1)));
            assert!(missed_slot(&g, k, g.slot_start(k + 1) + 1));
        }
        assert_eq!(slot_at(&g, 0), 0);
        assert_eq!(probe_slots_in(59, 30), 1);
        assert_eq!(probe_slots_in(60, 30), 2);
        assert_eq!(probe_slots_in(100, 1), 0);
    }
}
