// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `trace-diff` (design/021 section 8): the rows of two builds' traces
//! side by side, and whether the traced runs reproduce a judged
//! difference. It establishes nothing (OQ-49).
//!
//! - A row is a block, track and path of either side, its figures
//!   [`super::summary`]'s: medians over a run's frames, then over a side's
//!   runs. A path one side lacks in a block both have counts as 0 there; a
//!   block one side lacks has no row.
//! - Rows are in the order of the difference's magnitude, largest first,
//!   equal ones as [`super::summary::summarize`] orders them, A's before
//!   those only B has.
//! - **The reproduction lines.** With `--judged` and three or more traced
//!   runs of a block on each side, the block's difference in the row
//!   `frame_cpu` from the traced runs' own `summary.tsv` is set beside the
//!   judged table's: [`reproduction`]. The root slice's `host_cpu_us` is
//!   never used. A table that is itself a traced comparison's (a row's
//!   verdict is [`Verdict::Traced`]) is refused: nothing in it is judged.

use std::collections::{BTreeMap, BTreeSet};
use std::io::BufReader;
use std::path::{Path, PathBuf};

use super::CmdResult;
use super::file::TraceFile;
use super::summary::{SummaryRow, an_item, summarize};
use crate::checksum::{Checksum, checksum_file};
use crate::compare::{CompareFile, Verdict};
use crate::stats::median;
use crate::tsv::{
    SampleRecord, SamplesFile, SummaryFile, SummaryRecord, TsvError, escape, field, opt_field,
};

/// The row the reproduction lines are read from.
const FRAME_CPU: &str = "frame_cpu";

/// One row of `trace-diff`.
#[derive(Clone, Debug, PartialEq)]
pub struct DiffRow {
    /// The block.
    pub block: String,
    /// The track.
    pub track: String,
    /// The path.
    pub path: String,
    /// Side A's self time a frame, microseconds.
    pub self_a_us: f64,
    /// Side B's.
    pub self_b_us: f64,
    /// B less A.
    pub diff_us: f64,
    /// B over A; `None` when A's is 0.
    pub ratio: Option<f64>,
    /// The path's `items` a frame, B's or, where B has none, A's.
    pub items: Option<f64>,
    /// The difference an item, nanoseconds; `None` without items or with
    /// 0 of them.
    pub diff_ns_an_item: Option<f64>,
}

/// The columns of `trace-diff`'s table, in order.
pub const DIFF_COLUMNS: [&str; 9] = [
    "block",
    "track",
    "path",
    "self_a_us",
    "self_b_us",
    "diff_us",
    "ratio",
    "items",
    "diff_ns_an_item",
];

/// The rows of sides `a` and `b`, a trace a run, as the module says.
pub fn diff(a: &[TraceFile], b: &[TraceFile]) -> Vec<DiffRow> {
    let (a, b) = (summarize(a), summarize(b));
    let blocks = |rows: &[SummaryRow]| -> BTreeSet<String> {
        rows.iter().map(|r| r.block.clone()).collect()
    };
    let (in_a, in_b) = (blocks(&a), blocks(&b));
    let same = |r: &SummaryRow, o: &SummaryRow| {
        (&r.block, &r.track, &r.path) == (&o.block, &o.track, &o.path)
    };
    let of = |ra: Option<&SummaryRow>, rb: Option<&SummaryRow>| {
        let key = rb.or(ra)?;
        let self_us = |r: Option<&SummaryRow>| r.map_or(0.0, |r| r.self_us);
        let (self_a_us, self_b_us) = (self_us(ra), self_us(rb));
        let diff_us = self_b_us - self_a_us;
        let items = rb.and_then(|r| r.items).or(ra.and_then(|r| r.items));
        Some(DiffRow {
            block: key.block.clone(),
            track: key.track.clone(),
            path: key.path.clone(),
            self_a_us,
            self_b_us,
            diff_us,
            ratio: (self_a_us > 0.0).then_some(self_b_us / self_a_us),
            items,
            diff_ns_an_item: an_item(diff_us, items),
        })
    };
    let of_a = a
        .iter()
        .filter(|r| in_b.contains(&r.block))
        .map(|r| of(Some(r), b.iter().find(|o| same(r, o))));
    let only_b = b
        .iter()
        .filter(|r| in_a.contains(&r.block) && !a.iter().any(|o| same(r, o)))
        .map(|r| of(None, Some(r)));
    let mut rows: Vec<DiffRow> = of_a.chain(only_b).flatten().collect();
    // Stable: equal differences stay in the order above.
    rows.sort_by(|x, y| y.diff_us.abs().total_cmp(&x.diff_us.abs()));
    rows
}

/// Where to look below a loop: when the first of `rows` (the leading
/// difference) has `items`, a line that names its block as the one to
/// sample with `/usr/bin/sample` on each binary, and the line
/// `spinext-timing symbol-diff BIN_A BIN_B`; else none.
pub fn pointers(rows: &[DiffRow]) -> Vec<String> {
    match rows.first() {
        Some(r) if r.items.is_some() => vec![
            format!(
                "the leading difference is in a loop: sample each binary with /usr/bin/sample \
                 while it runs {}",
                r.block
            ),
            "spinext-timing symbol-diff BIN_A BIN_B".into(),
        ],
        _ => Vec::new(),
    }
}

/// A directory of traced runs, for the reproduction lines.
#[derive(Clone, Debug, PartialEq)]
pub struct TracedDir {
    /// Its `summary.tsv`.
    pub summary: SummaryFile,
    /// Its `samples.tsv`'s samples; `None` when it has no such file.
    pub samples: Option<Vec<SampleRecord>>,
}

/// A block's traced difference in `frame_cpu` beside the judged one.
#[derive(Clone, Debug, PartialEq)]
pub struct Reproduction {
    /// The block.
    pub block: String,
    /// B less A in the traced runs, microseconds: each side's figure is
    /// its directory's `median_us`, the median of them over several.
    pub traced_us: f64,
    /// The smallest and largest of side A's run medians, over its
    /// directories' samples; `None` when a directory of the side has no
    /// samples file.
    pub range_a: Option<(f64, f64)>,
    /// Side B's.
    pub range_b: Option<(f64, f64)>,
    /// B less A in the judged table.
    pub judged_us: f64,
    /// Whether the traced difference is half the judged one or more, in
    /// its direction; `false` when the judged one is 0.
    pub reproduced: bool,
}

/// The fewest traced runs a side for a reproduction line.
pub const REPRODUCTION_RUNS: u32 = 3;

/// The reproduction of `judged` by the traced runs of sides `a` and `b`:
/// one for each `frame_cpu` row of `judged`, in its order, whose block has
/// that row with [`REPRODUCTION_RUNS`] runs or more on each side (the
/// summaries' `runs`, summed over a side's directories).
pub fn reproduction(a: &[TracedDir], b: &[TracedDir], judged: &CompareFile) -> Vec<Reproduction> {
    let of = |block: &str, dirs: &[TracedDir]| -> Option<(f64, Option<(f64, f64)>)> {
        let rows: Vec<&SummaryRecord> = dirs
            .iter()
            .flat_map(|d| &d.summary.rows)
            .filter(|r| r.block == block && r.row == FRAME_CPU)
            .collect();
        if rows.iter().map(|r| r.runs).sum::<u32>() < REPRODUCTION_RUNS {
            return None;
        }
        let medians: Vec<f64> = rows.iter().map(|r| r.median_us).collect();
        Some((median(&medians)?, range(block, dirs)))
    };
    judged
        .rows
        .iter()
        .filter(|r| r.row == FRAME_CPU)
        .filter_map(|r| {
            let (us_a, range_a) = of(&r.block, a)?;
            let (us_b, range_b) = of(&r.block, b)?;
            let (traced_us, judged_us) = (us_b - us_a, r.median_b - r.median_a);
            Some(Reproduction {
                block: r.block.clone(),
                traced_us,
                range_a,
                range_b,
                judged_us,
                reproduced: judged_us != 0.0 && traced_us / judged_us >= 0.5,
            })
        })
        .collect()
}

/// The smallest and largest run median of `block`'s `frame_cpu` over the
/// samples of `dirs`; `None` when one has no samples file.
fn range(block: &str, dirs: &[TracedDir]) -> Option<(f64, f64)> {
    let mut medians: Vec<f64> = Vec::new();
    for d in dirs {
        let mut runs: BTreeMap<u32, Vec<f64>> = BTreeMap::new();
        for s in d.samples.as_ref()? {
            if s.block == block && s.row == FRAME_CPU {
                runs.entry(s.run).or_default().extend(s.value_us);
            }
        }
        medians.extend(runs.values().filter_map(|v| median(v)));
    }
    medians.sort_by(f64::total_cmp);
    Some((*medians.first()?, *medians.last()?))
}

/// A reproduction's line: `BLOCK: frame_cpu traced +T us (A LO to HI, B LO
/// to HI), judged +J us: reproduced`, or `: not reproduced`; signs always,
/// one decimal; a side without its range reads `A range not available`.
pub fn reproduction_line(r: &Reproduction) -> String {
    let side = |name: &str, range: Option<(f64, f64)>| match range {
        Some((lo, hi)) => format!("{name} {lo:.1} to {hi:.1}"),
        None => format!("{name} range not available"),
    };
    format!(
        "{}: {FRAME_CPU} traced {:+.1} us ({}, {}), judged {:+.1} us: {}",
        r.block,
        r.traced_us,
        side("A", r.range_a),
        side("B", r.range_b),
        r.judged_us,
        if r.reproduced {
            "reproduced"
        } else {
            "not reproduced"
        }
    )
}

/// `trace-diff`'s table as a TSV, every row, an absent figure `-`. Its
/// header, after a line that says what the table is: `a_trace_{k}_sha256`
/// and `a_trace_{k}_bytes` for trace `k`, from 1, of side A, the same with
/// `b_` for side B, and with a judged table `judged_sha256` and
/// `judged_bytes`. No path.
pub fn table(rows: &[DiffRow], sources: [&[Checksum]; 2], judged: Option<&Checksum>) -> String {
    let mut header = vec![(
        String::new(),
        "spinext-timing trace-diff: one row per block, track and path of two builds' traced runs \
         (design/021); self times a frame in microseconds, B less A, largest difference first; \
         establishes nothing"
            .into(),
    )];
    for (side, sums) in ["a", "b"].into_iter().zip(sources) {
        for (k, c) in sums.iter().enumerate() {
            header.extend(c.header_pairs(&format!("{side}_trace_{}", k + 1)));
        }
    }
    if let Some(c) = judged {
        header.extend(c.header_pairs("judged"));
    }
    let rows: Vec<Vec<String>> = rows
        .iter()
        .map(|r| {
            vec![
                escape(&r.block),
                escape(&r.track),
                escape(&r.path),
                field(r.self_a_us),
                field(r.self_b_us),
                field(r.diff_us),
                opt_field(&r.ratio),
                opt_field(&r.items),
                opt_field(&r.diff_ns_an_item),
            ]
        })
        .collect();
    super::table_text(&header, &DIFF_COLUMNS, &rows)
}

/// The rows printed without `--top`.
pub const DEFAULT_TOP: usize = 20;

/// `trace-diff`'s arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffArgs {
    /// `--a DIR...`: side A's directories, every argument up to the next
    /// option.
    pub a: Vec<PathBuf>,
    /// `--b DIR...`: side B's.
    pub b: Vec<PathBuf>,
    /// `--judged COMPARE.TSV`.
    pub judged: Option<PathBuf>,
    /// `--top N`: the rows printed, 1 or more ([`DEFAULT_TOP`]); `--out`'s
    /// table holds every row.
    pub top: usize,
    /// `--out TSV`.
    pub out: Option<PathBuf>,
}

/// Parses `trace-diff`'s arguments (those after it); both sides are
/// required.
pub fn parse_args(args: &[String]) -> Result<DiffArgs, String> {
    let mut a = DiffArgs {
        a: Vec::new(),
        b: Vec::new(),
        judged: None,
        top: DEFAULT_TOP,
        out: None,
    };
    let mut side: Option<&mut Vec<PathBuf>> = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--a" => side = Some(&mut a.a),
            "--b" => side = Some(&mut a.b),
            "--judged" => (a.judged, side) = (Some(value()?.into()), None),
            "--out" => (a.out, side) = (Some(value()?.into()), None),
            "--top" => {
                let v = value()?;
                let n = v.parse().ok().filter(|&n| n > 0);
                a.top = n.ok_or_else(|| format!("--top: {v:?} (1 or more)"))?;
                side = None;
            }
            dir => match &mut side {
                Some(s) if !dir.starts_with("--") => s.push(dir.into()),
                _ => return Err(format!("unknown argument {dir:?}")),
            },
        }
    }
    if a.a.is_empty() || a.b.is_empty() {
        return Err("--a and --b each need a directory of traced runs".into());
    }
    Ok(a)
}

/// The subcommand: reads both sides' traces, writes [`table`] to `--out`,
/// gives a line for each of the first `--top` rows (signs always), then
/// [`pointers`], then with `--judged` the reproduction lines. A judged
/// table that is a traced comparison's is an error, before anything is
/// written.
pub fn command(args: &[String]) -> CmdResult {
    let args = parse_args(args).map_err(super::bad_arguments)?;
    run(&args).map_err(super::failed)
}

fn run(args: &DiffArgs) -> Result<Vec<String>, String> {
    let (a, sums_a) = super::read_traces(&args.a)?;
    let (b, sums_b) = super::read_traces(&args.b)?;
    let rows = diff(&a, &b);
    let judged = match &args.judged {
        Some(path) => {
            let file = read(path, CompareFile::read)?
                .ok_or_else(|| format!("{}: not there", path.display()))?;
            if file.rows.iter().any(|r| r.verdict == Verdict::Traced) {
                return Err(format!(
                    "{}: a traced comparison, which judges nothing; --judged takes one of runs \
                     without a trace",
                    path.display()
                ));
            }
            Some((file, checksum_file(path)?))
        }
        None => None,
    };
    if let Some(out) = &args.out {
        let sum = judged.as_ref().map(|(_, c)| c);
        super::write_out(out, &table(&rows, [&sums_a, &sums_b], sum))?;
    }
    let mut lines: Vec<String> = rows.iter().take(args.top).map(row_line).collect();
    lines.extend(pointers(&rows));
    if let Some((judged, _)) = &judged {
        let side = |dirs: &[PathBuf]| dirs.iter().map(|d| traced_dir(d)).collect();
        let (a, b): (Result<Vec<_>, _>, Result<Vec<_>, _>) = (side(&args.a), side(&args.b));
        lines.extend(reproduction(&a?, &b?, judged).iter().map(reproduction_line));
    }
    Ok(lines)
}

/// A row as printed: the difference first, signs always.
fn row_line(r: &DiffRow) -> String {
    let mut line = format!(
        "{:+.1} us  {} {} {}: self A {:.1}, B {:.1}",
        r.diff_us, r.block, r.track, r.path, r.self_a_us, r.self_b_us
    );
    if let Some(x) = r.ratio {
        line.push_str(&format!(", ratio {x:.3}"));
    }
    if let Some(n) = r.items {
        line.push_str(&format!(", items {n}"));
    }
    if let Some(ns) = r.diff_ns_an_item {
        line.push_str(&format!(", {ns:+.1} ns an item"));
    }
    line
}

/// The file `path` read by `read`; `None` when it is not there.
fn read<T>(
    path: &Path,
    read: impl FnOnce(BufReader<std::fs::File>) -> Result<T, TsvError>,
) -> Result<Option<T>, String> {
    let err = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    match std::fs::File::open(path) {
        Ok(f) => read(BufReader::new(f)).map(Some).map_err(|e| err(&e)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(err(&e)),
    }
}

fn traced_dir(dir: &Path) -> Result<TracedDir, String> {
    let summary = dir.join("summary.tsv");
    Ok(TracedDir {
        summary: read(&summary, SummaryFile::read)?
            .ok_or_else(|| format!("{}: not there", summary.display()))?,
        samples: read(&dir.join("samples.tsv"), SamplesFile::read)?.map(|f| f.samples),
    })
}
