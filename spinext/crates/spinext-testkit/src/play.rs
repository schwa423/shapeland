// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Playing a [`Sequence`] on a renderer.
//!
//! [`play`] renders every frame of a sequence into one target carried
//! from frame to frame, with rasters retained or rebuilt ([`Reuse`]) and
//! with each step's damage or the whole surface ([`DamageMode`]), and
//! returns the target after each frame.
//!
//! A fill is held for the frames that use it as an instance's fill or as
//! a group clip's ([`FrameDesc::used_fills`]), so sequences whose steps
//! add, remove, move or replace group clips ([`StepKind::CLIPS`]) play as
//! the others do: a clip moved by whole pixels keeps its raster, and a
//! clip given a new fill releases the old raster after its last frame.
//!
//! [`FrameDesc::used_fills`]: crate::scene::FrameDesc::used_fills
//! [`StepKind::CLIPS`]: crate::generate::StepKind::CLIPS

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use spinext_core::{Error, Fill, RasterId, Rect, Renderer, Target, TileSize};

use crate::PrepareFn;
use crate::generate::Sequence;
use crate::scene::FillId;

/// How [`play`] manages rasters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reuse {
    /// One raster per fill id, made in the first frame that uses the fill
    /// (in an instance or a group clip) and released after the last frame
    /// that uses it.
    Retain,
    /// Every fill a frame uses is rasterized for that frame and released
    /// after it is rendered.
    Rebuild,
}

/// The damage [`play`] passes with each frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DamageMode {
    /// The step's damage; the first frame's is the whole surface.
    Minimal,
    /// The whole surface every frame.
    Full,
}

/// Why [`play`] stopped. Frames are numbered from 0.
#[derive(Clone, Debug, PartialEq)]
pub enum PlayError {
    /// The preparation function failed on a fill.
    Prepare {
        /// The frame.
        frame: usize,
        /// The fill.
        fill: FillId,
        /// The error.
        error: Error,
    },
    /// The renderer refused a prepared fill.
    Rasterize {
        /// The frame.
        frame: usize,
        /// The fill.
        fill: FillId,
        /// The error.
        error: Error,
    },
    /// The renderer failed to render a frame.
    Render {
        /// The frame.
        frame: usize,
        /// The error.
        error: Error,
    },
    /// The renderer failed to release a raster.
    Release {
        /// The frame after which the raster was released.
        frame: usize,
        /// The fill the raster was made from.
        fill: FillId,
        /// The error.
        error: Error,
    },
    /// An instance or a group clip names a fill the scene does not hold.
    MissingFill {
        /// The frame.
        frame: usize,
        /// The fill.
        fill: FillId,
    },
    /// A fill id names different content in a later frame than when its
    /// raster was made, so a retained raster would be stale.
    FillChanged {
        /// The frame.
        frame: usize,
        /// The fill.
        fill: FillId,
    },
}

impl fmt::Display for PlayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Prepare { frame, fill, error } => {
                write!(f, "frame {frame}: preparing {fill}: {error}")
            }
            Self::Rasterize { frame, fill, error } => {
                write!(f, "frame {frame}: rasterizing {fill}: {error}")
            }
            Self::Render { frame, error } => write!(f, "frame {frame}: render: {error}"),
            Self::Release { frame, fill, error } => {
                write!(f, "after frame {frame}: releasing {fill}: {error}")
            }
            Self::MissingFill { frame, fill } => {
                write!(
                    f,
                    "frame {frame}: an instance or group clip names {fill}, which the scene lacks"
                )
            }
            Self::FillChanged { frame, fill } => {
                write!(f, "frame {frame}: {fill} has new content under the same id")
            }
        }
    }
}

impl std::error::Error for PlayError {}

/// The rasters [`play`] holds, so that every exit releases them, each
/// with the fill it was made from.
struct Held<'r> {
    renderer: &'r mut dyn Renderer,
    rasters: BTreeMap<FillId, (RasterId, Arc<Fill>)>,
}

impl Held<'_> {
    fn make(
        &mut self,
        prepare: PrepareFn,
        frame: usize,
        id: FillId,
        fill: &Arc<Fill>,
    ) -> Result<(), PlayError> {
        let prepared = prepare(fill).map_err(|error| PlayError::Prepare {
            frame,
            fill: id,
            error,
        })?;
        let raster = self
            .renderer
            .rasterize(&prepared)
            .map_err(|error| PlayError::Rasterize {
                frame,
                fill: id,
                error,
            })?;
        self.rasters.insert(id, (raster, Arc::clone(fill)));
        Ok(())
    }

    fn release(&mut self, frame: usize, id: FillId) -> Result<(), PlayError> {
        if let Some((raster, _)) = self.rasters.remove(&id) {
            self.renderer
                .release(raster)
                .map_err(|error| PlayError::Release {
                    frame,
                    fill: id,
                    error,
                })?;
        }
        Ok(())
    }

    fn map(&self) -> BTreeMap<FillId, RasterId> {
        self.rasters.iter().map(|(&id, (r, _))| (id, *r)).collect()
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        for (_, (raster, _)) in std::mem::take(&mut self.rasters) {
            let _ = self.renderer.release(raster);
        }
    }
}

/// Renders every frame of `sequence` with tile size `tile` into one
/// target, initially (0, 0, 0, 0) everywhere, carried from frame to
/// frame, and returns a copy of the target after each frame.
///
/// Fills are prepared with `prepare` and rasterized by `renderer` as
/// `reuse` says. Frame 0 is rendered with damage over the whole surface;
/// later frames with their step's damage under [`DamageMode::Minimal`]
/// and with the whole surface under [`DamageMode::Full`].
///
/// On error every raster still held is released before returning.
pub fn play(
    sequence: &Sequence,
    prepare: PrepareFn,
    renderer: &mut dyn Renderer,
    reuse: Reuse,
    damage: DamageMode,
    tile: TileSize,
) -> Result<Vec<Target>, PlayError> {
    let scenes: Vec<_> = sequence.scenes().collect();
    let size = sequence.initial.frame.size;
    let mut target = Target::new(size);
    let mut out = Vec::with_capacity(scenes.len());

    // The last frame that uses each fill.
    let mut last_use: BTreeMap<FillId, usize> = BTreeMap::new();
    for (k, scene) in scenes.iter().enumerate() {
        for id in scene.frame.used_fills() {
            last_use.insert(id, k);
        }
    }

    let mut held = Held {
        renderer,
        rasters: BTreeMap::new(),
    };
    for (k, scene) in scenes.iter().enumerate() {
        let used = scene.frame.used_fills();
        for &id in &used {
            let fill = scene
                .fills
                .get(&id)
                .ok_or(PlayError::MissingFill { frame: k, fill: id })?;
            // Scenes of one sequence usually share a fill's `Arc`; comparing
            // pointers first skips comparing whole paths.
            match held.rasters.get(&id) {
                Some((_, made_from)) if Arc::ptr_eq(made_from, fill) || made_from == fill => {}
                Some(_) => return Err(PlayError::FillChanged { frame: k, fill: id }),
                None => held.make(prepare, k, id, fill)?,
            }
        }

        let mut frame = scene
            .to_frame(&held.map())
            .map_err(|fill| PlayError::MissingFill { frame: k, fill })?;
        frame.damage = match (damage, k) {
            (DamageMode::Minimal, k) if k > 0 => scene.frame.damage.clone(),
            _ => vec![Rect::of_surface(size)],
        };
        held.renderer
            .render(&frame, tile, &mut target)
            .map_err(|error| PlayError::Render { frame: k, error })?;
        out.push(target.clone());

        for id in used {
            if reuse == Reuse::Rebuild || last_use[&id] == k {
                held.release(k, id)?;
            }
        }
    }
    Ok(out)
}
