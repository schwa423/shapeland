// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `spinext-timing compare`: two builds' runs alternated, and the
//! established rule applied to each block row (design/009, "Measurement
//! method", A/B and Established).
//!
//! ```text
//! spinext-timing compare BIN_A BIN_B (--out DIR | --name NAME) [--runs N]
//!     [--timeout-s S] [--b-arg ARG]... [run's options]
//! spinext-timing compare --summarize DIR
//! ```
//!
//! - `BIN_A`, `BIN_B`: two `spinext-timing` binaries (for instance two
//!   commits built by `spinext/scripts/build-rev.sh`, or one binary twice).
//! - `--out DIR`: the comparison's directory; `--name NAME` makes it
//!   `spinext/reports/data/NAME` (relative to the current directory, so
//!   run from the worktree's root). One of the two is required; `--out`
//!   wins. The directory must not hold `a/runs.tsv`, `b/runs.tsv` or
//!   `compare.tsv` already.
//! - `--runs N`: runs per build, even, 2 to [`MAX_RUNS`] (default 20).
//! - `--timeout-s S`: each child's timeout, 1 to 3600 s (default
//!   [`CHILD_TIMEOUT_S`]); a child still running then is killed and the
//!   comparison stops with an error naming the run.
//! - `--b-arg ARG`: one argument given to build B's runs only, after the
//!   shared ones (repeat for several; for instance `--b-arg --busy-loop
//!   --b-arg 0.05`).
//! - every other argument is one of `run`'s workload and profile options
//!   (`crate::run`), given to both builds' runs; `--out` is not.
//!
//! The runs go in the order of [`order`] (A B B A repeated), each a child
//! process `BIN run --out DIR/a` (or `DIR/b`) with the options, 2 s apart;
//! a 90 s pause comes first unless the 1-minute load average is under 2.
//! `DIR/a` and `DIR/b` then hold the four files `run` writes (D-41 as
//! there), and `DIR/compare.tsv` is written from them by
//! [`summarize_dir`], which `compare --summarize DIR` runs alone: on a
//! stopped comparison it compares the runs completed (every run in each
//! directory; a failed run writes nothing). The table [`report_lines`]
//! gives is printed after either.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::profile::CoreType;
use crate::stats::{
    EstablishedRule, SlowThresholds, established, fisher_exact_greater, median, quartiles,
};
use crate::tsv::{
    self, RunRecord, RunsFile, SampleRecord, SamplesFile, TsvError, escape, field, opt_field,
    parse_field, parse_opt, read_table, write_table,
};

/// The most runs per build.
pub const MAX_RUNS: usize = 1000;
/// Runs per build by default (design/009, "Runs").
pub const DEFAULT_RUNS: usize = 20;
/// A child's timeout by default, seconds.
pub const CHILD_TIMEOUT_S: u64 = 300;
/// The pause before the first run unless the load average is low.
pub const PAUSE: Duration = Duration::from_secs(90);
/// The 1-minute load average under which there is no pause.
pub const PAUSE_LOAD: f64 = 2.0;
/// The gap between two children.
pub const GAP: Duration = Duration::from_secs(2);

/// One of the two builds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// `BIN_A`, the reference.
    A,
    /// `BIN_B`.
    B,
}

impl Side {
    /// `a` or `b`: the build's directory.
    pub fn dir(self) -> &'static str {
        match self {
            Side::A => "a",
            Side::B => "b",
        }
    }
}

impl fmt::Display for Side {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Side::A => "A",
            Side::B => "B",
        })
    }
}

/// The order of a comparison's `2 * runs` children: A B B A repeated,
/// `runs` of each when `runs` is even (an odd `runs` ends after the
/// first two of a group, A B).
///
/// ```
/// use spinext_timing::compare::{order, Side::{A, B}};
/// assert_eq!(order(4), vec![A, B, B, A, A, B, B, A]);
/// ```
pub fn order(runs: usize) -> Vec<Side> {
    const GROUP: [Side; 4] = [Side::A, Side::B, Side::B, Side::A];
    (0..2 * runs).map(|k| GROUP[k % 4]).collect()
}

/// The arguments of a comparison.
#[derive(Clone, Debug, PartialEq)]
pub struct CompareArgs {
    /// Build A's binary.
    pub a: PathBuf,
    /// Build B's binary.
    pub b: PathBuf,
    /// The comparison's directory.
    pub out: PathBuf,
    /// Runs per build.
    pub runs: usize,
    /// Each child's timeout.
    pub timeout: Duration,
    /// `run`'s options for both builds.
    pub run_args: Vec<String>,
    /// Further options for build B's runs only.
    pub b_args: Vec<String>,
}

/// What `compare` was asked to do.
#[derive(Clone, Debug, PartialEq)]
pub enum CompareCmd {
    /// Run the comparison, then summarize it.
    Run(CompareArgs),
    /// `--summarize DIR`: summarize a directory's runs only.
    Summarize(PathBuf),
}

/// Parses `compare`'s arguments (those after `compare`), as the module
/// says. The shared and B-only options are checked by `run`'s parser
/// ([`crate::run::parse_run_args`]) before anything runs.
///
/// ```
/// use spinext_timing::compare::{parse_compare_args, CompareCmd};
/// let v: Vec<String> = ["a", "b", "--out", "d", "--runs", "16", "--profile", "v1"]
///     .iter().map(|s| s.to_string()).collect();
/// let CompareCmd::Run(c) = parse_compare_args(&v).unwrap() else { panic!() };
/// assert_eq!((c.runs, c.run_args.len()), (16, 2));
/// assert!(parse_compare_args(&v[..6].iter().cloned().chain(["--runs".into(), "3".into()])
///     .collect::<Vec<_>>()).is_err());
/// ```
pub fn parse_compare_args(args: &[String]) -> Result<CompareCmd, String> {
    if args.first().map(String::as_str) == Some("--summarize") {
        return match args {
            [_, dir] => Ok(CompareCmd::Summarize(PathBuf::from(dir))),
            _ => Err("--summarize takes one directory and nothing else".into()),
        };
    }
    let mut bins = Vec::new();
    let mut out = None;
    let mut name = None;
    let mut runs = DEFAULT_RUNS;
    let mut timeout = Duration::from_secs(CHILD_TIMEOUT_S);
    let mut run_args = Vec::new();
    let mut b_args = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = || {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{a} needs a value"))
        };
        match a.as_str() {
            "--out" => out = Some(PathBuf::from(value()?)),
            "--name" => {
                let v = value()?;
                if v.is_empty() || v.contains('/') || v.starts_with('.') {
                    return Err(format!("--name: {v:?} is not a plain name"));
                }
                name = Some(v);
            }
            "--runs" => {
                let v = value()?;
                runs = v
                    .parse()
                    .ok()
                    .filter(|n: &usize| *n >= 2 && *n <= MAX_RUNS && n.is_multiple_of(2))
                    .ok_or_else(|| format!("--runs: {v:?} (even, 2 to {MAX_RUNS})"))?;
            }
            "--timeout-s" => {
                let v = value()?;
                let s: u64 = v
                    .parse()
                    .ok()
                    .filter(|s| (1..=3600).contains(s))
                    .ok_or_else(|| format!("--timeout-s: {v:?} (1 to 3600)"))?;
                timeout = Duration::from_secs(s);
            }
            "--b-arg" => b_args.push(value()?),
            "--summarize" => return Err("--summarize comes first, alone with its DIR".into()),
            s if s.starts_with("--") => {
                run_args.push(a.clone());
                // A `run` option and its value; `run`'s options all take
                // one.
                run_args.push(value()?);
            }
            _ => bins.push(PathBuf::from(a)),
        }
    }
    let [a, b]: [PathBuf; 2] = bins
        .try_into()
        .map_err(|v: Vec<PathBuf>| format!("two binaries needed, {} given", v.len()))?;
    let out = match (out, name) {
        (Some(o), _) => o,
        (None, Some(n)) => Path::new("spinext/reports/data").join(n),
        (None, None) => return Err("--out DIR or --name NAME is required".into()),
    };
    if run_args.iter().chain(&b_args).any(|a| a == "--out") {
        return Err("--out is the comparison's, not a run option".into());
    }
    for extra in [&[][..], &b_args[..]] {
        let mut v = vec!["--out".to_string(), "-".to_string()];
        v.extend(run_args.iter().cloned());
        v.extend(extra.iter().cloned());
        crate::run::parse_run_args(&v).map_err(|e| format!("a run option: {e}"))?;
    }
    Ok(CompareCmd::Run(CompareArgs {
        a,
        b,
        out,
        runs,
        timeout,
        run_args,
        b_args,
    }))
}

/// The verdict of a row. Only back-to-back rows are judged (D-44): a
/// paced row's verdict is [`Verdict::Paced`] and a probe row's
/// [`Verdict::Probe`], and neither counts as established or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The rule holds: the difference is established.
    Established,
    /// Both builds have enough runs and the rule does not hold.
    NotEstablished,
    /// A build has fewer runs of the row than the rule's minimum.
    NotEnoughRuns,
    /// A calibration probe's row ([`is_probe_row`]): it measures the
    /// machine, not the build, and is not judged.
    Probe,
    /// A row of a paced block ([`paced_blocks`]): reported with its
    /// figures, ratio and interval, and not judged (D-44).
    Paced,
}

impl Verdict {
    /// `established`, `not established`, `not enough runs`, `probe` or
    /// `paced`.
    pub fn name(self) -> &'static str {
        match self {
            Verdict::Established => "established",
            Verdict::NotEstablished => "not established",
            Verdict::NotEnoughRuns => "not enough runs",
            Verdict::Probe => "probe",
            Verdict::Paced => "paced",
        }
    }
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl std::str::FromStr for Verdict {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "established" => Ok(Verdict::Established),
            "not established" => Ok(Verdict::NotEstablished),
            "not enough runs" => Ok(Verdict::NotEnoughRuns),
            "probe" => Ok(Verdict::Probe),
            "paced" => Ok(Verdict::Paced),
            _ => Err(format!("not a verdict: {s:?}")),
        }
    }
}

/// One row of `compare.tsv`: a block row present in both builds.
#[derive(Clone, Debug, PartialEq)]
pub struct CompareRecord {
    /// The block.
    pub block: String,
    /// The row within the block.
    pub row: String,
    /// Build A's runs with a sample of the row.
    pub runs_a: u32,
    /// Build B's runs with a sample of the row.
    pub runs_b: u32,
    /// Build A's median of run medians, microseconds (as the row's unit).
    pub median_a: f64,
    /// Build A's first quartile of run medians.
    pub q1_a: f64,
    /// Build A's third quartile of run medians.
    pub q3_a: f64,
    /// Build B's median of run medians.
    pub median_b: f64,
    /// Build B's first quartile of run medians.
    pub q1_b: f64,
    /// Build B's third quartile of run medians.
    pub q3_b: f64,
    /// `median_b / median_a`; `None` when `median_a` is 0.
    pub ratio: Option<f64>,
    /// The bootstrap interval's lower end; `None` with the ratio.
    pub ci_lo: Option<f64>,
    /// The bootstrap interval's upper end; `None` with the ratio.
    pub ci_hi: Option<f64>,
    /// `ci_hi / ci_lo`: roughly the smallest ratio the comparison could
    /// have told from 1 on this row; `None` without an interval or when
    /// `ci_lo` is not above 0.
    pub interval_hi_over_lo: Option<f64>,
    /// The established rule's verdict.
    pub verdict: Verdict,
    /// The share of build A's runs in which the row is slow.
    pub slow_share_a: f64,
    /// The share of build B's runs in which the row is slow.
    pub slow_share_b: f64,
    /// Fisher's one-sided p that B is slow more often than A.
    pub fisher_p_b_slower: f64,
    /// Fisher's one-sided p that A is slow more often than B.
    pub fisher_p_a_slower: f64,
    /// Paced rows ([`Verdict::Paced`]): build A's upper median over runs of the block's missed
    /// frames.
    pub missed_frames_a: Option<f64>,
    /// Paced rows: build B's.
    pub missed_frames_b: Option<f64>,
    /// Paced rows: the share of build A's samples of the row that started
    /// on an E core, among those with a core type.
    pub e_start_share_a: Option<f64>,
    /// Paced rows: build B's.
    pub e_start_share_b: Option<f64>,
}

/// The columns of `compare.tsv`, in order.
pub const COMPARE_COLUMNS: [&str; 23] = [
    "block",
    "row",
    "runs_a",
    "runs_b",
    "median_a",
    "q1_a",
    "q3_a",
    "median_b",
    "q1_b",
    "q3_b",
    "ratio",
    "ci_lo",
    "ci_hi",
    "interval_hi_over_lo",
    "verdict",
    "slow_share_a",
    "slow_share_b",
    "fisher_p_b_slower",
    "fisher_p_a_slower",
    "missed_frames_a",
    "missed_frames_b",
    "e_start_share_a",
    "e_start_share_b",
];

/// One build's data: its `runs.tsv` records and `samples.tsv` samples.
#[derive(Clone, Copy, Debug)]
pub struct BuildData<'a> {
    /// The runs.
    pub runs: &'a [RunRecord],
    /// The samples.
    pub samples: &'a [SampleRecord],
}

/// One build's view of a row.
#[derive(Default)]
struct RowData {
    per_run: BTreeMap<u32, Vec<f64>>,
    with_core: usize,
    e: usize,
}

/// A row's key, (block, row).
type Key = (String, String);

fn rows_of(samples: &[SampleRecord]) -> (Vec<Key>, BTreeMap<Key, RowData>) {
    let mut order = Vec::new();
    let mut map: BTreeMap<Key, RowData> = BTreeMap::new();
    for s in samples {
        let key = (s.block.clone(), s.row.clone());
        let d = map.entry(key.clone()).or_insert_with(|| {
            order.push(key);
            RowData::default()
        });
        if let Some(v) = s.value_us {
            d.per_run.entry(s.run).or_default().push(v);
        }
        if let Some(c) = s.core_start {
            d.with_core += 1;
            d.e += usize::from(c == CoreType::E);
        }
    }
    (order, map)
}

/// Whether `row` is a calibration probe's row (design/009, "Terms"): its
/// name starts with `probe_`.
///
/// ```
/// use spinext_timing::compare::is_probe_row;
/// assert!(is_probe_row("probe_after_wall_us") && !is_probe_row("render_wall"));
/// ```
pub fn is_probe_row(row: &str) -> bool {
    row.starts_with("probe_")
}

/// The suffix of the `runs.tsv` item that marks a block paced: a paced or
/// display-paced block writes `{block}::period_ns` (its cadence's period,
/// [`crate::workloads::BlockResult::items`]), a back-to-back block does
/// not.
pub const PACED_ITEM: &str = "::period_ns";

/// The paced blocks of `runs`: each block with an item
/// `{block}`[`PACED_ITEM`] in any run.
///
/// ```
/// use spinext_timing::compare::paced_blocks;
/// use spinext_timing::tsv::RunRecord;
/// let r = RunRecord { run: 1, build: "x".into(), flags: String::new(),
///     items: [("blk::period_ns".to_string(), "8333333".to_string()),
///             ("other::frames".to_string(), "31".to_string())].into_iter().collect() };
/// assert_eq!(paced_blocks(&[r]).into_iter().collect::<Vec<_>>(), ["blk"]);
/// ```
pub fn paced_blocks(runs: &[RunRecord]) -> BTreeSet<&str> {
    runs.iter()
        .flat_map(|r| r.items.keys())
        .filter_map(|k| k.strip_suffix(PACED_ITEM))
        .collect()
}

/// The upper median over `runs` of the item `{block}::missed_frames`
/// parsed as a count; `None` when no run has it.
fn missed_frames(runs: &[RunRecord], block: &str) -> Option<f64> {
    let key = format!("{block}::missed_frames");
    let v: Vec<f64> = runs
        .iter()
        .filter_map(|r| r.items.get(&key)?.parse::<u64>().ok())
        .map(|n| n as f64)
        .collect();
    median(&v)
}

/// The rows of `compare.tsv` for builds `a` and `b`. A pure function.
///
/// Rows are the (block, row) pairs that have at least one sample with a
/// value in each build, in the order build A's samples first show them.
/// For each, each build's run medians are the [`median`]s of its
/// samples' values per run (a run with no value for the row is not
/// counted), and:
///
/// - `runs_a`, `runs_b`: the number of run medians; `median_*`, `q1_*`,
///   `q3_*`: their [`quartiles`];
/// - `ratio`, `ci_lo`, `ci_hi`, `verdict`: [`established`] on the two
///   builds' run medians (A first) with `rule`: `ratio` and the interval
///   from its bootstrap (all three `None` when it gives none, that is
///   when A's median is 0); `verdict` is `probe` on a calibration probe's
///   row ([`is_probe_row`]: probes measure the machine, not the build),
///   else `paced` on a row of a paced block (one [`paced_blocks`] gives
///   for either build: the `runs.tsv` item `{block}::period_ns`, which
///   paced and display-paced blocks write and back-to-back blocks do
///   not), else `not enough runs` when either build has fewer than
///   `rule.min_runs` run medians, else `established` or `not established`
///   as the rule says. Only back-to-back rows are judged (D-44): probe
///   and paced rows keep every figure but are never judged established
///   or not;
/// - `interval_hi_over_lo`: `ci_hi / ci_lo`, `None` when there is no
///   interval or `ci_lo` is not above 0; roughly the smallest ratio the
///   comparison could have told from 1 on the row;
/// - slow detection with **build A's** median of run medians as the
///   reference, for both builds: a run (of either build) is slow when its
///   run median is above `slow.row` times that reference, strictly;
///   `slow_share_*` is a build's slow runs over its runs;
///   `fisher_p_b_slower` is [`fisher_exact_greater`]`(slow_b, runs_b -
///   slow_b, slow_a, runs_a - slow_a)` and `fisher_p_a_slower` the same
///   with A's row first;
/// - paced rows (verdict `paced`, and the probe rows of paced blocks):
///   `missed_frames_*`, the upper
///   median over the build's runs that have it of the `runs.tsv` item
///   `{block}::missed_frames`, and `e_start_share_*`, the share of the
///   build's samples of the row whose `core_start` is E among those with
///   a `core_start`; each `None` when there is nothing to take it from,
///   and all four `None` on rows that are not paced.
///
/// ```
/// use spinext_timing::compare::{compare_rows, BuildData, Verdict};
/// use spinext_timing::stats::{EstablishedRule, SlowThresholds};
/// use spinext_timing::tsv::SampleRecord;
/// let s = |run, v| SampleRecord { run, block: "b".into(), row: "r".into(),
///     value_us: Some(v), ..SampleRecord::default() };
/// let a: Vec<_> = (1..=16).map(|r| s(r, 100.0 + (r % 4) as f64)).collect();
/// let b: Vec<_> = (1..=16).map(|r| s(r, 110.0 + (r % 4) as f64)).collect();
/// let rows = compare_rows(BuildData { runs: &[], samples: &a }, BuildData { runs: &[], samples: &b },
///     &SlowThresholds::default(), &EstablishedRule::default());
/// assert_eq!(rows[0].verdict, Verdict::Established);
/// assert!(rows[0].ratio.unwrap() > 1.09 && rows[0].missed_frames_a.is_none());
/// let few = compare_rows(BuildData { runs: &[], samples: &a[..15] },
///     BuildData { runs: &[], samples: &b }, &SlowThresholds::default(), &EstablishedRule::default());
/// assert_eq!(few[0].verdict, Verdict::NotEnoughRuns);
/// ```
pub fn compare_rows(
    a: BuildData<'_>,
    b: BuildData<'_>,
    slow: &SlowThresholds,
    rule: &EstablishedRule,
) -> Vec<CompareRecord> {
    let (order, rows_a) = rows_of(a.samples);
    let (_, rows_b) = rows_of(b.samples);
    let mut paced_set = paced_blocks(a.runs);
    paced_set.extend(paced_blocks(b.runs));
    let mut out = Vec::new();
    for key in order {
        let (Some(da), Some(db)) = (rows_a.get(&key), rows_b.get(&key)) else {
            continue;
        };
        let ma: Vec<f64> = da.per_run.values().filter_map(|v| median(v)).collect();
        let mb: Vec<f64> = db.per_run.values().filter_map(|v| median(v)).collect();
        let (Some(qa), Some(qb)) = (quartiles(&ma), quartiles(&mb)) else {
            continue;
        };
        let v = established(&ma, &mb, rule);
        let paced = paced_set.contains(key.0.as_str());
        let verdict = if is_probe_row(&key.1) {
            Verdict::Probe
        } else if paced {
            Verdict::Paced
        } else if !v.enough_runs {
            Verdict::NotEnoughRuns
        } else if v.established {
            Verdict::Established
        } else {
            Verdict::NotEstablished
        };
        let limit = slow.row * qa.median;
        let slow_a = ma.iter().filter(|&&m| m > limit).count() as u64;
        let slow_b = mb.iter().filter(|&&m| m > limit).count() as u64;
        let (na, nb) = (ma.len() as u64, mb.len() as u64);
        let e_share = |d: &RowData| (d.with_core > 0).then(|| d.e as f64 / d.with_core as f64);
        out.push(CompareRecord {
            block: key.0.clone(),
            row: key.1.clone(),
            runs_a: na as u32,
            runs_b: nb as u32,
            median_a: qa.median,
            q1_a: qa.q1,
            q3_a: qa.q3,
            median_b: qb.median,
            q1_b: qb.q1,
            q3_b: qb.q3,
            ratio: v.interval.map(|i| i.ratio),
            ci_lo: v.interval.map(|i| i.lo),
            ci_hi: v.interval.map(|i| i.hi),
            interval_hi_over_lo: v.interval.filter(|i| i.lo > 0.0).map(|i| i.hi / i.lo),
            verdict,
            slow_share_a: slow_a as f64 / na as f64,
            slow_share_b: slow_b as f64 / nb as f64,
            fisher_p_b_slower: fisher_exact_greater(slow_b, nb - slow_b, slow_a, na - slow_a),
            fisher_p_a_slower: fisher_exact_greater(slow_a, na - slow_a, slow_b, nb - slow_b),
            missed_frames_a: paced.then(|| missed_frames(a.runs, &key.0)).flatten(),
            missed_frames_b: paced.then(|| missed_frames(b.runs, &key.0)).flatten(),
            e_start_share_a: paced.then(|| e_share(da)).flatten(),
            e_start_share_b: paced.then(|| e_share(db)).flatten(),
        });
    }
    out
}

/// `compare.tsv`: header pairs and one [`CompareRecord`] per row, columns
/// [`COMPARE_COLUMNS`], in `crate::tsv`'s format.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CompareFile {
    /// The header pairs (among them [`tsv::method_params`]).
    pub header: Vec<(String, String)>,
    /// The rows.
    pub rows: Vec<CompareRecord>,
}

impl CompareFile {
    /// Writes the file.
    pub fn write(&self, w: impl Write) -> io::Result<()> {
        let rows: Vec<Vec<String>> = self
            .rows
            .iter()
            .map(|r| {
                vec![
                    escape(&r.block),
                    escape(&r.row),
                    field(r.runs_a),
                    field(r.runs_b),
                    field(r.median_a),
                    field(r.q1_a),
                    field(r.q3_a),
                    field(r.median_b),
                    field(r.q1_b),
                    field(r.q3_b),
                    opt_field(&r.ratio),
                    opt_field(&r.ci_lo),
                    opt_field(&r.ci_hi),
                    opt_field(&r.interval_hi_over_lo),
                    field(r.verdict),
                    field(r.slow_share_a),
                    field(r.slow_share_b),
                    field(r.fisher_p_b_slower),
                    field(r.fisher_p_a_slower),
                    opt_field(&r.missed_frames_a),
                    opt_field(&r.missed_frames_b),
                    opt_field(&r.e_start_share_a),
                    opt_field(&r.e_start_share_b),
                ]
            })
            .collect();
        write_table(w, &self.header, &COMPARE_COLUMNS, &rows)
    }

    /// Reads a file [`write`](Self::write) wrote.
    pub fn read(r: impl BufRead) -> Result<Self, TsvError> {
        let t = read_table(r)?;
        if t.columns != COMPARE_COLUMNS {
            return Err(TsvError {
                line: 0,
                message: "compare.tsv's columns differ from COMPARE_COLUMNS".into(),
            });
        }
        let first = t.header.len() + 2;
        let mut rows = Vec::with_capacity(t.rows.len());
        for (i, f) in t.rows.iter().enumerate() {
            let n = first + i;
            let c = &COMPARE_COLUMNS;
            let verdict: String = parse_field(&f[14], n, c[14])?;
            rows.push(CompareRecord {
                block: parse_field(&f[0], n, c[0])?,
                row: parse_field(&f[1], n, c[1])?,
                runs_a: parse_field(&f[2], n, c[2])?,
                runs_b: parse_field(&f[3], n, c[3])?,
                median_a: parse_field(&f[4], n, c[4])?,
                q1_a: parse_field(&f[5], n, c[5])?,
                q3_a: parse_field(&f[6], n, c[6])?,
                median_b: parse_field(&f[7], n, c[7])?,
                q1_b: parse_field(&f[8], n, c[8])?,
                q3_b: parse_field(&f[9], n, c[9])?,
                ratio: parse_opt(&f[10], n, c[10])?,
                ci_lo: parse_opt(&f[11], n, c[11])?,
                ci_hi: parse_opt(&f[12], n, c[12])?,
                interval_hi_over_lo: parse_opt(&f[13], n, c[13])?,
                verdict: verdict.parse().map_err(|m| TsvError {
                    line: n,
                    message: m,
                })?,
                slow_share_a: parse_field(&f[15], n, c[15])?,
                slow_share_b: parse_field(&f[16], n, c[16])?,
                fisher_p_b_slower: parse_field(&f[17], n, c[17])?,
                fisher_p_a_slower: parse_field(&f[18], n, c[18])?,
                missed_frames_a: parse_opt(&f[19], n, c[19])?,
                missed_frames_b: parse_opt(&f[20], n, c[20])?,
                e_start_share_a: parse_opt(&f[21], n, c[21])?,
                e_start_share_b: parse_opt(&f[22], n, c[22])?,
            });
        }
        Ok(CompareFile {
            header: t.header,
            rows,
        })
    }
}

/// The distinct values of `runs`' item `key` (or `build` and `flags`),
/// sorted, joined by ` | `; `-` when no run has it.
fn distinct(runs: &[RunRecord], key: &str) -> String {
    let set: BTreeSet<&str> = runs
        .iter()
        .filter_map(|r| match key {
            "build" => Some(r.build.as_str()),
            "flags" => Some(r.flags.as_str()),
            k => r.items.get(k).map(String::as_str),
        })
        .collect();
    if set.is_empty() {
        "-".into()
    } else {
        set.into_iter().collect::<Vec<_>>().join(" | ")
    }
}

/// The comparison file of builds `a` and `b`: [`compare_rows`] with the
/// default thresholds and rule, and a header naming the method, each
/// build's runs and their distinct `build`, `binary_sha256`, `profile`,
/// `params` and `flags`, then [`tsv::method_params`]. A pure function of
/// the data, so that `--summarize` reproduces it byte for byte.
pub fn compare_file(a: BuildData<'_>, b: BuildData<'_>) -> CompareFile {
    let slow = SlowThresholds::default();
    let rule = EstablishedRule::default();
    let mut header: Vec<(String, String)> = vec![
        (
            String::new(),
            "spinext-timing compare: one row per block row present in both builds (design/009, \
             A/B); A is the reference, ratios are B over A"
                .into(),
        ),
        (
            "units".into(),
            "medians and quartiles of run medians in the row's unit (microseconds; rows named \
             *_share are fractions)"
                .into(),
        ),
        (
            "verdict".into(),
            "established when both builds have at least established_min_runs runs, the \
             bootstrap interval of the ratio of medians of run medians excludes 1 and the ratio \
             is outside established_band_lo to established_band_hi; not enough runs when a \
             build has fewer runs; probe on the calibration probes' rows (probe_*), which \
             measure the machine, not the build, and are not judged; paced on the rows of paced \
             blocks (a block with the runs.tsv item {block}::period_ns), which are reported and \
             not judged (D-44): only back-to-back rows are judged"
                .into(),
        ),
        (
            "interval_hi_over_lo".into(),
            "ci_hi over ci_lo, - where there is no interval or ci_lo is not above 0: roughly the smallest ratio the \
             comparison could have told from 1 on the row"
                .into(),
        ),
        (
            "slow_reference".into(),
            "build A's median of run medians: a run of either build is slow when its run median \
             is above slow_row_threshold times it"
                .into(),
        ),
        (
            "fisher".into(),
            "one-sided Fisher exact p of the slow runs: fisher_p_b_slower that B is slow more \
             often than A, fisher_p_a_slower the reverse"
                .into(),
        ),
        (
            "paced".into(),
            "rows of paced blocks (the runs.tsv item {block}::period_ns): missed_frames_* the \
             upper median over runs of the block's missed frames, e_start_share_* the share of \
             samples started on an E core"
                .into(),
        ),
    ];
    for (side, d) in [("a", a), ("b", b)] {
        header.push((format!("{side}_runs"), d.runs.len().to_string()));
        for k in ["build", "binary_sha256", "profile", "params", "flags"] {
            header.push((format!("{side}_{k}"), distinct(d.runs, k)));
        }
    }
    header.extend(tsv::method_params(&slow, &rule));
    CompareFile {
        header,
        rows: compare_rows(a, b, &slow, &rule),
    }
}

fn read_build(dir: &Path) -> Result<(RunsFile, SamplesFile), String> {
    let open = |name: &str| -> Result<io::BufReader<std::fs::File>, String> {
        let p = dir.join(name);
        std::fs::File::open(&p)
            .map(io::BufReader::new)
            .map_err(|e| format!("{}: {e}", p.display()))
    };
    let runs = RunsFile::read(open("runs.tsv")?)
        .map_err(|e| format!("{}: {e}", dir.join("runs.tsv").display()))?;
    let samples = SamplesFile::read(open("samples.tsv")?)
        .map_err(|e| format!("{}: {e}", dir.join("samples.tsv").display()))?;
    Ok((runs, samples))
}

/// Reads `dir/a` and `dir/b` (each `runs.tsv` and `samples.tsv`), writes
/// `dir/compare.tsv` as [`compare_file`] makes it, and returns it.
pub fn summarize_dir(dir: &Path) -> Result<CompareFile, String> {
    let (ra, sa) = read_build(&dir.join("a"))?;
    let (rb, sb) = read_build(&dir.join("b"))?;
    let file = compare_file(
        BuildData {
            runs: &ra.runs,
            samples: &sa.samples,
        },
        BuildData {
            runs: &rb.runs,
            samples: &sb.samples,
        },
    );
    let mut bytes = Vec::new();
    file.write(&mut bytes)
        .map_err(|e| format!("compare.tsv: {e}"))?;
    let path = dir.join("compare.tsv");
    std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(file)
}

fn opt(v: Option<f64>) -> String {
    v.map_or_else(|| "-".into(), |v| format!("{v:.4}"))
}

/// The `interval_hi_over_lo` below which [`report_lines`] counts a row's
/// interval as narrow.
pub const NARROW_HI_OVER_LO: f64 = 1.05;

/// Whether `row` is a wall-time or GPU-time row, for the paced section of
/// [`report_lines`]: its name ends in `_wall` or `_gpu`, or is `gpu_cb`.
///
/// ```
/// use spinext_timing::compare::is_wall_or_gpu_row;
/// assert!(is_wall_or_gpu_row("frame_wall") && is_wall_or_gpu_row("gpu_cb"));
/// assert!(!is_wall_or_gpu_row("frame_cpu"));
/// ```
pub fn is_wall_or_gpu_row(row: &str) -> bool {
    row.ends_with("_wall") || row.ends_with("_gpu") || row == "gpu_cb"
}

/// The printed table of a comparison. A pure function. Lines, in order:
///
/// - `established: N rows`, then one line per established row (`ratio R
///   [LO, HI]  BLOCK :: ROW`, four decimals, `-` for a missing figure);
///   only back-to-back rows are judged, so these are back-to-back rows;
/// - `counts: rows compared N, established faster N, established slower
///   N, not established N, not enough runs N, probe N, paced N` (faster:
///   ratio below 1; rows compared counts every row, probe and paced rows
///   included);
/// - two lines on the interval's width, `interval hi/lo, b2b rows: N
///   rows, median M, under 1.05 S` and the same for `paced rows`, over
///   the rows with an `interval_hi_over_lo` whose verdict is not `probe`
///   (paced: verdict `paced`; b2b: the others); `M` the [`median`] of
///   that column, `S` the share of those rows whose value is below
///   [`NARROW_HI_OVER_LO`], both four decimals, `-` for both with no
///   rows. The column is roughly the smallest ratio the comparison could
///   have told from 1;
/// - `paced rows, reported and not judged (D-44), wall and GPU rows: N
///   rows`, then the rows of verdict `paced` that [`is_wall_or_gpu_row`]
///   accepts, grouped by block in the order blocks first appear, one line
///   each as for established rows;
/// - `machine drift between the builds' runs (probe rows whose interval
///   excludes 1): N rows`, then one line per such row as for established
///   rows; the block names which block's probes drifted;
/// - `slow share differs (Fisher p below 0.05): N rows` and one line per
///   such row (either direction, probe and paced rows included): `slow A
///   S, B S; p(B slower) P, p(A slower) P  BLOCK :: ROW`.
///
/// ```
/// use spinext_timing::compare::{report_lines, CompareFile};
/// let lines = report_lines(&CompareFile::default());
/// assert_eq!(lines[1], "counts: rows compared 0, established faster 0, established slower 0, \
///     not established 0, not enough runs 0, probe 0, paced 0");
/// assert_eq!(lines[2], "interval hi/lo, b2b rows: 0 rows, median -, under 1.05 -");
/// ```
pub fn report_lines(file: &CompareFile) -> Vec<String> {
    let interval_line = |r: &CompareRecord| {
        format!(
            "  ratio {} [{}, {}]  {} :: {}",
            opt(r.ratio),
            opt(r.ci_lo),
            opt(r.ci_hi),
            r.block,
            r.row
        )
    };
    let est: Vec<&CompareRecord> = file
        .rows
        .iter()
        .filter(|r| r.verdict == Verdict::Established)
        .collect();
    let mut lines = vec![format!("established: {} rows", est.len())];
    lines.extend(est.iter().map(|r| interval_line(r)));
    let faster = est
        .iter()
        .filter(|r| r.ratio.is_some_and(|x| x < 1.0))
        .count();
    let count = |v: Verdict| file.rows.iter().filter(|r| r.verdict == v).count();
    lines.push(format!(
        "counts: rows compared {}, established faster {}, established slower {}, not \
         established {}, not enough runs {}, probe {}, paced {}",
        file.rows.len(),
        faster,
        est.len() - faster,
        count(Verdict::NotEstablished),
        count(Verdict::NotEnoughRuns),
        count(Verdict::Probe),
        count(Verdict::Paced)
    ));
    for (kind, paced) in [("b2b rows", false), ("paced rows", true)] {
        let w: Vec<f64> = file
            .rows
            .iter()
            .filter(|r| r.verdict != Verdict::Probe && (r.verdict == Verdict::Paced) == paced)
            .filter_map(|r| r.interval_hi_over_lo)
            .collect();
        let narrow = w.iter().filter(|&&x| x < NARROW_HI_OVER_LO).count();
        let share = (!w.is_empty()).then(|| narrow as f64 / w.len() as f64);
        lines.push(format!(
            "interval hi/lo, {kind}: {} rows, median {}, under {NARROW_HI_OVER_LO} {}",
            w.len(),
            opt(median(&w)),
            opt(share)
        ));
    }
    let paced: Vec<&CompareRecord> = file
        .rows
        .iter()
        .filter(|r| r.verdict == Verdict::Paced && is_wall_or_gpu_row(&r.row))
        .collect();
    let mut blocks: Vec<&str> = Vec::new();
    for r in &paced {
        if !blocks.contains(&r.block.as_str()) {
            blocks.push(&r.block);
        }
    }
    lines.push(format!(
        "paced rows, reported and not judged (D-44), wall and GPU rows: {} rows",
        paced.len()
    ));
    for b in blocks {
        lines.extend(
            paced
                .iter()
                .filter(|r| r.block == b)
                .map(|r| interval_line(r)),
        );
    }
    let drift: Vec<&CompareRecord> = file
        .rows
        .iter()
        .filter(|r| r.verdict == Verdict::Probe)
        .filter(|r| match (r.ci_lo, r.ci_hi) {
            (Some(lo), Some(hi)) => lo > 1.0 || hi < 1.0,
            _ => false,
        })
        .collect();
    lines.push(format!(
        "machine drift between the builds' runs (probe rows whose interval excludes 1): {} rows",
        drift.len()
    ));
    lines.extend(drift.iter().map(|r| interval_line(r)));
    let differs: Vec<&CompareRecord> = file
        .rows
        .iter()
        .filter(|r| r.fisher_p_b_slower < 0.05 || r.fisher_p_a_slower < 0.05)
        .collect();
    lines.push(format!(
        "slow share differs (Fisher p below 0.05): {} rows",
        differs.len()
    ));
    for r in differs {
        lines.push(format!(
            "  slow A {:.4}, B {:.4}; p(B slower) {:.4}, p(A slower) {:.4}  {} :: {}",
            r.slow_share_a,
            r.slow_share_b,
            r.fisher_p_b_slower,
            r.fisher_p_a_slower,
            r.block,
            r.row
        ));
    }
    lines
}

/// The 1-minute load average; `None` when it cannot be read.
#[cfg(target_os = "macos")]
fn load_1min() -> Option<f64> {
    let mut l = [0.0f64; 3];
    // SAFETY: `getloadavg` writes at most 3 doubles into the array.
    let n = unsafe { libc::getloadavg(l.as_mut_ptr(), 3) };
    (n >= 1).then_some(l[0])
}

/// The 1-minute load average; not read off macOS.
#[cfg(not(target_os = "macos"))]
fn load_1min() -> Option<f64> {
    None
}

/// Runs a comparison as `args` says ([`order`], each child with its
/// timeout, a gap between children, the pause first unless the load is
/// low), printing a line before each child, then [`summarize_dir`]. Stops
/// at the first child that fails or passes its timeout (killed), with an
/// error naming the run; the runs completed stay in `a/` and `b/`.
pub fn execute(args: &CompareArgs) -> Result<CompareFile, String> {
    for bin in [&args.a, &args.b] {
        if !bin.is_file() {
            return Err(format!("{}: not a file", bin.display()));
        }
    }
    let total = 2 * args.runs;
    for side in [Side::A, Side::B] {
        let d = args.out.join(side.dir());
        if d.join("runs.tsv").exists() {
            return Err(format!("{} already holds runs", d.display()));
        }
        std::fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    if args.out.join("compare.tsv").exists() {
        return Err(format!("{} already holds compare.tsv", args.out.display()));
    }
    match load_1min() {
        Some(l) if l < PAUSE_LOAD => println!("compare: load average {l:.2}, no pause"),
        l => {
            println!(
                "compare: load average {}, pausing {} s",
                l.map_or_else(|| "unknown".into(), |l| format!("{l:.2}")),
                PAUSE.as_secs()
            );
            std::thread::sleep(PAUSE);
        }
    }
    for (k, side) in order(args.runs).into_iter().enumerate() {
        if k > 0 {
            std::thread::sleep(GAP);
        }
        let n = k + 1;
        let (bin, dir) = match side {
            Side::A => (&args.a, args.out.join("a")),
            Side::B => (&args.b, args.out.join("b")),
        };
        println!("compare: run {n} of {total}, build {side}");
        io::stdout().flush().ok();
        let mut cmd = Command::new(bin);
        cmd.arg("run").arg("--out").arg(&dir).args(&args.run_args);
        if side == Side::B {
            cmd.args(&args.b_args);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("run {n} of {total} (build {side}): {e}"))?;
        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break s,
                Ok(None) if started.elapsed() >= args.timeout => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!(
                        "run {n} of {total} (build {side}) passed its timeout of {} s and was \
                         killed",
                        args.timeout.as_secs()
                    ));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(100)),
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("run {n} of {total} (build {side}): {e}"));
                }
            }
        };
        if !status.success() {
            return Err(format!(
                "run {n} of {total} (build {side}) exited with {status}"
            ));
        }
    }
    summarize_dir(&args.out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Slow detection takes its reference from A: with A's run medians at
    /// 100 and B's at 130, every B run is slow (above 125) and no A run.
    #[test]
    fn slow_reference_is_a() {
        let s = |run, v| SampleRecord {
            run,
            block: "b".into(),
            row: "r".into(),
            value_us: Some(v),
            ..SampleRecord::default()
        };
        let a: Vec<_> = (1..=4).map(|r| s(r, 100.0)).collect();
        let b: Vec<_> = (1..=4).map(|r| s(r, 130.0)).collect();
        let none = BuildData {
            runs: &[],
            samples: &[],
        };
        let rows = compare_rows(
            BuildData {
                samples: &a,
                ..none
            },
            BuildData {
                samples: &b,
                ..none
            },
            &SlowThresholds::default(),
            &EstablishedRule::default(),
        );
        assert_eq!((rows[0].slow_share_a, rows[0].slow_share_b), (0.0, 1.0));
        assert!(rows[0].fisher_p_b_slower < 0.05 && rows[0].fisher_p_a_slower > 0.99);
        assert_eq!(rows[0].verdict, Verdict::NotEnoughRuns);
    }

    /// 16 runs per build of a result row and a probe row, both 10% slower
    /// in B: the result row is established, the probe row's verdict is
    /// `probe` (figures kept) and it is listed as machine drift, not
    /// counted as established. Mutation run: the `is_probe_row` branch of
    /// `compare_rows` removed (the probe row became established); restored.
    #[test]
    fn probe_rows_not_judged() {
        let s = |run, row: &str, v| SampleRecord {
            run,
            block: "blk".into(),
            row: row.into(),
            value_us: Some(v),
            ..SampleRecord::default()
        };
        let build = |base: f64| -> Vec<SampleRecord> {
            (1..=16)
                .flat_map(|r| {
                    let v = base + (r % 4) as f64;
                    [s(r, "render_wall", v), s(r, "probe_after_wall_us", v)]
                })
                .collect()
        };
        let (a, b) = (build(100.0), build(110.0));
        let rows = compare_rows(
            BuildData {
                runs: &[],
                samples: &a,
            },
            BuildData {
                runs: &[],
                samples: &b,
            },
            &SlowThresholds::default(),
            &EstablishedRule::default(),
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].verdict, Verdict::Established);
        assert_eq!(rows[1].row, "probe_after_wall_us");
        assert_eq!(rows[1].verdict, Verdict::Probe);
        assert_eq!(rows[1].ratio, rows[0].ratio);
        assert!(rows[1].ci_lo.unwrap() > 1.0);
        let file = CompareFile {
            header: Vec::new(),
            rows,
        };
        let lines = report_lines(&file);
        assert_eq!(lines[0], "established: 1 rows");
        assert!(lines[1].ends_with(":: render_wall"));
        assert_eq!(
            lines[2],
            "counts: rows compared 2, established faster 0, established slower 1, not \
             established 0, not enough runs 0, probe 1, paced 0"
        );
        let drift = lines
            .iter()
            .position(|l| l.starts_with("machine drift"))
            .unwrap();
        assert!(lines[drift].ends_with(": 1 rows"));
        assert!(lines[drift + 1].ends_with("blk :: probe_after_wall_us"));
        let mut bytes = Vec::new();
        file.write(&mut bytes).unwrap();
        assert_eq!(CompareFile::read(&bytes[..]).unwrap(), file);
    }

    fn record(row: &str, lo: Option<f64>, hi: Option<f64>, paced: bool) -> CompareRecord {
        CompareRecord {
            block: "blk".into(),
            row: row.into(),
            runs_a: 16,
            runs_b: 16,
            median_a: 1.0,
            q1_a: 1.0,
            q3_a: 1.0,
            median_b: 1.0,
            q1_b: 1.0,
            q3_b: 1.0,
            ratio: lo.map(|_| 1.0),
            ci_lo: lo,
            ci_hi: hi,
            interval_hi_over_lo: lo.zip(hi).filter(|(l, _)| *l > 0.0).map(|(l, h)| h / l),
            verdict: if row.starts_with("probe_") {
                Verdict::Probe
            } else if paced {
                Verdict::Paced
            } else {
                Verdict::NotEstablished
            },
            slow_share_a: 0.0,
            slow_share_b: 0.0,
            fisher_p_b_slower: 1.0,
            fisher_p_a_slower: 1.0,
            missed_frames_a: paced.then_some(0.0),
            missed_frames_b: None,
            e_start_share_a: None,
            e_start_share_b: None,
        }
    }

    /// `interval_hi_over_lo` is `ci_hi / ci_lo` from `compare_rows`, and
    /// the printed table gives per block kind the median of the column
    /// and the share under 1.05, probe rows and rows without an interval
    /// left out. Mutation run: the filter `r.verdict != Verdict::Probe`
    /// of `report_lines`' width lines removed (the probe row was counted
    /// among the b2b stage rows); restored.
    #[test]
    fn interval_width_by_kind() {
        let s = |run, v| SampleRecord {
            run,
            block: "b".into(),
            row: "r".into(),
            value_us: Some(v),
            ..SampleRecord::default()
        };
        let a: Vec<_> = (1..=16).map(|r| s(r, 100.0 + (r % 5) as f64)).collect();
        let rows = compare_rows(
            BuildData {
                runs: &[],
                samples: &a,
            },
            BuildData {
                runs: &[],
                samples: &a,
            },
            &SlowThresholds::default(),
            &EstablishedRule::default(),
        );
        let r = &rows[0];
        assert_eq!(
            r.interval_hi_over_lo,
            Some(r.ci_hi.unwrap() / r.ci_lo.unwrap())
        );
        assert!(r.interval_hi_over_lo.unwrap() > 1.0);

        let file = CompareFile {
            header: Vec::new(),
            rows: vec![
                record("x_wall", Some(0.99), Some(1.01), false),
                record("y_wall", Some(0.98), Some(1.078), false),
                record("z_wall", Some(0.9), Some(0.99), false),
                record("none", None, None, false),
                record("probe_after_wall_us", Some(0.5), Some(0.6), false),
                record("frame_wall", Some(0.9), Some(1.17), true),
                record("gpu_cb", Some(1.0), Some(1.2), true),
            ],
        };
        let lines = report_lines(&file);
        assert_eq!(
            lines[2],
            "interval hi/lo, b2b rows: 3 rows, median 1.1000, under 1.05 0.3333"
        );
        assert_eq!(
            lines[3],
            "interval hi/lo, paced rows: 2 rows, median 1.3000, under 1.05 0.0000"
        );
        assert!(lines[1].ends_with(", probe 1, paced 2"));
    }

    /// Samples of `rows` in two blocks over 16 runs, every value `base`
    /// plus a small spread: `paced-blk` (paced by its runs' item
    /// `paced-blk::period_ns`) and `b2b-blk`.
    fn two_blocks(base: f64, rows: &[&str]) -> Vec<SampleRecord> {
        (1..=16)
            .flat_map(|r| {
                ["paced-blk", "b2b-blk"].into_iter().flat_map(move |b| {
                    rows.iter().map(move |row| SampleRecord {
                        run: r,
                        block: b.into(),
                        row: (*row).into(),
                        value_us: Some(base + (r % 4) as f64),
                        ..SampleRecord::default()
                    })
                })
            })
            .collect()
    }

    /// 16 runs with `items` as each run's items.
    fn runs_with(items: &[(&str, &str)]) -> Vec<RunRecord> {
        (1..=16)
            .map(|r| RunRecord {
                run: r,
                build: "x".into(),
                flags: String::new(),
                items: items
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            })
            .collect()
    }

    /// A row 10% slower in B, in a back-to-back block and in a paced block
    /// (the item `{block}::period_ns` in build B's runs only): the
    /// back-to-back row is established; the paced row's interval excludes
    /// 1 too, yet its verdict is `paced`, with its ratio, interval and
    /// missed frames kept, and it reads back as `paced`. A block whose
    /// samples carry the process's CPU time but whose runs have no
    /// `period_ns` item is judged. Mutation run: the `else if paced`
    /// branch of `compare_rows` removed (the paced row became
    /// established); restored.
    #[test]
    fn paced_row_excluding_one_is_not_judged() {
        let a = two_blocks(100.0, &["frame_wall"]);
        let mut b = two_blocks(110.0, &["frame_wall"]);
        for s in b.iter_mut().filter(|s| s.block == "b2b-blk") {
            s.process_cpu_ns = Some(1000);
        }
        let ra = runs_with(&[("paced-blk::missed_frames", "3")]);
        let rb = runs_with(&[
            ("paced-blk::period_ns", "8333333"),
            ("paced-blk::missed_frames", "5"),
        ]);
        let rows = compare_rows(
            BuildData {
                runs: &ra,
                samples: &a,
            },
            BuildData {
                runs: &rb,
                samples: &b,
            },
            &SlowThresholds::default(),
            &EstablishedRule::default(),
        );
        assert_eq!(rows.len(), 2);
        let (p, q) = (&rows[0], &rows[1]);
        assert_eq!(
            (p.block.as_str(), q.block.as_str()),
            ("paced-blk", "b2b-blk")
        );
        assert_eq!(q.verdict, Verdict::Established);
        assert_eq!(p.verdict, Verdict::Paced);
        assert!(p.ci_lo.unwrap() > 1.0 && p.ratio == q.ratio);
        assert_eq!(
            (p.missed_frames_a, p.missed_frames_b),
            (Some(3.0), Some(5.0))
        );
        assert_eq!(q.missed_frames_b, None);
        let file = CompareFile {
            header: Vec::new(),
            rows,
        };
        let mut bytes = Vec::new();
        file.write(&mut bytes).unwrap();
        assert_eq!(CompareFile::read(&bytes[..]).unwrap(), file);
    }

    /// The printed table on a paced block and a back-to-back block, each
    /// with rows `frame_wall`, `frame_cpu`, `gpu_cb` 10% slower in B: the
    /// counts give `established slower 3` and `paced 3`, the established
    /// rows are the back-to-back block's only, and the paced section lists
    /// the paced block's wall and GPU rows (not `frame_cpu`). Mutation
    /// run: `count(Verdict::Paced)` in the counts line replaced by
    /// `count(Verdict::Probe)` (the line read `paced 0`); restored.
    #[test]
    fn paced_counts_and_section() {
        let rows3 = ["frame_wall", "frame_cpu", "gpu_cb"];
        let a = two_blocks(100.0, &rows3);
        let b = two_blocks(110.0, &rows3);
        let r = runs_with(&[("paced-blk::period_ns", "8333333")]);
        let rows = compare_rows(
            BuildData {
                runs: &r,
                samples: &a,
            },
            BuildData {
                runs: &r,
                samples: &b,
            },
            &SlowThresholds::default(),
            &EstablishedRule::default(),
        );
        let lines = report_lines(&CompareFile {
            header: Vec::new(),
            rows,
        });
        assert_eq!(lines[0], "established: 3 rows");
        assert!(lines[1..4].iter().all(|l| l.contains("  b2b-blk :: ")));
        assert_eq!(
            lines[4],
            "counts: rows compared 6, established faster 0, established slower 3, not \
             established 0, not enough runs 0, probe 0, paced 3"
        );
        assert!(lines[5].starts_with("interval hi/lo, b2b rows: 3 rows"));
        assert!(lines[6].starts_with("interval hi/lo, paced rows: 3 rows"));
        assert_eq!(
            lines[7],
            "paced rows, reported and not judged (D-44), wall and GPU rows: 2 rows"
        );
        assert!(lines[8].ends_with("  paced-blk :: frame_wall"));
        assert!(lines[9].ends_with("  paced-blk :: gpu_cb"));
        assert!(lines[10].starts_with("machine drift"));
    }
}
