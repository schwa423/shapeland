// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `cpu`, Spinext's reference implementation of `spinext/SPEC.md`: a
//! scalar, single-threaded [`Renderer`] that the faster implementations
//! are compared against byte for byte.
//!
//! `cpu` keeps raster values untiled and applies the tile size only
//! through the written set D_T, which R30 and R44 allow: how a raster is
//! stored is not specified, and only D_T depends on the tile size.

mod arith;
mod coverage;
mod rasterize;

use std::collections::BTreeMap;

use spinext_core::{
    Error, FillRule, Frame, Instance, PreparedFill, RasterId, RasterValue, Renderer, Target,
    TileSize, grow_damage, validate_prepared_fill, validate_render,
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

    /// Renders a frame (R40, R44) after checking it (R7). On error the
    /// target is unchanged.
    fn render(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> Result<(), Error> {
        validate_render(frame, target, |id| self.rasters.contains_key(&id))?;
        render_frame(&self.rasters, frame, tile, target);
        Ok(())
    }
}

/// R43: the written set D_T as one flag per surface pixel, row-major.
fn written_set(frame: &Frame, tile: TileSize) -> Vec<bool> {
    let w = frame.size.width as usize;
    let mut written = vec![false; w * frame.size.height as usize];
    for r in grow_damage(&frame.damage, tile, frame.size) {
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                written[y as usize * w + x as usize] = true;
            }
        }
    }
    written
}

/// R37 to R44 for a valid frame. Runs R40's per-pixel procedure for every
/// pixel of D_T at once: each entry of the stack is a whole-surface
/// buffer, and each step of R40 is applied to every written pixel. Writes
/// exactly the pixels of D_T.
///
/// Cost and memory per frame are therefore proportional to the surface
/// size times the number of groups opened, whatever the size of D_T: a
/// whole-surface buffer for the background and for each open group, a
/// whole-surface flag per pixel for D_T, and a whole-surface pass per
/// group closed and for the final write. Bounding these buffers is left
/// to S2.
fn render_frame(
    rasters: &BTreeMap<RasterId, Raster>,
    frame: &Frame,
    tile: TileSize,
    target: &mut Target,
) {
    let n = frame.size.width as usize * frame.size.height as usize;
    let written = written_set(frame, tile);

    // R40 step 1: the stack holds the background colour; no groups are
    // open.
    let mut stack: Vec<Vec<[u8; 4]>> = vec![vec![frame.background.to_bytes(); n]];
    let mut open: Vec<u32> = Vec::new();

    for k in &frame.instances {
        // R40 step 2, chain C_k (R13).
        let c = frame.chain(k.group);
        // R40 step 2a: while the open groups are not a prefix of C_k,
        // close the innermost open group.
        while !c.starts_with(&open) {
            let g = open
                .pop()
                .expect("the empty list is a prefix of every chain");
            close_group(frame, g, &mut stack, &written);
        }
        // R40 step 2b: while the open groups are a proper prefix of C_k,
        // open the next group of C_k: push (0, 0, 0, 0).
        while open.len() < c.len() {
            open.push(c[open.len()]);
            stack.push(vec![[0; 4]; n]);
        }
        // R40 step 2c: composite instance k's src onto the top.
        let top = stack.last_mut().expect("the stack holds the background");
        composite_instance(&rasters[&k.raster], k, frame, top, &written);
    }
    // R40 step 3: close all open groups, innermost first.
    while let Some(g) = open.pop() {
        close_group(frame, g, &mut stack, &written);
    }
    // R40: F is the single colour left on the stack.
    let out = stack.pop().expect("the stack holds the background");
    debug_assert!(stack.is_empty());

    // R44: write exactly D_T; every other pixel keeps its bytes.
    let bytes = target.as_bytes_mut();
    for (p, px) in out.iter().enumerate() {
        if written[p] {
            bytes[4 * p..4 * p + 4].copy_from_slice(px);
        }
    }
}

/// R40 step 4: closes group `g` at every written pixel. Pops the top
/// colour t, scales it by the group's opacity and composites the result
/// onto the new top.
fn close_group(frame: &Frame, g: u32, stack: &mut Vec<Vec<[u8; 4]>>, written: &[bool]) {
    let o = frame.group(g).expect("an open group exists").opacity;
    let t = stack.pop().expect("an open group has a buffer");
    let top = stack.last_mut().expect("the stack holds the background");
    for (p, (dst, &t)) in top.iter_mut().zip(&t).enumerate() {
        if written[p] {
            *dst = source_over(scale(t, o), *dst);
        }
    }
}

/// R40 step 4: t' = (div255(t_r·o_g), div255(t_g·o_g), div255(t_b·o_g),
/// div255(t_a·o_g)).
fn scale(t: [u8; 4], o: u8) -> [u8; 4] {
    t.map(|c| div255(u32::from(c) * u32::from(o)) as u8)
}

/// R37 to R39, R40 step 2c: composites instance `k`'s src onto `dst` at
/// every written pixel. Pixels where the instance's coverage is 0 are
/// skipped, which R41 allows: src is then (0, 0, 0, 0) and leaves dst
/// unchanged.
fn composite_instance(
    raster: &Raster,
    k: &Instance,
    frame: &Frame,
    dst: &mut [[u8; 4]],
    written: &[bool],
) {
    let (w, h) = (frame.size.width as usize, frame.size.height as usize);
    let (dx, dy) = (i64::from(k.dx), i64::from(k.dy));
    // R37: surface columns inside both the clip and the surface.
    let x0 = i64::from(k.clip.x0).max(0);
    let x1 = i64::from(k.clip.x1).min(w as i64);
    if x0 >= x1 {
        return;
    }
    let color = k.color.to_bytes();
    for (j, entries) in coverage::rows(&raster.value) {
        // R12: raster row j lands on surface row j + dy.
        let y = i64::from(j) + dy;
        if y < 0 || y >= h as i64 || y < i64::from(k.clip.y0) || y >= i64::from(k.clip.y1) {
            continue;
        }
        // R31: left of the row's first entry V is 0. Right of its last
        // entry V is 64 times the row's cover sum, which P3 makes 0 for
        // every fill `prepare` gives; a prepared fill built otherwise need
        // not be closed, so the sum is checked. Where V is 0 the coverage
        // is 0 and the pixel is skipped (R41), so only the span between
        // can change dst.
        let (first, last) = match (entries.first(), entries.last()) {
            (Some(first), Some(last)) => (first.i, last.i),
            _ => continue,
        };
        let closed = entries.iter().map(|e| e.cover).sum::<i64>() == 0;
        let x0 = x0.max(i64::from(first) + dx);
        let x1 = if closed {
            x1.min(i64::from(last) + 1 + dx)
        } else {
            x1
        };
        if x0 >= x1 {
            continue;
        }
        // R37: surface pixel x shows raster pixel x − dx. Within R7 these
        // indices fit in i32.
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
            dst[p] = source_over(src, dst[p]);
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
    std::array::from_fn(|c| (u32::from(src[c]) + div255(u32::from(dst[c]) * inv)) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use spinext_core::{Color, Group, Rect, Segment, SurfaceSize};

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
    fn r31_unclosed_row_covers_right_of_its_last_entry() {
        // One edge and no return: the row's cover sum is not 0, so R31
        // gives V = 64·Σcover right of the edge, out to the surface's
        // right side.
        let mut r = CpuRenderer::new();
        let id = r
            .rasterize(&fill(vec![Segment::new(0, 32, 0, 0)], FillRule::NonZero))
            .unwrap();
        let size = SurfaceSize::new(4, 1);
        let mut frame = Frame::new(size, Color::TRANSPARENT);
        frame
            .instances
            .push(instance(id, Color::new(255, 0, 0, 255), 255, size));
        let mut target = Target::new(size);
        r.render(&frame, TileSize::T4, &mut target).unwrap();
        assert_eq!(&target.as_bytes()[12..16], &[255, 0, 0, 255]);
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
            // background where written. R43 grows the damage to whole
            // tiles: at T4, (5, 3)-(13, 4) becomes x 4..16, y 0..4, which
            // misses both pixels; at T8 and T16 it covers both.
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

    /// A 1 × 1 frame on white with full-coverage instances of `raster`,
    /// one per (colour, opacity, group).
    fn one_pixel_frame(
        raster: RasterId,
        groups: Vec<Group>,
        items: &[([u8; 4], u8, u32)],
    ) -> Frame {
        let size = SurfaceSize::new(1, 1);
        let mut frame = Frame::new(size, Color::WHITE);
        frame.groups = groups;
        for &([r, g, b, a], opacity, group) in items {
            let mut k = instance(raster, Color::new(r, g, b, a), opacity, size);
            k.group = group;
            frame.instances.push(k);
        }
        frame
    }

    fn render_one(r: &mut CpuRenderer, frame: &Frame) -> [u8; 4] {
        let mut target = Target::new(frame.size);
        r.render(frame, TileSize::T4, &mut target).unwrap();
        target.as_bytes().try_into().unwrap()
    }

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    #[test]
    fn r40_step_4_scale() {
        assert_eq!(scale([0, 0, 255, 255], 128), [0, 0, 128, 128]);
        assert_eq!(scale([155, 0, 100, 255], 200), [122, 0, 78, 200]);
        assert_eq!(scale([9, 8, 7, 6], 255), [9, 8, 7, 6]);
        assert_eq!(scale([9, 8, 7, 6], 0), [0; 4]);
    }

    #[test]
    fn r40_example_9_5_group() {
        let mut r = CpuRenderer::new();
        let a = r.rasterize(&whole_pixel()).unwrap();
        let frame = one_pixel_frame(
            a,
            vec![Group {
                parent: 0,
                opacity: 128,
            }],
            &[(RED, 255, 1), (BLUE, 255, 1)],
        );
        assert_eq!(render_one(&mut r, &frame), [127, 127, 255, 255]);
    }

    #[test]
    fn r40_example_9_5_nested() {
        let mut r = CpuRenderer::new();
        let a = r.rasterize(&whole_pixel()).unwrap();
        let frame = one_pixel_frame(
            a,
            vec![
                Group {
                    parent: 0,
                    opacity: 200,
                },
                Group {
                    parent: 1,
                    opacity: 100,
                },
            ],
            &[(RED, 255, 1), (BLUE, 255, 2)],
        );
        assert_eq!(render_one(&mut r, &frame), [177, 55, 133, 255]);
    }

    #[test]
    fn r40_step_2a_closes_until_prefix() {
        // Group 1 holds group 2; group 3 is a sibling of 1. Instance
        // order: in 2, then in 3 (closes 2 and 1, opens 3), then in the
        // root (closes 3).
        let mut r = CpuRenderer::new();
        let a = r.rasterize(&whole_pixel()).unwrap();
        let frame = one_pixel_frame(
            a,
            vec![
                Group {
                    parent: 0,
                    opacity: 200,
                },
                Group {
                    parent: 1,
                    opacity: 100,
                },
                Group {
                    parent: 0,
                    opacity: 50,
                },
            ],
            &[(RED, 255, 2), (BLUE, 255, 3), ([0, 64, 0, 128], 255, 0)],
        );
        // By hand, R40: group 2's buffer is red; closing it gives
        // scale(red, 100) = (100, 0, 0, 100) onto (0, 0, 0, 0) in group 1;
        // closing 1: scale by 200 = (78, 0, 0, 78) onto white =
        // (78 + div255(255·177), ...) = (255, 177, 177, 255). Group 3:
        // blue, scaled by 50 = (0, 0, 50, 50) onto that = (div255(255·205),
        // div255(177·205), 50 + div255(177·205), 50 + div255(255·205)) =
        // (205, 142, 192, 255). Then (0, 64, 0, 128) in the root:
        // (div255(205·127), 64 + div255(142·127), div255(192·127),
        // 128 + div255(255·127)) = (102, 135, 96, 255).
        assert_eq!(render_one(&mut r, &frame), [102, 135, 96, 255]);
    }

    #[test]
    fn r41_single_instance_group_at_full_opacity_equals_root() {
        let mut r = CpuRenderer::new();
        let a = r.rasterize(&left_half()).unwrap();
        let grouped = one_pixel_frame(
            a,
            vec![Group {
                parent: 0,
                opacity: 255,
            }],
            &[([0, 0, 200, 200], 128, 1)],
        );
        let root = one_pixel_frame(a, vec![], &[([0, 0, 200, 200], 128, 0)]);
        assert_eq!(render_one(&mut r, &grouped), render_one(&mut r, &root));
    }

    #[test]
    fn r15_empty_group_has_no_effect() {
        let mut r = CpuRenderer::new();
        let a = r.rasterize(&whole_pixel()).unwrap();
        let with = one_pixel_frame(
            a,
            vec![Group {
                parent: 0,
                opacity: 7,
            }],
            &[([128, 0, 0, 128], 255, 0)],
        );
        let without = one_pixel_frame(a, vec![], &[([128, 0, 0, 128], 255, 0)]);
        assert_eq!(render_one(&mut r, &with), [255, 127, 127, 255]);
        assert_eq!(render_one(&mut r, &with), render_one(&mut r, &without));
    }

    #[test]
    fn r40_nesting_to_depth_32() {
        // A chain of 32 groups, each at opacity 255, holding one opaque
        // instance in the innermost: every close is exact (R41), so F is
        // the instance's colour. At opacity 254 each close changes it.
        let mut r = CpuRenderer::new();
        let a = r.rasterize(&whole_pixel()).unwrap();
        for (opacity, expected) in [
            (255u8, BLUE),
            (254, {
                // R40 step 4 applied 32 times to (0, 0, 255, 255), each onto
                // (0, 0, 0, 0), then the last onto white.
                let mut t = BLUE;
                for _ in 0..31 {
                    t = source_over(scale(t, 254), [0; 4]);
                }
                source_over(scale(t, 254), [255; 4])
            }),
        ] {
            let groups = (0..32).map(|g| Group { parent: g, opacity }).collect();
            let frame = one_pixel_frame(a, groups, &[(BLUE, 255, 32)]);
            assert_eq!(render_one(&mut r, &frame), expected, "opacity {opacity}");
        }
    }

    #[test]
    fn r44_groups_write_exactly_d_t() {
        // A group spanning the surface with damage on part of it: written
        // pixels hold F, the others their previous bytes.
        let mut r = CpuRenderer::new();
        let id = r.rasterize(&rectangle()).unwrap();
        let size = SurfaceSize::new(6, 6);
        let mut frame = Frame::new(size, Color::WHITE);
        frame.groups = vec![Group {
            parent: 0,
            opacity: 128,
        }];
        let mut k = instance(id, Color::new(255, 0, 0, 255), 255, size);
        k.group = 1;
        frame.instances.push(k);
        frame.damage = vec![Rect::new(1, 1, 2, 2)];
        let previous = Color::new(1, 2, 3, 4);
        let mut full = Target::filled(size, previous);
        let mut whole = frame.clone();
        whole.damage = vec![Rect::of_surface(size)];
        r.render(&whole, TileSize::T4, &mut full).unwrap();
        // Example 9.1's rectangle covers (1, 1) and (2, 1): red at
        // opacity 128 over white.
        assert_eq!(full.pixel(1, 1), Color::new(255, 127, 127, 255));
        assert_eq!(full.pixel(0, 1), Color::WHITE);
        for tile in TileSize::ALL {
            let mut target = Target::filled(size, previous);
            r.render(&frame, tile, &mut target).unwrap();
            let t = tile.pixels();
            for y in 0..6 {
                for x in 0..6 {
                    let expected = if x < t && y < t {
                        full.pixel(x, y)
                    } else {
                        previous
                    };
                    assert_eq!(target.pixel(x, y), expected, "{tile:?} ({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn r7_group_errors_leave_target_unchanged() {
        let mut r = CpuRenderer::new();
        let a = r.rasterize(&whole_pixel()).unwrap();
        let previous = Color::new(1, 2, 3, 4);
        // An instance in an unknown group, a parent not below its group,
        // and a group reopened after closing (R15).
        let unknown = one_pixel_frame(a, vec![], &[(RED, 255, 1)]);
        let parent = one_pixel_frame(
            a,
            vec![Group {
                parent: 1,
                opacity: 9,
            }],
            &[],
        );
        let reopened = one_pixel_frame(
            a,
            vec![Group {
                parent: 0,
                opacity: 9,
            }],
            &[(RED, 255, 1), (RED, 255, 0), (RED, 255, 1)],
        );
        for (frame, err) in [
            (
                unknown,
                Error::UnknownGroup {
                    instance: 0,
                    group: 1,
                },
            ),
            (
                parent,
                Error::InvalidParent {
                    group: 1,
                    parent: 1,
                },
            ),
            (
                reopened,
                Error::NotContiguous {
                    group: 1,
                    instance: 2,
                },
            ),
        ] {
            let mut target = Target::filled(frame.size, previous);
            assert_eq!(r.render(&frame, TileSize::T8, &mut target), Err(err));
            assert_eq!(target, Target::filled(frame.size, previous));
        }
    }

    #[test]
    fn r39_source_over_opaque_and_clear() {
        assert_eq!(source_over([0, 0, 0, 0], [9, 8, 7, 200]), [9, 8, 7, 200]);
        assert_eq!(source_over([1, 2, 3, 255], [9, 8, 7, 200]), [1, 2, 3, 255]);
        assert_eq!(source_color(0, 255, [255; 4]), [0; 4]);
        assert_eq!(source_color(128, 128, [0, 0, 200, 200]), [0, 0, 50, 50]);
    }
}
