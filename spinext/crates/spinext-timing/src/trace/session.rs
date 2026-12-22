// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A traced run's session on the measuring thread (design/021 sections 3
//! and 7): started before its first block, recording around each timed
//! frame only, drained after each block's last probe; and what the run
//! says of it in `runs.tsv`.

use super::file::Block;
use super::mapping::Mapping;
use crate::checksum::Checksum;
use crate::tsv::RunRecord;
use crate::workloads::Params;

/// The flag a run with `--trace` or `--trace-discard` gains.
pub const TRACED_FLAG: &str = "traced";
/// The item it gains ([`trace_item`]).
pub const TRACE_ITEM: &str = "trace";

/// A run's session and what its blocks recorded.
#[derive(Debug)]
pub struct Tracer {
    session: spinext_trace::Session,
    /// The clock's mapping, read at the start.
    pub mapping: Mapping,
    /// The blocks drained, in the order run.
    pub blocks: Vec<Block>,
    /// Events (slices and counters' values) drained.
    pub events: u64,
    /// Events dropped.
    pub dropped: u64,
}

impl Tracer {
    /// The tracer of a run with `params`, on the measuring thread, named
    /// [`super::file::MEASURE`]; `None`, and no session, with
    /// [`super::TraceMode::Off`]. An error when another session lives or
    /// the clocks cannot be read.
    pub fn start(params: &Params) -> Result<Option<Tracer>, String> {
        if params.trace == super::TraceMode::Off {
            return Ok(None);
        }
        todo!()
    }

    /// Turns recording on before a timed frame's root slice, off after it.
    pub fn record(&self, on: bool) {
        self.session.record(on);
    }

    /// Drains the session into the block `name`, after its last probe.
    pub fn end_block(&mut self, name: &str) {
        let _ = name;
        todo!()
    }
}

/// The `trace` item: `events N dropped N`, and with a file its checksum,
/// ` bytes N sha256 HEX` (`-` where there is no hash). Never a path.
pub fn trace_item(events: u64, dropped: u64, file: Option<&Checksum>) -> String {
    let _ = (events, dropped, file);
    todo!()
}

/// Whether `run`'s flags hold [`TRACED_FLAG`], a word of them.
pub fn is_traced(run: &RunRecord) -> bool {
    let _ = run;
    todo!()
}

/// Refuses a run that is `traced` or not into a directory with an
/// `earlier` run that differs from it in that (design/021 section 7,
/// "Directories"): an error that names the flag. A run is checked before
/// its first block.
pub fn check_directory(earlier: &[RunRecord], traced: bool) -> Result<(), String> {
    let _ = (earlier, traced);
    todo!()
}
