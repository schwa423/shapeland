// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The trait every implementation (`cpu`, `simd`, `metal`) implements, so
//! that one conformance suite runs against all of them (R46, R47).

use crate::damage::TileSize;
use crate::error::Error;
use crate::frame::{Frame, RasterId, validate_frame_with_images};
use crate::image::{ImageDesc, ImageId, TexelRect};
use crate::prepared::PreparedFill;
use crate::raster::RasterValue;
use crate::target::Target;
use crate::timeline::TimelineValue;
use alloc::vec::Vec;

/// A Spinext implementation. It owns the rasters it makes and hands out
/// [`RasterId`]s for them; frames refer to rasters by those ids. Methods
/// take `&mut self` so that an implementation may hold and update GPU
/// resources. The trait is object safe, so a test body can take
/// `&mut dyn Renderer`.
///
/// A raster id is never reused within a renderer's lifetime: after
/// [`Renderer::release`], no later [`Renderer::rasterize`] returns that id
/// again. A batch of GPU work that ends in error, a lost device included,
/// is [`Error::GpuFailed`] (design/030). Any other failure outside those
/// `SPEC.md` defines, such as an allocation failure, panics; [`Error`] has
/// no variant for it.
///
/// This trait is unrelated to Shapeland's own `Renderer` trait. It has no
/// per-stage interfaces: `metal`'s stage seams are in
/// `spinext_metal::renderer::testing`, and its staged model in
/// `spinext_metal::model`.
pub trait Renderer {
    /// A short name for test reports, such as `"cpu"`.
    fn name(&self) -> &str;

    /// Rasterizes a prepared fill (section 4) and retains the raster (R11).
    /// Fails with [`Error::TooManySegments`] or
    /// [`Error::PreparedVertexOutOfRange`] as [`crate::validate_prepared_fill`]
    /// checks.
    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error>;

    /// Rasterizes every fill of `fills` (section 4), retains their rasters
    /// (R11) and returns their ids in slice order: the k-th id names the
    /// raster of `fills[k]`.
    ///
    /// - The rasters are those of one [`Renderer::rasterize`] call per
    ///   fill in slice order: each has the raster value that call would
    ///   give. The ids are distinct from each other and from every id the
    ///   renderer returned before, as for `rasterize`; they need not equal
    ///   the ids those calls would return. A fill that occurs more than
    ///   once gets one raster per occurrence, each with its own id.
    /// - An empty slice returns an empty list and retains nothing.
    /// - If any fill fails [`crate::validate_prepared_fill`], the call
    ///   fails with the error of the first such fill in slice order
    ///   ([`Error::TooManySegments`] or [`Error::PreparedVertexOutOfRange`])
    ///   and retains no raster of the call: afterwards the renderer holds
    ///   exactly the rasters it held before, with their values unchanged.
    fn rasterize_all(&mut self, fills: &[PreparedFill]) -> Result<Vec<RasterId>, Error> {
        for fill in fills {
            crate::prepared::validate_prepared_fill(fill)?;
        }
        fills.iter().map(|fill| self.rasterize(fill)).collect()
    }

    /// Releases a raster. Its id becomes unknown. Fails with
    /// [`Error::UnknownRaster`] if the id is not held.
    fn release(&mut self, raster: RasterId) -> Result<(), Error>;

    /// The raster value of a held raster in canonical form (R29, R30).
    /// Fails with [`Error::UnknownRaster`] if the id is not held.
    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error>;

    /// Renders `frame` into `target` with tile size `tile` (R44): writes
    /// exactly the pixels of D_T with their full-frame values and leaves
    /// every other pixel unchanged. On error the target is unchanged (R7).
    /// Errors are those of [`validate_render`], in its order; for a
    /// renderer that holds images, of [`validate_render_with_images`].
    fn render(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> Result<(), Error>;

    /// Makes an image, every texel zero (R49), and returns its id, which
    /// no earlier call returned. Fails with [`Error::ImageSize`] beyond
    /// R7's limits and then makes none.
    ///
    /// The default is for a renderer that holds no images: it fails with
    /// [`Error::NoImages`] whatever `desc` is.
    fn create_image(&mut self, desc: ImageDesc) -> Result<ImageId, Error> {
        let _ = desc;
        Err(Error::NoImages)
    }

    /// Writes the texels of `rect`: `bytes` is its rows from the top, with
    /// no padding, each texel four bytes r, g, b, a of a colour image or
    /// one byte of a coverage image. Every later render that draws the
    /// image sees them, and no earlier one.
    ///
    /// Fails with [`Error::UnknownImage`] if the image is not held, then
    /// as [`ImageDesc::validate_write`]; the image is then unchanged.
    fn write_image(&mut self, image: ImageId, rect: TexelRect, bytes: &[u8]) -> Result<(), Error> {
        let _ = (rect, bytes);
        Err(Error::UnknownImage { image, paint: None })
    }

    /// Releases an image. Its id becomes unknown. Fails with
    /// [`Error::UnknownImage`] if the id is not held.
    fn release_image(&mut self, image: ImageId) -> Result<(), Error> {
        Err(Error::UnknownImage { image, paint: None })
    }
}

/// A raster's size as its renderer stores it, counted in the canonical
/// form of the raster pool ([`crate::layout`]): 16 bytes per
/// [`crate::layout::Entry`], 4 per row start, and 32 for its
/// [`crate::layout::RasterHeader`]. Its entries are the pixels of its
/// raster value (R29, R30) on every renderer. Its row starts are the
/// ones the renderer keeps: `rows + 1` with the rows running from the
/// first row holding an entry to the last (0 for an empty raster), or
/// more where a renderer reserves a raster's rows before it knows them.
/// So two renderers may report different sizes for one raster value.
///
/// `exact` once the number is final; else `bytes` is an upper bound on
/// it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RasterBytes {
    /// The size in bytes, or an upper bound on it.
    pub bytes: u64,
    /// Whether `bytes` is the size rather than a bound.
    pub exact: bool,
}

impl RasterBytes {
    /// The bytes of a raster of `entries` entries and `row_starts` row
    /// starts (its rows + 1), in the canonical form.
    ///
    /// ```
    /// use spinext_core::RasterBytes;
    /// // 3 entries over 2 rows: 3 row starts and the header.
    /// assert_eq!(RasterBytes::size(3, 3), 3 * 16 + 3 * 4 + 32);
    /// ```
    pub const fn size(entries: u64, row_starts: u64) -> u64 {
        16 * entries + 4 * row_starts + 32
    }
}

/// What the retention layer asks of a renderer beyond [`Renderer`]: the
/// timeline's queries (design/014, "The public surface") and a raster's
/// size. Nothing here blocks except [`Intermediates::wait_until`].
///
/// A renderer that finishes every call before returning (`cpu`, `simd`)
/// has only [`TimelineValue::default()`]: it is both the last value
/// issued and the completed one.
pub trait Intermediates: Renderer {
    /// The completed value: every command buffer up to it has finished.
    /// Never blocks.
    fn completed(&self) -> TimelineValue;

    /// The value after which `raster` can be read: `None` while its fill
    /// is queued (no command buffer has been given it yet). Never blocks.
    /// Fails with [`Error::UnknownRaster`] if `raster` is not held.
    fn ready_at(&self, raster: RasterId) -> Result<Option<TimelineValue>, Error>;

    /// Returns once [`Intermediates::completed`] is at least `value`: the
    /// one call of these that blocks. Panics if `value` is above the last
    /// value issued, since it would never complete.
    fn wait_until(&self, value: TimelineValue);

    /// The size of `raster` in the canonical form ([`RasterBytes`]):
    /// exact once the renderer knows it, else an upper bound. Never
    /// blocks. Fails with [`Error::UnknownRaster`] if `raster` is not
    /// held.
    fn bytes(&self, raster: RasterId) -> Result<RasterBytes, Error>;
}

/// Checks a render's inputs before any pixel is written: first
/// [`crate::validate_frame`] with `is_known` resolving raster ids, then
/// that the target's size equals the frame's surface size. Every image is
/// unknown.
pub fn validate_render(
    frame: &Frame,
    target: &Target,
    is_known: impl FnMut(RasterId) -> bool,
) -> Result<(), Error> {
    validate_render_with_images(frame, target, is_known, |_| None)
}

/// [`validate_render`] for a renderer that holds images: first
/// [`validate_frame_with_images`], then that the target's size equals the
/// frame's surface size.
pub fn validate_render_with_images(
    frame: &Frame,
    target: &Target,
    is_known: impl FnMut(RasterId) -> bool,
    image_of: impl FnMut(ImageId) -> Option<ImageDesc>,
) -> Result<(), Error> {
    validate_frame_with_images(frame, is_known, image_of)?;
    if target.size() != frame.size {
        return Err(Error::TargetSizeMismatch {
            target: target.size(),
            frame: frame.size,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Color;
    use crate::frame::{Instance, Rect, SurfaceSize};
    use crate::prepared::validate_prepared_fill;
    use alloc::collections::BTreeMap;

    /// A renderer that keeps raster values but draws nothing, to show the
    /// trait can be implemented and used through `dyn`.
    #[derive(Default)]
    struct Stub {
        next: u32,
        rasters: BTreeMap<RasterId, RasterValue>,
    }

    impl Renderer for Stub {
        fn name(&self) -> &str {
            "stub"
        }

        fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
            validate_prepared_fill(fill)?;
            let id = RasterId(self.next);
            self.next += 1;
            self.rasters.insert(id, RasterValue::new());
            Ok(id)
        }

        fn release(&mut self, raster: RasterId) -> Result<(), Error> {
            self.rasters
                .remove(&raster)
                .map(|_| ())
                .ok_or(Error::UnknownRaster {
                    raster,
                    instance: None,
                })
        }

        fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
            self.rasters
                .get(&raster)
                .cloned()
                .ok_or(Error::UnknownRaster {
                    raster,
                    instance: None,
                })
        }

        fn render(
            &mut self,
            frame: &Frame,
            _tile: TileSize,
            target: &mut Target,
        ) -> Result<(), Error> {
            validate_render(frame, target, |id| self.rasters.contains_key(&id))
        }
    }

    fn exercise(r: &mut dyn Renderer) {
        let id = r.rasterize(&PreparedFill::default()).unwrap();
        assert_eq!(r.raster_value(id), Ok(RasterValue::new()));

        let size = SurfaceSize::new(4, 4);
        let mut frame = Frame::new(size, Color::WHITE);
        frame.instances.push(Instance {
            raster: id,
            dx: 0,
            dy: 0,
            color: Color::WHITE,
            opacity: 255,
            clip: Rect::of_surface(size),
            group: 0,
        });
        let mut target = Target::new(size);
        assert_eq!(r.render(&frame, TileSize::T4, &mut target), Ok(()));

        let mut small = Target::new(SurfaceSize::new(2, 4));
        assert_eq!(
            r.render(&frame, TileSize::T4, &mut small),
            Err(Error::TargetSizeMismatch {
                target: SurfaceSize::new(2, 4),
                frame: size
            })
        );

        r.release(id).unwrap();
        let unknown = Err(Error::UnknownRaster {
            raster: id,
            instance: None,
        });
        assert_eq!(r.release(id), unknown);
        assert_eq!(r.raster_value(id), unknown.map(|()| RasterValue::new()));
        assert_eq!(
            r.render(&frame, TileSize::T8, &mut target),
            Err(Error::UnknownRaster {
                raster: id,
                instance: Some(0)
            })
        );
    }

    #[test]
    fn trait_is_usable_through_dyn() {
        let mut stub = Stub::default();
        assert_eq!(stub.name(), "stub");
        exercise(&mut stub);
    }
}
