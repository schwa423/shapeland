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
//!   kept, and carries the time cut off, microseconds, as `clamped`.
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

/// The slices of a frame's GPU work: the `render`'s command buffer and,
/// where the module says so, its stages, and a slice a flush of `flushes`,
/// in their order.
///
/// A skeleton: step t3 builds it, and it gives no slice until then.
pub fn slices(render: Option<&Render>, flushes: &[Flush], m: &Mapping) -> Vec<GpuSlice> {
    let _ = (render, flushes, m);
    Vec::new()
}
