// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A traced run's session on the measuring thread (design/021 sections 3
//! and 7): started before its first block, recording around each timed
//! frame only, drained after each block's last probe; and what the run
//! says of it in `runs.tsv`.

use std::cell::RefCell;
use std::path::Path;

use spinext_trace::{Session, track_slice};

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
    /// The session's first reading of both clocks, once taken; `Some(None)`
    /// when it was of no use.
    first: Option<Option<Pair>>,
    /// The reading taken last since the last block's end.
    last: Option<Pair>,
    /// The clock each block drained was placed by.
    placed: Vec<Option<GpuClock>>,
    /// The GPU work of the frames traced since the last block's end.
    work: RefCell<Vec<gpu::Work>>,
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
            first: None,
            last: None,
            placed: Vec::new(),
            work: RefCell::default(),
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
        match self.first {
            None => self.first = Some(pair),
            Some(_) => self.last = pair,
        }
    }

    /// Keeps the GPU work of a traced frame, whose slices the block's end
    /// places ([`gpu::slices_by`]) by the clock through the session's first
    /// reading and the one taken last ([`GpuClock::between`]), or without a
    /// clock when either was of no use.
    pub fn gpu_work(&self, work: gpu::Work) {
        self.work.borrow_mut().push(work);
    }

    /// The clock the last block ended was placed by.
    pub fn clock(&self) -> Option<GpuClock> {
        self.placed.last().copied().flatten()
    }

    /// Drains the session into the block `name`, after its last probe, and
    /// places the GPU work of its frames. That work's slices are recorded
    /// into the buffer the first drain emptied, so they take no room from
    /// the frames' own.
    pub fn end_block(&mut self, name: &str) {
        let mut d = self.session.drain();
        let pairs = self.first.flatten().zip(self.last.take());
        let clock = pairs.and_then(|(first, last)| GpuClock::between(first, last));
        self.session.record(true);
        for w in self.work.get_mut().drain(..) {
            let clock = clock.as_ref();
            for s in gpu::slices_by(w.render.as_ref(), &w.flushes, &self.mapping, clock) {
                track_slice(s.track, s.name, s.start_ns, s.dur_ns, &s.args);
            }
        }
        self.session.record(false);
        self.placed.push(clock);
        let gpu = self.session.drain();
        d.tracks.extend(gpu.tracks);
        d.dropped += gpu.dropped;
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
        // `None` as soon as one block had no clock.
        let errors: Option<Vec<u64>> = self
            .placed
            .iter()
            .map(|c| c.map(|c| c.error_ns()))
            .collect();
        let file = TraceFile {
            meta: Meta {
                build: build.into(),
                clock_slack_ns: self.mapping.slack_ns,
                gpu_clock_error_ns: errors.and_then(|e| e.into_iter().max()),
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
