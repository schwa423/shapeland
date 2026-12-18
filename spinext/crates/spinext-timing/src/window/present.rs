// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window's present P1 (design/009, "The window"): after the
//! renderer's `InPlace::wait()`, a render pass on the harness's own
//! command queue draws one triangle over the drawable whose fragment
//! shader (`present.metal`) reads the renderer's target buffer; then
//! `presentDrawable`, the commit, and a wait for the pass to complete, so
//! that the renderer's next render (on its own queue, not ordered with
//! this one) never writes the buffer while the pass reads it.
//!
//! Bounds (D-21), as `present.metal` states them: the width and height
//! the shader clamps its index with are written here, on the CPU, into a
//! uniform buffer the harness owns ([`Presenter::new`] checks each is
//! within 1 to [`MAX_SIDE`]); [`Presenter::present`] checks the target
//! buffer holds at least `4 * width * height` bytes before binding it,
//! and that the drawable's texture is `width` by `height` `BGRA8Unorm`.

use objc2::Message;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::{
    MTLBlitCommandEncoder, MTLBuffer, MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandEncoder,
    MTLCommandQueue, MTLDevice, MTLLibrary, MTLLoadAction, MTLOrigin, MTLPixelFormat,
    MTLPrimitiveType, MTLRenderCommandEncoder, MTLRenderPassDescriptor,
    MTLRenderPipelineDescriptor, MTLRenderPipelineState, MTLResourceOptions, MTLSize,
    MTLStoreAction, MTLTexture,
};
use objc2_quartz_core::CAMetalDrawable;
use spinext_metal::metal::{Buffer, Device};

/// The shader's source.
pub const SOURCE: &str = include_str!("present.metal");

/// The vertex function's name.
const VERTEX: &str = "spinext_timing_present_vertex";
/// The fragment function's name.
const FRAGMENT: &str = "spinext_timing_present_fragment";

/// The largest width or height presented (the renderer's own limit on a
/// surface's side).
pub const MAX_SIDE: u32 = 16384;

/// The drawable's pixel format.
pub const PIXEL_FORMAT: MTLPixelFormat = MTLPixelFormat::BGRA8Unorm;

type Queue = ProtocolObject<dyn MTLCommandQueue>;
type RenderPipeline = ProtocolObject<dyn MTLRenderPipelineState>;

/// What one present did.
#[derive(Clone, Debug, PartialEq)]
pub struct Presented {
    /// The present's command buffer's `GPUStartTime` and `GPUEndTime`,
    /// host seconds.
    pub gpu: (f64, f64),
    /// With a readback, the drawable's texture as presented: `width` by
    /// `height` pixels of 4 bytes, in the texture's memory order (blue,
    /// green, red, alpha), row by row.
    pub readback: Option<Vec<u8>>,
}

/// The present's queue, pipeline and uniform buffer on one device, for
/// one surface size.
pub struct Presenter {
    device: Retained<Device>,
    queue: Retained<Queue>,
    pipeline: Retained<RenderPipeline>,
    size: Retained<Buffer>,
    width: u32,
    height: u32,
}

impl Presenter {
    /// Compiles `present.metal` on `device`, makes the harness's command
    /// queue and the uniform buffer holding `width` and `height`, written
    /// here. Fails if either side is outside 1 to [`MAX_SIDE`] or the
    /// shader does not compile.
    pub fn new(device: &Device, width: u32, height: u32) -> Result<Presenter, String> {
        if !(1..=MAX_SIDE).contains(&width) || !(1..=MAX_SIDE).contains(&height) {
            return Err(format!(
                "a present of {width} x {height} (each side 1 to {MAX_SIDE})"
            ));
        }
        autoreleasepool(|_| {
            let library = device
                .newLibraryWithSource_options_error(&NSString::from_str(SOURCE), None)
                .map_err(|e| format!("present.metal: {}", e.localizedDescription()))?;
            let function = |name: &str| {
                library
                    .newFunctionWithName(&NSString::from_str(name))
                    .ok_or_else(|| format!("no function {name}"))
            };
            let desc = MTLRenderPipelineDescriptor::new();
            let (vertex, fragment) = (function(VERTEX)?, function(FRAGMENT)?);
            desc.setVertexFunction(Some(&vertex));
            desc.setFragmentFunction(Some(&fragment));
            // SAFETY: attachment 0 is within the descriptor's array.
            unsafe { desc.colorAttachments().objectAtIndexedSubscript(0) }
                .setPixelFormat(PIXEL_FORMAT);
            let pipeline = device
                .newRenderPipelineStateWithDescriptor_error(&desc)
                .map_err(|e| format!("present pipeline: {}", e.localizedDescription()))?;
            let queue = device
                .newCommandQueue()
                .ok_or("the present's command queue")?;
            let size = device
                .newBufferWithLength_options(
                    2 * size_of::<u32>(),
                    MTLResourceOptions::StorageModeShared,
                )
                .ok_or("the present's uniform buffer")?;
            // SAFETY: a shared buffer of two words, not yet used by the GPU.
            unsafe {
                let words = size.contents().cast::<u32>().as_ptr();
                words.write(width);
                words.add(1).write(height);
            }
            Ok(Presenter {
                device: device.retain(),
                queue,
                pipeline,
                size,
                width,
                height,
            })
        })
    }

    /// Whether the present runs on `device` (the same object).
    pub fn is_on(&self, device: &Device) -> bool {
        std::ptr::eq(&*self.device, device)
    }

    /// Presents `target` (the renderer's target buffer, its render
    /// complete) to `drawable`: the render pass, with `readback` a blit of
    /// the drawable's texture into a shared buffer after it, then
    /// `presentDrawable`, the commit and a wait until the command buffer
    /// completes. Fails, encoding nothing, if `target` holds fewer than
    /// `4 * width * height` bytes or the drawable's texture is not `width`
    /// by `height` [`PIXEL_FORMAT`]; fails if the command buffer does not
    /// complete.
    pub fn present(
        &self,
        drawable: &ProtocolObject<dyn CAMetalDrawable>,
        target: &Buffer,
        readback: bool,
    ) -> Result<Presented, String> {
        let (w, h) = (self.width as usize, self.height as usize);
        let bytes = 4 * w * h;
        if target.length() < bytes {
            return Err(format!(
                "the target buffer holds {} bytes, fewer than 4 x {w} x {h}",
                target.length()
            ));
        }
        autoreleasepool(|_| {
            let texture = drawable.texture();
            if texture.width() != w
                || texture.height() != h
                || texture.pixelFormat() != PIXEL_FORMAT
            {
                return Err(format!(
                    "the drawable is {} x {} {:?}, not {w} x {h} {PIXEL_FORMAT:?}",
                    texture.width(),
                    texture.height(),
                    texture.pixelFormat()
                ));
            }
            let cb = self
                .queue
                .commandBuffer()
                .ok_or("the present's command buffer")?;
            let pass = MTLRenderPassDescriptor::new();
            // SAFETY: attachment 0 is within the descriptor's array.
            let color = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
            color.setTexture(Some(&texture));
            color.setLoadAction(MTLLoadAction::DontCare);
            color.setStoreAction(MTLStoreAction::Store);
            let encoder = cb
                .renderCommandEncoderWithDescriptor(&pass)
                .ok_or("the present's render encoder")?;
            encoder.setRenderPipelineState(&self.pipeline);
            // SAFETY: `target` holds at least 4 * width * height bytes
            // (checked above) and the shader reads word `index` only for
            // `index < width * height`; `size` holds the two words the
            // shader reads.
            unsafe {
                encoder.setFragmentBuffer_offset_atIndex(Some(target), 0, 0);
                encoder.setFragmentBuffer_offset_atIndex(Some(&self.size), 0, 1);
                encoder.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::Triangle, 0, 3);
            }
            encoder.endEncoding();
            let copy = if readback {
                let out = self
                    .device
                    .newBufferWithLength_options(bytes, MTLResourceOptions::StorageModeShared)
                    .ok_or("the readback's buffer")?;
                let blit = cb.blitCommandEncoder().ok_or("the readback's encoder")?;
                // SAFETY: the copy is the texture's whole `w` by `h` extent
                // into a buffer of exactly `4 * w * h` bytes, 4 bytes per
                // pixel of a BGRA8 texture.
                unsafe {
                    blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toBuffer_destinationOffset_destinationBytesPerRow_destinationBytesPerImage(
                        &texture,
                        0,
                        0,
                        MTLOrigin { x: 0, y: 0, z: 0 },
                        MTLSize { width: w, height: h, depth: 1 },
                        &out,
                        0,
                        4 * w,
                        bytes,
                    );
                }
                blit.endEncoding();
                Some(out)
            } else {
                None
            };
            cb.presentDrawable(ProtocolObject::from_ref(drawable));
            cb.commit();
            cb.waitUntilCompleted();
            if cb.status() != MTLCommandBufferStatus::Completed {
                return Err(format!(
                    "the present's command buffer ended with status {:?}",
                    cb.status()
                ));
            }
            let readback = copy.map(|out| {
                // SAFETY: a shared buffer of `bytes` bytes whose writer, the
                // blit, has completed.
                unsafe { std::slice::from_raw_parts(out.contents().cast::<u8>().as_ptr(), bytes) }
                    .to_vec()
            });
            Ok(Presented {
                gpu: (cb.GPUStartTime(), cb.GPUEndTime()),
                readback,
            })
        })
    }
}
