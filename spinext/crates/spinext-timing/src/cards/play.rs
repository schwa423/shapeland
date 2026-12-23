// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The cards on a renderer. A card's raster is kept as its shadow's image
//! is: until its outline in pixels or the fraction of its position changes.

use shapeland_effects::Limits;
use spinext_core::{
    Error, Fill, FillRule, Frame, Instance, RasterId, Rect, Renderer, SurfaceSize, Target,
    TileSize, Transform, prepare,
};

use super::shadow::{ShadowNode, Shadows, meet, on_grid};
use super::{Card, Cards};
use crate::meadow::shapes::Outline;

/// The counts of the last frame built.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// The cards.
    pub cards: u64,
    /// The shadows drawn.
    pub shadows: u64,
    /// The shadows' images made for it.
    pub images_made: u64,
    /// The bytes of the images held.
    pub image_bytes: u64,
    /// The cards' rasters made for it.
    pub rasters_made: u64,
}

/// All that a card's raster is made from, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    size: [f64; 2],
    radius: f64,
    /// The fraction of the position in 256ths, as its shadow's
    /// [`super::shadow::Key::fraction`].
    fraction: [u8; 2],
}

/// A card on the surface.
#[derive(Clone, Copy, Debug)]
struct Placed {
    shape: Shape,
    /// The whole pixel its first corner is in.
    at: [i32; 2],
    raster: RasterId,
}

impl Placed {
    /// The surface pixels it may touch.
    fn area(&self, surface: SurfaceSize) -> Rect {
        let [x, y] = self.at;
        let [x1, y1] = self.shape.ends().map(|v| v.ceil() as i32);
        meet(Rect::new(x, y, x + x1, y + y1), Rect::of_surface(surface))
    }
}

impl Shape {
    /// The first corner in the raster.
    fn corner(&self) -> [f64; 2] {
        self.fraction.map(|f| f64::from(f) / 256.0)
    }

    /// The last corner in the raster.
    fn ends(&self) -> [f64; 2] {
        let [x, y] = self.corner();
        [x + self.size[0], y + self.size[1]]
    }

    /// Its outline.
    fn fill(&self) -> Fill {
        let ([x0, y0], [x1, y1]) = (self.corner(), self.ends());
        fill(Outline::new().slab([x0, y0, x1, y1], self.radius))
    }
}

fn fill(outline: Outline) -> Fill {
    Fill {
        path: outline.0,
        rule: FillRule::NonZero,
        transform: Transform::IDENTITY,
    }
}

/// What a card is on the pixel grid: its shape and the pixel it is in.
fn on_surface(card: &Card) -> (Shape, [i32; 2]) {
    let size = card.outline.size.map(|s| s * card.scale);
    let radius = card.outline.radius * card.scale;
    let [(x, fx), (y, fy)] = card.position.map(on_grid);
    let shape = Shape {
        size,
        radius: radius.min(0.5 * size[0].min(size[1])),
        fraction: [fx, fy],
    };
    (shape, [x as i32, y as i32])
}

/// The scene with its rasters and images on one renderer, which every call
/// must be given.
#[derive(Debug)]
pub struct Player {
    cards: Cards,
    shadows: Shadows,
    /// The raster that shadows are drawn through: all of the surface.
    cover: RasterId,
    /// The cards of the last frame, and each on the surface. The second is
    /// empty before the first frame.
    now: Vec<Card>,
    placed: Vec<Placed>,
    /// Rasters the last frame does not use.
    stale: Vec<RasterId>,
    frame: Frame,
    /// Whether the next frame's damage is all of the surface.
    whole: bool,
    counts: Counts,
}

impl Player {
    /// The scene for a surface of `size`, with design/022's limits.
    pub fn new(r: &mut dyn Renderer, size: SurfaceSize) -> Result<Self, String> {
        let cards = Cards::new(size);
        let whole = [0.0, 0.0, f64::from(size.width), f64::from(size.height)];
        let [cover] = rasterize(r, &[fill(Outline::new().slab(whole, 0.0))])?[..] else {
            return Err("a raster for one fill".into());
        };
        Ok(Self {
            shadows: Shadows::new(size, Limits::DEFAULT),
            cover,
            now: Vec::new(),
            placed: Vec::new(),
            stale: Vec::new(),
            frame: Frame::new(size, cards.background()),
            whole: true,
            counts: Counts::default(),
            cards,
        })
    }

    /// The scene.
    pub fn cards(&self) -> &Cards {
        &self.cards
    }

    /// The shadows.
    pub fn shadows(&self) -> &Shadows {
        &self.shadows
    }

    /// Composes frame `f`, which it gives: under each card its shadow. Its
    /// damage is what differs from the frame built before, whatever that
    /// one's number was; all of the surface for the first, and for the
    /// first after [`Self::redraw`] or an error. The rasters no longer used
    /// are held until [`Self::release`], which comes before the next build.
    pub fn build(&mut self, r: &mut dyn Renderer, f: u64) -> Result<&Frame, String> {
        debug_assert!(self.stale.is_empty(), "the last frame's rasters");
        // Until this frame is whole, the next one is owed all of it.
        let whole = std::mem::replace(&mut self.whole, true);
        let size = self.frame.size;
        let surface = Rect::of_surface(size);
        let before = std::mem::take(&mut self.now);
        self.cards.at(f, &mut self.now);

        let shadow = |c: &Card| ShadowNode {
            node: c.node,
            shadow: c.shadow,
            position: c.position,
            scale: c.scale,
            opacity: c.shadow_opacity,
            clip: surface,
        };
        let nodes: Vec<ShadowNode> = self.now.iter().map(shadow).collect();
        let shadows = self.shadows.frame(r, &nodes)?;

        let shapes: Vec<(Shape, [i32; 2])> = self.now.iter().map(on_surface).collect();
        let is_new = |i: &usize| self.placed.get(*i).map(|p| p.shape) != Some(shapes[*i].0);
        let new: Vec<usize> = (0..shapes.len()).filter(is_new).collect();
        let fills: Vec<Fill> = new.iter().map(|i| shapes[*i].0.fill()).collect();
        let made = rasterize(r, &fills)?;

        let mut damage = shadows.damage;
        let mut fresh = new.iter().zip(&made).peekable();
        for (i, (shape, at)) in shapes.into_iter().enumerate() {
            let raster = fresh.next_if(|(j, _)| **j == i).map(|(_, id)| *id);
            let was = self.placed.get(i).copied();
            let Some(raster) = raster.or(was.map(|p| p.raster)) else {
                return Err("a card without a raster".into());
            };
            let now = Placed { shape, at, raster };
            let Some(was) = was else {
                self.placed.push(now);
                continue;
            };
            let recolored = before.get(i).map(|c| c.color) != Some(self.now[i].color);
            if was.raster != raster || was.at != at || recolored {
                damage.extend([was.area(size), now.area(size)]);
            }
            if was.raster != raster {
                self.stale.push(was.raster);
            }
            self.placed[i] = now;
        }

        self.frame.instances.clear();
        self.frame.paints.clear();
        for ((card, placed), shadow) in self.now.iter().zip(&self.placed).zip(&shadows.items) {
            if let Some(shadow) = shadow {
                shadow.push(&mut self.frame, self.cover);
            }
            self.frame.instances.push(Instance {
                raster: placed.raster,
                dx: placed.at[0],
                dy: placed.at[1],
                color: card.color,
                opacity: 255,
                clip: surface,
                group: 0,
            });
        }
        self.frame.damage = if whole { vec![surface] } else { damage };
        self.whole = false;
        self.counts = Counts {
            cards: self.now.len() as u64,
            shadows: shadows.items.iter().flatten().count() as u64,
            images_made: shadows.made.len() as u64,
            image_bytes: self.shadows.bytes(),
            rasters_made: made.len() as u64,
        };
        Ok(&self.frame)
    }

    /// The last frame built.
    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    /// Makes the next frame's damage all of the surface: for a target that
    /// does not hold the last frame.
    pub fn redraw(&mut self) {
        self.whole = true;
    }

    /// Releases the rasters the last frame built does not use: after its
    /// render.
    pub fn release(&mut self, r: &mut dyn Renderer) -> Result<(), String> {
        while let Some(id) = self.stale.pop() {
            r.release(id).map_err(|e| format!("release: {e:?}"))?;
        }
        Ok(())
    }

    /// Releases every shadow's image, so that the next frame makes those it
    /// draws. The damage is as without this.
    pub fn drop_images(&mut self, r: &mut dyn Renderer) -> Result<(), String> {
        self.shadows.drop_images(r)
    }

    /// Frame `f` drawn into `target`, which holds the last frame drawn
    /// unless the damage is all of the surface; then [`Self::release`].
    pub fn draw(
        &mut self,
        r: &mut dyn Renderer,
        f: u64,
        tile: TileSize,
        target: &mut Target,
    ) -> Result<(), String> {
        self.build(r, f)?;
        let drawn = r.render(&self.frame, tile, target);
        if drawn.is_err() {
            self.redraw();
        }
        self.release(r)?;
        drawn.map_err(|e| format!("render: {e:?}"))
    }

    /// The counts of the last frame built.
    pub fn counts(&self) -> Counts {
        self.counts
    }

    /// Releases everything it holds on `r`: the rasters and the images.
    pub fn close(mut self, r: &mut dyn Renderer) -> Result<(), String> {
        let placed = self.placed.iter().map(|p| p.raster);
        self.stale.extend(placed.chain([self.cover]));
        self.release(r)?;
        self.drop_images(r)
    }
}

/// The rasters of `fills`, made together; nothing is asked of `r` for none.
fn rasterize(r: &mut dyn Renderer, fills: &[Fill]) -> Result<Vec<RasterId>, String> {
    if fills.is_empty() {
        return Ok(Vec::new());
    }
    let prepared: Result<Vec<_>, Error> = fills.iter().map(prepare).collect();
    prepared
        .and_then(|fills| r.rasterize_all(&fills))
        .map_err(|e| format!("rasterize: {e:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use spinext_cpu::CpuRenderer;

    /// With no room for a shadow the cards' own damage is all there is.
    ///
    /// Catches: a card's damage left out where its shadow's covers it.
    #[test]
    fn cards_without_shadows_are_never_stale() {
        let size = SurfaceSize::new(256, 256);
        let mut limits = Limits::DEFAULT;
        limits.display_areas = 0;
        let mut r = CpuRenderer::new();
        let mut player = Player::new(&mut r, size).unwrap();
        player.shadows = Shadows::new(size, limits);
        let (mut kept, mut anew) = (Target::new(size), Target::new(size));
        for f in [0, 1, 2, 60, 61, 90, 400, 401, 30] {
            player.draw(&mut r, f, TileSize::T4, &mut kept).unwrap();
            assert_eq!(player.counts().shadows, 0);
            player.redraw();
            player.draw(&mut r, f, TileSize::T4, &mut anew).unwrap();
            assert!(kept.as_bytes() == anew.as_bytes(), "frame {f}");
        }
    }
}
