// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A box for each closed loop of an oversized fill (D-150), macOS only,
//! pure: no window, no GPU.
//!
//! A path is a list of loops: each begins at its `MoveTo`, and a drawing
//! command never follows a `Close` (R9), so a loop is the commands from
//! one `MoveTo` to the next. Every loop is closed, by `Close` or
//! implicitly (R20). In each pixel row the signed covers of a closed loop
//! sum to 0, so in a pixel its box does not reach, on either side of it,
//! a loop adds 0 to the winding number, and both fill rules read only the
//! sum over the loops. A loop whose box misses G by more than
//! [`MARGIN_PX`] can therefore be left out before the clipper
//! ([`super::clip`]) walks it, and every pixel of G stays as it is.
//!
//! One outcome differs from the whole path's: a loop beside G that is
//! walked puts segments on G's border, so a fill that R21 refuses for its
//! number of segments may be within the limit, and drawn, without them.
//! Every other error is the same.
//!
//! [`Loops`] is made when a fill is first clipped, for a path of
//! [`MIN_COMMANDS`] commands or more with at least two loops, and holds
//! path units, so it serves every view. [`LoopCache`] keeps it while the
//! scene's fills are the same. A scene that clips nothing makes none.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

use spinext_core::limits::SUBPIXELS_PER_PIXEL;
use spinext_core::{Path, PathCommand, Point, validate_path};
use spinext_retain::WordBuild;
use spinext_testkit::scene::FillId;

use super::clip::{MAX_CLIP_SUBPIXELS, Region, transform};

/// A path of fewer commands has no boxes: walking it costs less than
/// keeping them. `frame_oracle.rs` counts segments against a builder that
/// clips the whole path, so no shape it clips may lose a loop: Tiger's
/// clipped shapes of several loops are below this.
pub const MIN_COMMANDS: usize = 256;

/// The least part of a path's commands, one in this many, that is worth
/// leaving out: the other loops are copied, 56 bytes a command, which
/// costs less than walking them but not nothing.
pub const LEAST_SHARE: usize = 4;

/// How far beyond G a loop's box must lie to be left out, px. One pixel
/// covers R20's rounding of the vertices to subpixels.
pub const MARGIN_PX: f64 = 1.0;

/// The loops of a path: where each begins and the box of its control
/// points (x0, y0, x1, y1), in path units.
#[derive(Clone, Debug, PartialEq)]
pub struct Loops {
    /// Each loop's first command, its `MoveTo`, in order.
    first: Vec<u32>,
    boxes: Vec<[f64; 4]>,
}

impl Loops {
    /// The loops of `path`, or `None` when no loop of it can be left out
    /// or it is not worth it: fewer than [`MIN_COMMANDS`] commands, one
    /// loop, a sequence R9 refuses or a point that is not finite (the
    /// clipper then sees the whole path and reports the error).
    pub fn of(path: &Path) -> Option<Loops> {
        if path.commands.len() < MIN_COMMANDS || validate_path(path).is_err() {
            return None;
        }
        let mut loops = Loops {
            first: Vec::new(),
            boxes: Vec::new(),
        };
        let mut finite = true;
        for (i, command) in path.commands.iter().enumerate() {
            if let PathCommand::MoveTo(p) = *command {
                loops.first.push(u32::try_from(i).ok()?);
                loops.boxes.push([p.x, p.y, p.x, p.y]);
            }
            let b = loops.boxes.last_mut()?;
            let mut add = |p: Point| {
                finite &= p.x.is_finite() && p.y.is_finite();
                *b = [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)];
            };
            match *command {
                PathCommand::MoveTo(p) | PathCommand::LineTo(p) => add(p),
                PathCommand::QuadTo(c, p) => {
                    add(c);
                    add(p);
                }
                PathCommand::CubicTo(c1, c2, p) => {
                    add(c1);
                    add(c2);
                    add(p);
                }
                PathCommand::Close => {}
            }
        }
        (finite && loops.first.len() > 1).then_some(loops)
    }

    /// `path`, which these are the loops of, without the loops that miss
    /// `region`'s G, as [`super::clip::clip_fill`] places it with `l`,
    /// `shift` and `region`; `path` itself when they have less than one in
    /// [`LEAST_SHARE`] of its commands.
    pub fn near<'a>(
        &self,
        path: &'a Path,
        l: [[f64; 2]; 2],
        shift: [f64; 2],
        region: &Region,
    ) -> Cow<'a, Path> {
        // The commands that stay, in runs, and how many they are.
        let mut runs: Vec<Range<usize>> = Vec::new();
        let mut stay = 0;
        // The loops from `from` on, up to the one looked at, all stay.
        let mut from = 0;
        let start = |i: usize| match self.first.get(i) {
            Some(&c) => c as usize,
            None => path.commands.len(),
        };
        let mut close = |run: Range<usize>| {
            if !run.is_empty() {
                stay += run.len();
                runs.push(run);
            }
        };
        for (i, b) in self.boxes.iter().enumerate() {
            if misses(*b, l, shift, region) {
                close(start(from)..start(i));
                from = i + 1;
            }
        }
        close(start(from)..path.commands.len());
        if (path.commands.len() - stay) * LEAST_SHARE < path.commands.len() {
            return Cow::Borrowed(path);
        }
        let mut commands = Vec::with_capacity(stay);
        for run in runs {
            commands.extend_from_slice(&path.commands[run]);
        }
        Cow::Owned(Path { commands })
    }
}

/// Whether the loop with the box `b` (path units) lies more than
/// [`MARGIN_PX`] beyond G. Its control points are placed by the clipper's
/// own expressions, which are monotone in each coordinate, so the four
/// corners' box holds every one of them. `false` for a loop that reaches
/// beyond the vertices the clipper takes: it is walked, and refused.
fn misses(b: [f64; 4], l: [[f64; 2]; 2], shift: [f64; 2], region: &Region) -> bool {
    let (x0, x1) = (b[0] + shift[0], b[2] + shift[0]);
    let (y0, y1) = (b[1] + shift[1], b[3] + shift[1]);
    let at = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].map(|(x, y)| transform(l, x, y));
    let far = MAX_CLIP_SUBPIXELS as f64 / f64::from(SUBPIXELS_PER_PIXEL);
    let axis = |v: [f64; 4], a: usize| -> Option<bool> {
        let lo = v[0].min(v[1]).min(v[2].min(v[3]));
        let hi = v[0].max(v[1]).max(v[2].max(v[3]));
        // From O, as the clipper bounds its vertices, with a pixel to
        // spare for the rounding.
        let from_o = (region.offset[a] - region.origin[a]) as f64;
        let inside = |v: f64| v.abs() < far - 1.0 && (v + from_o).abs() < far - 1.0;
        if !(inside(lo) && inside(hi)) {
            return None;
        }
        let d = region.offset[a] as f64;
        let (g0, g1) = (region.guard[a] as f64, region.guard[a + 2] as f64);
        Some(hi + d < g0 - MARGIN_PX || lo + d > g1 + MARGIN_PX)
    };
    match (axis(at.map(|p| p.0), 0), axis(at.map(|p| p.1), 1)) {
        (Some(x), Some(y)) => x || y,
        _ => false,
    }
}

/// The loops of the fills clipped so far in one scene, by fill (`None`
/// for a fill [`Loops::of`] has none for).
#[derive(Debug, Default)]
pub(super) struct LoopCache {
    of: HashMap<FillId, Option<Loops>, WordBuild>,
}

impl LoopCache {
    /// [`Loops::near`] of the path `path` of `fill`, its loops found the
    /// first time; the whole path when it has none.
    pub(super) fn near<'a>(
        &mut self,
        fill: FillId,
        path: &'a Path,
        l: [[f64; 2]; 2],
        shift: [f64; 2],
        region: &Region,
    ) -> Cow<'a, Path> {
        match self.of.entry(fill).or_insert_with(|| Loops::of(path)) {
            Some(loops) => loops.near(path, l, shift, region),
            None => Cow::Borrowed(path),
        }
    }

    /// Forgets every fill: when the scene's fills are not the ones the
    /// loops were found in.
    pub(super) fn clear(&mut self) {
        *self = LoopCache::default();
    }
}

#[cfg(test)]
#[path = "loops_tests.rs"]
mod tests;
