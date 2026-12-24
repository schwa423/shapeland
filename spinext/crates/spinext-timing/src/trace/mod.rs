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
//! - [`clocks`], the GPU's clock on Mach host time.
//! - [`mod@file`], the trace file, its writer and its reader.
//! - [`gpu`], a frame's GPU work as slices.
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

use crate::checksum::{Checksum, checksum_reader};

pub mod clocks;
pub mod cost;
pub mod diff;
pub mod file;
pub mod gpu;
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

/// The events a thread's buffer holds by default (`--trace-events`): 2^16,
/// about 16 MB at an event's 248 bytes (D-106).
pub const TRACE_EVENTS: usize = 1 << 16;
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

/// An error of a subcommand's arguments: status 2.
fn bad_arguments(e: String) -> (u8, String) {
    (2, e)
}

/// Another error of a subcommand: status 1.
fn failed(e: String) -> (u8, String) {
    (1, e)
}

/// The traces `inputs` name ([`trace_paths`]), in order, with each file's
/// checksum.
fn read_traces(inputs: &[PathBuf]) -> Result<(Vec<file::TraceFile>, Vec<Checksum>), String> {
    let (mut traces, mut sums) = (Vec::new(), Vec::new());
    for input in inputs {
        for path in trace_paths(input)? {
            let err = |e: String| format!("{}: {e}", path.display());
            let bytes = std::fs::read(&path).map_err(|e| err(e.to_string()))?;
            sums.push(checksum_reader(&bytes[..]).map_err(|e| err(e.to_string()))?);
            let text = std::str::from_utf8(&bytes).map_err(|e| err(e.to_string()))?;
            traces.push(file::TraceFile::read(text).map_err(err)?);
        }
    }
    Ok((traces, sums))
}

/// Writes `text` to `out`.
fn write_out(out: &Path, text: &str) -> Result<(), String> {
    std::fs::write(out, text).map_err(|e| format!("{}: {e}", out.display()))
}

/// A table as text ([`crate::tsv::write_table`]).
fn table_text(header: &[(String, String)], columns: &[&str], rows: &[Vec<String>]) -> String {
    let mut bytes = Vec::new();
    crate::tsv::write_table(&mut bytes, header, columns, rows).expect("a Vec takes every write");
    String::from_utf8(bytes).expect("a table is UTF-8")
}

/// The trace files a `trace-summary` or `trace-diff` input names: a file
/// itself; a directory's `run-N.trace.json` files by `N`. An error for a
/// path that is neither, or a directory with none.
pub fn trace_paths(input: &Path) -> Result<Vec<PathBuf>, String> {
    let err = |e: &dyn std::fmt::Display| format!("{}: {e}", input.display());
    if !std::fs::metadata(input).map_err(|e| err(&e))?.is_dir() {
        return Ok(vec![input.into()]);
    }
    let mut runs: Vec<(u32, PathBuf)> = Vec::new();
    for e in std::fs::read_dir(input).map_err(|e| err(&e))? {
        let path = e.map_err(|e| err(&e))?.path();
        let run = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_prefix("run-")?.strip_suffix(".trace.json"))
            .and_then(|n| n.parse().ok());
        if let Some(run) = run {
            runs.push((run, path));
        }
    }
    if runs.is_empty() {
        return Err(err(&"no run-N.trace.json"));
    }
    runs.sort();
    Ok(runs.into_iter().map(|(_, p)| p).collect())
}
