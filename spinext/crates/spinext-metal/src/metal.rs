// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Metal helpers: the device's limits, compiling a kernel source that
//! starts with the generated header, shared buffers, one dispatch, and
//! committing a command buffer and checking how it ended.

use core::fmt;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::{
    MTLBuffer, MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandEncoder,
    MTLComputeCommandEncoder, MTLComputePipelineState, MTLDevice, MTLGPUFamily, MTLLibrary,
    MTLResourceOptions, MTLSize,
};

pub use objc2_metal::MTLCreateSystemDefaultDevice;

use crate::msl;

/// A Metal device.
pub type Device = ProtocolObject<dyn MTLDevice>;
/// A Metal buffer.
pub type Buffer = ProtocolObject<dyn MTLBuffer>;
/// A Metal command buffer.
pub type CommandBuffer = ProtocolObject<dyn MTLCommandBuffer>;
/// A compute command encoder.
pub type ComputeEncoder = ProtocolObject<dyn MTLComputeCommandEncoder>;
/// A Metal library.
pub type Library = ProtocolObject<dyn MTLLibrary>;
/// A compute pipeline.
pub type Pipeline = ProtocolObject<dyn MTLComputePipelineState>;

/// What a device reports about itself that the kernels' sizes depend on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceReport {
    /// The device's name.
    pub name: String,
    /// The longest buffer, in bytes.
    pub max_buffer_length: usize,
    /// The most threads per threadgroup along each axis.
    pub max_threads_per_threadgroup: [usize; 3],
    /// The most threadgroup memory per threadgroup, in bytes.
    pub max_threadgroup_memory: usize,
    /// The working set Metal recommends staying under, in bytes.
    pub recommended_max_working_set: u64,
    /// Whether the CPU and GPU share memory.
    pub unified_memory: bool,
    /// Whether the device supports Apple GPU family 7, 8 and 9 and Metal 3.
    pub families: [(&'static str, bool); 4],
}

impl DeviceReport {
    /// Asks `device` for its limits. Does no GPU work.
    pub fn of(device: &Device) -> Self {
        let threads = device.maxThreadsPerThreadgroup();
        let family = |f: MTLGPUFamily| device.supportsFamily(f);
        Self {
            name: device.name().to_string(),
            max_buffer_length: device.maxBufferLength(),
            max_threads_per_threadgroup: [threads.width, threads.height, threads.depth],
            max_threadgroup_memory: device.maxThreadgroupMemoryLength(),
            recommended_max_working_set: device.recommendedMaxWorkingSetSize(),
            unified_memory: device.hasUnifiedMemory(),
            families: [
                ("Apple7", family(MTLGPUFamily::Apple7)),
                ("Apple8", family(MTLGPUFamily::Apple8)),
                ("Apple9", family(MTLGPUFamily::Apple9)),
                ("Metal3", family(MTLGPUFamily::Metal3)),
            ],
        }
    }
}

impl fmt::Display for DeviceReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [w, h, d] = self.max_threads_per_threadgroup;
        writeln!(f, "Metal device: {}", self.name)?;
        writeln!(
            f,
            "  max buffer length: {} bytes ({:.2} GiB)",
            self.max_buffer_length,
            self.max_buffer_length as f64 / (1u64 << 30) as f64
        )?;
        writeln!(f, "  max threads per threadgroup: {w} x {h} x {d}")?;
        writeln!(
            f,
            "  max threadgroup memory: {} bytes",
            self.max_threadgroup_memory
        )?;
        writeln!(
            f,
            "  recommended max working set: {} bytes ({:.2} GiB)",
            self.recommended_max_working_set,
            self.recommended_max_working_set as f64 / (1u64 << 30) as f64
        )?;
        writeln!(f, "  unified memory: {}", self.unified_memory)?;
        writeln!(
            f,
            "  per-thread stack: not reported by Metal (no device query exists)"
        )?;
        let families: Vec<String> = self
            .families
            .iter()
            .map(|(name, yes)| format!("{name} {}", if *yes { "yes" } else { "no" }))
            .collect();
        write!(f, "  families: {}", families.join(", "))
    }
}

/// Compiles `body` after the generated header ([`msl::kernel_source`]).
pub fn compile(device: &Device, body: &str) -> Result<Retained<Library>, String> {
    let source = msl::kernel_source(body);
    device
        .newLibraryWithSource_options_error(&NSString::from_str(&source), None)
        .map_err(|e| e.localizedDescription().to_string())
}

/// The compute pipeline of the function `name` in `library`.
pub fn pipeline(
    device: &Device,
    library: &Library,
    name: &str,
) -> Result<Retained<Pipeline>, String> {
    let function = library
        .newFunctionWithName(&NSString::from_str(name))
        .ok_or_else(|| format!("no function {name}"))?;
    device
        .newComputePipelineStateWithFunction_error(&function)
        .map_err(|e| e.localizedDescription().to_string())
}

/// A buffer of shared storage holding a copy of `bytes`, which must not
/// be empty.
///
/// # Panics
///
/// If `bytes` is empty or the buffer cannot be allocated.
pub fn shared_buffer(device: &Device, bytes: &[u8]) -> Retained<Buffer> {
    assert!(!bytes.is_empty(), "a Metal buffer of no bytes");
    let buffer = device
        .newBufferWithLength_options(bytes.len(), MTLResourceOptions::StorageModeShared)
        .expect("a shared buffer");
    let contents = buffer.contents().as_ptr().cast::<u8>();
    // SAFETY: the buffer was just made with shared storage, so `contents`
    // points to `bytes.len()` bytes the CPU may write, that no GPU work uses
    // yet and that no Rust reference covers.
    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), contents, bytes.len()) };
    buffer
}

/// A copy of a buffer of shared storage.
///
/// # Safety
///
/// `buffer` has shared storage, and no GPU work that writes it is
/// pending: every command buffer that uses it has completed.
pub unsafe fn read_shared(buffer: &Buffer) -> Vec<u8> {
    let len = buffer.length();
    let mut bytes = vec![0u8; len];
    let contents = buffer.contents().as_ptr().cast::<u8>().cast_const();
    // SAFETY: the buffer holds `len` bytes at `contents`, readable by the
    // CPU and written by no pending GPU work (the caller's contract), and
    // `bytes` is a distinct allocation of that length.
    unsafe { core::ptr::copy_nonoverlapping(contents, bytes.as_mut_ptr(), len) };
    bytes
}

/// Encodes one dispatch of `groups` threadgroups of `threads` threads
/// each, with `buffers` bound at indices 0, 1, ... in order.
pub fn dispatch(
    command_buffer: &CommandBuffer,
    pipeline: &Pipeline,
    buffers: &[&Buffer],
    groups: usize,
    threads: usize,
) {
    let encoder = compute_encoder(command_buffer);
    dispatch_in(&encoder, pipeline, buffers, groups, threads);
    encoder.endEncoding();
}

/// Encodes one dispatch, as [`dispatch`] does, into an open compute
/// encoder. The encoder is serial, so a dispatch after it in the same
/// encoder sees its writes.
pub fn dispatch_in(
    encoder: &ComputeEncoder,
    pipeline: &Pipeline,
    buffers: &[&Buffer],
    groups: usize,
    threads: usize,
) {
    encoder.setComputePipelineState(pipeline);
    for (index, buffer) in buffers.iter().enumerate() {
        // SAFETY: the buffer is a live Metal buffer; the kernel's accesses
        // are the kernel's contract, checked by shader validation in tests.
        unsafe { encoder.setBuffer_offset_atIndex(Some(buffer), 0, index) };
    }
    let size = |n| MTLSize {
        width: n,
        height: 1,
        depth: 1,
    };
    encoder.dispatchThreadgroups_threadsPerThreadgroup(size(groups), size(threads));
}

/// A compute encoder on `command_buffer`.
///
/// Metal returns the encoder autoreleased, and the encoder holds its
/// command buffer, which holds its queue and the buffers it uses. The
/// autorelease is drained here, so that the encoder lives only as long as
/// the returned reference whether or not the caller drains a pool: a
/// renderer used for many frames, or made and dropped many times on a
/// thread whose pool is never drained, otherwise keeps every queue it
/// made, and the GPU runs out of contexts.
pub fn compute_encoder(command_buffer: &CommandBuffer) -> Retained<ComputeEncoder> {
    autoreleasepool(|_| {
        command_buffer
            .computeCommandEncoder()
            .expect("a compute command encoder")
    })
}

/// Commits `command_buffer`, waits for it, and returns the error's text
/// if it did not complete.
pub fn commit_and_wait(command_buffer: &CommandBuffer) -> Result<(), String> {
    command_buffer.commit();
    wait(command_buffer)
}

/// Whether a committed command buffer has finished, completed or not.
pub fn is_finished(command_buffer: &CommandBuffer) -> bool {
    matches!(
        command_buffer.status(),
        MTLCommandBufferStatus::Completed | MTLCommandBufferStatus::Error
    )
}

/// Waits for a committed command buffer, and returns the error's text if
/// it did not complete. Waiting again for a finished one returns at once.
pub fn wait(command_buffer: &CommandBuffer) -> Result<(), String> {
    command_buffer.waitUntilCompleted();
    let error = command_buffer
        .error()
        .map(|e| e.localizedDescription().to_string());
    completion(command_buffer.status(), error.as_deref())
}

/// Whether a command buffer that ended with `status`, and with `error`'s
/// text if it has one, completed; the error's text if it did not.
pub fn completion(status: MTLCommandBufferStatus, error: Option<&str>) -> Result<(), String> {
    match status {
        MTLCommandBufferStatus::Completed => Ok(()),
        MTLCommandBufferStatus::Error => Err(error.map_or_else(
            || "command buffer error with no NSError".to_owned(),
            str::to_owned,
        )),
        other => Err(format!("command buffer status {} after waiting", other.0)),
    }
}

/// Whether to keep waiting for a flush command buffer last seen with
/// `status` (and with `error`'s text if it has one): true while it has not
/// finished, false once it completed.
///
/// # Panics
///
/// If it ended in error: the pool it writes may be half written.
pub fn keep_flush(status: MTLCommandBufferStatus, error: Option<&str>) -> bool {
    match status {
        MTLCommandBufferStatus::Completed => false,
        MTLCommandBufferStatus::Error => {
            let e = completion(status, error).expect_err("an error status");
            panic!(
                "internal error: a flush's or a joined render's command buffer did not complete: {e}"
            );
        }
        _ => true,
    }
}

/// A copy of `len` bytes of a buffer of shared storage, from byte
/// `offset`.
///
/// # Safety
///
/// As for [`read_shared`].
///
/// # Panics
///
/// If the range extends past the buffer.
pub unsafe fn read_shared_range(buffer: &Buffer, offset: usize, len: usize) -> Vec<u8> {
    let end = offset.checked_add(len).expect("a range within usize");
    assert!(
        end <= buffer.length(),
        "bytes {offset}..{end} of a buffer of {}",
        buffer.length()
    );
    let mut bytes = vec![0u8; len];
    if len == 0 {
        return bytes;
    }
    let contents = buffer.contents().as_ptr().cast::<u8>().cast_const();
    // SAFETY: `offset..end` lies within the buffer's bytes at `contents`
    // (checked above), readable by the CPU and written by no pending GPU
    // work (the caller's contract); `bytes` is a distinct allocation of
    // `len` bytes.
    unsafe { core::ptr::copy_nonoverlapping(contents.add(offset), bytes.as_mut_ptr(), len) };
    bytes
}

/// A buffer of private storage of `bytes` bytes (at least one word), for
/// scratch data only the GPU reads and writes.
///
/// # Panics
///
/// If the buffer cannot be allocated.
pub fn private_buffer(device: &Device, bytes: usize) -> Retained<Buffer> {
    device
        .newBufferWithLength_options(bytes.max(4), MTLResourceOptions::StorageModePrivate)
        .expect("a private buffer")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flush that completed is dropped.
    #[test]
    fn keep_flush_drops_a_completed_flush() {
        assert!(!keep_flush(MTLCommandBufferStatus::Completed, None));
    }

    /// A flush that ended in error panics with its error's text.
    ///
    /// Mutation checked: `keep_flush` returning false for `Error` fails
    /// this test (no panic).
    #[test]
    #[should_panic(
        expected = "internal error: a flush's or a joined render's command buffer did not complete: boom"
    )]
    fn keep_flush_panics_on_an_error() {
        keep_flush(MTLCommandBufferStatus::Error, Some("boom"));
    }

    /// A flush that has not finished is kept.
    #[test]
    fn keep_flush_keeps_an_unfinished_flush() {
        for status in [
            MTLCommandBufferStatus::NotEnqueued,
            MTLCommandBufferStatus::Enqueued,
            MTLCommandBufferStatus::Committed,
            MTLCommandBufferStatus::Scheduled,
        ] {
            assert!(keep_flush(status, None), "status {}", status.0);
        }
    }
}
