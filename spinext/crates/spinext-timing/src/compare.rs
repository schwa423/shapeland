// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `spinext-timing compare`: two builds' runs alternated, and the
//! established rule applied to each block row (design/009, "Measurement
//! method", A/B and Established).
//!
//! ```text
//! spinext-timing compare BIN_A BIN_B (--out DIR | --name NAME) [--runs N]
//!     [--timeout-s S] [--pause-s P] [--b-arg ARG]... [run's options]
//! spinext-timing compare --summarize DIR
//! spinext-timing compare --rejudge DIR
//! spinext-timing compare --export DIR [--to DEST]
//! ```
//!
//! - `BIN_A`, `BIN_B`: two `spinext-timing` binaries (for instance two
//!   commits built by `spinext/scripts/build-rev.sh`, or one binary twice).
//! - `--out DIR`: the comparison's directory; `--name NAME` makes it
//!   `target/timing-data/NAME` under the checkout's root (D-46;
//!   [`checkout_root`] of the current directory: outside a checkout,
//!   `--name` is an error and `--out` is needed). One of the two is
//!   required; `--out` wins. The directory must not hold `a/runs.tsv`,
//!   `b/runs.tsv` or `compare.tsv` already.
//! - `--runs N`: runs per build, even, 2 to [`MAX_RUNS`] (default 20).
//! - `--timeout-s S`: each child's timeout, 1 to 3600 s (default
//!   [`CHILD_TIMEOUT_S`]); a child still running then is killed and the
//!   comparison stops with an error naming the run.
//! - `--pause-s P`: the pause before the first run when the load average
//!   is not low, 0 to 3600 s (default 90, [`PAUSE`]); 0 disables it.
//! - `--b-arg ARG`: one argument given to build B's runs only, after the
//!   shared ones (repeat for several; for instance `--b-arg --busy-loop
//!   --b-arg 0.05`).
//! - every other argument is one of `run`'s workload and profile options
//!   (`crate::run`), given to both builds' runs; `--out` is not. Of the
//!   options without a value, those of [`crate::run::SWITCHES`] only.
//!
//! The runs go in the order of [`order`] (A B B A repeated), each a child
//! process `BIN run --out DIR/a` (or `DIR/b`) with the options, 2 s apart;
//! a pause (`--pause-s`, 90 s by default) comes first unless it is 0 or
//! the 1-minute load average is under 2.
//! Each child gets `SPINEXT_CORPUS` and `SPINEXT_BENCH_SCENES` from
//! [`child_env`]: when one is unset in `compare`'s environment and the
//! directory exists in the checkout `compare` runs from, it is set to it
//! (so a binary built by `build-rev.sh` finds the corpus and the bench
//! scenes with no setup); when set, the child inherits it.
//! `DIR/a` and `DIR/b` then hold the four files `run` writes (D-41 as
//! there), and `DIR/compare.tsv` is written from them by
//! [`summarize_dir`], which `compare --summarize DIR` runs alone: on a
//! stopped comparison it compares the runs completed (every run in each
//! directory; a failed run writes nothing). Before rewriting,
//! `--summarize` prints what [`check_samples`] says: whether each
//! build's `samples.tsv` has the SHA-256 and size an existing
//! `compare.tsv` records (D-47); it summarizes either way. The table
//! [`report_lines`] gives is printed after either. `--summarize` refuses a
//! directory whose `compare.tsv` was judged before D-166 (its columns are
//! not [`COMPARE_COLUMNS`]): rewriting it would change recorded verdicts.
//!
//! `compare --rejudge DIR` judges a finished comparison again by the rule
//! below, running nothing: [`rejudge_dir`] writes `DIR/`[`REJUDGED`], a new
//! file, and leaves `compare.tsv` as it is. It serves a comparison started
//! after D-166 by a binary that did not have it yet; in an older directory
//! its verdicts are for information only (D-166). It refuses when the
//! samples are not those `compare.tsv` records.
//!
//! **The drift rule (D-45, amended by D-166).** A block's probes tell
//! whether the machine was the same for both builds. When one of its probe
//! rows meets the established rule, the block has moved, and how it is
//! judged depends on which probes moved ([`only_gpu_side`]):
//!
//! - the CPU loop's (with or without others): the whole block is withheld,
//!   every row `drift`, because a machine whose CPU changed can have moved
//!   any row;
//! - GPU-time or wall probe rows only: the block is judged by parts, by
//!   what each row reads ([`ROW_CLOCKS`]):
//!   1. a GPU-time row stays `drift`: the GPU's clock scales it directly;
//!   2. a row of thread CPU time is judged by the ordinary rule: the
//!      thread's CPU clock does not run while it waits for the GPU;
//!   3. a wall row is `established` only if its interval, widened on both
//!      sides by the change of the block's GPU time a frame
//!      ([`frame_gpu_change`]) over the row's median, lies wholly outside
//!      the band ([`clears_the_band`]), else `drift`: a slower GPU can
//!      delay a frame by no more than the GPU's own added time, so this
//!      charges the whole GPU change to the clock;
//!   4. a row in none of the classes, or a wall row in a block without a
//!      GPU row a frame in both builds, stays `drift`: nothing bounds what
//!      moved it.
//!
//! The GPU's probe reads the clock level left by the work just before it,
//! so a build that gives the GPU less or denser work moves it with no
//! change of the machine; withholding such blocks whole hid real CPU
//! changes (`research/spinext-drift-guard.md`, which has the counts and
//! the cases against). The rule adds no constant. The last column of
//! `compare.tsv`, `verdict_d45`, says beside each verdict what the rule
//! before D-166 (every row of a moved block `drift`) gives. D-66 stands: a
//! slower verdict must repeat before a step is reverted for it.
//!
//! `compare --export DIR` copies what a report commits (D-46) from a
//! comparison's directory, [`export`]: `compare.tsv`, `a/runs.tsv`,
//! `a/summary.tsv`, `b/runs.tsv`, `b/summary.tsv`, never `samples.tsv`
//! or `names.local.tsv`, into `spinext/reports/data/NAME/` under the
//! checkout's root, `NAME` being `DIR`'s last component, or into `DEST`
//! with `--to`; and [`REJUDGED`] when `DIR` has it. It refuses, copying
//! nothing, when any of them is already there.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::checksum::{Checksum, checksum_file};
use crate::profile::CoreType;
use crate::stats::{
    EstablishedRule, SlowThresholds, established, fisher_exact_greater, median, quartiles,
};
use crate::trace::session::{TRACED_FLAG, is_traced};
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
/// The pause before the first run unless the load average is low, by
/// default (`--pause-s`).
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
    /// The pause before the first run unless the load average is low;
    /// zero for none.
    pub pause: Duration,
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
    /// `--rejudge DIR`: judge a finished comparison again into a new file.
    Rejudge(PathBuf),
    /// `--export DIR [--to DEST]`: copy the small tables.
    Export {
        /// The comparison's directory.
        dir: PathBuf,
        /// Where they go.
        dest: PathBuf,
    },
}

/// The checkout's root: the first of `start` and its ancestors that holds
/// `Cargo.toml` and `spinext/crates/spinext-timing/Cargo.toml`; `None`
/// outside a checkout. The binary cannot find it from its own path (one
/// built by `build-rev.sh` lives in `target/timing-bin/` but was built in
/// a temporary worktree since removed), so `compare` looks from the
/// current directory.
pub fn checkout_root(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|d| {
            d.join("Cargo.toml").is_file()
                && d.join("spinext/crates/spinext-timing/Cargo.toml").is_file()
        })
        .map(Path::to_path_buf)
}

/// The test kit's corpus variable (`spinext_testkit::corpus::CORPUS_VAR`;
/// the test kit is a dependency on macOS only): the directory that is
/// `spinext/corpus` in a checkout.
pub const CORPUS_VAR: &str = "SPINEXT_CORPUS";

/// The variables `compare` sets for the runs it starts: for each of
/// [`CORPUS_VAR`] (the checkout's `spinext/corpus`) and
/// [`crate::workloads::bench::BENCH_SCENES_VAR`] (its
/// `target/bench-scenes`) that `is_set` says is not set, the directory
/// under `root` when `root` is given and the directory exists. A variable
/// already set is not listed: the child inherits it.
///
/// ```
/// use spinext_timing::compare::child_env;
/// assert!(child_env(None, |_| false).is_empty());
/// ```
pub fn child_env(
    root: Option<&Path>,
    is_set: impl Fn(&str) -> bool,
) -> Vec<(&'static str, PathBuf)> {
    let Some(root) = root else {
        return Vec::new();
    };
    [
        (CORPUS_VAR, "spinext/corpus"),
        (
            crate::workloads::bench::BENCH_SCENES_VAR,
            crate::workloads::bench::BENCH_SCENES_DIR,
        ),
    ]
    .into_iter()
    .filter(|(var, _)| !is_set(var))
    .map(|(var, rel)| (var, root.join(rel)))
    .filter(|(_, dir)| dir.is_dir())
    .collect()
}

/// Where comparisons are kept by default, relative to the checkout's
/// root (D-46).
pub const DATA_DIR: &str = "target/timing-data";
/// Where a report's committed tables go, relative to the checkout's root.
pub const REPORTS_DIR: &str = "spinext/reports/data";

fn root_of_cwd(what: &str) -> Result<PathBuf, String> {
    let cwd = std::env::current_dir().map_err(|e| format!("the current directory: {e}"))?;
    checkout_root(&cwd).ok_or_else(|| {
        format!(
            "{what}: {} is not inside a checkout (no Cargo.toml beside \
             spinext/crates/spinext-timing above it); give the directory explicitly",
            cwd.display()
        )
    })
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
    if args.first().map(String::as_str) == Some("--rejudge") {
        return match args {
            [_, dir] => Ok(CompareCmd::Rejudge(PathBuf::from(dir))),
            _ => Err("--rejudge takes one directory and nothing else".into()),
        };
    }
    if args.first().map(String::as_str) == Some("--export") {
        let (dir, to) = match args {
            [_, dir] => (PathBuf::from(dir), None),
            [_, dir, flag, to] if flag == "--to" => (PathBuf::from(dir), Some(PathBuf::from(to))),
            _ => return Err("--export takes DIR and optionally --to DEST, nothing else".into()),
        };
        let dest = match to {
            Some(t) => t,
            None => {
                let name = dir
                    .file_name()
                    .and_then(|n| n.to_str())
                    .filter(|n| !n.starts_with('.'))
                    .ok_or_else(|| format!("--export: {} has no plain name", dir.display()))?
                    .to_string();
                root_of_cwd("--export")?.join(REPORTS_DIR).join(name)
            }
        };
        return Ok(CompareCmd::Export { dir, dest });
    }
    let mut bins = Vec::new();
    let mut out = None;
    let mut name = None;
    let mut runs = DEFAULT_RUNS;
    let mut timeout = Duration::from_secs(CHILD_TIMEOUT_S);
    let mut pause = PAUSE;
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
            "--pause-s" => {
                let v = value()?;
                let s: u64 = v
                    .parse()
                    .ok()
                    .filter(|s| *s <= 3600)
                    .ok_or_else(|| format!("--pause-s: {v:?} (0 to 3600)"))?;
                pause = Duration::from_secs(s);
            }
            "--b-arg" => b_args.push(value()?),
            "--summarize" | "--rejudge" | "--export" => {
                return Err(format!("{a} comes first, with its own arguments only"));
            }
            s if crate::run::SWITCHES.contains(&s) => run_args.push(a.clone()),
            s if s.starts_with("--") => {
                run_args.push(a.clone());
                // A `run` option and its value.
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
        (None, Some(n)) => root_of_cwd("--name")?.join(DATA_DIR).join(n),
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
        pause,
        run_args,
        b_args,
    }))
}

/// The verdict of a row. Only back-to-back rows are judged (D-44), and
/// of those only rows that pass the two guards (D-45). The verdicts are
/// decided in this order, the first that applies winning:
///
/// 1. [`Verdict::Traced`]: any row, when a run of either build is traced
///    (design/021 section 7);
/// 2. [`Verdict::Probe`]: a calibration probe's row;
/// 3. [`Verdict::Paced`]: a row of a paced block;
/// 4. [`Verdict::NotEnoughRuns`]: a build has fewer runs than the rule's
///    minimum;
/// 5. [`Verdict::NearZero`]: the row's median is under the floor in
///    either build ([`is_near_zero`]);
/// 6. [`Verdict::Drift`]: the block's probes drift ([`meets_rule`] on a
///    probe row of the block), except the rows that judging by parts
///    judges when only GPU-side probes did (D-166, the module's "The drift
///    rule");
/// 7. [`Verdict::Established`] or [`Verdict::NotEstablished`], as the
///    established rule says.
///
/// Only the last two are judgements; a row with any other verdict keeps
/// its figures and counts as neither established nor not.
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
    /// A row whose median of run medians is under the floor in either
    /// build, or not positive ([`is_near_zero`]): its ratio means nothing,
    /// and it is not judged (D-45).
    NearZero,
    /// A row of a block whose probes drift between the builds' runs (a
    /// probe row of the block [`meets_rule`]) that the change of the
    /// machine, or of the GPU's clock, may account for: not judged (D-45).
    /// Every row of the block when its CPU-loop probe drifts: the machine
    /// differed, and the remedy is more runs. Else the rows that judging by
    /// parts leaves (D-166): it is then usually the build that left the GPU
    /// at another clock level, and more runs show the same again.
    Drift,
    /// A row of a comparison one of whose runs, of either build, has the
    /// flag `traced` ([`crate::trace::session::is_traced`]): reported with
    /// its figures, ratio and interval, and not judged. Such a comparison's
    /// header gains the item `traced`, and its counts line ends `, traced
    /// N`; without a traced run both are as if there were no such verdict.
    Traced,
}

impl Verdict {
    /// `established`, `not established`, `not enough runs`, `probe`,
    /// `paced`, `near zero`, `drift` or `traced`.
    pub fn name(self) -> &'static str {
        match self {
            Verdict::Established => "established",
            Verdict::NotEstablished => "not established",
            Verdict::NotEnoughRuns => "not enough runs",
            Verdict::Probe => "probe",
            Verdict::Paced => "paced",
            Verdict::NearZero => "near zero",
            Verdict::Drift => "drift",
            Verdict::Traced => "traced",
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
            "near zero" => Ok(Verdict::NearZero),
            "drift" => Ok(Verdict::Drift),
            "traced" => Ok(Verdict::Traced),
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
    /// The verdict of the rule before D-166, under which every row of a
    /// block whose probes drift is `drift`. It decides nothing: it stands
    /// beside `verdict` so that a reader sees where the two rules differ.
    /// In a table read from before D-166 it is `verdict` itself, which that
    /// rule gave.
    pub verdict_d45: Verdict,
}

/// The columns of `compare.tsv`, in order. `verdict_d45` (D-166) is last,
/// not beside `verdict`, so that the columns before it keep their places:
/// scripts take the verdict as the 15th field, in committed tables and new
/// ones alike.
pub const COMPARE_COLUMNS: [&str; 24] = [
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
    "verdict_d45",
];

/// The columns of a `compare.tsv` written before D-166: all but the last.
/// The committed tables have these, and [`CompareFile::read`] takes both.
const COLUMNS_BEFORE_D166: usize = COMPARE_COLUMNS.len() - 1;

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

/// The suffix of the `runs.tsv` item in which a block records the hash of
/// its outputs: a `prepare` or `prepare-reused` block writes
/// `{block}::outputs_sha256` ([`crate::workloads::Unit::Prepare`]),
/// the SHA-256 of what
/// `spinext_core::prepare` produced for the scene's fills.
pub const OUTPUTS_ITEM: &str = "::outputs_sha256";

/// The start of the `compare.tsv` header key that says whether a block's
/// outputs are equal between the builds: `outputs::{block}`.
pub const OUTPUTS_KEY: &str = "outputs::";

/// Whether the two builds' outputs of one block are the same, from the
/// [`OUTPUTS_ITEM`] items of their runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputsCheck {
    /// The block.
    pub block: String,
    /// True when every run of both builds that has the item records the
    /// same hash, and each build has at least one such run.
    pub equal: bool,
    /// Build A's distinct hashes, sorted.
    pub a: Vec<String>,
    /// Build B's distinct hashes, sorted.
    pub b: Vec<String>,
}

impl OutputsCheck {
    /// `outputs equal` or `outputs differ`.
    pub fn status(&self) -> &'static str {
        if self.equal {
            "outputs equal"
        } else {
            "outputs differ"
        }
    }

    /// The `compare.tsv` header pair: key `outputs::{block}`, value
    /// `outputs equal; sha256 H` or `outputs differ; A H | H; B H`
    /// (each build's distinct hashes, `-` for none).
    pub fn header_pair(&self) -> (String, String) {
        let list = |v: &[String]| {
            if v.is_empty() {
                "-".to_string()
            } else {
                v.join(" | ")
            }
        };
        let value = if self.equal {
            format!("{}; sha256 {}", self.status(), list(&self.a))
        } else {
            format!(
                "{}; A {}; B {}",
                self.status(),
                list(&self.a),
                list(&self.b)
            )
        };
        (format!("{OUTPUTS_KEY}{}", self.block), value)
    }
}

/// For every block with an [`OUTPUTS_ITEM`] item in either build's runs,
/// whether the builds' outputs are equal ([`OutputsCheck::equal`]); the
/// blocks whose outputs differ first, then those equal, each in block
/// name order. A pure function.
///
/// ```
/// use spinext_timing::compare::outputs_checks;
/// use spinext_timing::tsv::RunRecord;
/// let r = |block: &str, h: &str| RunRecord { run: 1, build: "x".into(), flags: String::new(),
///     items: [(format!("{block}::outputs_sha256"), h.to_string())].into_iter().collect() };
/// let c = outputs_checks(&[r("p/a", "1"), r("p/b", "2")], &[r("p/a", "1"), r("p/b", "3")]);
/// assert_eq!((c[0].block.as_str(), c[0].equal), ("p/b", false));
/// assert_eq!((c[1].block.as_str(), c[1].equal), ("p/a", true));
/// ```
pub fn outputs_checks(a: &[RunRecord], b: &[RunRecord]) -> Vec<OutputsCheck> {
    let hashes = |runs: &[RunRecord], block: &str| -> Vec<String> {
        let key = format!("{block}{OUTPUTS_ITEM}");
        let set: BTreeSet<&str> = runs
            .iter()
            .filter_map(|r| r.items.get(&key).map(String::as_str))
            .collect();
        set.into_iter().map(str::to_string).collect()
    };
    let blocks: BTreeSet<&str> = a
        .iter()
        .chain(b)
        .flat_map(|r| r.items.keys())
        .filter_map(|k| k.strip_suffix(OUTPUTS_ITEM))
        .collect();
    let mut out: Vec<OutputsCheck> = blocks
        .into_iter()
        .map(|block| {
            let (ha, hb) = (hashes(a, block), hashes(b, block));
            OutputsCheck {
                block: block.to_string(),
                equal: ha.len() == 1 && ha == hb,
                a: ha,
                b: hb,
            }
        })
        .collect();
    // A stable sort: differing blocks first, name order kept within each.
    out.sort_by_key(|c| c.equal);
    out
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

/// The near-zero guard's floor (D-45), microseconds: a row whose median
/// of run medians is under it in either build is not judged. Written into
/// `compare.tsv`'s header as `near_zero_floor_us`.
pub const NEAR_ZERO_FLOOR_US: f64 = 1.0;

/// Whether `row` is a fraction rather than a time in microseconds: its
/// name ends in `_share` or `_ratio` (the stage set's `tick_ratio`, the
/// markers' span over the command buffer's GPU time, about 1).
///
/// ```
/// use spinext_timing::compare::is_fraction_row;
/// assert!(is_fraction_row("tick_ratio") && is_fraction_row("p_share"));
/// assert!(!is_fraction_row("cb_outside_span"));
/// ```
pub fn is_fraction_row(row: &str) -> bool {
    row.ends_with("_share") || row.ends_with("_ratio")
}

/// The near-zero guard (D-45): whether a row with medians of run medians
/// `median_a` and `median_b` is near zero. For a row in microseconds,
/// when either median is under `floor_us` or is not positive (or not a
/// number). For a fraction ([`is_fraction_row`]), only when either median
/// is not positive: the floor is a time, and a fraction is no time (a
/// `tick_ratio` of 0.996 is not near zero), so it is not held to it.
///
/// ```
/// use spinext_timing::compare::is_near_zero;
/// assert!(is_near_zero("cb_outside_span", 0.00001, 5.0, 1.0));
/// assert!(is_near_zero("gpu_cb", 250.0, -3.0, 1.0));
/// assert!(!is_near_zero("gpu_cb", 1.0, 250.0, 1.0));
/// assert!(!is_near_zero("tick_ratio", 0.996, 0.997, 1.0));
/// assert!(is_near_zero("tick_ratio", 0.996, 0.0, 1.0));
/// ```
pub fn is_near_zero(row: &str, median_a: f64, median_b: f64, floor_us: f64) -> bool {
    let fraction = is_fraction_row(row);
    let low = |m: f64| m.is_nan() || m <= 0.0 || (!fraction && m < floor_us);
    low(median_a) || low(median_b)
}

/// The established rule on a row of `compare.tsv`, as [`established`]
/// applies it: both builds have at least `rule.min_runs` runs, the
/// interval excludes 1 and the ratio is below `rule.band_lo` or above
/// `rule.band_hi`. The one criterion for both a judged row's
/// `established` and a probe row's drift (D-45): a block's probes drift
/// when one of its probe rows meets it.
///
/// ```
/// use spinext_timing::compare::meets_rule;
/// use spinext_timing::stats::EstablishedRule;
/// # use spinext_timing::compare::{CompareRecord, Verdict};
/// # let r = CompareRecord { block: "b".into(), row: "probe_after_gpu_us".into(),
/// #     runs_a: 16, runs_b: 16, median_a: 1.0, q1_a: 1.0, q3_a: 1.0, median_b: 1.0,
/// #     q1_b: 1.0, q3_b: 1.0, ratio: Some(0.62), ci_lo: Some(0.55), ci_hi: Some(0.7),
/// #     interval_hi_over_lo: None, verdict: Verdict::Probe, slow_share_a: 0.0,
/// #     slow_share_b: 0.0, fisher_p_b_slower: 1.0, fisher_p_a_slower: 1.0,
/// #     missed_frames_a: None, missed_frames_b: None, e_start_share_a: None,
/// #     e_start_share_b: None, verdict_d45: Verdict::Probe };
/// let rule = EstablishedRule::default();
/// assert!(meets_rule(&r, &rule));
/// let inside = CompareRecord { ratio: Some(1.01), ci_lo: Some(1.005), ..r.clone() };
/// assert!(!meets_rule(&inside, &rule));
/// assert!(!meets_rule(&CompareRecord { runs_b: 15, ..r }, &rule));
/// ```
pub fn meets_rule(r: &CompareRecord, rule: &EstablishedRule) -> bool {
    let enough = r.runs_a as usize >= rule.min_runs && r.runs_b as usize >= rule.min_runs;
    match (r.ratio, r.ci_lo, r.ci_hi) {
        (Some(x), Some(lo), Some(hi)) => {
            enough && (lo > 1.0 || hi < 1.0) && (x < rule.band_lo || x > rule.band_hi)
        }
        _ => false,
    }
}

/// The blocks whose probes drift: those with a probe row ([`is_probe_row`])
/// that [`meets_rule`], each with those rows, in the order the rows come.
pub fn drifting_blocks<'a>(
    rows: &'a [CompareRecord],
    rule: &EstablishedRule,
) -> Vec<(&'a str, Vec<&'a CompareRecord>)> {
    let mut out: Vec<(&str, Vec<&CompareRecord>)> = Vec::new();
    for r in rows
        .iter()
        .filter(|r| is_probe_row(&r.row) && meets_rule(r, rule))
    {
        match out.iter_mut().find(|(b, _)| *b == r.block) {
            Some((_, v)) => v.push(r),
            None => out.push((&r.block, vec![r])),
        }
    }
    out
}

/// Whether every one of `probes` (a drifting block's probe rows that meet
/// the rule) reads the GPU: named `probe_*_gpu_us`, the GPU kernel's GPU
/// time, or `probe_*_wall_us`, the wall time of the CPU loop and the kernel
/// together. The block is then judged by parts (D-166). A wall row counts
/// as the GPU's because the loop has a row of its own: with that one still,
/// what moved is the rest of the probe, the kernel and the wait for it.
///
/// A block of which only wall rows moved is taken in because D-166 says so,
/// not because the build is known to have moved them: in the study they
/// moved as often between identical builds (6 of 90 blocks) as between
/// different ones (136 of 1,767) and repeated in 8 of 19, which looks like
/// chance. Withholding for chance protects nothing, so little is risked.
///
/// It asks for the names it knows rather than for the absence of
/// `cpu_loop`, so that a probe added later withholds the whole block until
/// someone decides what it reads.
///
/// ```
/// use spinext_timing::compare::only_gpu_side;
/// assert!(only_gpu_side(["probe_after_gpu_us", "probe_before_wall_us"]));
/// assert!(!only_gpu_side(["probe_after_gpu_us", "probe_after_cpu_loop_us"]));
/// ```
pub fn only_gpu_side<'a>(probes: impl IntoIterator<Item = &'a str>) -> bool {
    probes
        .into_iter()
        .all(|p| is_probe_row(p) && (p.ends_with("_gpu_us") || p.ends_with("_wall_us")))
}

/// What a row's figure is read from ([`ROW_CLOCKS`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowClock {
    /// The measuring thread's CPU time.
    ThreadCpu,
    /// Time elapsed on the host's clock.
    Wall,
    /// The GPU's own time stamps.
    Gpu,
}

/// Which rows are thread CPU time, wall time and GPU time: the one list
/// that judging by parts (D-166) goes by.
///
/// Names, not suffixes, because the names do not say it: `early_cpu` is
/// wall time, and judging it as CPU time would let a GPU's delay through as
/// a build's change. A new row belongs here only once its clock has been
/// looked up where it is measured; until then it is in no class and stays
/// `drift` in a moved block, which hides a change but asserts none.
///
/// Left out on purpose: `waits` and `in_flight_at_release`, which are
/// counts; the rows only paced blocks have, which are never judged; and
/// rows that past builds' tables hold and no workload makes now, such as
/// `compaction` (GPU time, so withheld in a class or out of one).
pub const ROW_CLOCKS: [(RowClock, &[&str]); 3] = [
    // Each a difference of two readings of the thread's CPU clock
    // (`profile::thread_cpu_ns`), which stands still while the thread waits:
    // a slower GPU makes the wait longer, not this. (Not proof: the study
    // has one block, `sp1`'s typing step 29, where CPU time followed the
    // GPU's level; D-66's repeat is the answer to that.)
    (
        RowClock::ThreadCpu,
        &["frame_cpu", "prepare_cpu", "heavy_cpu"],
    ),
    // Each spans host clock readings on the measuring thread, inside or
    // equal to a frame, and may include waiting for the GPU: so the bound
    // by the frame's GPU time, which holds for a part of a frame as for the
    // whole. The `early_*` rows are a flush's `flush_queue` call and the
    // instants around its commit; `heavy_prepare` is `prepare_wall` under
    // the `first-heavy` blocks' name.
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
            "copy_wall",
            "heavy_wall",
            "heavy_prepare",
            "int_wall",
            "float_wall",
            "early_cpu",
            "early_bubble",
            "early_window",
        ],
    ),
    // Each a difference, sum or ratio of command buffers' start and end
    // times or of stage markers: the clock level the probe saw move scales
    // them directly, so none can be told from the clock. They are listed,
    // though a row in no class is withheld too, so that the list says
    // whether a row was looked up.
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
            "init",
            "count",
            "scan",
            "emit",
            "reduce",
            "sum",
            "int_gpu",
            "float_gpu",
            "int_minus_float_gpu",
            "heavy_gpu",
        ],
    ),
];

/// What `row` is read from, by [`ROW_CLOCKS`]; `None` for a row in none of
/// its classes.
///
/// ```
/// use spinext_timing::compare::{RowClock, row_clock};
/// assert_eq!(row_clock("frame_cpu"), Some(RowClock::ThreadCpu));
/// assert_eq!(row_clock("early_cpu"), Some(RowClock::Wall));
/// assert_eq!(row_clock("sort"), Some(RowClock::Gpu));
/// assert_eq!(row_clock("waits"), None);
/// ```
pub fn row_clock(row: &str) -> Option<RowClock> {
    ROW_CLOCKS
        .iter()
        .find(|(_, rows)| rows.contains(&row))
        .map(|&(clock, _)| clock)
}

/// The rows that hold a block's GPU time a frame, the first present taken.
/// `gpu_frame` comes first because it holds the most: the render's command
/// buffer and the flushes in command buffers of their own. It is not quite
/// all: the buffers of a fill too large for one, rasterized in chunks, are
/// recorded in no row, so a change in them alone widens nothing.
/// `gpu_cb_plain` and `gpu_cb` (with stage markers) are the render's buffer
/// alone, without early flushes. They serve blocks measured without
/// `gpu_frame`, where a flush of its own, if there was one, is not known.
pub const FRAME_GPU_ROWS: [&str; 3] = ["gpu_frame", "gpu_cb_plain", "gpu_cb"];

/// The blocks of builds with samples `a` and `b` whose GPU time a frame
/// only one build has: the first of [`FRAME_GPU_ROWS`] with a value in
/// either build has none in the other. The value says which, as `gpu_frame
/// in build B only`.
///
/// Such a row is not among the compared ones, which need both builds, so a
/// search of those would find the next in the list and miss the flushes: a
/// build that flushes 300 µs more beside an unchanged render would widen its
/// frame by 0 and be called slower on the GPU's account. It happens when the
/// builds lie on both sides of the change that added the row.
pub fn gpu_row_in_one_build(a: &[SampleRecord], b: &[SampleRecord]) -> BTreeMap<String, String> {
    fn present(samples: &[SampleRecord]) -> BTreeSet<(&str, &str)> {
        samples
            .iter()
            .filter(|s| s.value_us.is_some() && FRAME_GPU_ROWS.contains(&s.row.as_str()))
            .map(|s| (s.block.as_str(), s.row.as_str()))
            .collect()
    }
    let (in_a, in_b) = (present(a), present(b));
    let blocks: BTreeSet<&str> = in_a.union(&in_b).map(|&(block, _)| block).collect();
    let one = |block: &str| -> Option<String> {
        let builds = |row| (in_a.contains(&(block, row)), in_b.contains(&(block, row)));
        let first = FRAME_GPU_ROWS
            .into_iter()
            .find(|&row| builds(row) != (false, false))?;
        let side = match builds(first) {
            (true, false) => Side::A,
            (false, true) => Side::B,
            _ => return None,
        };
        Some(format!("{first} in build {side} only"))
    };
    blocks
        .into_iter()
        .filter_map(|block| Some((block.to_string(), one(block)?)))
        .collect()
}

/// The start of the `compare.tsv` header key that keeps what
/// [`gpu_row_in_one_build`] says of a block with withheld rows,
/// `gpu_row_in_one_build::{block}`: the table's rows alone cannot tell it.
pub const GPU_ROW_IN_ONE_BUILD_KEY: &str = "gpu_row_in_one_build::";

/// The absolute change of `block`'s GPU time a frame between the builds'
/// medians, from the first of [`FRAME_GPU_ROWS`] it has: what a wall row's
/// interval is widened by (D-166). `one_build` is
/// [`gpu_row_in_one_build`]'s.
///
/// An error, which keeps the block's wall rows `drift`, says why there is no
/// bound: the block has none of the rows, only one build has it, or it could
/// not be judged itself (fewer than `rule.min_runs` runs in a build, or near
/// zero), its medians then being no measure of the GPU's part. The next row
/// is not tried instead, because it would leave out the flushes and bound
/// too little.
pub fn frame_gpu_change(
    rows: &[CompareRecord],
    block: &str,
    one_build: &BTreeMap<String, String>,
    rule: &EstablishedRule,
) -> Result<f64, String> {
    if let Some(which) = one_build.get(block) {
        return Err(which.clone());
    }
    let gpu = FRAME_GPU_ROWS
        .iter()
        .find_map(|name| rows.iter().find(|r| r.block == block && r.row == *name))
        .ok_or("no GPU row a frame")?;
    if (gpu.runs_a as usize) < rule.min_runs || (gpu.runs_b as usize) < rule.min_runs {
        return Err(format!("{} has not enough runs", gpu.row));
    }
    if is_near_zero(&gpu.row, gpu.median_a, gpu.median_b, NEAR_ZERO_FLOOR_US) {
        return Err(format!("{} is near zero", gpu.row));
    }
    Ok((gpu.median_b - gpu.median_a).abs())
}

/// Whether row `r` [`meets_rule`] and its interval, widened on both sides
/// by `change_us` over its median, still lies wholly outside the band
/// `rule.band_lo` to `rule.band_hi` (D-166, wall rows).
///
/// The median is build A's: the ratio is B over A, so a delay of
/// `change_us` in B moves it by `change_us` over A's median. Both sides are
/// widened, not only the one the GPU moved to, because either build may
/// have met the slower clock. The rule itself is asked for too: a
/// percentile interval need not contain the ratio it is of.
pub fn clears_the_band(r: &CompareRecord, change_us: f64, rule: &EstablishedRule) -> bool {
    let w = change_us / r.median_a;
    let (Some(lo), Some(hi)) = (r.ci_lo, r.ci_hi) else {
        return false;
    };
    meets_rule(r, rule) && (lo - w > rule.band_hi || hi + w < rule.band_lo)
}

/// The verdict by parts (D-166) of row `r` of a block of which only
/// GPU-side probes drift ([`only_gpu_side`]), `change_us` being its
/// [`frame_gpu_change`]. The module's "The drift rule" gives the reasons.
///
/// A wall row that does not clear the band is `drift`, not `not
/// established`: after the widening nothing says that it did not change
/// either.
fn verdict_by_parts(r: &CompareRecord, change_us: Option<f64>, rule: &EstablishedRule) -> Verdict {
    match row_clock(&r.row) {
        Some(RowClock::ThreadCpu) if meets_rule(r, rule) => Verdict::Established,
        Some(RowClock::ThreadCpu) => Verdict::NotEstablished,
        Some(RowClock::Wall) if change_us.is_some_and(|c| clears_the_band(r, c, rule)) => {
            Verdict::Established
        }
        Some(RowClock::Wall | RowClock::Gpu) | None => Verdict::Drift,
    }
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
///   when A's median is 0); `verdict`, the first that applies of (the
///   order [`Verdict`] documents): `traced` on every row when a run of
///   either build is traced ([`is_traced`]); `probe` on a calibration
///   probe's row
///   ([`is_probe_row`]: probes measure the machine, not the build);
///   `paced` on a row of a paced block (one [`paced_blocks`] gives for
///   either build: the `runs.tsv` item `{block}::period_ns`, which paced
///   and display-paced blocks write and back-to-back blocks do not); `not
///   enough runs` when either build has fewer than `rule.min_runs` run
///   medians; `near zero` when [`is_near_zero`] holds with
///   [`NEAR_ZERO_FLOOR_US`]; when the row's block is one of
///   [`drifting_blocks`] (a probe row of the block [`meets_rule`]),
///   `drift`, or, when [`only_gpu_side`] holds of those probe rows, what
///   judging by parts gives (D-166, the module's "The drift rule"); else
///   `established` when the row [`meets_rule`], `not established` when
///   not. Only back-to-back rows that pass both guards are judged (D-44,
///   D-45): the others keep every figure but are never judged
///   established or not;
/// - `verdict_d45`: the same without judging by parts, `drift` on every
///   row of a drifting block that gets as far as that guard;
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
/// let rows = compare_rows(BuildData { runs: &[], samples: &a },
///     BuildData { runs: &[], samples: &b }, &SlowThresholds::default(),
///     &EstablishedRule::default());
/// assert_eq!(rows[0].verdict, Verdict::Established);
/// assert!(rows[0].ratio.unwrap() > 1.09 && rows[0].missed_frames_a.is_none());
/// let few = compare_rows(BuildData { runs: &[], samples: &a[..15] },
///     BuildData { runs: &[], samples: &b }, &SlowThresholds::default(),
///     &EstablishedRule::default());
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
    let traced = traced(a, b);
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
        // The guards' verdicts; drift is decided below, once every probe
        // row is known, and only on rows still to be judged.
        let verdict = if traced {
            Verdict::Traced
        } else if is_probe_row(&key.1) {
            Verdict::Probe
        } else if paced {
            Verdict::Paced
        } else if !v.enough_runs {
            Verdict::NotEnoughRuns
        } else if is_near_zero(&key.1, qa.median, qb.median, NEAR_ZERO_FLOOR_US) {
            Verdict::NearZero
        } else {
            Verdict::NotEstablished
        };
        let limit = slow.row * qa.median;
        let slow_a = ma.iter().filter(|&&m| m > limit).count() as u64;
        let slow_b = mb.iter().filter(|&&m| m > limit).count() as u64;
        let (na, nb) = (ma.len() as u64, mb.len() as u64);
        let e_share = |d: &RowData| (d.with_core > 0).then_some(d.e as f64 / d.with_core as f64);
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
            verdict_d45: verdict,
        });
    }
    // Each drifting block: whether it is judged by parts, and the change of
    // its GPU time a frame. Both read other rows of the block, so they are
    // taken before the pass that writes verdicts.
    let one_build = gpu_row_in_one_build(a.samples, b.samples);
    let drifting: BTreeMap<String, (bool, Option<f64>)> = drifting_blocks(&out, rule)
        .into_iter()
        .map(|(b, probes)| {
            let parts = only_gpu_side(probes.iter().map(|p| p.row.as_str()));
            let change = frame_gpu_change(&out, b, &one_build, rule).ok();
            (b.to_string(), (parts, change))
        })
        .collect();
    for r in out
        .iter_mut()
        .filter(|r| r.verdict == Verdict::NotEstablished)
    {
        (r.verdict, r.verdict_d45) = match drifting.get(&r.block) {
            Some(&(true, change)) => (verdict_by_parts(r, change, rule), Verdict::Drift),
            Some((false, _)) => (Verdict::Drift, Verdict::Drift),
            None if meets_rule(r, rule) => (Verdict::Established, Verdict::Established),
            None => (Verdict::NotEstablished, Verdict::NotEstablished),
        };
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
                    field(r.verdict_d45),
                ]
            })
            .collect();
        write_table(w, &self.header, &COMPARE_COLUMNS, &rows)
    }

    /// Reads a file [`write`](Self::write) wrote, or a table from before
    /// D-166 (without the last column), whose `verdict_d45` is then its
    /// `verdict`.
    pub fn read(r: impl BufRead) -> Result<Self, TsvError> {
        let t = read_table(r)?;
        let before_d166 = t.columns == COMPARE_COLUMNS[..COLUMNS_BEFORE_D166];
        if t.columns != COMPARE_COLUMNS && !before_d166 {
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
            let verdict_at = |i: usize| -> Result<Verdict, TsvError> {
                parse_field::<String>(&f[i], n, c[i])?
                    .parse::<Verdict>()
                    .map_err(|message| TsvError { line: n, message })
            };
            let verdict = verdict_at(14)?;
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
                verdict,
                slow_share_a: parse_field(&f[15], n, c[15])?,
                slow_share_b: parse_field(&f[16], n, c[16])?,
                fisher_p_b_slower: parse_field(&f[17], n, c[17])?,
                fisher_p_a_slower: parse_field(&f[18], n, c[18])?,
                missed_frames_a: parse_opt(&f[19], n, c[19])?,
                missed_frames_b: parse_opt(&f[20], n, c[20])?,
                e_start_share_a: parse_opt(&f[21], n, c[21])?,
                e_start_share_b: parse_opt(&f[22], n, c[22])?,
                verdict_d45: if before_d166 {
                    verdict
                } else {
                    verdict_at(COLUMNS_BEFORE_D166)?
                },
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
/// Whether a run of either build is traced ([`is_traced`]).
fn traced(a: BuildData<'_>, b: BuildData<'_>) -> bool {
    a.runs.iter().chain(b.runs).any(is_traced)
}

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

/// The header key of [`by_parts_text`]: a table without it was judged by the
/// rule before D-166.
const BY_PARTS_KEY: &str = "judged_by_parts";

/// The header's statement of judging by parts (D-166), its row names from
/// [`ROW_CLOCKS`] and [`FRAME_GPU_ROWS`], so that a table says by which list
/// it was judged after the list has changed.
fn by_parts_text() -> String {
    let rows = |clock: RowClock| {
        let of = ROW_CLOCKS.iter().filter(|(c, _)| *c == clock);
        of.flat_map(|(_, rows)| rows.iter().copied())
            .collect::<Vec<_>>()
            .join(" ")
    };
    format!(
        "D-166, amending D-45: when the probe rows of a block that meet the rule are all GPU- \
         time or wall rows (probe_*_gpu_us, probe_*_wall_us), its GPU-time rows stay drift; its \
         rows of thread CPU time are judged by the rule; a wall row is established only if its \
         interval, widened on both sides by the absolute change of the medians of the block's \
         GPU time a frame (the first it has of {}) over median_a, lies wholly outside \
         established_band_lo to established_band_hi, and is drift otherwise, also when the \
         block has no such GPU row or only one build has the first of them (then named by \
         gpu_row_in_one_build::BLOCK); a row in none of these classes stays drift. When a CPU- \
         loop probe row meets the rule every row of the block stays drift. A slower verdict \
         must repeat before a step is reverted for it (D-66). \
         Thread CPU time: {}. Wall time: {}. GPU time: {}",
        FRAME_GPU_ROWS.join(", "),
        rows(RowClock::ThreadCpu),
        rows(RowClock::Wall),
        rows(RowClock::Gpu)
    )
}

/// The comparison file of builds `a` and `b`: [`compare_rows`] with the
/// default thresholds and rule, and a header naming the method, each
/// build's runs and their distinct `build`, `binary_sha256`, `profile`,
/// `params` and `flags`, then [`tsv::method_params`], and only when a run
/// is traced the item `traced`, and an item
/// [`GPU_ROW_IN_ONE_BUILD_KEY`]`{block}` for each block with withheld rows
/// that [`gpu_row_in_one_build`] names. A pure function of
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
             *_share or *_ratio are fractions)"
                .into(),
        ),
        (
            "verdict".into(),
            "the first that applies of: probe on the calibration probes' rows (probe_*), which \
             measure the machine, not the build; paced on the rows of paced blocks (a block \
             with the runs.tsv item {block}::period_ns), reported and not judged (D-44); not \
             enough runs when a build has fewer than established_min_runs runs; near zero when \
             the median of run medians is under near_zero_floor_us in either build or is not \
             positive (rows named *_share or *_ratio, fractions: only when not positive), its \
             ratio meaningless (D-45); drift when a probe row of the block meets the rule below \
             (the machine or the GPU's clock was not the same for both builds over the block; \
             D-45), except the rows judged_by_parts judges; else established when the rule \
             holds, not established when not. More runs are the remedy when a CPU-loop probe \
             row met the rule, the machine having differed; when only GPU-side ones did, it is \
             usually the build that moved the GPU's clock, and more runs show it again. The rule: \
             both builds have at least established_min_runs runs, the bootstrap interval of \
             the ratio of medians of run medians excludes 1 and the ratio is outside \
             established_band_lo to established_band_hi. Only established and not established \
             are judgements"
                .into(),
        ),
        (BY_PARTS_KEY.into(), by_parts_text()),
        (
            "verdict_d45".into(),
            "the last column: the verdict of the rule before D-166, every row of a block whose \
             probes moved drift; for comparison only, it decides nothing"
                .into(),
        ),
        (
            "interval_hi_over_lo".into(),
            "ci_hi over ci_lo, - where there is no interval or ci_lo is not above 0: roughly \
             the smallest ratio the comparison could have told from 1 on the row"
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
    header.push((NEAR_ZERO_KEY.into(), NEAR_ZERO_FLOOR_US.to_string()));
    let outputs = outputs_checks(a.runs, b.runs);
    if !outputs.is_empty() {
        header.push((
            "outputs".into(),
            "per block whose runs record a hash of their outputs (the runs.tsv item \
             {block}::outputs_sha256, prepare blocks): outputs::{block} says outputs equal when \
             every run of both builds records the same hash, else outputs differ with each \
             build's distinct hashes; blocks whose outputs differ first"
                .into(),
        ));
        header.extend(outputs.iter().map(OutputsCheck::header_pair));
    }
    if traced(a, b) {
        header.push((
            TRACED_FLAG.into(),
            "a run of a build has the flag traced (design/021): every row's verdict is traced, \
             before every other, and no row is judged"
                .into(),
        ));
    }
    let rows = compare_rows(a, b, &slow, &rule);
    let withheld: BTreeSet<&str> = rows
        .iter()
        .filter(|r| r.verdict_d45 == Verdict::Drift)
        .map(|r| r.block.as_str())
        .collect();
    header.extend(
        gpu_row_in_one_build(a.samples, b.samples)
            .into_iter()
            .filter(|(block, _)| withheld.contains(block.as_str()))
            .map(|(block, which)| (format!("{GPU_ROW_IN_ONE_BUILD_KEY}{block}"), which)),
    );
    CompareFile { header, rows }
}

/// The header key of the near-zero guard's floor.
pub const NEAR_ZERO_KEY: &str = "near_zero_floor_us";

/// The prefix of the header pairs recording build `side`'s samples file
/// ([`crate::checksum::Checksum::header_pairs`]): `a_samples` or
/// `b_samples`.
fn samples_prefix(side: Side) -> String {
    format!("{}_samples", side.dir())
}

/// Each build's `samples.tsv` checksum, A then B.
fn samples_checksums(dir: &Path) -> Result<[Checksum; 2], String> {
    Ok([
        checksum_file(&dir.join("a").join("samples.tsv"))?,
        checksum_file(&dir.join("b").join("samples.tsv"))?,
    ])
}

/// How [`check_samples`]'s line starts when a file is not the recorded one.
const SAMPLES_DIFFER: &str = "samples differ: ";

/// Whether the samples files in `dir` are the ones an existing
/// `dir/compare.tsv` was computed from (D-47): one line, `samples match`
/// when both builds' `samples.tsv` have the SHA-256 and size the file's
/// header records (`a_samples_sha256`, `a_samples_bytes` and B's), else
/// `samples differ: ` and for each build that differs `a/samples.tsv
/// (recorded SHA BYTES bytes, on disk SHA BYTES bytes)` (`-` for a hash
/// not computed), joined by `; `; or a line saying there is nothing to
/// check against (no `compare.tsv`, or one that records no checksums).
/// An error only when a samples file cannot be read.
pub fn check_samples(dir: &Path) -> Result<String, String> {
    let path = dir.join("compare.tsv");
    let header = match std::fs::File::open(&path) {
        Ok(f) => {
            read_table(io::BufReader::new(f))
                .map_err(|e| format!("{}: {e}", path.display()))?
                .header
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok("samples not checked: no compare.tsv records them".into());
        }
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let disk = samples_checksums(dir)?;
    let mut differ = Vec::new();
    for (side, now) in [Side::A, Side::B].into_iter().zip(&disk) {
        let Some(rec) = Checksum::from_header(&header, &samples_prefix(side)) else {
            return Ok("samples not checked: compare.tsv records no checksum of them".into());
        };
        if rec != *now {
            let show =
                |c: &Checksum| format!("{} {} bytes", c.sha256.as_deref().unwrap_or("-"), c.bytes);
            differ.push(format!(
                "{}/samples.tsv (recorded {}, on disk {})",
                side.dir(),
                show(&rec),
                show(now)
            ));
        }
    }
    Ok(if differ.is_empty() {
        "samples match".into()
    } else {
        format!("{SAMPLES_DIFFER}{}", differ.join("; "))
    })
}

/// The files [`export`] copies, relative to a comparison's directory.
pub const EXPORTED: [&str; 5] = [
    "compare.tsv",
    "a/runs.tsv",
    "a/summary.tsv",
    "b/runs.tsv",
    "b/summary.tsv",
];

/// Copies [`EXPORTED`] from the comparison directory `dir` to `dest`
/// (D-46: what a report commits; never `samples.tsv` or
/// `names.local.tsv`), and [`REJUDGED`] when `dir` has it: a report that
/// quotes its verdicts needs it, and most comparisons have none, so that it
/// is missing is no error. Refuses, copying nothing, when a source is
/// missing or any destination file exists; each file is created anew
/// (an existing one made between the check and the copy is an error,
/// not overwritten). Returns the paths written.
pub fn export(dir: &Path, dest: &Path) -> Result<Vec<PathBuf>, String> {
    let again = dir.join(REJUDGED).is_file().then_some(REJUDGED);
    let files = || EXPORTED.into_iter().chain(again);
    for f in files() {
        if !dir.join(f).is_file() {
            return Err(format!("{}: not a file", dir.join(f).display()));
        }
        if dest.join(f).exists() {
            return Err(format!(
                "{} exists; nothing copied (export never overwrites)",
                dest.join(f).display()
            ));
        }
    }
    let mut written = Vec::new();
    for f in files() {
        let (from, to) = (dir.join(f), dest.join(f));
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        let mut src = std::fs::File::open(&from).map_err(|e| format!("{}: {e}", from.display()))?;
        let mut dst = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&to)
            .map_err(|e| format!("{}: {e}", to.display()))?;
        io::copy(&mut src, &mut dst).map_err(|e| format!("{}: {e}", to.display()))?;
        written.push(to);
    }
    Ok(written)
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

/// The table of `dir/a` and `dir/b` (each `runs.tsv` and `samples.tsv`):
/// [`compare_file`]'s with, last in its header, each build's samples file's
/// SHA-256 and size (`a_samples_sha256`, `a_samples_bytes`,
/// `b_samples_sha256`, `b_samples_bytes`; [`crate::checksum`], D-47).
fn table_of_dir(dir: &Path) -> Result<CompareFile, String> {
    let sums = samples_checksums(dir)?;
    let (ra, sa) = read_build(&dir.join("a"))?;
    let (rb, sb) = read_build(&dir.join("b"))?;
    let mut file = compare_file(
        BuildData {
            runs: &ra.runs,
            samples: &sa.samples,
        },
        BuildData {
            runs: &rb.runs,
            samples: &sb.samples,
        },
    );
    for (side, sum) in [Side::A, Side::B].into_iter().zip(&sums) {
        file.header.extend(sum.header_pairs(&samples_prefix(side)));
    }
    Ok(file)
}

fn table_bytes(file: &CompareFile, name: &str) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    file.write(&mut bytes).map_err(|e| format!("{name}: {e}"))?;
    Ok(bytes)
}

/// Writes `dir/compare.tsv`, the table of `dir/a` and `dir/b`, and returns
/// it: [`compare_file`]'s, with each build's samples file's SHA-256 and size
/// last in its header (D-47).
///
/// An error, writing nothing, when `dir/compare.tsv` has other columns than
/// [`COMPARE_COLUMNS`]: it was judged before D-166, this rule would replace
/// its verdicts, and no recorded verdict changes. Any other columns, not
/// only the last format's: there are tables of the one before it too.
/// [`rejudge_dir`] writes beside it instead.
pub fn summarize_dir(dir: &Path) -> Result<CompareFile, String> {
    let path = dir.join("compare.tsv");
    match std::fs::File::open(&path) {
        Ok(f) => {
            let old = read_table(io::BufReader::new(f))
                .map_err(|e| format!("{}: {e}", path.display()))?;
            if old.columns != COMPARE_COLUMNS {
                return Err(format!(
                    "{} was judged by the rule before D-166 and keeps its verdicts; `compare \
                     --rejudge` judges the runs again into {REJUDGED} beside it",
                    path.display()
                ));
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{}: {e}", path.display())),
    }
    let file = table_of_dir(dir)?;
    std::fs::write(&path, table_bytes(&file, "compare.tsv")?)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(file)
}

/// The file [`rejudge_dir`] writes in a comparison's directory: named for
/// the decision whose rule it holds, so that it is not taken for the
/// recorded `compare.tsv`.
pub const REJUDGED: &str = "compare-d166.tsv";

/// Judges the finished comparison in `dir` again, running nothing: writes
/// the table [`summarize_dir`] would, with a header item `rejudged` saying
/// what it is, to `dir/`[`REJUDGED`], and returns it. `compare.tsv` is not
/// touched.
///
/// An error, writing nothing, when `dir` has no `compare.tsv` (the
/// comparison is still running or was stopped, and `--summarize` is the
/// command for the runs it completed), when the samples are not the ones
/// `compare.tsv` records ([`check_samples`]): the two tables would then stand
/// side by side as two readings of one comparison and be readings of two; or
/// when [`REJUDGED`] is there already: a table a report may quote is never
/// replaced. A `compare.tsv` that records no checksums cannot be checked and
/// is let through.
pub fn rejudge_dir(dir: &Path) -> Result<CompareFile, String> {
    if !dir.join("compare.tsv").is_file() {
        return Err(format!(
            "{} has no compare.tsv: the comparison has not finished (`compare --summarize` \
             compares the runs completed)",
            dir.display()
        ));
    }
    let path = dir.join(REJUDGED);
    let exists = || format!("{} exists; nothing written", path.display());
    // Asked before the reading, which takes seconds, for the plain case;
    // `create_new` below is what guarantees it.
    if path.exists() {
        return Err(exists());
    }
    let samples = check_samples(dir)?;
    if samples.starts_with(SAMPLES_DIFFER) {
        return Err(format!("{samples}; nothing written"));
    }
    let mut file = table_of_dir(dir)?;
    file.header.push((
        "rejudged".into(),
        "judged again from the recorded runs by compare --rejudge; compare.tsv beside it keeps \
         the verdicts it was written with, and for a comparison started before D-166 those are \
         the ones that count"
            .into(),
    ));
    let bytes = table_bytes(&file, REJUDGED)?;
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| match e.kind() {
            io::ErrorKind::AlreadyExists => exists(),
            _ => format!("{}: {e}", path.display()),
        })?;
    out.write_all(&bytes)
        .map_err(|e| format!("{}: {e}", path.display()))?;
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

/// The printed table of a comparison. A pure function. The rule and the
/// near-zero floor are read from the file's header ([`tsv::parse_method_params`],
/// [`NEAR_ZERO_KEY`]), the defaults when it has none. Lines, in order:
///
/// - only when the header has [`OUTPUTS_KEY`] pairs (blocks that record a
///   hash of their outputs, the `prepare` blocks): `outputs: N blocks, D
///   differ`, then one line per such block, those whose value starts
///   `outputs differ` first, each group in the header's order: `  outputs
///   equal  BLOCK` or `  outputs differ  BLOCK` (a timing comparison of
///   a block whose outputs differ compares different work);
/// - `established: N rows`, then one line per established row (`ratio R
///   [LO, HI]  BLOCK :: ROW`, four decimals, `-` for a missing figure);
///   only back-to-back rows that pass both guards are judged, so these
///   are such rows;
/// - `counts: rows compared N, established faster N, established slower
///   N, not established N, not enough runs N, near zero N, drift N, probe
///   N, paced N` (faster: ratio below 1; rows compared counts every row,
///   whatever its verdict), then `, traced N` when `N` is over 0;
/// - two lines on the interval's width, `interval hi/lo, b2b rows: N
///   rows, median M, under 1.05 S` and the same for `paced rows`, over
///   the rows with an `interval_hi_over_lo` whose verdict is none of
///   `probe`, `near zero` and `traced` (paced: verdict `paced`; b2b: the
///   others);
///   `M` the [`median`] of that column, `S` the share of those rows whose
///   value is below [`NARROW_HI_OVER_LO`], both four decimals, `-` for
///   both with no rows. The column is roughly the smallest ratio the
///   comparison could have told from 1;
/// - `paced rows, reported and not judged (D-44), wall and GPU rows: N
///   rows`, then the rows of verdict `paced` that [`is_wall_or_gpu_row`]
///   accepts, grouped by block in the order blocks first appear, one line
///   each as for established rows;
/// - `machine drift between the builds' runs, or the GPU's clock moved by a
///   build (probe rows meeting the established rule): N rows`, then one line per such row
///   ([`drifting_blocks`]'s rows) as for established rows; the block
///   names which block's probes drifted;
/// - `withheld for drift (D-45, D-166; not judged): N blocks, M rows`, then
///   for each block with rows of verdict `drift`, in the order
///   [`drifting_blocks`] gives, `  BLOCK: K rows withheld, E of them meeting
///   the rule; WHY`, its drifting probe rows as `    probe ratio R [LO, HI]
///   ROW`, and its withheld rows that meet the rule as `    withheld ratio R
///   [LO, HI]  ROW`. `WHY` is `whole block (PROBE moved; the remedy is more
///   runs)` with the first probe row that is not GPU-side, `by parts (only
///   GPU-side probes moved)`, or, in a table from before D-166, `whole block
///   (the rule before D-166)`. By parts, a wall row has after its interval
///   what kept it: ` widened by W` (four decimals, [`frame_gpu_change`] over
///   its median) or ` no bound: ` and the reason, as `no GPU row a frame`;
/// - only when some row is judged that `verdict_d45` calls `drift`:
///   `judged by parts (D-166; the rule before it says drift): N rows, E
///   established`, then one line per such row, `  VERDICT  ratio R [LO,
///   HI]  BLOCK :: ROW`, a wall row's with ` widened by W` as above;
/// - `near zero (D-45; median under F us in either build, or not
///   positive; not judged): N rows`, then one line per such row: `  median
///   A MA, B MB  BLOCK :: ROW` (six significant decimals);
/// - `slow share differs (Fisher p below 0.05): N rows` and one line per
///   such row (either direction, every verdict included): `slow A S, B S;
///   p(B slower) P, p(A slower) P  BLOCK :: ROW`.
///
/// ```
/// use spinext_timing::compare::{report_lines, CompareFile};
/// let lines = report_lines(&CompareFile::default());
/// assert_eq!(lines[1], "counts: rows compared 0, established faster 0, established slower 0, \
///     not established 0, not enough runs 0, near zero 0, drift 0, probe 0, paced 0");
/// assert_eq!(lines[2], "interval hi/lo, b2b rows: 0 rows, median -, under 1.05 -");
/// ```
pub fn report_lines(file: &CompareFile) -> Vec<String> {
    let rule =
        tsv::parse_method_params(&file.header).map_or_else(EstablishedRule::default, |p| p.1);
    let floor = file
        .header
        .iter()
        .find(|(k, _)| k == NEAR_ZERO_KEY)
        .and_then(|(_, v)| v.parse::<f64>().ok())
        .unwrap_or(NEAR_ZERO_FLOOR_US);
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
    let mut lines = outputs_lines(&file.header);
    lines.push(format!("established: {} rows", est.len()));
    lines.extend(est.iter().map(|r| interval_line(r)));
    let faster = est
        .iter()
        .filter(|r| r.ratio.is_some_and(|x| x < 1.0))
        .count();
    let count = |v: Verdict| file.rows.iter().filter(|r| r.verdict == v).count();
    let mut counts = format!(
        "counts: rows compared {}, established faster {}, established slower {}, not \
         established {}, not enough runs {}, near zero {}, drift {}, probe {}, paced {}",
        file.rows.len(),
        faster,
        est.len() - faster,
        count(Verdict::NotEstablished),
        count(Verdict::NotEnoughRuns),
        count(Verdict::NearZero),
        count(Verdict::Drift),
        count(Verdict::Probe),
        count(Verdict::Paced)
    );
    let traced = count(Verdict::Traced);
    if traced > 0 {
        counts.push_str(&format!(", traced {traced}"));
    }
    lines.push(counts);
    for (kind, paced) in [("b2b rows", false), ("paced rows", true)] {
        let w: Vec<f64> = file
            .rows
            .iter()
            .filter(|r| {
                !matches!(
                    r.verdict,
                    Verdict::Probe | Verdict::NearZero | Verdict::Traced
                )
            })
            .filter(|r| (r.verdict == Verdict::Paced) == paced)
            .filter_map(|r| r.interval_hi_over_lo)
            .collect();
        let narrow = w.iter().filter(|&&x| x < NARROW_HI_OVER_LO).count();
        let share = (!w.is_empty()).then_some(narrow as f64 / w.len() as f64);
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
    let drifting = drifting_blocks(&file.rows, &rule);
    let probes: Vec<&CompareRecord> = file
        .rows
        .iter()
        .filter(|r| is_probe_row(&r.row) && meets_rule(r, &rule))
        .collect();
    lines.push(format!(
        "machine drift between the builds' runs, or the GPU's clock moved by a build (probe rows \
         meeting the established rule): {} rows",
        probes.len()
    ));
    lines.extend(probes.iter().map(|r| interval_line(r)));
    let withheld: Vec<(&str, &Vec<&CompareRecord>, Vec<&CompareRecord>)> = drifting
        .iter()
        .map(|(b, p)| {
            let rows: Vec<&CompareRecord> = file
                .rows
                .iter()
                .filter(|r| r.block == *b && r.verdict == Verdict::Drift)
                .collect();
            (*b, p, rows)
        })
        .filter(|(_, _, rows)| !rows.is_empty())
        .collect();
    lines.push(format!(
        "withheld for drift (D-45, D-166; not judged): {} blocks, {} rows",
        withheld.len(),
        withheld.iter().map(|(_, _, r)| r.len()).sum::<usize>()
    ));
    let short = |tag: &str, r: &CompareRecord, widened: String| {
        format!(
            "    {tag} ratio {} [{}, {}]{widened}  {}",
            opt(r.ratio),
            opt(r.ci_lo),
            opt(r.ci_hi),
            r.row
        )
    };
    let by_parts = file.header.iter().any(|(k, _)| k == BY_PARTS_KEY);
    let one_build: BTreeMap<String, String> = file
        .header
        .iter()
        .filter_map(|(k, v)| Some((k.strip_prefix(GPU_ROW_IN_ONE_BUILD_KEY)?.into(), v.clone())))
        .collect();
    for (b, p, rows) in &withheld {
        let meeting: Vec<&&CompareRecord> = rows.iter().filter(|r| meets_rule(r, &rule)).collect();
        let machine = p.iter().find(|r| !only_gpu_side([r.row.as_str()]));
        let (parts, why) = match machine {
            _ if !by_parts => (false, "whole block (the rule before D-166)".to_string()),
            Some(r) => (
                false,
                format!("whole block ({} moved; the remedy is more runs)", r.row),
            ),
            None => (true, "by parts (only GPU-side probes moved)".to_string()),
        };
        lines.push(format!(
            "  {b}: {} rows withheld, {} of them meeting the rule; {why}",
            rows.len(),
            meeting.len()
        ));
        lines.extend(p.iter().map(|r| short("probe", r, String::new())));
        lines.extend(meeting.iter().map(|r| {
            let widened = if parts {
                widened_text(r, &file.rows, &one_build, &rule)
            } else {
                String::new()
            };
            short("withheld", r, widened)
        }));
    }
    lines.extend(by_parts_lines(&file.rows, &one_build, &rule));
    let near: Vec<&CompareRecord> = file
        .rows
        .iter()
        .filter(|r| r.verdict == Verdict::NearZero)
        .collect();
    lines.push(format!(
        "near zero (D-45; median under {floor} us in either build, or not positive; not \
         judged): {} rows",
        near.len()
    ));
    for r in near {
        lines.push(format!(
            "  median A {:.6}, B {:.6}  {} :: {}",
            r.median_a, r.median_b, r.block, r.row
        ));
    }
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

/// What judging by parts added to the interval of row `r`, for the printed
/// table: ` widened by W`, or ` no bound: ` and why; nothing for a row that
/// is not wall time, which no bound decides.
fn widened_text(
    r: &CompareRecord,
    rows: &[CompareRecord],
    one_build: &BTreeMap<String, String>,
    rule: &EstablishedRule,
) -> String {
    if row_clock(&r.row) != Some(RowClock::Wall) {
        return String::new();
    }
    match frame_gpu_change(rows, &r.block, one_build, rule) {
        Ok(change) => format!(" widened by {:.4}", change / r.median_a),
        Err(why) => format!(" no bound: {why}"),
    }
}

/// [`report_lines`]'s section on judging by parts (D-166): the rows it
/// judged, none when there are none. The rows it left `drift` are in the
/// section before, with those of the blocks withheld whole.
fn by_parts_lines(
    rows: &[CompareRecord],
    one_build: &BTreeMap<String, String>,
    rule: &EstablishedRule,
) -> Vec<String> {
    let judged: Vec<&CompareRecord> = rows
        .iter()
        .filter(|r| r.verdict_d45 == Verdict::Drift && r.verdict != Verdict::Drift)
        .collect();
    if judged.is_empty() {
        return Vec::new();
    }
    let est = judged
        .iter()
        .filter(|r| r.verdict == Verdict::Established)
        .count();
    let mut lines = vec![format!(
        "judged by parts (D-166; the rule before it says drift): {} rows, {est} established",
        judged.len()
    )];
    lines.extend(judged.iter().map(|r| {
        format!(
            "  {}  ratio {} [{}, {}]{}  {} :: {}",
            r.verdict,
            opt(r.ratio),
            opt(r.ci_lo),
            opt(r.ci_hi),
            widened_text(r, rows, one_build, rule),
            r.block,
            r.row
        )
    }));
    lines
}

/// [`report_lines`]'s first section, from the header's [`OUTPUTS_KEY`]
/// pairs: none without them.
fn outputs_lines(header: &[(String, String)]) -> Vec<String> {
    let mut blocks: Vec<(&str, bool)> = header
        .iter()
        .filter_map(|(k, v)| {
            let block = k.strip_prefix(OUTPUTS_KEY)?;
            Some((block, v.starts_with("outputs equal")))
        })
        .collect();
    if blocks.is_empty() {
        return Vec::new();
    }
    // A stable sort: differing blocks first, the header's order within.
    blocks.sort_by_key(|&(_, equal)| equal);
    let differ = blocks.iter().filter(|(_, equal)| !equal).count();
    let mut lines = vec![format!("outputs: {} blocks, {differ} differ", blocks.len())];
    lines.extend(blocks.iter().map(|(b, equal)| {
        let status = if *equal {
            "outputs equal"
        } else {
            "outputs differ"
        };
        format!("  {status}  {b}")
    }));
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
/// timeout, a gap between children, the pause first unless it is zero
/// or the load is low), printing a line before each child, then
/// [`summarize_dir`]. Stops at the first child that fails or passes its
/// timeout (killed), with an error naming the run; the runs completed
/// stay in `a/` and `b/`.
pub fn execute(args: &CompareArgs) -> Result<CompareFile, String> {
    for bin in [&args.a, &args.b] {
        if !bin.is_file() {
            return Err(format!("{}: not a file", bin.display()));
        }
    }
    let total = 2 * args.runs;
    let root = std::env::current_dir().ok().and_then(|d| checkout_root(&d));
    let env = child_env(root.as_deref(), |v| {
        std::env::var_os(v).is_some_and(|x| !x.is_empty())
    });
    for (var, _) in &env {
        println!("compare: {var} set for the runs from this checkout");
    }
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
        _ if args.pause.is_zero() => println!("compare: --pause-s 0, no pause"),
        Some(l) if l < PAUSE_LOAD => println!("compare: load average {l:.2}, no pause"),
        l => {
            println!(
                "compare: load average {}, pausing {} s",
                l.map_or_else(|| "unknown".into(), |l| format!("{l:.2}")),
                args.pause.as_secs()
            );
            std::thread::sleep(args.pause);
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
        cmd.envs(env.iter().map(|(k, v)| (*k, v.as_os_str())));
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

    /// `--pause-s`: 90 s when not given, 0 to disable, up to 3600; a value
    /// that is not a whole number of seconds in that range, or none, is
    /// refused.
    #[test]
    fn pause_s_sets_the_pause() {
        let pause = |extra: &[&str]| {
            let v: Vec<String> = ["a", "b", "--out", "d"]
                .iter()
                .chain(extra)
                .map(|s| s.to_string())
                .collect();
            parse_compare_args(&v).map(|c| match c {
                CompareCmd::Run(c) => c.pause,
                other => panic!("{extra:?}: {other:?}"),
            })
        };
        assert_eq!(pause(&[]), Ok(PAUSE));
        assert_eq!(PAUSE, Duration::from_secs(90));
        assert_eq!(pause(&["--pause-s", "0"]), Ok(Duration::ZERO));
        assert_eq!(pause(&["--pause-s", "5"]), Ok(Duration::from_secs(5)));
        assert_eq!(pause(&["--pause-s", "3600"]), Ok(Duration::from_secs(3600)));
        for bad in ["3601", "-1", "1.5", "x", ""] {
            assert!(pause(&["--pause-s", bad]).is_err(), "--pause-s {bad:?}");
        }
        assert!(pause(&["--pause-s"]).is_err());
        assert_eq!(
            pause(&["--pause-s", "0", "--runs", "4"]),
            Ok(Duration::ZERO)
        );
    }

    /// dm4: `child_env` lists each variable not set whose directory
    /// exists under the root, and nothing outside a checkout or for a
    /// variable set. Mutation, run and restored (D-19): the filter made
    /// `is_set(var)` (unset variables skipped): caught here.
    #[test]
    fn the_children_get_the_corpus_and_the_scenes() {
        let root = std::env::temp_dir().join(format!("spinext-child-env-{}", std::process::id()));
        std::fs::create_dir_all(root.join("spinext/corpus")).unwrap();
        let bench = crate::workloads::bench::BENCH_SCENES_VAR;
        assert_eq!(
            child_env(Some(&root), |_| false),
            vec![(CORPUS_VAR, root.join("spinext/corpus"))]
        );
        std::fs::create_dir_all(root.join("target/bench-scenes")).unwrap();
        assert_eq!(
            child_env(Some(&root), |_| false),
            vec![
                (CORPUS_VAR, root.join("spinext/corpus")),
                (bench, root.join("target/bench-scenes")),
            ]
        );
        assert_eq!(
            child_env(Some(&root), |v| v == CORPUS_VAR),
            vec![(bench, root.join("target/bench-scenes"))]
        );
        assert!(child_env(Some(&root), |_| true).is_empty());
        assert!(child_env(None, |_| false).is_empty());
        std::fs::remove_dir_all(&root).unwrap();
        #[cfg(target_os = "macos")]
        assert_eq!(CORPUS_VAR, spinext_testkit::corpus::CORPUS_VAR);
    }

    /// The outputs check: a block whose hashes agree in every run of both
    /// builds is equal; one whose builds record different hashes, one
    /// whose build A has two hashes across its runs, and one only build B
    /// records differ. The header pairs and the printed table list the
    /// differing blocks first, in name order, and survive a write and a
    /// read of `compare.tsv`; a file with no such block prints no
    /// outputs section. Mutation run: `outputs_checks`'s
    /// `equal: ha.len() == 1 && ha == hb` made `ha.first() == hb.first()`
    /// (a build's second hash ignored): `p/two` came out equal and the
    /// test failed; restored. Second mutation: `outputs_lines`' sort
    /// removed: with the shuffled header the equal block was printed
    /// first and the test failed; restored.
    #[test]
    fn outputs_equal_or_differ() {
        let run = |n: u32, items: &[(&str, &str)]| RunRecord {
            run: n,
            build: "x".into(),
            flags: String::new(),
            items: items
                .iter()
                .map(|(b, h)| (format!("{b}{OUTPUTS_ITEM}"), h.to_string()))
                .chain([("other::frames".to_string(), "241".to_string())])
                .collect(),
        };
        let a = [
            run(1, &[("p/same", "h1"), ("p/diff", "h2"), ("p/two", "h3")]),
            run(2, &[("p/same", "h1"), ("p/diff", "h2"), ("p/two", "h4")]),
        ];
        let b = [
            run(
                1,
                &[
                    ("p/same", "h1"),
                    ("p/diff", "h5"),
                    ("p/two", "h3"),
                    ("p/onlyb", "h6"),
                ],
            ),
            run(
                2,
                &[
                    ("p/same", "h1"),
                    ("p/diff", "h5"),
                    ("p/two", "h3"),
                    ("p/onlyb", "h6"),
                ],
            ),
        ];
        let c = outputs_checks(&a, &b);
        let got: Vec<(&str, bool)> = c.iter().map(|c| (c.block.as_str(), c.equal)).collect();
        assert_eq!(
            got,
            [
                ("p/diff", false),
                ("p/onlyb", false),
                ("p/two", false),
                ("p/same", true)
            ]
        );
        assert_eq!(c[2].a, ["h3", "h4"]);
        assert_eq!(c[1].a, Vec::<String>::new());
        assert_eq!(
            c[3].header_pair(),
            (
                "outputs::p/same".to_string(),
                "outputs equal; sha256 h1".to_string()
            )
        );
        assert_eq!(
            c[1].header_pair().1,
            "outputs differ; A -; B h6".to_string()
        );
        assert_eq!(c[2].header_pair().1, "outputs differ; A h3 | h4; B h3");

        let none = BuildData {
            runs: &[],
            samples: &[],
        };
        let file = compare_file(
            BuildData {
                runs: &a,
                samples: &[],
            },
            BuildData {
                runs: &b,
                samples: &[],
            },
        );
        let pairs: Vec<&(String, String)> = file
            .header
            .iter()
            .filter(|(k, _)| k.starts_with(OUTPUTS_KEY))
            .collect();
        assert_eq!(pairs.len(), 4);
        assert_eq!(pairs[0].0, "outputs::p/diff");
        assert_eq!(pairs[3].0, "outputs::p/same");
        let mut bytes = Vec::new();
        file.write(&mut bytes).unwrap();
        let back = CompareFile::read(&bytes[..]).unwrap();
        assert_eq!(back, file);
        let want = [
            "outputs: 4 blocks, 3 differ",
            "  outputs differ  p/diff",
            "  outputs differ  p/onlyb",
            "  outputs differ  p/two",
            "  outputs equal  p/same",
        ];
        assert_eq!(report_lines(&back)[..5], want);
        assert!(report_lines(&back)[5].starts_with("established: "));

        // The header's pairs in another order: the printed table still
        // puts the differing blocks first, keeping the header's order
        // within each group.
        let mut shuffled = file.clone();
        shuffled.header.retain(|(k, _)| !k.starts_with(OUTPUTS_KEY));
        for i in [3, 0, 2, 1] {
            shuffled.header.push(c[i].header_pair());
        }
        assert_eq!(
            report_lines(&shuffled)[..5],
            [
                "outputs: 4 blocks, 3 differ",
                "  outputs differ  p/diff",
                "  outputs differ  p/two",
                "  outputs differ  p/onlyb",
                "  outputs equal  p/same",
            ]
        );

        let plain = compare_file(none, none);
        assert!(!plain.header.iter().any(|(k, _)| k.starts_with("outputs")));
        assert!(report_lines(&plain)[0].starts_with("established: "));
    }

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
    /// in B: the probe row's verdict is `probe` (figures kept) and it is
    /// listed as machine drift, not counted as established; since it meets
    /// the rule, its block drifts and the result row is `drift` (D-45).
    /// Mutation run: the `is_probe_row` branch of `compare_rows` removed
    /// (the probe row's verdict became `drift`); restored.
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
        assert_eq!(rows[0].verdict, Verdict::Drift);
        assert_eq!(rows[1].row, "probe_after_wall_us");
        assert_eq!(rows[1].verdict, Verdict::Probe);
        assert_eq!(rows[1].ratio, rows[0].ratio);
        assert!(rows[1].ci_lo.unwrap() > 1.0);
        let file = CompareFile {
            header: Vec::new(),
            rows,
        };
        let lines = report_lines(&file);
        assert_eq!(lines[0], "established: 0 rows");
        assert_eq!(
            lines[1],
            "counts: rows compared 2, established faster 0, established slower 0, not \
             established 0, not enough runs 0, near zero 0, drift 1, probe 1, paced 0"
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
        let verdict = if row.starts_with("probe_") {
            Verdict::Probe
        } else if paced {
            Verdict::Paced
        } else {
            Verdict::NotEstablished
        };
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
            verdict,
            slow_share_a: 0.0,
            slow_share_b: 0.0,
            fisher_p_b_slower: 1.0,
            fisher_p_a_slower: 1.0,
            missed_frames_a: paced.then_some(0.0),
            missed_frames_b: None,
            e_start_share_a: None,
            e_start_share_b: None,
            verdict_d45: verdict,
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
             established 0, not enough runs 0, near zero 0, drift 0, probe 0, paced 3"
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

    /// 16 runs of `row` in `block`, run `r`'s value `base + step * (r % 4)`.
    fn series(block: &str, row: &str, base: f64, step: f64) -> Vec<SampleRecord> {
        (1..=16)
            .map(|r| SampleRecord {
                run: r,
                block: block.into(),
                row: row.into(),
                value_us: Some(base + step * (r % 4) as f64),
                ..SampleRecord::default()
            })
            .collect()
    }

    fn rows_of_builds(
        a: &[SampleRecord],
        b: &[SampleRecord],
        runs: &[RunRecord],
    ) -> Vec<CompareRecord> {
        compare_rows(
            BuildData { runs, samples: a },
            BuildData { runs, samples: b },
            &SlowThresholds::default(),
            &EstablishedRule::default(),
        )
    }

    fn verdict_of(rows: &[CompareRecord], block: &str, row: &str) -> Verdict {
        rows.iter()
            .find(|r| r.block == block && r.row == row)
            .unwrap()
            .verdict
    }

    /// The drift guard (D-45). Block `moved`: its probe 10% slower in B
    /// (meets the rule), two GPU stage rows 10% slower and unchanged, both
    /// `drift`, by parts as by the rule before D-166. Block `nudged`: its
    /// probe 1% slower with a tight interval
    /// (excludes 1, ratio inside the band: does not meet the rule), its
    /// result row 10% slower stays `established`. The printed table counts
    /// `drift 2`, lists the one drifting probe row, and the withheld block
    /// with its probe and the one withheld row meeting the rule. Mutation
    /// run: `drifting_blocks`' filter `meets_rule(r, rule)` replaced by
    /// the interval excluding 1 alone (block `nudged` drifted, its row
    /// became `drift`); restored.
    #[test]
    fn drift_withholds_the_block() {
        let mut a = Vec::new();
        let mut b = Vec::new();
        a.extend(series("moved", "probe_after_gpu_us", 100.0, 1.0));
        b.extend(series("moved", "probe_after_gpu_us", 110.0, 1.1));
        a.extend(series("moved", "sort", 50.0, 0.5));
        b.extend(series("moved", "sort", 55.0, 0.55));
        a.extend(series("moved", "place", 50.0, 0.5));
        b.extend(series("moved", "place", 50.0, 0.5));
        a.extend(series("nudged", "probe_after_gpu_us", 100.0, 0.01));
        b.extend(series("nudged", "probe_after_gpu_us", 101.0, 0.01));
        a.extend(series("nudged", "sort", 50.0, 0.5));
        b.extend(series("nudged", "sort", 55.0, 0.55));
        let rows = rows_of_builds(&a, &b, &[]);
        let nudged = rows
            .iter()
            .find(|r| r.block == "nudged" && r.row == "probe_after_gpu_us")
            .unwrap();
        assert!(nudged.ci_lo.unwrap() > 1.0 && nudged.ratio.unwrap() < 1.02);
        assert_eq!(verdict_of(&rows, "moved", "sort"), Verdict::Drift);
        assert_eq!(verdict_of(&rows, "moved", "place"), Verdict::Drift);
        assert_eq!(verdict_of(&rows, "nudged", "sort"), Verdict::Established);
        let file = CompareFile {
            header: vec![(BY_PARTS_KEY.into(), by_parts_text())],
            rows,
        };
        let lines = report_lines(&file);
        assert_eq!(lines[0], "established: 1 rows");
        assert!(lines[2].ends_with("near zero 0, drift 2, probe 2, paced 0"));
        let m = lines
            .iter()
            .position(|l| l.starts_with("machine drift"))
            .unwrap();
        assert!(lines[m].ends_with(": 1 rows"));
        assert!(lines[m + 1].ends_with("moved :: probe_after_gpu_us"));
        assert_eq!(
            lines[m + 2],
            "withheld for drift (D-45, D-166; not judged): 1 blocks, 2 rows"
        );
        assert_eq!(
            lines[m + 3],
            "  moved: 2 rows withheld, 1 of them meeting the rule; by parts (only GPU-side \
             probes moved)"
        );
        assert!(lines[m + 4].starts_with("    probe ratio 1.1000"));
        assert!(lines[m + 4].ends_with("  probe_after_gpu_us"));
        assert!(lines[m + 5].starts_with("    withheld ratio 1.1000"));
        assert!(lines[m + 5].ends_with("  sort"));
        assert!(lines[m + 6].starts_with("near zero"));
        let mut bytes = Vec::new();
        file.write(&mut bytes).unwrap();
        assert_eq!(CompareFile::read(&bytes[..]).unwrap(), file);
    }

    /// The near-zero guard (D-45), each row 10% slower in B: a row at
    /// 0.5 µs, one at -3 µs in B, and one at exactly the floor in A;
    /// the first two are `near zero`, the third is judged (`established`).
    /// A fraction row (`tick_ratio`, about 0.99) is held only to being
    /// positive and is judged. The table counts `near zero 2` and lists
    /// both with their medians. Mutation run: `!fraction &&` removed from
    /// `is_near_zero` (the `tick_ratio` row became `near zero`); restored.
    #[test]
    fn near_zero_rows_not_judged() {
        let mut a = Vec::new();
        let mut b = Vec::new();
        a.extend(series("blk", "cb_outside_span", 0.5, 0.001));
        b.extend(series("blk", "cb_outside_span", 0.55, 0.0011));
        a.extend(series("blk", "neg", 20.0, 0.1));
        b.extend(series("blk", "neg", -3.0, 0.01));
        a.extend(series("blk", "floor", 1.0, 0.0));
        b.extend(series("blk", "floor", 1.1, 0.0));
        a.extend(series("blk", "tick_ratio", 0.99, 0.001));
        b.extend(series("blk", "tick_ratio", 1.089, 0.0011));
        let rows = rows_of_builds(&a, &b, &[]);
        assert_eq!(
            verdict_of(&rows, "blk", "cb_outside_span"),
            Verdict::NearZero
        );
        assert_eq!(verdict_of(&rows, "blk", "neg"), Verdict::NearZero);
        assert_eq!(verdict_of(&rows, "blk", "floor"), Verdict::Established);
        assert_eq!(verdict_of(&rows, "blk", "tick_ratio"), Verdict::Established);
        let lines = report_lines(&CompareFile {
            header: vec![(NEAR_ZERO_KEY.into(), "1".into())],
            rows,
        });
        assert!(lines[3].ends_with("not enough runs 0, near zero 2, drift 0, probe 0, paced 0"));
        let n = lines
            .iter()
            .position(|l| l.starts_with("near zero"))
            .unwrap();
        assert_eq!(
            lines[n],
            "near zero (D-45; median under 1 us in either build, or not positive; not \
             judged): 2 rows"
        );
        assert!(lines[n + 1].starts_with("  median A 0.50"));
        assert!(lines[n + 1].ends_with("blk :: cb_outside_span"));
        assert!(lines[n + 2].ends_with("blk :: neg"));
    }

    /// The order of the verdicts ([`Verdict`]): in a block whose probes
    /// drift, a near-zero row is `near zero`, a row with 15 runs in B
    /// `not enough runs`, and the rest `drift`; in a paced block whose
    /// probes drift, the rows stay `paced`. Mutation run: the drift pass
    /// of `compare_rows` applied to `near zero` rows too (the near-zero
    /// row became `drift`); restored.
    #[test]
    fn verdict_order() {
        let mut a = Vec::new();
        let mut b = Vec::new();
        for blk in ["b2b", "paced"] {
            a.extend(series(blk, "probe_before_wall_us", 100.0, 1.0));
            b.extend(series(blk, "probe_before_wall_us", 130.0, 1.3));
            a.extend(series(blk, "gpu_cb", 100.0, 1.0));
            b.extend(series(blk, "gpu_cb", 110.0, 1.1));
        }
        a.extend(series("b2b", "cb_outside_span", 0.01, 0.001));
        b.extend(series("b2b", "cb_outside_span", 0.02, 0.001));
        a.extend(series("b2b", "few", 100.0, 1.0));
        b.extend(series("b2b", "few", 110.0, 1.1).into_iter().take(15));
        let runs = runs_with(&[("paced::period_ns", "8333333")]);
        let rows = rows_of_builds(&a, &b, &runs);
        assert_eq!(
            verdict_of(&rows, "b2b", "probe_before_wall_us"),
            Verdict::Probe
        );
        assert_eq!(
            verdict_of(&rows, "b2b", "cb_outside_span"),
            Verdict::NearZero
        );
        assert_eq!(verdict_of(&rows, "b2b", "few"), Verdict::NotEnoughRuns);
        assert_eq!(verdict_of(&rows, "b2b", "gpu_cb"), Verdict::Drift);
        assert_eq!(verdict_of(&rows, "paced", "gpu_cb"), Verdict::Paced);
        assert_eq!(
            verdict_of(&rows, "paced", "probe_before_wall_us"),
            Verdict::Probe
        );
    }

    /// A scratch directory of the system's for one test, empty.
    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("spinext-timing-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Checksums of the samples (D-47) and the export (D-46) on a
    /// hand-made comparison: `compare.tsv`'s header records each build's
    /// `samples.tsv` SHA-256 and size as [`checksum_file`] gives them;
    /// [`check_samples`] says `samples match`, then, after one byte is
    /// appended to B's file, names B's file only; the export writes the
    /// five files and refuses a second time, leaving them as they were.
    /// Mutation run: `check_samples` compared B's recorded values with
    /// A's file (`disk[0]` for both builds); the check said `samples
    /// differ` on the untouched pair; restored.
    #[test]
    fn checksums_and_export() {
        let d = scratch("checksums");
        for (side, base) in [("a", 100.0), ("b", 101.0)] {
            let dir = d.join(side);
            std::fs::create_dir_all(&dir).unwrap();
            let runs = RunsFile {
                header: Vec::new(),
                runs: runs_with(&[]),
            };
            let samples = SamplesFile {
                header: Vec::new(),
                samples: series("blk", "sort", base, 1.0),
            };
            let mut bytes = Vec::new();
            runs.write(&mut bytes).unwrap();
            std::fs::write(dir.join("runs.tsv"), &bytes).unwrap();
            let mut bytes = Vec::new();
            samples.write(&mut bytes).unwrap();
            std::fs::write(dir.join("samples.tsv"), &bytes).unwrap();
            std::fs::write(dir.join("summary.tsv"), "summary\n").unwrap();
            std::fs::write(dir.join("names.local.tsv"), "names\n").unwrap();
        }
        assert!(
            check_samples(&d)
                .unwrap()
                .starts_with("samples not checked")
        );
        let file = summarize_dir(&d).unwrap();
        for side in ["a", "b"] {
            let c = checksum_file(&d.join(side).join("samples.tsv")).unwrap();
            assert_eq!(
                Checksum::from_header(&file.header, &format!("{side}_samples")),
                Some(c)
            );
        }
        assert_eq!(check_samples(&d).unwrap(), "samples match");
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(d.join("b/samples.tsv"))
            .unwrap();
        f.write_all(b"x").unwrap();
        drop(f);
        let line = check_samples(&d).unwrap();
        assert!(
            line.starts_with("samples differ: b/samples.tsv (recorded "),
            "{line}"
        );
        assert!(!line.contains("a/samples.tsv"));

        let dest = d.join("export");
        let written = export(&d, &dest).unwrap();
        assert_eq!(written.len(), 5);
        let mut found: Vec<String> = Vec::new();
        for side in ["", "a", "b"] {
            for e in std::fs::read_dir(dest.join(side)).unwrap() {
                let e = e.unwrap();
                if e.file_type().unwrap().is_file() {
                    found.push(format!("{side}/{}", e.file_name().to_string_lossy()));
                }
            }
        }
        found.sort();
        assert_eq!(
            found,
            [
                "/compare.tsv",
                "a/runs.tsv",
                "a/summary.tsv",
                "b/runs.tsv",
                "b/summary.tsv"
            ]
        );
        let before = std::fs::read(dest.join("compare.tsv")).unwrap();
        assert!(export(&d, &dest).is_err());
        assert_eq!(std::fs::read(dest.join("compare.tsv")).unwrap(), before);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
