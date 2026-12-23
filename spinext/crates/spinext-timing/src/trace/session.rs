// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A traced run's session on the measuring thread (design/021 sections 3
//! and 7): started before its first block, recording around each timed
//! frame only, drained after each block's last probe; and what the run
//! says of it in `runs.tsv`.

use std::path::Path;

use spinext_trace::Session;

use super::clocks::{GpuClock, Pair};
use super::file::{Block, Meta, TraceFile, Track};
use super::gpu::{self, FLUSH_TID, FLUSH_TRACK, STAGE_TID};
use super::mapping::Mapping;
use super::{TraceMode, trace_file_name, write_out};
use crate::checksum::{Checksum, checksum_file};
use crate::tsv::RunRecord;
use crate::workloads::Params;

/// The flag a run with `--trace` or `--trace-discard` gains.
pub const TRACED_FLAG: &str = "traced";
/// The item it gains ([`trace_item`]).
pub const TRACE_ITEM: &str = "trace";

/// A run's session and what its blocks recorded.
#[derive(Debug)]
pub struct Tracer {
    session: Session,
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
    /// [`TraceMode::Off`]. An error when another session lives or
    /// the clocks cannot be read.
    pub fn start(params: &Params) -> Result<Option<Tracer>, String> {
        if params.trace == TraceMode::Off {
            return Ok(None);
        }
        let session = Session::start(params.trace_events).map_err(|e| e.to_string())?;
        Session::name_thread(super::file::MEASURE);
        Ok(Some(Tracer {
            session,
            mapping: Mapping::read()?,
            blocks: Vec::new(),
            events: 0,
            dropped: 0,
        }))
    }

    /// Turns recording on before a timed frame's root slice, off after it.
    pub fn record(&self, on: bool) {
        self.session.record(on);
    }

    /// Takes a reading of the CPU's and the GPU's clocks, `None` when it
    /// was of no use: the session's first before its first block's first
    /// frame, then one after each block's last frame, before
    /// [`end_block`](Tracer::end_block).
    pub fn clocks(&mut self, pair: Option<Pair>) {
        let _ = pair;
        todo!("t7")
    }

    /// Keeps the GPU work of a traced frame, whose slices the block's end
    /// places ([`gpu::slices_by`]) by the clock through the session's first
    /// reading and the one taken last ([`GpuClock::between`]), or without a
    /// clock when either was of no use.
    pub fn gpu_work(&self, work: gpu::Work) {
        let _ = work;
        todo!("t7")
    }

    /// The clock the last block ended was placed by.
    pub fn clock(&self) -> Option<GpuClock> {
        todo!("t7")
    }

    /// Drains the session into the block `name`, after its last probe.
    pub fn end_block(&mut self, name: &str) {
        let d = self.session.drain();
        self.events +=
            (d.counters.len() + d.tracks.iter().map(|t| t.slices.len()).sum::<usize>()) as u64;
        self.dropped += d.dropped;
        self.blocks.push(Block::of(name, &d));
    }
}

impl Tracer {
    /// Ends the session of the directory `out`'s run `run`: with
    /// [`TraceMode::Write`], writes its trace file, whose metadata names
    /// `build` and `params`, the run's items. Returns the run's `trace`
    /// item. An error, and no file, when more flushes ran at once than
    /// their tracks have `tid`s ([`FLUSH_TID`]).
    pub fn finish(
        self,
        out: &Path,
        run: u32,
        build: &str,
        params: String,
        mode: TraceMode,
    ) -> Result<String, String> {
        let (events, dropped) = (self.events, self.dropped);
        if mode != TraceMode::Write {
            return Ok(trace_item(events, dropped, None));
        }
        for b in &self.blocks {
            let past = |t: &Track| t.name == FLUSH_TRACK.0 && t.tid >= STAGE_TID;
            if b.tracks.iter().any(past) {
                return Err(format!(
                    "the trace of the block {} has more than {} flushes on the GPU at once, \
                     and no track for the next",
                    b.name,
                    STAGE_TID - FLUSH_TID
                ));
            }
        }
        let file = TraceFile {
            meta: Meta {
                build: build.into(),
                clock_slack_ns: self.mapping.slack_ns,
                gpu_clock_error_ns: None,
                dropped,
                params,
            },
            blocks: self.blocks,
        };
        let path = out.join(trace_file_name(run));
        write_out(&path, &file.write())?;
        Ok(trace_item(events, dropped, Some(&checksum_file(&path)?)))
    }
}

/// The `trace` item: `events N dropped N`, and with a file its checksum,
/// ` bytes N sha256 HEX` (`-` where there is no hash). Never a path.
pub fn trace_item(events: u64, dropped: u64, file: Option<&Checksum>) -> String {
    let mut item = format!("events {events} dropped {dropped}");
    if let Some(c) = file {
        let sha = c.sha256.as_deref().unwrap_or("-");
        item.push_str(&format!(" bytes {} sha256 {sha}", c.bytes));
    }
    item
}

/// Whether `run`'s flags hold [`TRACED_FLAG`], a word of them.
pub fn is_traced(run: &RunRecord) -> bool {
    run.flags.split(' ').any(|f| f == TRACED_FLAG)
}

/// Refuses a run that is `traced` or not into a directory with an
/// `earlier` run that differs from it in that (design/021 section 7,
/// "Directories"): an error that names the flag. A run is checked before
/// its first block.
pub fn check_directory(earlier: &[RunRecord], traced: bool) -> Result<(), String> {
    match earlier.iter().find(|r| is_traced(r) != traced) {
        None => Ok(()),
        Some(r) => Err(format!(
            "the directory's run {} is {}flagged {TRACED_FLAG} and this one would {}be: a \
             directory holds only traced runs or none (--trace, --trace-discard)",
            r.run,
            if traced { "not " } else { "" },
            if traced { "" } else { "not " },
        )),
    }
}
