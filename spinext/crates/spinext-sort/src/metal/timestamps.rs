// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! GPU timestamps at the start and end of compute passes, through a
//! counter sample buffer of the device's `timestamp` counter set
//! (`research/metal-profiling.md`, section 1).
//!
//! [`support`] reports the device's counter sets and sampling points.
//! [`StageSamples`] owns a sample buffer of shared storage; a compute
//! pass made by [`sampled_encoder`] writes its start and end timestamps
//! to two of its entries, and [`StageSamples::resolve`] reads them after
//! the command buffer completes. [`crate::metal::MetalSorter::sort_sampled`]
//! encodes a sort with each stage of each pass in its own sampled pass.
//!
//! The timestamps are in GPU ticks; [`Support::timestamp_frequency`] is
//! the device's own statement of ticks per second.

use super::{CommandBuffer, Device, Encoder};
use core::fmt;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSRange;
use objc2_metal::{
    MTLCommandBuffer, MTLCommonCounterSetTimestamp, MTLComputePassDescriptor, MTLCounterErrorValue,
    MTLCounterSampleBuffer, MTLCounterSampleBufferDescriptor, MTLCounterSamplingPoint,
    MTLCounterSet, MTLDevice, MTLStorageMode,
};

/// What the device offers for counter sampling.
#[derive(Clone, Debug)]
pub struct Support {
    /// The names of the device's counter sets.
    pub counter_sets: Vec<String>,
    /// Each sampling point's name and whether the device supports it.
    pub sampling_points: Vec<(&'static str, bool)>,
    /// GPU timestamp ticks per second, as `queryTimestampFrequency`
    /// reports it.
    pub timestamp_frequency: u64,
}

impl Support {
    /// Whether [`StageSamples`] can be made: a `timestamp` counter set and
    /// sampling at the start and end of compute passes.
    pub fn stage_timestamps(&self) -> bool {
        self.counter_sets.iter().any(|s| s == &timestamp_set_name())
            && self
                .sampling_points
                .iter()
                .any(|&(name, supported)| name == "stage boundary" && supported)
    }
}

impl fmt::Display for Support {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let points: Vec<String> = self
            .sampling_points
            .iter()
            .map(|(name, yes)| format!("{name}: {}", if *yes { "yes" } else { "no" }))
            .collect();
        write!(
            f,
            "counter sets [{}]; sampling {}",
            self.counter_sets.join(", "),
            points.join(", ")
        )?;
        write!(
            f,
            "; timestamp frequency {} ticks per second",
            self.timestamp_frequency
        )
    }
}

fn timestamp_set_name() -> String {
    // SAFETY: a constant `NSString` Metal exports, read only.
    unsafe { MTLCommonCounterSetTimestamp }.to_string()
}

/// The device's counter sets and sampling points.
pub fn support(device: &Device) -> Support {
    let counter_sets = device
        .counterSets()
        .map(|sets| {
            (0..sets.count())
                .map(|i| sets.objectAtIndex(i).name().to_string())
                .collect()
        })
        .unwrap_or_default();
    let sampling_points = [
        ("stage boundary", MTLCounterSamplingPoint::AtStageBoundary),
        ("draw boundary", MTLCounterSamplingPoint::AtDrawBoundary),
        (
            "dispatch boundary",
            MTLCounterSamplingPoint::AtDispatchBoundary,
        ),
        (
            "tile dispatch boundary",
            MTLCounterSamplingPoint::AtTileDispatchBoundary,
        ),
        ("blit boundary", MTLCounterSamplingPoint::AtBlitBoundary),
    ]
    .map(|(name, point)| (name, device.supportsCounterSampling(point)))
    .to_vec();
    Support {
        counter_sets,
        sampling_points,
        timestamp_frequency: device.queryTimestampFrequency(),
    }
}

/// A counter sample buffer of timestamps, shared storage.
#[derive(Debug)]
pub struct StageSamples {
    buffer: Retained<ProtocolObject<dyn MTLCounterSampleBuffer>>,
    len: usize,
}

impl StageSamples {
    /// A sample buffer of `len` timestamps on `device`, or why none can
    /// be made.
    pub fn new(device: &Device, len: usize) -> Result<Self, String> {
        assert!(len > 0, "a sample buffer of no samples");
        let name = timestamp_set_name();
        let sets = device
            .counterSets()
            .ok_or("the device has no counter sets")?;
        let set: Retained<ProtocolObject<dyn MTLCounterSet>> = (0..sets.count())
            .map(|i| sets.objectAtIndex(i))
            .find(|s| s.name().to_string() == name)
            .ok_or_else(|| format!("the device has no {name} counter set"))?;
        if !device.supportsCounterSampling(MTLCounterSamplingPoint::AtStageBoundary) {
            return Err("the device does not sample at stage boundaries".into());
        }
        let descriptor = MTLCounterSampleBufferDescriptor::new();
        descriptor.setCounterSet(Some(&set));
        descriptor.setStorageMode(MTLStorageMode::Shared);
        // SAFETY: a positive count; Metal reports an error rather than
        // allocating if it is too large.
        unsafe { descriptor.setSampleCount(len) };
        let buffer = device
            .newCounterSampleBufferWithDescriptor_error(&descriptor)
            .map_err(|e| e.localizedDescription().to_string())?;
        Ok(Self { buffer, len })
    }

    /// The timestamps the buffer holds.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether the buffer holds no timestamps; never true.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The first `n` timestamps, in ticks, each `None` where the sample
    /// failed (Metal's error value) or is zero, which Apple's example also
    /// treats as invalid. Call after every command buffer that samples
    /// into the buffer has completed.
    ///
    /// # Panics
    ///
    /// If `n` is above [`len`](Self::len), or the resolved data is not
    /// `n` 8-byte values.
    pub fn resolve(&self, n: usize) -> Vec<Option<u64>> {
        assert!(n <= self.len, "{n} samples of {}", self.len);
        if n == 0 {
            return Vec::new();
        }
        // SAFETY: the range lies within the buffer's `len` samples
        // (checked above), and the buffer has shared storage, as
        // resolving on the CPU requires.
        let data = unsafe {
            self.buffer.resolveCounterRange(NSRange {
                location: 0,
                length: n,
            })
        }
        .expect("resolved counter data");
        let bytes = data.to_vec();
        assert_eq!(bytes.len(), 8 * n, "resolved {} bytes", bytes.len());
        bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|b| u64::from_ne_bytes(*b))
            .map(|t| (t != 0 && t != MTLCounterErrorValue).then_some(t))
            .collect()
    }
}

/// A compute encoder on `command_buffer`, which must retain the objects
/// it uses, whose pass writes its start timestamp to entry `start` of
/// `samples` and its end timestamp to entry `start + 1`.
///
/// # Panics
///
/// If `start + 1` is not below the buffer's length, or as
/// [`crate::metal::MetalSorter::sort`] panics.
pub fn sampled_encoder(
    command_buffer: &CommandBuffer,
    samples: &StageSamples,
    start: usize,
) -> Retained<Encoder> {
    assert!(
        start + 1 < samples.len,
        "samples {start} and {} of {}",
        start + 1,
        samples.len
    );
    assert!(
        command_buffer.retainedReferences(),
        "the command buffer must retain the objects it uses"
    );
    let descriptor = MTLComputePassDescriptor::computePassDescriptor();
    // SAFETY: index 0 is below the four sample buffer attachments a
    // compute pass has.
    let attachment = unsafe {
        descriptor
            .sampleBufferAttachments()
            .objectAtIndexedSubscript(0)
    };
    attachment.setSampleBuffer(Some(&samples.buffer));
    // SAFETY: both indices are below the buffer's sample count (checked
    // above).
    unsafe {
        attachment.setStartOfEncoderSampleIndex(start);
        attachment.setEndOfEncoderSampleIndex(start + 1);
    }
    command_buffer
        .computeCommandEncoderWithDescriptor(&descriptor)
        .expect("a compute encoder: the command buffer may already have one open")
}
