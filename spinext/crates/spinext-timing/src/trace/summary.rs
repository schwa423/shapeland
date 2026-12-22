// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `trace-summary` (design/021 section 8): a row per block, track and
//! path of one or more traced runs.
//!
//! - **Nesting** is read from the times, in the file's order: a slice is
//!   the child of the last slice before it on its track that started no
//!   later than it and ends after its start. A slice's **path** is its
//!   ancestors' names and its own joined by `/`; its **self time** is its
//!   duration less its children's.
//! - **Frames** are a block's root slices `frame` on its track `measure`;
//!   a slice of any track belongs to the frame its start lies in, and one
//!   in no frame is in no row.
//! - Per frame, a path's inclusive time, self time and `items` are the
//!   sums over its slices in that frame, 0 where it has none. A run's
//!   figure is the median over its frames ([`crate::stats::median`]),
//!   several runs' the median of the runs' medians. A run without the
//!   block is not counted.
//! - Slices a frame are the path's slices over the block's frames, both
//!   summed over the runs: a mean, so that a block's rows add up to its
//!   slices a frame.
//! - Rows are in the order the traces first show their block, track and
//!   path.

use std::path::PathBuf;

use super::CmdResult;
use super::cost::Cost;
use super::file::TraceFile;
use crate::checksum::Checksum;

/// One row of `trace-summary`.
#[derive(Clone, Debug, PartialEq)]
pub struct SummaryRow {
    /// The block.
    pub block: String,
    /// The track.
    pub track: String,
    /// The path.
    pub path: String,
    /// The block's frames, over the runs.
    pub frames: u64,
    /// The path's slices a frame.
    pub slices_a_frame: f64,
    /// Its inclusive time a frame, microseconds.
    pub inclusive_us: f64,
    /// Its self time a frame, microseconds.
    pub self_us: f64,
    /// Its `items` a frame; `None` when no slice of it carries them.
    pub items: Option<f64>,
    /// Its inclusive time an item, nanoseconds; `None` without items or
    /// with 0 of them.
    pub ns_an_item: Option<f64>,
}

/// The columns of `trace-summary`'s table, in order.
pub const SUMMARY_COLUMNS: [&str; 9] = [
    "block",
    "track",
    "path",
    "frames",
    "slices_a_frame",
    "inclusive_us",
    "self_us",
    "items",
    "ns_an_item",
];

/// The rows of `runs`, as the module says.
pub fn summarize(runs: &[TraceFile]) -> Vec<SummaryRow> {
    let _ = runs;
    todo!()
}

/// `trace-summary`'s table as a TSV ([`crate::tsv::write_table`]), an
/// absent figure `-`. Its header, after a line that says what the table
/// is: for trace `k` (from 1) of `sources`, `trace_{k}_sha256` and
/// `trace_{k}_bytes` ([`Checksum::header_pairs`]), and with `cost`,
/// `slice_ns` and `site_ns` ([`Cost`]). No path.
pub fn table(rows: &[SummaryRow], sources: &[Checksum], cost: Option<Cost>) -> String {
    let _ = (rows, sources, cost);
    todo!()
}

/// What `trace-summary` prints: for each block, `BLOCK: F frames, S slices
/// a frame` (over all its tracks, two decimals), then a line per row.
pub fn lines(rows: &[SummaryRow]) -> Vec<String> {
    let _ = rows;
    todo!()
}

/// `trace-summary`'s arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummaryArgs {
    /// Directories and trace files, one or more.
    pub inputs: Vec<PathBuf>,
    /// `--out TSV`.
    pub out: Option<PathBuf>,
}

/// Parses `trace-summary`'s arguments (those after it).
pub fn parse_args(args: &[String]) -> Result<SummaryArgs, String> {
    let _ = args;
    todo!()
}

/// The subcommand: reads the inputs' trace files ([`super::trace_paths`]),
/// writes [`table`] to `--out`, gives [`lines`].
pub fn command(args: &[String]) -> CmdResult {
    let _ = args;
    todo!()
}
