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
//!   never used.

use std::path::PathBuf;

use super::CmdResult;
use super::file::TraceFile;
use crate::checksum::Checksum;
use crate::compare::CompareFile;
use crate::tsv::{SampleRecord, SummaryFile};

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
    let _ = (a, b);
    todo!()
}

/// Where to look below a loop: when the first of `rows` (the leading
/// difference) has `items`, a line that names its block as the one to
/// sample with `/usr/bin/sample` on each binary, and the line
/// `spinext-timing symbol-diff BIN_A BIN_B`; else none.
pub fn pointers(rows: &[DiffRow]) -> Vec<String> {
    let _ = rows;
    todo!()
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
    let _ = (a, b, judged);
    todo!()
}

/// A reproduction's line: `BLOCK: frame_cpu traced +T us (A LO to HI, B LO
/// to HI), judged +J us: reproduced`, or `: not reproduced`; signs always,
/// one decimal; a side without its range reads `A range not available`.
pub fn reproduction_line(r: &Reproduction) -> String {
    let _ = r;
    todo!()
}

/// `trace-diff`'s table as a TSV, every row, an absent figure `-`. Its
/// header, after a line that says what the table is: `a_trace_{k}_sha256`
/// and `a_trace_{k}_bytes` for trace `k`, from 1, of side A, the same with
/// `b_` for side B, and with a judged table `judged_sha256` and
/// `judged_bytes`. No path.
pub fn table(rows: &[DiffRow], sources: [&[Checksum]; 2], judged: Option<&Checksum>) -> String {
    let _ = (rows, sources, judged);
    todo!()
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
    let _ = args;
    todo!()
}

/// The subcommand: reads both sides' traces, writes [`table`] to `--out`,
/// gives a line for each of the first `--top` rows (signs always), then
/// [`pointers`], then with `--judged` the reproduction lines.
pub fn command(args: &[String]) -> CmdResult {
    let _ = args;
    todo!()
}
