// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A frame's GPU work as slices (design/021 sections 3 to 5): its render's
//! command buffer, the flushes committed in command buffers of their own,
//! and the render's four stages, each on a track that is no thread.
//!
//! - A **command buffer** runs from its GPU start to its GPU end, host
//!   seconds, placed on the recorder's clock by [`Mapping::at`].
//! - The **stages** have GPU ticks alone (OQ-48), read as nanoseconds.
//!   Stage `i` runs from marker `i`'s end to marker `i + 1`'s start; with
//!   `e` the last marker's end, it starts at the command buffer's end less
//!   (`e` less marker `i`'s end). The markers are the first pass's, so a
//!   render of several passes has no stage slice. A stage that would start
//!   before its command buffer is cut at the buffer's start, its end
//!   kept, and carries the time cut off, microseconds, as `clamped`; one
//!   that lies wholly before it is written at the buffer's start with no
//!   duration, all of it cut off.
//!
//! **Why a stage may be placed so.** It takes a tick for a nanosecond and
//! the last marker's end for the command buffer's, and asks the device for
//! neither. On the one machine it was checked on, an Apple M1 Max, both
//! hold: readings of the CPU's and the GPU's clocks taken together
//! (`sampleTimestamps:gpuTimestamp:`) moved 800 stages by 42 ns at most, one
//! tick of the host's clock, where stages last tens to thousands of
//! microseconds. Placing by such readings needs a call of its own in each
//! graphics API, so it was taken out (D-180); it is in the history at
//! 07cfa8d7.
//!
//! On another machine two rows of a sampled block would show it false. A
//! tick that is no nanosecond makes `tick_ratio`, the markers' span over the
//! command buffer's time, other than about 1. Work after the last marker is
//! in `cb_outside_span` (a slice's `cb_outside_span_us`), 0 to 7 µs here:
//! while a tick is a nanosecond that is the most a stage can be off by, so a
//! value that matters beside the stages calls for the paired readings.
//!
//! Every host: the times come as plain numbers.

use spinext_trace::{Track, Value};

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
/// where the module says so, its stages, and a slice a flush of `flushes`,
/// in their order.
pub fn slices(render: Option<&Render>, flushes: &[Flush], m: &Mapping) -> Vec<GpuSlice> {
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
        if let Some(marks) = r.marks.as_ref().filter(|_| r.passes == 1) {
            let cb_us = (r.gpu_end - r.gpu_start) * 1e6;
            out.extend(stages(marks, (start, end), cb_us).into_iter().flatten());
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

/// The four stages of `marks`, placed from the end of their command
/// buffer's slice (`start` to `end`, nanoseconds; `cb_us` its GPU time in
/// microseconds) as the module says; `None` with a sample that failed.
fn stages(marks: &Marks, (start, end): (u64, u64), cb_us: f64) -> Option<[GpuSlice; 4]> {
    let mut ticks = [[0; 2]; 5];
    for (t, m) in ticks.iter_mut().zip(marks) {
        *t = [m[0]?, m[1]?];
    }
    let last = ticks[4][1];
    let outside = cb_us - last.saturating_sub(ticks[0][0]) as f64 / 1e3;
    Some(std::array::from_fn(|i| {
        let from = ticks[i][1];
        let dur = ticks[i + 1][0].saturating_sub(from);
        // How far before the command buffer's start it would start.
        let before = (start + last.saturating_sub(from)).saturating_sub(end);
        let cut = before.min(dur);
        let mut args = vec![("cb_outside_span_us", Value::F64(outside))];
        if cut > 0 {
            args.push(("clamped", Value::F64(cut as f64 / 1e3)));
        }
        GpuSlice {
            track: STAGE_TRACK,
            name: STAGES[i],
            start_ns: (end + before).saturating_sub(last.saturating_sub(from)),
            dur_ns: dur - cut,
            args,
        }
    }))
}
