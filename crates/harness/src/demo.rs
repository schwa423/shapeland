// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The M1 demo animation: bouncing shapes whose motion is scripted, so each
//! frame's damage rects are known a priori (design/002, "Frame loop"). Pure
//! logic, no GPU; the damage derivation is unit-tested below.

use shapeland_damage::{Damage, PixelRect};
use shapeland_render::{Color, Item, SceneSpec, Shape};

/// Padding around a shape's bbox when deriving damage: antialiased coverage
/// can bleed a fraction of a pixel past the geometric edge.
const PAD: f64 = 2.0;

/// One bouncing shape: geometry, velocity, color.
struct Mover {
    /// Center position.
    pos: (f64, f64),
    /// Velocity in pixels per frame.
    vel: (f64, f64),
    /// Half-extent: radius for circles, half width/height for rects.
    half: (f64, f64),
    circle: bool,
    color: Color,
}

impl Mover {
    fn bbox(&self) -> PixelRect {
        PixelRect::new(
            (self.pos.0 - self.half.0 - PAD).floor() as i32,
            (self.pos.1 - self.half.1 - PAD).floor() as i32,
            (self.pos.0 + self.half.0 + PAD).ceil() as i32,
            (self.pos.1 + self.half.1 + PAD).ceil() as i32,
        )
    }

    fn step(&mut self, width: f64, height: f64) {
        self.pos.0 += self.vel.0;
        self.pos.1 += self.vel.1;
        // Bounce: reflect off each wall, keeping the shape inside.
        for (pos, vel, half, limit) in [
            (&mut self.pos.0, &mut self.vel.0, self.half.0, width),
            (&mut self.pos.1, &mut self.vel.1, self.half.1, height),
        ] {
            if *pos - half < 0.0 {
                *pos = half + (half - *pos);
                *vel = -*vel;
            } else if *pos + half > limit {
                let over = *pos + half - limit;
                *pos -= 2.0 * over;
                *vel = -*vel;
            }
        }
    }

    fn item(&self) -> Item {
        let shape = if self.circle {
            Shape::Circle {
                cx: self.pos.0,
                cy: self.pos.1,
                radius: self.half.0,
            }
        } else {
            Shape::Rect {
                x0: self.pos.0 - self.half.0,
                y0: self.pos.1 - self.half.1,
                x1: self.pos.0 + self.half.0,
                y1: self.pos.1 + self.half.1,
            }
        };
        Item {
            shape,
            color: self.color,
        }
    }
}

/// The demo state: a handful of movers over a dark background.
pub struct Demo {
    movers: Vec<Mover>,
    width: f64,
    height: f64,
}

impl Demo {
    /// A demo sized to the target, shapes on deterministic paths.
    pub fn new(width: u32, height: u32) -> Self {
        let (w, h) = (f64::from(width), f64::from(height));
        let colors = [
            Color::rgb(0.94, 0.53, 0.24),
            Color::rgb(0.20, 0.72, 0.42),
            Color::rgb(0.35, 0.55, 0.94),
            Color::rgb(0.90, 0.30, 0.40),
            Color {
                r: 0.95,
                g: 0.85,
                b: 0.30,
                a: 0.7,
            },
        ];
        let movers = (0..5)
            .map(|i| {
                let f = f64::from(i);
                Mover {
                    pos: (w * (0.2 + 0.15 * f), h * (0.3 + 0.1 * f)),
                    vel: (2.0 + 0.7 * f, 1.5 + 0.9 * ((i % 3) as f64)),
                    half: if i % 2 == 0 {
                        (18.0 + 6.0 * f, 18.0 + 6.0 * f)
                    } else {
                        (30.0 + 8.0 * f, 20.0 + 4.0 * f)
                    },
                    circle: i % 2 == 0,
                    color: colors[i as usize],
                }
            })
            .collect();
        Self {
            movers,
            width: w,
            height: h,
        }
    }

    /// Adapts to a new target size. Shape positions are clamped by the next
    /// step's bounce logic; the caller's resize already forces a full frame.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.width = f64::from(width);
        self.height = f64::from(height);
        for m in &mut self.movers {
            m.pos.0 = m.pos.0.min(self.width - m.half.0).max(m.half.0);
            m.pos.1 = m.pos.1.min(self.height - m.half.1).max(m.half.1);
        }
    }

    /// Advances one frame, returning the scene and its a-priori damage: per
    /// shape, old bbox ∪ new bbox.
    pub fn frame(&mut self) -> (SceneSpec, Damage) {
        let mut damage = Damage::EMPTY;
        let mut items = Vec::with_capacity(self.movers.len());
        for m in &mut self.movers {
            let old = m.bbox();
            m.step(self.width, self.height);
            damage.add(old.union(m.bbox()));
            items.push(m.item());
        }
        let scene = SceneSpec {
            background: Color::rgb(0.08, 0.10, 0.13),
            items,
        };
        (scene, damage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every pixel of `r` lies inside at least one damage rect.
    fn covers(damage: &Damage, r: PixelRect) -> bool {
        let rects = match damage {
            Damage::Full => return true,
            Damage::Rects(list) => list.as_slice(),
        };
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                let px = PixelRect::new(x, y, x + 1, y + 1);
                if !rects.iter().any(|d| d.contains(px)) {
                    return false;
                }
            }
        }
        true
    }

    /// The scripted damage must cover every pixel that changes between two
    /// consecutively rendered frames; positions must stay in bounds.
    #[test]
    fn damage_covers_shape_movement_and_shapes_stay_in_bounds() {
        let mut demo = Demo::new(400, 300);
        let (_, _) = demo.frame();
        for _ in 0..500 {
            let before: Vec<PixelRect> = demo.movers.iter().map(Mover::bbox).collect();
            let (scene, damage) = demo.frame();
            assert_eq!(scene.items.len(), demo.movers.len());
            for (m, old) in demo.movers.iter().zip(before) {
                let moved = old.union(m.bbox());
                assert!(
                    covers(&damage, moved),
                    "damage must cover each mover's old ∪ new bbox"
                );
                assert!(m.pos.0 - m.half.0 >= -0.01, "left bound");
                assert!(m.pos.1 - m.half.1 >= -0.01, "top bound");
                assert!(m.pos.0 + m.half.0 <= demo.width + 0.01, "right bound");
                assert!(m.pos.1 + m.half.1 <= demo.height + 0.01, "bottom bound");
            }
        }
    }
}
