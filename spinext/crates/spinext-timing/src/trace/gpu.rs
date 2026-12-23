// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A frame's GPU work as slices (design/021 sections 3 to 5): its render's
//! command buffer, the flushes committed in command buffers of their own,
//! and the render's four stages, each on a track that is no thread.
//!
//! - A **command buffer** runs from its GPU start to its GPU end, host
//!   seconds, placed on the recorder's clock by [`Mapping::at`].
//! - The **stages** have GPU ticks alone (OQ-48). Stage `i` runs from
//!   marker `i`'s end to marker `i + 1`'s start, both placed by the GPU's
//!   clock, a [`GpuClock`] read around the block. The markers are the first
//!   pass's, so a render of several passes has no stage slice. What of a
//!   stage lies outside its command buffer, at either end, is cut off, and
//!   the stage carries the time cut off, microseconds, as `clamped`; one
//!   that lies wholly outside is written at the buffer's nearer end with no
//!   duration, all of it cut off.
//! - **Without a GPU clock** a tick is read as a nanosecond and the last
//!   marker's end `e` as the command buffer's: stage `i` starts at the
//!   buffer's end less (`e` less marker `i`'s end), and is cut as above, at
//!   the buffer's start alone.
//!
//! Every host: the times come as plain numbers.

use spinext_trace::{Track, Value};

use super::clocks::GpuClock;
use super::mapping::Mapping;

#[cfg(test)]
mod tests;

/// The renders' command buffers.
pub const FRAME_TRACK: Track = Track("gpu frame cb");
/// The flushes' own command buffers.
pub const FLUSH_TRACK: Track = Track("gpu flush cb");
/// The renders' stages.
pub const STAGE_TRACK: Track = Track("gpu stages");
/// [`FRAME_TRACK`]'s `tid` in the file.
pub const FRAME_TID: u32 = 101;
/// [`FLUSH_TRACK`]'s first `tid`: a flush that overlaps the one before it
/// takes the next, up to the one before [`STAGE_TID`]; the write of a
/// trace with more flushes at once is an error.
pub const FLUSH_TID: u32 = 102;
/// [`STAGE_TRACK`]'s `tid`.
pub const STAGE_TID: u32 = 111;
/// The slices of [`FRAME_TRACK`] and [`FLUSH_TRACK`].
pub const FRAME_CB: &str = "frame_cb";
/// See [`FRAME_CB`].
pub const FLUSH_CB: &str = "flush_cb";
/// The stages' slices, in order.
pub const STAGES: [&str; 4] = ["place", "sort", "segment", "composite"];
/// The renderer's CPU slice whose `value` a GPU slice's flow starts at.
pub const SUBMIT: &str = "submit";
/// The category of a flow's two events.
pub const FLOW_CAT: &str = "flow";
/// The name of a flow's two events.
pub const FLOW_NAME: &str = "commit";

/// Each marker's start and end, GPU ticks; `None` where a sample failed.
pub type Marks = [[Option<u64>; 2]; 5];

/// One render's command buffer.
#[derive(Clone, Debug, PartialEq)]
pub struct Render {
    /// Its timeline value.
    pub value: u64,
    /// The render's keys.
    pub keys: u32,
    /// The render's passes.
    pub passes: u32,
    /// `GPUStartTime`, host seconds.
    pub gpu_start: f64,
    /// `GPUEndTime`, host seconds.
    pub gpu_end: f64,
    /// The first pass's markers, of a sampled render.
    pub marks: Option<Marks>,
}

/// One flush's own command buffer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flush {
    /// Its timeline value.
    pub value: u64,
    /// Whether it was an early flush.
    pub early: bool,
    /// `GPUStartTime`, host seconds.
    pub gpu_start: f64,
    /// `GPUEndTime`, host seconds.
    pub gpu_end: f64,
}

/// A slice of GPU work, on the recorder's clock.
#[derive(Clone, Debug, PartialEq)]
pub struct GpuSlice {
    /// Its track.
    pub track: Track,
    /// Its name.
    pub name: &'static str,
    /// Its start, nanoseconds.
    pub start_ns: u64,
    /// Its duration, nanoseconds.
    pub dur_ns: u64,
    /// Its arguments.
    pub args: Vec<(&'static str, Value)>,
}

/// A frame's GPU work, as a traced frame hands it to the host.
#[derive(Clone, Debug, PartialEq)]
pub struct Work {
    /// Its render's command buffer, when one was recorded.
    pub render: Option<Render>,
    /// Its flushes' own command buffers, oldest first.
    pub flushes: Vec<Flush>,
}

/// The slices of a frame's GPU work: the `render`'s command buffer and,
/// where the module says so, its stages, placed without a GPU clock, and a
/// slice a flush of `flushes`, in their order.
pub fn slices(render: Option<&Render>, flushes: &[Flush], m: &Mapping) -> Vec<GpuSlice> {
    slices_by(render, flushes, m, None)
}

/// [`slices`], with the stages where `clock` puts their markers, when there
/// is one: stage `i` from marker `i`'s end to marker `i + 1`'s start, each
/// mapped by [`GpuClock::host_ns`]. What of a stage lies before its command
/// buffer's slice or after it is cut off, `clamped` the time cut at both
/// ends together; a stage wholly before it is at the slice's start and one
/// wholly after it at its end, with no duration. `cb_outside_span_us` is
/// the command buffer's time less the markers' span, both on host time.
/// Without a clock, [`slices`].
pub fn slices_by(
    render: Option<&Render>,
    flushes: &[Flush],
    m: &Mapping,
    clock: Option<&GpuClock>,
) -> Vec<GpuSlice> {
    let mut out = Vec::with_capacity(flushes.len() + 1 + STAGES.len());
    if let Some(r) = render {
        let cb = command_buffer(
            (FRAME_TRACK, FRAME_CB),
            (r.gpu_start, r.gpu_end),
            vec![
                ("value", Value::U64(r.value)),
                ("keys", Value::U64(r.keys.into())),
                ("passes", Value::U64(r.passes.into())),
            ],
            m,
        );
        let (start, end) = (cb.start_ns, cb.start_ns + cb.dur_ns);
        out.push(cb);
        let marks = r.marks.as_ref().filter(|_| r.passes == 1);
        if let Some(ticks) = marks.and_then(whole) {
            let cb_us = (r.gpu_end - r.gpu_start) * 1e6;
            out.extend(match clock {
                Some(c) => {
                    let at = |t| m.at_ns(c.host_ns(t));
                    stages_at(&ticks.map(|t| t.map(at)), (start, end), cb_us)
                }
                None => stages_from_end(&ticks, (start, end), cb_us),
            });
        }
    }
    out.extend(flushes.iter().map(|f| {
        command_buffer(
            (FLUSH_TRACK, FLUSH_CB),
            (f.gpu_start, f.gpu_end),
            vec![
                ("value", Value::U64(f.value)),
                ("early", Value::U64(f.early.into())),
            ],
            m,
        )
    }));
    out
}

/// The slice of a command buffer that ran from `start` to `end`, host
/// seconds. Its duration is their difference, rounded once.
fn command_buffer(
    (track, name): (Track, &'static str),
    (start, end): (f64, f64),
    args: Vec<(&'static str, Value)>,
    m: &Mapping,
) -> GpuSlice {
    GpuSlice {
        track,
        name,
        start_ns: m.at(start).max(0) as u64,
        dur_ns: ((end - start) * 1e9).round().max(0.0) as u64,
        args,
    }
}

/// The ticks of `marks`; `None` with a sample that failed.
fn whole(marks: &Marks) -> Option<[[u64; 2]; 5]> {
    let mut ticks = [[0; 2]; 5];
    for (t, m) in ticks.iter_mut().zip(marks) {
        *t = [m[0]?, m[1]?];
    }
    Some(ticks)
}

/// Stage `i` from `start_ns` for `dur_ns`, `cut` nanoseconds of it cut off;
/// `outside` is its `cb_outside_span_us`.
fn stage(i: usize, (start_ns, dur_ns): (u64, u64), cut: u64, outside: f64) -> GpuSlice {
    let mut args = vec![("cb_outside_span_us", Value::F64(outside))];
    if cut > 0 {
        args.push(("clamped", Value::F64(cut as f64 / 1e3)));
    }
    GpuSlice {
        track: STAGE_TRACK,
        name: STAGES[i],
        start_ns,
        dur_ns,
        args,
    }
}

/// The four stages of the markers `at`, each its start and end on the
/// recorder's clock, cut at both ends of their command buffer's slice
/// (`start` to `end`, nanoseconds; `cb_us` its GPU time in microseconds).
fn stages_at(at: &[[i64; 2]; 5], (start, end): (u64, u64), cb_us: f64) -> [GpuSlice; 4] {
    let outside = cb_us - (at[4][1] - at[0][0]) as f64 / 1e3;
    std::array::from_fn(|i| {
        let from = at[i][1];
        let to = at[i + 1][0].max(from);
        let within = |t: i64| t.clamp(start as i64, end as i64) as u64;
        let (a, b) = (within(from), within(to));
        let cut = (to - from) as u64 - (b - a);
        stage(i, (a, b - a), cut, outside)
    })
}

/// The four stages of the markers `ticks` without a GPU clock, placed from
/// the end of their command buffer's slice (`start` to `end`, nanoseconds;
/// `cb_us` its GPU time in microseconds) as the module says.
fn stages_from_end(ticks: &[[u64; 2]; 5], (start, end): (u64, u64), cb_us: f64) -> [GpuSlice; 4] {
    let last = ticks[4][1];
    let outside = cb_us - last.saturating_sub(ticks[0][0]) as f64 / 1e3;
    std::array::from_fn(|i| {
        let from = ticks[i][1];
        let dur = ticks[i + 1][0].saturating_sub(from);
        // How far before the command buffer's start it would start.
        let before = (start + last.saturating_sub(from)).saturating_sub(end);
        let cut = before.min(dur);
        let at = (end + before).saturating_sub(last.saturating_sub(from));
        stage(i, (at, dur - cut), cut, outside)
    })
}
