// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `cpu`, Spinext's reference implementation of `spinext/SPEC.md`: a
//! scalar, single-threaded [`Renderer`] that the faster implementations
//! are compared against byte for byte.

mod arith;
mod coverage;
mod rasterize;

use std::collections::BTreeMap;

use spinext_core::{
    Error, FillRule, Frame, PreparedFill, RasterId, RasterValue, Renderer, Target, TileSize,
    grow_damage, validate_prepared_fill, validate_render,
};

use crate::arith::div255;

/// R11: a retained raster, its raster value with its fill rule.
#[derive(Debug)]
struct Raster {
    value: RasterValue,
    rule: FillRule,
}

/// The `cpu` renderer. It rasterizes prepared fills (section 4), retains
/// their rasters, and composites frames (sections 5 to 7). Raster ids are
/// never reused within one renderer.
#[derive(Debug)]
pub struct CpuRenderer {
    /// The id the next raster gets. Ids are handed out in increasing
    /// order and never decrease, so a released id is never returned
    /// again.
    next_id: u32,
    rasters: BTreeMap<RasterId, Raster>,
}

impl CpuRenderer {
    /// A renderer holding no rasters.
    pub fn new() -> Self {
        Self {
            next_id: 0,
            rasters: BTreeMap::new(),
        }
    }

    fn unknown(raster: RasterId) -> Error {
        Error::UnknownRaster {
            raster,
            instance: None,
        }
    }
}

impl Default for CpuRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl Renderer for CpuRenderer {
    fn name(&self) -> &str {
        "cpu"
    }

    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        validate_prepared_fill(fill)?;
        let value = rasterize::raster_value(&fill.segments);
        let id = RasterId(self.next_id);
        self.next_id = self
            .next_id
            .checked_add(1)
            .expect("raster ids exhausted: ids are never reused");
        self.rasters.insert(
            id,
            Raster {
                value,
                rule: fill.rule,
            },
        );
        Ok(id)
    }

    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.rasters
            .remove(&raster)
            .map(|_| ())
            .ok_or(Self::unknown(raster))
    }

    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        self.rasters
            .get(&raster)
            .map(|r| r.value.clone())
            .ok_or(Self::unknown(raster))
    }

    /// Renders frames whose instances are all in the root group. Frames
    /// with an instance in a group are not yet supported and panic.
    fn render(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> Result<(), Error> {
        validate_render(frame, target, |id| self.rasters.contains_key(&id))?;
        if frame.instances.iter().any(|k| k.group != 0) {
            unimplemented!("CpuRenderer::render with groups");
        }
        render_root_only(&self.rasters, frame, tile, target);
        Ok(())
    }
}

/// R37 to R44 for a valid frame whose instances are all in the root: the
/// stack of R40 then never holds more than one colour, so every pixel's
/// F is the background with each instance's src composited on in
/// z-order. Writes exactly the pixels of D_T.
fn render_root_only(
    rasters: &BTreeMap<RasterId, Raster>,
    frame: &Frame,
    tile: TileSize,
    target: &mut Target,
) {
    let (w, h) = (frame.size.width as usize, frame.size.height as usize);

    // R43: the written set D_T.
    let mut written = vec![false; w * h];
    for r in grow_damage(&frame.damage, tile, frame.size) {
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                written[y as usize * w + x as usize] = true;
            }
        }
    }

    // R40 step 1: every pixel starts as the background.
    let mut out = vec![frame.background.to_bytes(); w * h];

    // R40 step 2c for each instance in z-order. Pixels where the instance's
    // coverage is 0 are skipped, which R41 allows: src is then
    // (0, 0, 0, 0) and leaves dst unchanged.
    for k in &frame.instances {
        let raster = &rasters[&k.raster];
        let (dx, dy) = (i64::from(k.dx), i64::from(k.dy));
        // R37: surface columns inside both the clip and the surface.
        let x0 = i64::from(k.clip.x0).max(0);
        let x1 = i64::from(k.clip.x1).min(w as i64);
        if x0 >= x1 {
            continue;
        }
        let color = k.color.to_bytes();
        for (j, entries) in coverage::rows(&raster.value) {
            // R12: raster row j lands on surface row j + dy.
            let y = i64::from(j) + dy;
            if y < 0 || y >= h as i64 || y < i64::from(k.clip.y0) || y >= i64::from(k.clip.y1) {
                continue;
            }
            // R37: surface pixel x shows raster pixel x − dx. Within R7
            // these indices fit in i32.
            let i0 = i32::try_from(x0 - dx).expect("raster column fits in i32");
            let i1 = i32::try_from(x1 - dx).expect("raster column fits in i32");
            let values = coverage::row_values(&entries, i0, i1);
            for (x, &v) in (x0..x1).zip(&values) {
                let p = y as usize * w + x as usize;
                if !written[p] {
                    continue;
                }
                let cov = coverage::coverage(v, raster.rule);
                if cov == 0 {
                    continue;
                }
                let src = source_color(cov, k.opacity, color);
                out[p] = source_over(src, out[p]);
            }
        }
    }

    // R44: write exactly D_T; every other pixel keeps its bytes.
    let bytes = target.as_bytes_mut();
    for (p, px) in out.iter().enumerate() {
        if written[p] {
            bytes[4 * p..4 * p + 4].copy_from_slice(px);
        }
    }
}

/// R38: the source colour of an instance with coverage `cov`, opacity
/// `o` and colour `color`.
fn source_color(cov: u8, o: u8, color: [u8; 4]) -> [u8; 4] {
    // R38: s = div255(cov·o).
    let s = div255(u32::from(cov) * u32::from(o));
    // R38: src = (div255(r·s), div255(g·s), div255(b·s), div255(a·s)).
    color.map(|c| div255(u32::from(c) * s) as u8)
}

/// R39: src composited onto dst, per channel
/// out_c = src_c + div255(dst_c·(255 − src_a)).
fn source_over(src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    let inv = 255 - u32::from(src[3]);
    let mut out = [0u8; 4];
    for c in 0..4 {
        out[c] = (u32::from(src[c]) + div255(u32::from(dst[c]) * inv)) as u8;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use spinext_core::{Color, Instance, Rect, Segment, SurfaceSize};

    fn fill(segments: Vec<Segment>, rule: FillRule) -> PreparedFill {
        PreparedFill { segments, rule }
    }

    /// Example 9.1's prepared rectangle.
    fn rectangle() -> PreparedFill {
        fill(
            vec![
                Segment::new(32, 32, 96, 32),
                Segment::new(96, 32, 96, 64),
                Segment::new(96, 64, 32, 64),
                Segment::new(32, 64, 32, 32),
            ],
            FillRule::NonZero,
        )
    }

    /// A unit square at the origin, clockwise, covering pixel (0, 0).
    fn whole_pixel() -> PreparedFill {
        fill(
            vec![
                Segment::new(0, 0, 32, 0),
                Segment::new(32, 0, 32, 32),
                Segment::new(32, 32, 0, 32),
                Segment::new(0, 32, 0, 0),
            ],
            FillRule::NonZero,
        )
    }

    /// The left half of pixel (0, 0), V = −1024 (example 9.4).
    fn left_half() -> PreparedFill {
        fill(
            vec![
                Segment::new(0, 0, 16, 0),
                Segment::new(16, 0, 16, 32),
                Segment::new(16, 32, 0, 32),
                Segment::new(0, 32, 0, 0),
            ],
            FillRule::NonZero,
        )
    }

    fn instance(raster: RasterId, color: Color, opacity: u8, size: SurfaceSize) -> Instance {
        Instance {
            raster,
            dx: 0,
            dy: 0,
            color,
            opacity,
            clip: Rect::of_surface(size),
            group: 0,
        }
    }

    #[test]
    fn name() {
        assert_eq!(CpuRenderer::new().name(), "cpu");
    }

    #[test]
    fn r29_raster_value_and_r11_retention() {
        let mut r = CpuRenderer::new();
        let id = r.rasterize(&rectangle()).unwrap();
        let expected: RasterValue = [(1, 1, -32, 0), (3, 1, 32, 0)].into_iter().collect();
        assert_eq!(r.raster_value(id), Ok(expected.clone()));
        // Reading the value does not change the raster.
        assert_eq!(r.raster_value(id), Ok(expected));
    }

    #[test]
    fn r22_empty_fill_gives_empty_raster() {
        let mut r = CpuRenderer::new();
        let id = r.rasterize(&PreparedFill::default()).unwrap();
        assert_eq!(r.raster_value(id), Ok(RasterValue::new()));
    }

    #[test]
    fn r7_prepared_fill_limits_are_errors() {
        let mut r = CpuRenderer::new();
        let m = spinext_core::limits::MAX_PREPARED_COORDINATE;
        let bad = fill(vec![Segment::new(0, 0, m + 1, 5)], FillRule::NonZero);
        assert_eq!(
            r.rasterize(&bad),
            Err(Error::PreparedVertexOutOfRange {
                x: (m + 1).into(),
                y: 5.into()
            })
        );
        // A failed rasterize holds nothing and uses no id.
        let id = r.rasterize(&rectangle()).unwrap();
        assert_eq!(id, RasterId(0));
    }

    #[test]
    fn raster_ids_are_never_reused() {
        let mut r = CpuRenderer::new();
        let a = r.rasterize(&rectangle()).unwrap();
        let b = r.rasterize(&rectangle()).unwrap();
        assert_ne!(a, b);
        r.release(a).unwrap();
        r.release(b).unwrap();
        let c = r.rasterize(&rectangle()).unwrap();
        assert!(c != a && c != b);
        // Equal fills give equal raster values under distinct ids (R30).
        let d = r.rasterize(&rectangle()).unwrap();
        assert_ne!(c, d);
        assert_eq!(r.raster_value(c), r.raster_value(d));
    }

    #[test]
    fn release_and_unknown_ids() {
        let mut r = CpuRenderer::new();
        let id = r.rasterize(&rectangle()).unwrap();
        r.release(id).unwrap();
        let unknown = Error::UnknownRaster {
            raster: id,
            instance: None,
        };
        assert_eq!(r.release(id), Err(unknown));
        assert_eq!(r.raster_value(id), Err(unknown));
        let never = RasterId(77);
        assert_eq!(
            r.release(never),
            Err(Error::UnknownRaster {
                raster: never,
                instance: None
            })
        );
    }

    #[test]
    fn r37_coverage_frame_example_9_1() {
        let mut r = CpuRenderer::new();
        let id = r.rasterize(&rectangle()).unwrap();
        let size = SurfaceSize::new(5, 3);
        let mut frame = Frame::new(size, Color::TRANSPARENT);
        frame.instances.push(instance(id, Color::WHITE, 255, size));
        let mut target = Target::new(size);
        r.render(&frame, TileSize::T8, &mut target).unwrap();
        let red: Vec<u8> = target.as_bytes().chunks_exact(4).map(|p| p[0]).collect();
        #[rustfmt::skip]
        assert_eq!(red, vec![
            0, 0, 0, 0, 0,
            0, 255, 255, 0, 0,
            0, 0, 0, 0, 0,
        ]);
    }

    #[test]
    fn r37_offset_and_clip() {
        let mut r = CpuRenderer::new();
        let id = r.rasterize(&rectangle()).unwrap();
        let size = SurfaceSize::new(4, 2);
        let mut frame = Frame::new(size, Color::TRANSPARENT);
        let mut k = instance(id, Color::WHITE, 255, size);
        // Raster pixels (1, 1), (2, 1) land on (0, 0), (1, 0); the clip
        // keeps only column 1.
        k.dx = -1;
        k.dy = -1;
        k.clip = Rect::new(1, -5, 9, 9);
        frame.instances.push(k);
        let mut target = Target::new(size);
        r.render(&frame, TileSize::T4, &mut target).unwrap();
        let red: Vec<u8> = target.as_bytes().chunks_exact(4).map(|p| p[0]).collect();
        assert_eq!(red, vec![0, 255, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn r37_covers_left_of_the_surface_count() {
        // The rectangle's left edge lies left of the surface.
        let mut r = CpuRenderer::new();
        let id = r.rasterize(&rectangle()).unwrap();
        let size = SurfaceSize::new(1, 1);
        let mut frame = Frame::new(size, Color::TRANSPARENT);
        let mut k = instance(id, Color::WHITE, 255, size);
        k.dx = -2;
        k.dy = -1;
        frame.instances.push(k);
        let mut target = Target::new(size);
        r.render(&frame, TileSize::T4, &mut target).unwrap();
        assert_eq!(target.as_bytes(), &[255, 255, 255, 255]);
    }

    #[test]
    fn r38_r39_example_9_4() {
        let mut r = CpuRenderer::new();
        let a = r.rasterize(&whole_pixel()).unwrap();
        let b = r.rasterize(&left_half()).unwrap();
        let size = SurfaceSize::new(1, 1);
        let mut frame = Frame::new(size, Color::WHITE);
        frame
            .instances
            .push(instance(a, Color::new(128, 0, 0, 128), 255, size));
        let mut target = Target::new(size);
        r.render(&frame, TileSize::T4, &mut target).unwrap();
        assert_eq!(target.as_bytes(), &[255, 127, 127, 255]);

        frame
            .instances
            .push(instance(b, Color::new(0, 0, 200, 200), 128, size));
        r.render(&frame, TileSize::T4, &mut target).unwrap();
        assert_eq!(target.as_bytes(), &[205, 102, 152, 255]);
    }

    #[test]
    fn r38_r39_example_9_5_root_variant() {
        // Both instances in the root with opacity 128 each.
        let mut r = CpuRenderer::new();
        let a = r.rasterize(&whole_pixel()).unwrap();
        let size = SurfaceSize::new(1, 1);
        let mut frame = Frame::new(size, Color::WHITE);
        frame
            .instances
            .push(instance(a, Color::new(255, 0, 0, 255), 128, size));
        frame
            .instances
            .push(instance(a, Color::new(0, 0, 255, 255), 128, size));
        let mut target = Target::new(size);
        r.render(&frame, TileSize::T16, &mut target).unwrap();
        assert_eq!(target.as_bytes(), &[127, 63, 191, 255]);
    }

    #[test]
    fn r44_writes_exactly_d_t() {
        let mut r = CpuRenderer::new();
        let id = r.rasterize(&whole_pixel()).unwrap();
        let size = SurfaceSize::new(20, 12);
        let mut frame = Frame::new(size, Color::new(10, 20, 30, 40));
        frame.instances.push(instance(id, Color::WHITE, 255, size));
        // Example 9.6's damage.
        frame.damage = vec![
            Rect::new(5, 3, 13, 4),
            Rect::new(18, 10, 30, 11),
            Rect::new(7, 7, 7, 9),
        ];
        let previous = Color::new(1, 2, 3, 4);
        for (tile, written) in [
            (TileSize::T4, 64),
            (TileSize::T8, 144),
            (TileSize::T16, 240),
        ] {
            let mut target = Target::filled(size, previous);
            r.render(&frame, tile, &mut target).unwrap();
            let px: Vec<&[u8]> = target.as_bytes().chunks_exact(4).collect();
            let changed = px.iter().filter(|p| **p != previous.to_bytes()).count();
            assert_eq!(changed, written, "{tile:?}");
            // Pixel (0, 0) holds the instance where written; (2, 2) the
            // background where written.
            let at = |x: usize, y: usize| px[y * 20 + x];
            if tile != TileSize::T4 {
                assert_eq!(at(0, 0), &[255, 255, 255, 255]);
                assert_eq!(at(2, 2), &[10, 20, 30, 40]);
            } else {
                assert_eq!(at(2, 2), &previous.to_bytes());
            }
        }
    }

    #[test]
    fn render_errors_leave_target_unchanged() {
        let mut r = CpuRenderer::new();
        let id = r.rasterize(&whole_pixel()).unwrap();
        r.release(id).unwrap();
        let size = SurfaceSize::new(2, 2);
        let mut frame = Frame::new(size, Color::WHITE);
        frame.instances.push(instance(id, Color::WHITE, 255, size));
        let mut target = Target::new(size);
        assert_eq!(
            r.render(&frame, TileSize::T4, &mut target),
            Err(Error::UnknownRaster {
                raster: id,
                instance: Some(0)
            })
        );
        assert_eq!(target, Target::new(size));
    }

    #[test]
    fn r39_source_over_opaque_and_clear() {
        assert_eq!(source_over([0, 0, 0, 0], [9, 8, 7, 200]), [9, 8, 7, 200]);
        assert_eq!(source_over([1, 2, 3, 255], [9, 8, 7, 200]), [1, 2, 3, 255]);
        assert_eq!(source_color(0, 255, [255; 4]), [0; 4]);
        assert_eq!(source_color(128, 128, [0, 0, 200, 200]), [0, 0, 50, 50]);
    }
}
