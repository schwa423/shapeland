// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The GPU calibration probe (design/009, "Terms"): the harness's own
//! kernel (`probe.metal`), on the renderer's device and a command queue of
//! the harness's own, one dispatch of known work timed by its command
//! buffer's `GPUStartTime` and `GPUEndTime`.
//!
//! Bounds (D-21): the kernel's loop count is a compile-time constant of
//! the kernel; its one index, the thread's position, is checked below the
//! kernel's constant `PROBE_THREADS`, which equals [`PROBE_THREADS`] here,
//! and the only buffer is allocated at exactly [`PROBE_THREADS`] words;
//! the kernel reads no buffer. The dispatch size is one of the fixed set
//! [`WorkFactor`] selects, each at most [`PROBE_THREADS`] and a multiple of
//! [`THREADS_PER_GROUP`].

use objc2::Message;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::{
    MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandEncoder, MTLCommandQueue,
    MTLComputeCommandEncoder, MTLComputePipelineState, MTLDevice, MTLLibrary, MTLResourceOptions,
    MTLSize,
};
use spinext_metal::metal::{Buffer, Device, Pipeline};

/// The kernel's source.
pub const SOURCE: &str = include_str!("probe.metal");

/// The kernel's function name.
const FUNCTION: &str = "spinext_timing_probe";

/// Threads of the largest dispatch, and the words of the kernel's output
/// buffer: the kernel's own constant `PROBE_THREADS`, which
/// [`GpuProbe::new`] checks the source declares with this value.
pub const PROBE_THREADS: usize = 262_144;

/// Threads per threadgroup of every dispatch.
pub const THREADS_PER_GROUP: usize = 256;

/// The probe's work: one of a fixed set of dispatch sizes, 1, 2 or 4
/// times the smallest, so that a known multiple of the work can be run.
/// Each thread's work is the same (the kernel's constant loop count).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkFactor {
    /// [`PROBE_THREADS`] / 4 threads: the harness's probe.
    One,
    /// Twice [`WorkFactor::One`]'s threads.
    Two,
    /// Four times [`WorkFactor::One`]'s threads: [`PROBE_THREADS`].
    Four,
}

impl WorkFactor {
    /// Every factor, smallest first.
    pub const ALL: [WorkFactor; 3] = [WorkFactor::One, WorkFactor::Two, WorkFactor::Four];

    /// The factor: 1, 2 or 4.
    pub fn factor(self) -> usize {
        match self {
            WorkFactor::One => 1,
            WorkFactor::Two => 2,
            WorkFactor::Four => 4,
        }
    }

    /// The threads dispatched: `factor() * PROBE_THREADS / 4`.
    ///
    /// ```
    /// # #[cfg(target_os = "macos")] {
    /// use spinext_timing::workloads::gpu_probe::{PROBE_THREADS, THREADS_PER_GROUP, WorkFactor};
    /// for f in WorkFactor::ALL {
    ///     assert!(f.threads() <= PROBE_THREADS);
    ///     assert!(f.threads().is_multiple_of(THREADS_PER_GROUP));
    /// }
    /// assert_eq!(WorkFactor::Four.threads(), PROBE_THREADS);
    /// # }
    /// ```
    pub fn threads(self) -> usize {
        self.factor() * (PROBE_THREADS / 4)
    }
}

/// A command buffer's GPU start and end, host seconds on the clock of
/// `CACurrentMediaTime` (Mach absolute time in seconds).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GpuTimes {
    /// `GPUStartTime`.
    pub start: f64,
    /// `GPUEndTime`.
    pub end: f64,
}

impl GpuTimes {
    /// `end - start`, seconds.
    pub fn seconds(&self) -> f64 {
        self.end - self.start
    }
}

#[cfg(all(test, feature = "app-blocks"))]
thread_local! {
    /// The factor of every [`GpuProbe::run`] of the thread since
    /// [`take_runs`].
    static RUNS: std::cell::RefCell<Vec<WorkFactor>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Tests: the factors of the dispatches [`GpuProbe::run`] was asked for on
/// this thread since the last call, in order.
#[cfg(all(test, feature = "app-blocks"))]
pub(super) fn take_runs() -> Vec<WorkFactor> {
    RUNS.take()
}

type Queue = ProtocolObject<dyn MTLCommandQueue>;

/// The probe on one device: its queue, pipeline and output buffer.
pub struct GpuProbe {
    device: Retained<Device>,
    queue: Retained<Queue>,
    pipeline: Retained<Pipeline>,
    out: Retained<Buffer>,
}

impl GpuProbe {
    /// Compiles the kernel on `device` and makes the harness's command
    /// queue and the output buffer of [`PROBE_THREADS`] words (private
    /// storage). Fails if the source does not declare `PROBE_THREADS` as
    /// [`PROBE_THREADS`], the kernel does not compile, or its pipeline
    /// cannot run [`THREADS_PER_GROUP`] threads per threadgroup.
    pub fn new(device: &Device) -> Result<GpuProbe, String> {
        let declared = format!("constant uint PROBE_THREADS = {PROBE_THREADS};");
        if !SOURCE.contains(&declared) {
            return Err(format!("probe.metal does not declare {declared:?}"));
        }
        autoreleasepool(|_| {
            let library = device
                .newLibraryWithSource_options_error(&NSString::from_str(SOURCE), None)
                .map_err(|e| format!("probe.metal: {}", e.localizedDescription()))?;
            let function = library
                .newFunctionWithName(&NSString::from_str(FUNCTION))
                .ok_or_else(|| format!("no function {FUNCTION}"))?;
            let pipeline = device
                .newComputePipelineStateWithFunction_error(&function)
                .map_err(|e| format!("probe pipeline: {}", e.localizedDescription()))?;
            if pipeline.maxTotalThreadsPerThreadgroup() < THREADS_PER_GROUP {
                return Err(format!(
                    "the probe's pipeline runs at most {} threads per threadgroup",
                    pipeline.maxTotalThreadsPerThreadgroup()
                ));
            }
            let queue = device
                .newCommandQueue()
                .ok_or("the probe's command queue")?;
            let out = device
                .newBufferWithLength_options(
                    PROBE_THREADS * size_of::<u32>(),
                    MTLResourceOptions::StorageModePrivate,
                )
                .ok_or("the probe's buffer")?;
            Ok(GpuProbe {
                device: device.retain(),
                queue,
                pipeline,
                out,
            })
        })
    }

    /// Whether the probe runs on `device` (the same object).
    pub fn is_on(&self, device: &Device) -> bool {
        std::ptr::eq(&*self.device, device)
    }

    /// Runs one dispatch of `factor`'s size in a command buffer of its own
    /// on the harness's queue, waits for it, and returns its GPU start and
    /// end. Fails if the command buffer does not complete.
    pub fn run(&self, factor: WorkFactor) -> Result<GpuTimes, String> {
        #[cfg(all(test, feature = "app-blocks"))]
        RUNS.with_borrow_mut(|r| r.push(factor));
        let threads = factor.threads();
        if threads > PROBE_THREADS || !threads.is_multiple_of(THREADS_PER_GROUP) {
            return Err(format!("a probe dispatch of {threads} threads"));
        }
        autoreleasepool(|_| {
            let cb = self
                .queue
                .commandBuffer()
                .ok_or("the probe's command buffer")?;
            let encoder = cb
                .computeCommandEncoder()
                .ok_or("the probe's compute encoder")?;
            encoder.setComputePipelineState(&self.pipeline);
            // SAFETY: `out` is a live buffer of `PROBE_THREADS` words; the
            // kernel writes word `gid` only for `gid < PROBE_THREADS`.
            unsafe { encoder.setBuffer_offset_atIndex(Some(&self.out), 0, 0) };
            let size = |n| MTLSize {
                width: n,
                height: 1,
                depth: 1,
            };
            encoder.dispatchThreadgroups_threadsPerThreadgroup(
                size(threads / THREADS_PER_GROUP),
                size(THREADS_PER_GROUP),
            );
            encoder.endEncoding();
            cb.commit();
            cb.waitUntilCompleted();
            if cb.status() != MTLCommandBufferStatus::Completed {
                return Err(format!(
                    "the probe's command buffer ended with status {:?}",
                    cb.status()
                ));
            }
            Ok(GpuTimes {
                start: cb.GPUStartTime(),
                end: cb.GPUEndTime(),
            })
        })
    }
}
