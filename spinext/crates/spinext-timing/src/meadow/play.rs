// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The meadow on a renderer. Each shape is flattened and uploaded once a
//! level, the smallest power of two at or above the norm of the map it is
//! filled under (design/017); a raster is a shape placed. The stills'
//! rasters are made at the start and held; a frame's are made together by
//! one `rasterize_placed_all` and released after its render.

use std::collections::{HashMap, HashSet};

use spinext_core::flat::{
    FlatFigures, PlacedBounds, place_figures, validate_flat, validate_placed,
};
use spinext_core::flat_renderer::{FlatId, FlatRenderer};
use spinext_core::{
    Error, FillRule, Frame, Group, GroupClip, Instance, Placed, RasterId, Rect, SurfaceSize,
    Target, TileSize, flatten,
};
use spinext_testkit::flat::level_for;

use super::shapes::Shape;
use super::{Make, Meadow, Moment, Raster};

/// The counts of a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// The paths the frame draws: distinct shapes with an instance or a
    /// clip in it.
    pub paths: u64,
    /// Its instances.
    pub instances: u64,
    /// Its groups.
    pub groups: u64,
    /// Those of them with a clip.
    pub clips: u64,
    /// The rasters it makes.
    pub rasters_made: u64,
    /// The bound of those rasters' pieces, Σ `PlacedBounds::pieces`, about
    /// twice the true count.
    pub pieces_bound: u64,
    /// The rasters kept from the start.
    pub rasters_kept: u64,
    /// The bound of the pieces of the rasters kept.
    pub kept_pieces_bound: u64,
    /// The tiles of 16 pixels that the instances' boxes meet on the
    /// surface, each instance counted for itself.
    pub tiles_covered: u64,
}

/// Rasters made together.
#[derive(Default)]
struct Batch {
    placed: Vec<(FlatId, Placed)>,
    bounds: Vec<PlacedBounds>,
    ids: Vec<RasterId>,
}

/// A shape flattened at a level and uploaded.
type Upload = (FlatId, FlatFigures);

/// The uploads by shape and level's bits.
#[derive(Default)]
struct Uploads(HashMap<(Shape, u64), Upload>);

impl Uploads {
    /// `shape` of `meadow` at the level that serves a map of norm `norm`,
    /// uploaded to `r` the first time.
    fn get(
        &mut self,
        r: &mut dyn FlatRenderer,
        meadow: &Meadow,
        shape: Shape,
        norm: f64,
    ) -> Result<Upload, Error> {
        let level = level_for(norm);
        let key = (shape, level.to_bits());
        if let Some(&known) = self.0.get(&key) {
            return Ok(known);
        }
        let flat = flatten(&meadow.paths()[shape.0], FillRule::NonZero, level)?;
        let figures = validate_flat(&flat)?;
        let upload = (r.upload_flat(&flat)?, figures);
        self.0.insert(key, upload);
        Ok(upload)
    }

    /// Places `makes` and makes their rasters.
    fn make(
        &mut self,
        r: &mut dyn FlatRenderer,
        meadow: &Meadow,
        makes: &[Make],
        out: &mut Batch,
    ) -> Result<(), String> {
        out.placed.clear();
        out.bounds.clear();
        for make in makes {
            let m = make.at.linear();
            let norm = make.at.m.iter().map(|v| v * v).sum::<f64>().sqrt();
            // Above a norm that rounds the other way in the renderer's sum.
            let norm = norm * (1.0 + 1e-12);
            let (placed, bounds) = self
                .get(r, meadow, make.shape, norm)
                .and_then(|(id, figures)| {
                    let placed = place_figures(&figures, m, make.at.t)?;
                    Ok(((id, placed), validate_placed(&figures, &placed)?))
                })
                .map_err(|e| format!("placing {:?}: {e:?}", make.shape))?;
            out.placed.push(placed);
            out.bounds.push(bounds);
        }
        out.ids = r
            .rasterize_placed_all(&out.placed)
            .map_err(|e| format!("rasterize: {e:?}"))?;
        Ok(())
    }
}

/// A meadow with its rasters on one renderer, which every call must be
/// given.
pub struct Player {
    meadow: Meadow,
    moment: Moment,
    uploads: Uploads,
    still: Batch,
    made: Batch,
    frame: Frame,
}

impl Player {
    /// The meadow for a surface of `size`, the stills' rasters made on `r`.
    pub fn new(r: &mut dyn FlatRenderer, size: SurfaceSize) -> Result<Player, String> {
        let meadow = Meadow::new(size);
        let mut uploads = Uploads::default();
        let mut still = Batch::default();
        uploads.make(r, &meadow, meadow.stills(), &mut still)?;
        Ok(Player {
            frame: Frame::new(size, super::art::SKY[0]),
            meadow,
            moment: Moment::default(),
            uploads,
            still,
            made: Batch::default(),
        })
    }

    /// The meadow.
    pub fn meadow(&self) -> &Meadow {
        &self.meadow
    }

    /// The last frame built.
    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    /// How many rasters it holds: the stills', and between
    /// [`Self::build`] and [`Self::release`] the frame's.
    pub fn held(&self) -> usize {
        self.still.ids.len() + self.made.ids.len()
    }

    /// How many rasters the last frame built made.
    pub fn made(&self) -> usize {
        self.moment.makes.len()
    }

    /// The rasters it holds.
    pub fn rasters(&self) -> impl Iterator<Item = RasterId> {
        self.still.ids.iter().chain(&self.made.ids).copied()
    }

    /// Places frame `f`'s rasters, makes them on `r` and composes the
    /// frame, which it gives. The last frame's must have been released.
    pub fn build(&mut self, r: &mut dyn FlatRenderer, f: u64) -> Result<&Frame, String> {
        debug_assert!(self.made.ids.is_empty(), "the last frame's rasters");
        self.meadow.moment(f, &mut self.moment);
        let makes = &self.moment.makes;
        self.uploads.make(r, &self.meadow, makes, &mut self.made)?;
        let (still, made) = (&self.still.ids, &self.made.ids);
        let id = |raster: Raster| match raster {
            Raster::Still(i) => still[i],
            Raster::Made(i) => made[i],
        };
        let clip = Rect::of_surface(self.frame.size);
        self.frame.instances.clear();
        let instances = self.moment.marks.iter().map(|m| Instance {
            raster: id(m.raster),
            dx: m.by[0],
            dy: m.by[1],
            color: m.color,
            opacity: m.opacity,
            clip,
            group: m.group,
        });
        self.frame.instances.extend(instances);
        self.frame.groups.clear();
        let groups = self.moment.groups.iter().map(|g| Group {
            parent: g.parent,
            opacity: g.opacity,
            clip: g.clip.map(|(raster, [dx, dy])| GroupClip {
                raster: id(raster),
                dx,
                dy,
            }),
        });
        self.frame.groups.extend(groups);
        Ok(&self.frame)
    }

    /// Releases the frame's rasters: after its render.
    pub fn release(&mut self, r: &mut dyn FlatRenderer) -> Result<(), String> {
        for id in self.made.ids.drain(..) {
            r.release(id).map_err(|e| format!("release: {e:?}"))?;
        }
        Ok(())
    }

    /// Releases everything it holds on `r`: the rasters and the uploads.
    pub fn close(mut self, r: &mut dyn FlatRenderer) -> Result<(), String> {
        self.release(r)?;
        for id in self.still.ids {
            r.release(id).map_err(|e| format!("release: {e:?}"))?;
        }
        for (id, _) in self.uploads.0.into_values() {
            r.release_flat(id)
                .map_err(|e| format!("release_flat: {e:?}"))?;
        }
        Ok(())
    }

    /// Frame `f` drawn into `target`, whose size is the surface's, its
    /// rasters released.
    pub fn draw(
        &mut self,
        r: &mut dyn FlatRenderer,
        f: u64,
        tile: TileSize,
        target: &mut Target,
    ) -> Result<(), String> {
        self.build(r, f)?;
        let drawn = r
            .render(&self.frame, tile, target)
            .map_err(|e| format!("render: {e:?}"));
        self.release(r)?;
        drawn
    }

    /// The counts of the last frame built.
    pub fn counts(&self) -> Counts {
        let (still, made) = (&self.still.bounds, &self.made.bounds);
        let shape = |raster: Raster| match raster {
            Raster::Still(i) => self.meadow.stills()[i].shape,
            Raster::Made(i) => self.moment.makes[i].shape,
        };
        let clips = self.moment.groups.iter().filter_map(|g| g.clip);
        let marks = self.moment.marks.iter();
        let paths: HashSet<Shape> = marks
            .map(|m| m.raster)
            .chain(clips.clone().map(|(raster, _)| raster))
            .map(shape)
            .collect();
        let tiles = |from: i64, n: u32, whole: u32| -> u64 {
            let (a, b) = (from.max(0), (from + i64::from(n)).min(i64::from(whole)));
            if a < b {
                ((b - 1) / 16 - a / 16 + 1) as u64
            } else {
                0
            }
        };
        let tiles_covered = self.moment.marks.iter().map(|m| {
            let b = match m.raster {
                Raster::Still(i) => &still[i],
                Raster::Made(i) => &made[i],
            };
            let size = self.frame.size;
            tiles(i64::from(b.column0 + m.by[0]), b.columns, size.width)
                * tiles(i64::from(b.row0 + m.by[1]), b.rows, size.height)
        });
        let pieces = |b: &[PlacedBounds]| b.iter().map(|b| b.pieces).sum();
        Counts {
            paths: paths.len() as u64,
            instances: self.moment.marks.len() as u64,
            groups: self.moment.groups.len() as u64,
            clips: clips.count() as u64,
            rasters_made: self.moment.makes.len() as u64,
            pieces_bound: pieces(made),
            rasters_kept: still.len() as u64,
            kept_pieces_bound: pieces(still),
            tiles_covered: tiles_covered.sum(),
        }
    }
}
