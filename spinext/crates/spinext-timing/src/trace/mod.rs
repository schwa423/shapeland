// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Nested-slice tracing of the frame loop (design/021): what a traced
//! `run` records and writes, and the subcommands that read it. The
//! recorder is the crate `spinext-trace`; the names are in
//! `spinext/TRACE.md`.
//!
//! ```text
//! spinext-timing run --out DIR --blocks UNIT --trace [--trace-events N]
//! spinext-timing trace-summary DIR|FILE... [--out TSV]
//! spinext-timing trace-diff --a DIR... --b DIR... [--judged COMPARE.TSV]
//!     [--top N] [--out TSV]
//! spinext-timing symbol-diff BIN_A BIN_B
//! spinext-timing trace-cost
//! ```
//!
//! - [`mapping`], the recorder's clock on Mach host time.
//! - [`file`], the trace file, its writer and its reader.
//! - [`session`], a traced run's session and blocks, on the measuring
//!   thread; the run's `trace` item and the directory's refusal.
//! - [`summary`], `trace-summary`.
//! - [`diff`], `trace-diff` and its reproduction line.
//! - [`symbols`], `symbol-diff`, with the rule on mangled names.
//! - [`cost`], `trace-cost`.
//! - [`names`], the scan that holds the sites to `TRACE.md`.
//!
//! Every host: nothing here needs macOS but the mapping's reads and what
//! runs `nm`.

use std::path::{Path, PathBuf};

pub mod cost;
pub mod diff;
pub mod file;
pub mod mapping;
pub mod names;
pub mod session;
pub mod summary;
pub mod symbols;

#[cfg(test)]
pub(crate) mod tests;

/// What a run does with a trace (`run`'s options).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TraceMode {
    /// Neither option: nothing is recorded, no session is started.
    #[default]
    Off,
    /// `--trace`: `DIR/run-N.trace.json` is written, `N` the run's number.
    Write,
    /// `--trace-discard`: recorded and drained as with `--trace`, and
    /// nothing written.
    Discard,
}

/// The events a thread's buffer holds by default (`--trace-events`).
pub const TRACE_EVENTS: usize = 1 << 18;
/// The most `--trace-events` takes.
pub const MAX_TRACE_EVENTS: usize = 1 << 24;

/// The name of run `run`'s trace file in its directory.
///
/// ```
/// assert_eq!(spinext_timing::trace::trace_file_name(3), "run-3.trace.json");
/// ```
pub fn trace_file_name(run: u32) -> String {
    format!("run-{run}.trace.json")
}

/// What a subcommand gives: the lines it prints, or its exit status and
/// message (2 for bad arguments, 1 for another error).
pub type CmdResult = Result<Vec<String>, (u8, String)>;

/// The trace files a `trace-summary` or `trace-diff` input names: a file
/// itself; a directory's `run-N.trace.json` files by `N`. An error for a
/// path that is neither, or a directory with none.
pub fn trace_paths(input: &Path) -> Result<Vec<PathBuf>, String> {
    let _ = input;
    todo!()
}
