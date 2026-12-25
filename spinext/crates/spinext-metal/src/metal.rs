// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Metal helpers: the device's limits, compiling a kernel source that
//! starts with the generated header, shared buffers, one dispatch,
//! committing a command buffer and checking how it ended, the thread's
//! [`Tally`] of encoders made, bytes read back and waits, and, for tests,
//! a recording of what it compiles and encodes ([`record`]).

use core::cell::{Cell, RefCell};
use core::fmt;
use std::collections::BTreeMap;

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::{
    MTLBuffer, MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandEncoder,
    MTLComputeCommandEncoder, MTLComputePipelineState, MTLDevice, MTLGPUFamily, MTLLibrary,
    MTLResourceOptions, MTLSize,
};

pub use objc2_metal::MTLCreateSystemDefaultDevice;
use spinext_sort::metal::{IndirectCount, MetalSorter, ResultBuffer, SortError};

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

/// What the current thread did through this module since it started:
/// compute encoders made ([`compute_encoder`], [`dispatch`], the sorts
/// of [`sort_indirect`] and those counted by [`count_encoder`]), bytes
/// the CPU read from buffers ([`read_shared`], [`read_shared_range`] and
/// those counted by [`count_read`]), and waits for a command buffer
/// ([`wait`], [`commit_and_wait`]), each counted whether or not it
/// blocked. A renderer logs the difference between the tally after a
/// call and before it ([`Tally::since`]); a renderer is not `Send`, so
/// its calls run on one thread and no other thread's work enters the
/// difference.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    /// Compute encoders made.
    pub encoders: u64,
    /// Bytes read from buffers by the CPU.
    pub bytes_read: u64,
    /// Waits for a command buffer.
    pub waits: u64,
}

impl Tally {
    /// What was counted after `start`, a tally taken earlier on the same
    /// thread.
    pub fn since(self, start: Self) -> Self {
        Self {
            encoders: self.encoders - start.encoders,
            bytes_read: self.bytes_read - start.bytes_read,
            waits: self.waits - start.waits,
        }
    }
}

thread_local! {
    static TALLY: Cell<Tally> = const {
        Cell::new(Tally {
            encoders: 0,
            bytes_read: 0,
            waits: 0,
        })
    };
}

/// The current thread's [`Tally`].
pub fn tally() -> Tally {
    TALLY.with(Cell::get)
}

/// Adds to the current thread's [`Tally`].
fn add(f: impl FnOnce(&mut Tally)) {
    TALLY.with(|t| {
        let mut tally = t.get();
        f(&mut tally);
        t.set(tally);
    });
}

/// Counts `bytes` read by the CPU from a buffer in the [`Tally`], for a
/// read made without [`read_shared`] or [`read_shared_range`].
pub fn count_read(bytes: usize) {
    add(|t| t.bytes_read += bytes as u64);
}

/// Counts one compute encoder in the [`Tally`], for an encoder made
/// without [`compute_encoder`].
pub fn count_encoder() {
    add(|t| t.encoders += 1);
}

/// Counts one wait in the [`Tally`], for a wait made without [`wait`]:
/// the renderer's timeline counts one per `wait_until` call
/// (design/014, "The counter").
pub(crate) fn count_wait() {
    add(|t| t.waits += 1);
}

/// One dispatch, as [`record`] keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Encoded {
    /// The kernel function's name, or `sort` and its first sorted bit for
    /// the sorter's passes, whose own dispatches are not listed.
    pub kernel: String,
    /// What is bound at indices 0, 1, and so on.
    pub args: Vec<EncodedArg>,
    /// The threadgroups; 0 for a sort.
    pub groups: usize,
    /// The threads of a threadgroup; 0 for a sort.
    pub threads: usize,
}

/// A binding of an [`Encoded`] dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncodedArg {
    /// A buffer, numbered from 0 in the order the recording meets them.
    Buffer {
        /// Its number.
        buffer: usize,
        /// The bound byte offset.
        offset: usize,
    },
    /// Bytes copied at encoding: how many.
    Bytes(usize),
}

impl fmt::Display for Encoded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.kernel)?;
        for a in &self.args {
            match a {
                EncodedArg::Buffer { buffer, offset: 0 } => write!(f, " b{buffer}")?,
                EncodedArg::Buffer { buffer, offset } => write!(f, " b{buffer}+{offset}")?,
                EncodedArg::Bytes(n) => write!(f, " ={n}")?,
            }
        }
        write!(f, " {}x{}", self.groups, self.threads)
    }
}

/// What the thread compiled and encoded while [`record`] was on.
#[derive(Clone, Debug, Default)]
pub struct Recording {
    /// The sources given to the compiler, header included.
    pub sources: Vec<String>,
    /// The dispatches, in the order encoded.
    pub encoded: Vec<Encoded>,
    /// The buffers met, by address.
    buffers: Vec<usize>,
}

/// A binding as an encoder is given it.
pub(crate) enum Bound<'a> {
    /// A buffer and an offset into it.
    Buffer(&'a Buffer, usize),
    /// This many bytes.
    Bytes(usize),
}

impl Recording {
    fn arg(&mut self, bound: Bound<'_>) -> EncodedArg {
        match bound {
            Bound::Buffer(b, offset) => {
                let at = core::ptr::from_ref::<Buffer>(b).addr();
                let known = self.buffers.iter().position(|&x| x == at);
                let buffer = known.unwrap_or_else(|| {
                    self.buffers.push(at);
                    self.buffers.len() - 1
                });
                EncodedArg::Buffer { buffer, offset }
            }
            Bound::Bytes(n) => EncodedArg::Bytes(n),
        }
    }
}

thread_local! {
    static RECORDER: RefCell<Option<Recording>> = const { RefCell::new(None) };
    /// The names of the pipelines made while recording, by address.
    static PIPELINES: RefCell<BTreeMap<usize, String>> = const { RefCell::new(BTreeMap::new()) };
}

/// Starts (`on`, from empty) or ends the thread's recording of what this
/// crate compiles and encodes. A renderer to be recorded is made while it
/// is on, which is when its kernels' names are learned.
pub fn record(on: bool) {
    RECORDER.set(on.then(Recording::default));
}

/// What was recorded since [`record`] or the last call; the recording
/// goes on from empty.
///
/// # Panics
///
/// If the thread is not recording.
pub fn take_recording() -> Recording {
    RECORDER.with_borrow_mut(|r| core::mem::take(r.as_mut().expect("the thread is recording")))
}

/// Runs `f` on the thread's recording, if it is on.
fn recording(f: impl FnOnce(&mut Recording)) {
    RECORDER.with_borrow_mut(|r| {
        if let Some(r) = r {
            f(r);
        }
    });
}

/// Records one dispatch, if the thread is recording.
pub(crate) fn record_dispatch<'a>(
    pipeline: &Pipeline,
    bound: impl Iterator<Item = Bound<'a>>,
    groups: usize,
    threads: usize,
) {
    recording(|r| {
        let at = core::ptr::from_ref::<Pipeline>(pipeline).addr();
        let kernel = PIPELINES.with_borrow(|p| p.get(&at).cloned());
        let args = bound.map(|b| r.arg(b)).collect();
        r.encoded.push(Encoded {
            kernel: kernel.unwrap_or_else(|| "a kernel made before the recording".to_owned()),
            args,
            groups,
            threads,
        });
    });
}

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
    recording(|r| r.sources.push(source.clone()));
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
    let made = device
        .newComputePipelineStateWithFunction_error(&function)
        .map_err(|e| e.localizedDescription().to_string())?;
    if RECORDER.with_borrow(Option::is_some) {
        let at = core::ptr::from_ref::<Pipeline>(&made).addr();
        PIPELINES.with_borrow_mut(|p| p.insert(at, name.to_owned()));
    }
    Ok(made)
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

/// A copy of a buffer of shared storage, counted in the [`Tally`].
///
/// # Safety
///
/// `buffer` has shared storage, and no GPU work that writes it is
/// pending: every command buffer that uses it has completed.
pub unsafe fn read_shared(buffer: &Buffer) -> Vec<u8> {
    let len = buffer.length();
    count_read(len);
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

/// [`dispatch`] with each buffer bound at a byte offset.
pub(crate) fn dispatch_at(
    command_buffer: &CommandBuffer,
    pipeline: &Pipeline,
    buffers: &[(&Buffer, usize)],
    groups: usize,
    threads: usize,
) {
    let encoder = compute_encoder(command_buffer);
    dispatch_at_in(&encoder, pipeline, buffers.iter().copied(), groups, threads);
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
    let buffers = buffers.iter().map(|&b| (b, 0));
    dispatch_at_in(encoder, pipeline, buffers, groups, threads);
}

/// [`dispatch_in`] with each buffer bound at a byte offset.
fn dispatch_at_in<'a>(
    encoder: &ComputeEncoder,
    pipeline: &Pipeline,
    buffers: impl Iterator<Item = (&'a Buffer, usize)> + Clone,
    groups: usize,
    threads: usize,
) {
    encoder.setComputePipelineState(pipeline);
    for (index, (buffer, offset)) in buffers.clone().enumerate() {
        // SAFETY: the buffer is a live Metal buffer, and the offset is 0 or
        // that of an image inside it; the kernel's accesses are the
        // kernel's contract, checked by shader validation in tests.
        unsafe { encoder.setBuffer_offset_atIndex(Some(buffer), offset, index) };
    }
    let bound = buffers.map(|(b, offset)| Bound::Buffer(b, offset));
    record_dispatch(pipeline, bound, groups, threads);
    let size = |n| MTLSize {
        width: n,
        height: 1,
        depth: 1,
    };
    encoder.dispatchThreadgroups_threadsPerThreadgroup(size(groups), size(threads));
}

/// A compute encoder on `command_buffer`, counted in the [`Tally`].
///
/// Metal returns the encoder autoreleased, and the encoder holds its
/// command buffer, which holds its queue and the buffers it uses. The
/// autorelease is drained here, so that the encoder lives only as long as
/// the returned reference whether or not the caller drains a pool: a
/// renderer used for many frames, or made and dropped many times on a
/// thread whose pool is never drained, otherwise keeps every queue it
/// made, and the GPU runs out of contexts.
pub fn compute_encoder(command_buffer: &CommandBuffer) -> Retained<ComputeEncoder> {
    count_encoder();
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
/// Every call is counted in the [`Tally`], whether or not it blocked.
pub fn wait(command_buffer: &CommandBuffer) -> Result<(), String> {
    add(|t| t.waits += 1);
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
/// `status` (and with `error`'s text if it has one, which does not
/// matter): true while it has not finished, false once it has. Whether it
/// then completed or ended in error, [`completion`] tells.
pub fn keep_flush(status: MTLCommandBufferStatus, _error: Option<&str>) -> bool {
    !matches!(
        status,
        MTLCommandBufferStatus::Completed | MTLCommandBufferStatus::Error
    )
}

/// The error's text of a command buffer that a test asked to be reported
/// failed ([`Statuses::fail_commit`]).
const HOOK_ERROR: &str = "reported failed by a test hook";

/// Completion over Metal command buffers, for the renderer's timeline
/// (`crate::model::timeline`, design/014 "The counter", pick (A)): a
/// command buffer's status polled on the caller's thread, and
/// `waitUntilCompleted`. Neither counts in the [`Tally`]: the timeline's
/// owner counts one wait per `wait_until` call ([`count_wait`]).
///
/// A test may ask for one of the command buffers committed later to be
/// reported failed (design/030, section 5, hook 1): it runs as any other,
/// and is reported so only once it has really finished.
#[derive(Default)]
pub(crate) struct Statuses {
    /// The commits left up to and including the one to report failed; 0
    /// when none is asked for.
    until_failure: u64,
    /// The command buffers to report failed.
    failing: Vec<Retained<CommandBuffer>>,
}

impl Statuses {
    /// Asks for the `n`-th command buffer committed from now to be
    /// reported failed; 0 for none.
    pub(crate) fn fail_commit(&mut self, n: u64) {
        self.until_failure = n;
    }

    /// Counts a commit, of `buffer`, for [`Self::fail_commit`].
    pub(crate) fn committed(&mut self, buffer: &Retained<CommandBuffer>) {
        if self.until_failure > 0 {
            self.until_failure -= 1;
            if self.until_failure == 0 {
                self.failing.push(buffer.clone());
            }
        }
    }

    /// Whether `buffer`, finished with `status`, completed; its error's
    /// text if it did not.
    fn outcome(
        &self,
        buffer: &Retained<CommandBuffer>,
        status: MTLCommandBufferStatus,
    ) -> Result<(), String> {
        let same = |b: &Retained<CommandBuffer>| Retained::as_ptr(b) == Retained::as_ptr(buffer);
        if self.failing.iter().any(same) {
            return Err(HOOK_ERROR.to_owned());
        }
        let error = (status == MTLCommandBufferStatus::Error)
            .then(|| buffer.error().map(|e| e.localizedDescription().to_string()))
            .flatten();
        completion(status, error.as_deref())
    }
}

impl crate::model::timeline::Completion for Statuses {
    type Buffer = Retained<CommandBuffer>;

    /// Running while [`keep_flush`] keeps it; then whether it completed.
    fn status(&mut self, buffer: &Self::Buffer) -> crate::model::timeline::Status {
        use crate::model::timeline::Status;
        let status = buffer.status();
        if keep_flush(status, None) {
            return Status::Running;
        }
        match self.outcome(buffer, status) {
            Ok(()) => Status::Completed,
            Err(e) => Status::Failed(e),
        }
    }

    /// As [`wait`], without counting in the [`Tally`].
    fn wait(&mut self, buffer: &Self::Buffer) -> Result<(), String> {
        buffer.waitUntilCompleted();
        self.outcome(buffer, buffer.status())
    }
}

/// A copy of `len` bytes of a buffer of shared storage, from byte
/// `offset`, counted in the [`Tally`].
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
    count_read(len);
    let contents = buffer.contents().as_ptr().cast::<u8>().cast_const();
    // SAFETY: `offset..end` lies within the buffer's bytes at `contents`
    // (checked above), readable by the CPU and written by no pending GPU
    // work (the caller's contract); `bytes` is a distinct allocation of
    // `len` bytes.
    unsafe { core::ptr::copy_nonoverlapping(contents.add(offset), bytes.as_mut_ptr(), len) };
    bytes
}

/// `sorter`'s [`MetalSorter::sort_indirect`], its one compute encoder
/// counted in the [`Tally`] when it makes one: when it accepts its
/// arguments, `lo` is below 64 and `count.max_count` is not 0.
///
/// # Errors
///
/// As [`MetalSorter::sort_indirect`].
pub fn sort_indirect(
    sorter: &MetalSorter,
    command_buffer: &CommandBuffer,
    a: &Buffer,
    b: &Buffer,
    count: IndirectCount<'_>,
    lo: u32,
) -> Result<ResultBuffer, SortError> {
    let encodes = lo < 64 && count.max_count > 0;
    let result = sorter.sort_indirect(command_buffer, a, b, count, lo)?;
    if encodes {
        count_encoder();
        recording(|r| {
            let args = [a, b].map(|b| r.arg(Bound::Buffer(b, 0))).to_vec();
            r.encoded.push(Encoded {
                kernel: format!("sort {lo}"),
                args,
                groups: 0,
                threads: 0,
            });
        });
    }
    Ok(result)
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

    /// The counting functions add to the thread's tally, and a
    /// difference holds only what was counted after its start.
    ///
    /// Mutation checked: `Tally::since` returning `self` fails this test
    /// (the counts before the start are kept), and so does `count_read`
    /// adding to `waits`.
    #[test]
    fn tally_counts_since_its_start() {
        count_read(3);
        count_encoder();
        let start = tally();
        count_read(12);
        count_read(4);
        count_encoder();
        assert_eq!(
            tally().since(start),
            Tally {
                encoders: 1,
                bytes_read: 16,
                waits: 0,
            }
        );
    }

    /// A flush that completed is dropped.
    #[test]
    fn keep_flush_drops_a_completed_flush() {
        assert!(!keep_flush(MTLCommandBufferStatus::Completed, None));
    }

    /// A flush that ended in error is not waited for again, and its
    /// error's text is reported, not a panic.
    ///
    /// Wrong model caught: `keep_flush` returning true for `Error`, which
    /// would poll it for ever.
    #[test]
    fn keep_flush_drops_a_flush_that_ended_in_error() {
        let status = MTLCommandBufferStatus::Error;
        assert!(!keep_flush(status, Some("boom")));
        assert_eq!(completion(status, Some("boom")), Err("boom".to_owned()));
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
