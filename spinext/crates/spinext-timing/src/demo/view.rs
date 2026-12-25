// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The demo's view and its input (design/013, "The view and the input",
//! "From a view to a frame"): pure logic, compiled on every host and
//! tested without a window.
//!
//! A [`View`] maps scene units to pixels, x ↦ L·x + t, with L =
//! z·R_θ·H_s, H_s = [[1, s], [0, 1]], |s| ≤ [`MAX_SHEAR`]. t is kept as a
//! whole part and a fraction, so that a whole-pixel pan changes the whole
//! part only and leaves every phase bit for bit ([`place`]). A
//! [`Controller`] applies [`Input`] events to a view: pans snapped to
//! whole pixels with the remainder carried (or, with fractional pans on,
//! exact), zoom and rotation about the cursor (or the window centre for
//! keys), shear about the window centre, spin, the zoom clamped to
//! [`MIN_SCALE`] to [`MAX_SCALE`]; on a multi-app scene
//! ([`Freedom::PanZoom`]) it refuses rotation, shear and spin.
//! [`frame_kind`] names what a change of view costs (design/012's frame
//! kinds), [`map_clip`] maps a multi-app window rectangle, [`Guard`] is
//! the guard rectangle G that culling and clipping use, [`Command`]
//! names the keys that switch scene, renderer, tile size and animation,
//! and [`Readout`] is the window title's text.

use std::f64::consts::PI;
use std::fmt;

/// The largest zoom, px per scene unit (‖L‖₂): 2^32 (design/013,
/// "Limits").
pub const MAX_SCALE: f64 = 4_294_967_296.0;
/// The smallest zoom, px per scene unit: 2^-12, so that L stays
/// invertible; at it Paris's 7,800 units span under 2 px.
pub const MIN_SCALE: f64 = 1.0 / 4096.0;
/// The mouse wheel's zoom per line (`LineDelta`).
pub const WHEEL_ZOOM_PER_LINE: f64 = 1.1;
/// The `=` and `-` keys' zoom.
pub const KEY_ZOOM: f64 = 1.25;
/// The `[` and `]` keys' rotation, degrees.
pub const KEY_ROTATE_DEG: f64 = 0.5;
/// Shift's factor on the `[` and `]` keys.
pub const SHIFT_ROTATE: f64 = 10.0;
/// Shift's factor on the arrow keys.
pub const SHIFT_PAN: i64 = 50;
/// The `,` and `.` keys' shear step (design/013's table: ∓0.05).
pub const KEY_SHEAR: f64 = 0.05;
/// The largest |s| of the shear H_s, so that L stays invertible.
pub const MAX_SHEAR: f64 = 1.0;
/// Spin's rotation per displayed frame, degrees, clockwise on the screen.
pub const SPIN_DEG: f64 = 1.0;
/// The largest |t| a view keeps, px: well inside f64's exact integers and
/// i64's range. A pan, zoom or rotation that would go beyond it leaves the
/// view unchanged.
pub const MAX_TRANSLATION: f64 = 1.0e15;

/// A view: x ↦ L·x + t from scene units to pixels, L =
/// `scale`·R_`angle`·H_`shear`, t = `whole` + `frac`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// z, px per scene unit: ‖L‖₂.
    pub scale: f64,
    /// θ, radians, in [-π, π); positive turns clockwise on the screen (y
    /// grows downward).
    pub angle: f64,
    /// t's whole pixels.
    pub whole: [i64; 2],
    /// t's fraction, each in [-0.5, 0.5].
    pub frac: [f64; 2],
    /// s of H_s = [[1, s], [0, 1]], in [-[`MAX_SHEAR`], [`MAX_SHEAR`]]; 0
    /// unless sheared.
    pub shear: f64,
}

/// Where an instance goes under a view (design/013, "Terms"): c = L·a + t
/// for its anchor a, the offset d = c rounded to whole pixels, the phase
/// f = c − d.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// d, whole pixels.
    pub offset: [i64; 2],
    /// f, each in [-0.5, 0.5].
    pub phase: [f64; 2],
}

impl View {
    /// The view of `scale` and `angle` (radians), unsheared, whose
    /// translation is `t`; `None` when an argument is not finite, `scale` is not positive, or
    /// |t| exceeds [`MAX_TRANSLATION`].
    pub fn new(scale: f64, angle: f64, t: [f64; 2]) -> Option<View> {
        if !(scale.is_finite() && scale > 0.0 && angle.is_finite()) {
            return None;
        }
        let (whole, frac) = split(t)?;
        Some(View {
            scale,
            angle: wrap_angle(angle),
            whole,
            frac,
            shear: 0.0,
        })
    }

    /// The home view: `rect` (x0, y0, x1, y1 in scene units) fitted to a
    /// window of `size` pixels and centred, unrotated. `None` for an empty
    /// or non-finite rectangle or an empty window.
    pub fn home(rect: [f64; 4], size: (u32, u32)) -> Option<View> {
        let (w, h) = (rect[2] - rect[0], rect[3] - rect[1]);
        if !(w > 0.0 && h > 0.0 && size.0 > 0 && size.1 > 0) {
            return None;
        }
        let (sw, sh) = (f64::from(size.0), f64::from(size.1));
        let scale = (sw / w).min(sh / h).clamp(MIN_SCALE, MAX_SCALE);
        let centre = [(rect[0] + rect[2]) / 2.0, (rect[1] + rect[3]) / 2.0];
        View::new(
            scale,
            0.0,
            [sw / 2.0 - scale * centre[0], sh / 2.0 - scale * centre[1]],
        )
    }

    /// L, row by row: [[z·cos θ, −z·sin θ], [z·sin θ, z·cos θ]] times
    /// H_s on the right, [[z·cos θ, z·cos θ·s − z·sin θ], [z·sin θ, z·sin
    /// θ·s + z·cos θ]]; unsheared, exactly the first.
    pub fn matrix(&self) -> [[f64; 2]; 2] {
        let (s, c) = self.angle.sin_cos();
        let (zc, zs) = (self.scale * c, self.scale * s);
        if self.shear == 0.0 {
            // `0.0 - zs` rather than `-zs`: +0 when θ is 0, as the
            // identity's.
            return [[zc, 0.0 - zs], [zs, zc]];
        }
        let h = self.shear;
        [[zc, zc * h - zs], [zs, zs * h + zc]]
    }

    /// L·v.
    pub fn linear(&self, v: [f64; 2]) -> [f64; 2] {
        let m = self.matrix();
        [
            m[0][0] * v[0] + m[0][1] * v[1],
            m[1][0] * v[0] + m[1][1] * v[1],
        ]
    }

    /// L⁻¹·v = H_−s·R_−θ·v / z.
    pub fn inverse_linear(&self, v: [f64; 2]) -> [f64; 2] {
        let (s, c) = self.angle.sin_cos();
        let w = [
            (c * v[0] + s * v[1]) / self.scale,
            (c * v[1] - s * v[0]) / self.scale,
        ];
        if self.shear == 0.0 {
            return w;
        }
        [w[0] - self.shear * w[1], w[1]]
    }

    /// t.
    pub fn translation(&self) -> [f64; 2] {
        [
            self.whole[0] as f64 + self.frac[0],
            self.whole[1] as f64 + self.frac[1],
        ]
    }

    /// L·p + t, the pixel of scene point `p`.
    pub fn apply(&self, p: [f64; 2]) -> [f64; 2] {
        let l = self.linear(p);
        [
            (l[0] + self.frac[0]) + self.whole[0] as f64,
            (l[1] + self.frac[1]) + self.whole[1] as f64,
        ]
    }

    /// The scene point at pixel `q`: L⁻¹·(q − t).
    pub fn unapply(&self, q: [f64; 2]) -> [f64; 2] {
        let t = self.translation();
        self.inverse_linear([q[0] - t[0], q[1] - t[1]])
    }

    /// Moves t by `d` whole pixels; `false`, the view unchanged, when t
    /// would pass [`MAX_TRANSLATION`].
    pub fn pan_whole(&mut self, d: [i64; 2]) -> bool {
        let w = [
            self.whole[0].saturating_add(d[0]),
            self.whole[1].saturating_add(d[1]),
        ];
        if w.iter().any(|v| v.unsigned_abs() as f64 > MAX_TRANSLATION) {
            return false;
        }
        self.whole = w;
        true
    }

    /// Moves t by `d` px exactly (a fractional pan): t's fraction plus `d`
    /// is split again into whole pixels and a fraction. `false`, the view
    /// unchanged, for a `d` that is not finite or a translation past
    /// [`MAX_TRANSLATION`].
    pub fn pan_by(&mut self, d: [f64; 2]) -> bool {
        if !d
            .iter()
            .all(|v| v.is_finite() && v.abs() <= MAX_TRANSLATION)
        {
            return false;
        }
        let Some((w, frac)) = split([self.frac[0] + d[0], self.frac[1] + d[1]]) else {
            return false;
        };
        let whole = [
            self.whole[0].saturating_add(w[0]),
            self.whole[1].saturating_add(w[1]),
        ];
        if whole
            .iter()
            .any(|v| v.unsigned_abs() as f64 > MAX_TRANSLATION)
        {
            return false;
        }
        self.whole = whole;
        self.frac = frac;
        true
    }

    /// Shears by `delta` keeping the scene point at pixel `c` there: L ←
    /// L·H_delta (so s ← s + delta, clamped to ±[`MAX_SHEAR`], a result
    /// within 10⁻¹² of 0 made 0), t ← c − L·p for p the scene point at
    /// `c` before. `false`, the view unchanged, when s does not change,
    /// for an argument that is not finite, or a translation past
    /// [`MAX_TRANSLATION`].
    pub fn shear_about(&mut self, delta: f64, c: [f64; 2]) -> bool {
        if !(delta.is_finite() && c.iter().all(|v| v.is_finite())) {
            return false;
        }
        let mut shear = (self.shear + delta).clamp(-MAX_SHEAR, MAX_SHEAR);
        if shear.abs() < 1e-12 {
            shear = 0.0;
        }
        if shear == self.shear {
            return false;
        }
        let p = self.unapply(c);
        let mut next = View { shear, ..*self };
        let l = next.linear(p);
        let Some((whole, frac)) = split([c[0] - l[0], c[1] - l[1]]) else {
            return false;
        };
        next.whole = whole;
        next.frac = frac;
        *self = next;
        true
    }

    /// Zooms by `factor` about pixel `c`: z ← z·f, t ← f·(t − c) + c, with
    /// z clamped to [`MIN_SCALE`]..=[`MAX_SCALE`] and f the factor that
    /// remains after the clamp, so the scene point at `c` stays there.
    /// `false`, the view unchanged, for a factor that is not finite and
    /// positive or a translation past [`MAX_TRANSLATION`].
    pub fn zoom_about(&mut self, factor: f64, c: [f64; 2]) -> bool {
        if !(factor.is_finite() && factor > 0.0 && c.iter().all(|v| v.is_finite())) {
            return false;
        }
        let scale = (self.scale * factor).clamp(MIN_SCALE, MAX_SCALE);
        let f = scale / self.scale;
        let t = self.translation();
        let Some((whole, frac)) = split([f * (t[0] - c[0]) + c[0], f * (t[1] - c[1]) + c[1]])
        else {
            return false;
        };
        *self = View {
            scale,
            angle: self.angle,
            whole,
            frac,
            shear: self.shear,
        };
        true
    }

    /// Rotates by `radians` about pixel `c`: L ← R·L, t ← R·(t − c) + c;
    /// R·z·R_θ·H_s = z·R_(θ+radians)·H_s, so the shear is kept.
    /// `false`, the view unchanged, for an angle that is not finite or a
    /// translation past [`MAX_TRANSLATION`].
    pub fn rotate_about(&mut self, radians: f64, c: [f64; 2]) -> bool {
        if !(radians.is_finite() && c.iter().all(|v| v.is_finite())) {
            return false;
        }
        let (s, co) = radians.sin_cos();
        let t = self.translation();
        let v = [t[0] - c[0], t[1] - c[1]];
        let Some((whole, frac)) = split([co * v[0] - s * v[1] + c[0], s * v[0] + co * v[1] + c[1]])
        else {
            return false;
        };
        *self = View {
            scale: self.scale,
            angle: wrap_angle(self.angle + radians),
            whole,
            frac,
            shear: self.shear,
        };
        true
    }
}

/// `t` split into whole pixels (rounded to nearest) and a fraction in
/// [-0.5, 0.5]; `None` when not finite or past [`MAX_TRANSLATION`]. The
/// subtraction is exact: both terms are within a factor of two of each
/// other or the fraction is the value itself.
fn split(t: [f64; 2]) -> Option<([i64; 2], [f64; 2])> {
    if !t
        .iter()
        .all(|v| v.is_finite() && v.abs() <= MAX_TRANSLATION)
    {
        return None;
    }
    let r = [t[0].round(), t[1].round()];
    Some(([r[0] as i64, r[1] as i64], [t[0] - r[0], t[1] - r[1]]))
}

/// `a` wrapped into [-π, π).
fn wrap_angle(a: f64) -> f64 {
    if (-PI..PI).contains(&a) {
        a
    } else {
        (a + PI).rem_euclid(2.0 * PI) - PI
    }
}

/// The placement of an instance whose anchor is `anchor` (scene units)
/// under `view`: c = (L·a + frac) + whole, d = round(L·a + frac) + whole,
/// f = (L·a + frac) − round(L·a + frac). A whole-pixel pan changes d only.
/// `None` when c is not finite or d is past [`MAX_TRANSLATION`].
pub fn place(view: &View, anchor: [f64; 2]) -> Option<Placement> {
    let l = view.linear(anchor);
    let c = [l[0] + view.frac[0], l[1] + view.frac[1]];
    if !c
        .iter()
        .all(|v| v.is_finite() && v.abs() <= MAX_TRANSLATION)
    {
        return None;
    }
    let r = [c[0].round(), c[1].round()];
    let offset = [
        (r[0] as i64).checked_add(view.whole[0])?,
        (r[1] as i64).checked_add(view.whole[1])?,
    ];
    if offset
        .iter()
        .any(|v| v.unsigned_abs() as f64 > MAX_TRANSLATION)
    {
        return None;
    }
    Some(Placement {
        offset,
        phase: [c[0] - r[0], c[1] - r[1]],
    })
}

/// A multi-app window rectangle `r` (x0, y0, x1, y1, whole pixels at the
/// home view, which is the identity) under `view` (design/013, "Clips"):
/// each edge mapped by z·x + t and rounded to the nearest pixel, as
/// round(z·x + t's fraction) + t's whole pixels, so that a whole-pixel
/// pan moves it by exactly the pan. `None` for a view with a rotation or
/// a shear (a rotated rectangle is not one R12 allows) or a mapped edge
/// that is not finite or past [`MAX_TRANSLATION`].
pub fn map_clip(view: &View, r: [i64; 4]) -> Option<[i64; 4]> {
    if view.angle != 0.0 || view.shear != 0.0 {
        return None;
    }
    let edge = |v: i64, axis: usize| -> Option<i64> {
        let c = (view.scale * v as f64 + view.frac[axis]).round();
        if !(c.is_finite() && c.abs() <= MAX_TRANSLATION) {
            return None;
        }
        (c as i64).checked_add(view.whole[axis])
    };
    Some([
        edge(r[0], 0)?,
        edge(r[1], 1)?,
        edge(r[2], 0)?,
        edge(r[3], 1)?,
    ])
}

/// The guard rectangle G (design/013, "Terms", "With anchoring and
/// culling"): the surface grown by half its width and height on each
/// side (rounded up), with whole-pixel edges, made for one view and
/// fixed in device space then. A whole-pixel pan moves it with the scene,
/// as it moves every instance, so that its clipped fills stay valid;
/// any other change of view (L or t's fraction) makes it again. It is
/// made again too when the view's edge comes within one pixel of its
/// own ([`Guard::holds`]). Its origin O is its centre in whole pixels:
/// the offset of every clipped fill's raster.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guard {
    /// G at the view it was made for, device px: x0, y0, x1, y1.
    rect: [i64; 4],
    /// O at that view, device px.
    origin: [i64; 2],
    /// That view's whole pixels of t.
    whole: [i64; 2],
    /// That view's z, θ, s and t's fraction, bit for bit.
    shape: [u64; 5],
}

/// z, θ, s and t's fraction of `v`, bit for bit: what a whole-pixel pan
/// keeps.
fn shape_bits(v: &View) -> [u64; 5] {
    [
        v.scale.to_bits(),
        v.angle.to_bits(),
        v.shear.to_bits(),
        v.frac[0].to_bits(),
        v.frac[1].to_bits(),
    ]
}

impl Guard {
    /// G around a surface of `size` pixels under `view`: x from
    /// −⌈w/2⌉ to w + ⌈w/2⌉, y likewise; O its centre rounded down to
    /// whole pixels (exact when w and h are even).
    pub fn around(view: &View, size: (u32, u32)) -> Guard {
        let (w, h) = (i64::from(size.0), i64::from(size.1));
        let (gx, gy) = ((w + 1) / 2, (h + 1) / 2);
        let rect = [-gx, -gy, w + gx, h + gy];
        Guard {
            rect,
            origin: [
                (rect[0] + rect[2]).div_euclid(2),
                (rect[1] + rect[3]).div_euclid(2),
            ],
            whole: view.whole,
            shape: shape_bits(view),
        }
    }

    /// How far `view` has panned in whole pixels since G was made; `None`
    /// when its L or t's fraction differs (G no longer applies) or the
    /// pan does not fit.
    fn moved(&self, view: &View) -> Option<[i64; 2]> {
        if shape_bits(view) != self.shape {
            return None;
        }
        Some([
            view.whole[0].checked_sub(self.whole[0])?,
            view.whole[1].checked_sub(self.whole[1])?,
        ])
    }

    /// G under `view`, device px (x0, y0, x1, y1): where it was made,
    /// moved by the whole-pixel pan since; `None` when it no longer
    /// applies (`view`'s L or t's fraction differs from its own).
    pub fn rect(&self, view: &View) -> Option<[i64; 4]> {
        let m = self.moved(view)?;
        Some([
            self.rect[0].checked_add(m[0])?,
            self.rect[1].checked_add(m[1])?,
            self.rect[2].checked_add(m[0])?,
            self.rect[3].checked_add(m[1])?,
        ])
    }

    /// O under `view`, device px, as [`Guard::rect`].
    pub fn origin(&self, view: &View) -> Option<[i64; 2]> {
        let m = self.moved(view)?;
        Some([
            self.origin[0].checked_add(m[0])?,
            self.origin[1].checked_add(m[1])?,
        ])
    }

    /// Whether G still serves `view` on a surface of `size`: it applies
    /// ([`Guard::rect`]) and every edge of the surface is more than one
    /// pixel inside G's. When the view's edge comes within one pixel of
    /// G's (or crosses it), `false`: G is made again around the view.
    pub fn holds(&self, view: &View, size: (u32, u32)) -> bool {
        let Some(g) = self.rect(view) else {
            return false;
        };
        let (w, h) = (i64::from(size.0), i64::from(size.1));
        -g[0] > 1 && -g[1] > 1 && g[2] - w > 1 && g[3] - h > 1
    }
}

/// What a frame changes (design/012's frame kinds, as design/013's table
/// names them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameKind {
    /// Nothing: no frame is rendered.
    Unchanged,
    /// Whole-pixel offsets only: every raster is kept.
    Move,
    /// L or a phase changes: the fills are prepared again.
    TransformChange,
    /// Every fill new: the first frame, the scene's fills replaced, or
    /// another renderer.
    FullRedraw,
    /// The same view and rasters drawn at another tile size.
    TileChange,
}

impl fmt::Display for FrameKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            FrameKind::Unchanged => "unchanged",
            FrameKind::Move => "move",
            FrameKind::TransformChange => "transform change",
            FrameKind::FullRedraw => "full redraw",
            FrameKind::TileChange => "tile change",
        })
    }
}

/// The kind of the frame that shows `next` after a frame that showed
/// `prev` with the same fills: [`FrameKind::FullRedraw`] without one;
/// [`FrameKind::Unchanged`] when the views are equal bit for bit;
/// [`FrameKind::Move`] when z, θ, s and t's fraction are equal bit for
/// bit (so L and every phase are) and only t's whole pixels differ;
/// [`FrameKind::TransformChange`] otherwise.
pub fn frame_kind(prev: Option<&View>, next: &View) -> FrameKind {
    let Some(prev) = prev else {
        return FrameKind::FullRedraw;
    };
    let bits = |v: &View| {
        [
            v.scale.to_bits(),
            v.angle.to_bits(),
            v.frac[0].to_bits(),
            v.frac[1].to_bits(),
            v.shear.to_bits(),
        ]
    };
    if bits(prev) != bits(next) {
        FrameKind::TransformChange
    } else if prev.whole != next.whole {
        FrameKind::Move
    } else {
        FrameKind::Unchanged
    }
}

/// A key the view responds to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Pan left by 1 px (shift: 50).
    Left,
    /// Pan right by 1 px (shift: 50).
    Right,
    /// Pan up by 1 px (shift: 50).
    Up,
    /// Pan down by 1 px (shift: 50).
    Down,
    /// `=`: zoom in by [`KEY_ZOOM`] about the window centre.
    ZoomIn,
    /// `-`: zoom out by [`KEY_ZOOM`] about the window centre.
    ZoomOut,
    /// `[`: rotate counter-clockwise on the screen by [`KEY_ROTATE_DEG`]
    /// (shift: ×[`SHIFT_ROTATE`]) about the window centre.
    RotateLeft,
    /// `]`: rotate clockwise on the screen, as `[`.
    RotateRight,
    /// `0`: the home view.
    Reset,
    /// `,`: shear by −[`KEY_SHEAR`] about the window centre.
    ShearLeft,
    /// `.`: shear by +[`KEY_SHEAR`] about the window centre.
    ShearRight,
    /// `space`: spin on or off ([`SPIN_DEG`] per displayed frame).
    Spin,
    /// `f`: fractional pans on or off (design/013, Q2).
    Fractional,
}

impl Key {
    /// The key a character names: `=` (or `+`), `-` (or `_`), `[` (or
    /// `{`), `]` (or `}`), `0` (or `)`), `,` (or `<`), `.` (or `>`), each
    /// with and without shift on a US layout, ` ` (space), `f` (or `F`);
    /// `None` for any other (the scene, renderer and tile keys are
    /// [`Command`]s).
    pub fn from_char(s: &str) -> Option<Key> {
        Some(match s {
            "=" | "+" => Key::ZoomIn,
            "-" | "_" => Key::ZoomOut,
            "[" | "{" => Key::RotateLeft,
            "]" | "}" => Key::RotateRight,
            "0" | ")" => Key::Reset,
            "," | "<" => Key::ShearLeft,
            "." | ">" => Key::ShearRight,
            " " => Key::Spin,
            "f" | "F" => Key::Fractional,
            _ => return None,
        })
    }
}

/// A renderer the demo draws with (design/013, "Renderers and
/// presentation").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RendererKind {
    /// `spinext-cpu`, key `c`.
    Cpu,
    /// `spinext-simd`, key `s`.
    Simd,
    /// `spinext-metal`, key `m`.
    Metal,
}

impl RendererKind {
    /// The name the title shows.
    pub fn name(self) -> &'static str {
        match self {
            RendererKind::Cpu => "cpu",
            RendererKind::Simd => "simd",
            RendererKind::Metal => "metal",
        }
    }
}

/// A key that switches what is drawn rather than the view: the render
/// thread acts on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// `1` to `5`: the scene of that key (Glyph, Line, Paragraph, Tiger,
    /// Paris).
    Scene(u8),
    /// `c`, `s`, `m`: the renderer.
    Renderer(RendererKind),
    /// `t`: the next tile size ([`next_tile`]).
    Tile,
    /// `a`: the next animation of the scene `cards`; nothing in another.
    Animation,
}

impl Command {
    /// The command a character names: `1` to `5`, `c`, `s`, `m`, `t`, `a`
    /// (and their capitals); `None` for any other.
    pub fn from_char(s: &str) -> Option<Command> {
        Some(match s {
            "1" => Command::Scene(1),
            "2" => Command::Scene(2),
            "3" => Command::Scene(3),
            "4" => Command::Scene(4),
            "5" => Command::Scene(5),
            "c" | "C" => Command::Renderer(RendererKind::Cpu),
            "s" | "S" => Command::Renderer(RendererKind::Simd),
            "m" | "M" => Command::Renderer(RendererKind::Metal),
            "t" | "T" => Command::Tile,
            "a" | "A" => Command::Animation,
            _ => return None,
        })
    }
}

/// The tile size after `tile` px in the `t` key's cycle 16, 8, 4, 16;
/// 16 after any other.
pub fn next_tile(tile: u32) -> u32 {
    match tile {
        16 => 8,
        8 => 4,
        _ => 16,
    }
}

/// What a scene lets the view do (design/013, Q3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freedom {
    /// Pan, zoom, rotation, shear and spin: the bench scenes.
    Full,
    /// Pan and zoom only: the multi-app scenes, whose window rectangles
    /// must stay axis-aligned (R12). Rotation, shear and spin are
    /// refused.
    PanZoom,
}

/// One input event, in window pixels (the drawable's: the window is not
/// scaled), as the main thread forwards it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    /// The cursor is at (x, y).
    Cursor {
        /// x, px.
        x: f64,
        /// y, px.
        y: f64,
    },
    /// The left button went down (`true`) or up.
    LeftButton(bool),
    /// A precise (trackpad) scroll: pan by (dx, dy) px.
    PixelScroll {
        /// x, px.
        dx: f64,
        /// y, px.
        dy: f64,
    },
    /// A mouse wheel's lines: zoom about the cursor by
    /// [`WHEEL_ZOOM_PER_LINE`] per line of `lines` (positive zooms in).
    LineScroll {
        /// Lines, vertical.
        lines: f64,
    },
    /// A pinch: zoom about the cursor by (1 + delta).
    Pinch {
        /// Magnification.
        delta: f64,
    },
    /// A two-finger rotation, degrees, positive counter-clockwise on the
    /// screen (as `winit` reports it).
    Rotate {
        /// Degrees.
        degrees: f64,
    },
    /// The two-finger double tap: the home view.
    DoubleTap,
    /// Shift went down (`true`) or up.
    Shift(bool),
    /// A key went down.
    Key(Key),
}

/// The view as the input moves it, with what the input needs between
/// events: the cursor, the drag, the pan's carried remainder, shift, what
/// the scene allows, fractional pans and spin.
#[derive(Clone, Debug, PartialEq)]
pub struct Controller {
    /// The current view.
    pub view: View,
    home: View,
    centre: [f64; 2],
    cursor: [f64; 2],
    drag: Option<[f64; 2]>,
    carry: [f64; 2],
    shift: bool,
    freedom: Freedom,
    fractional: bool,
    spin: bool,
}

impl Controller {
    /// A controller at `home` for a window of `size` pixels, the cursor at
    /// the window's centre, every motion allowed ([`Freedom::Full`]),
    /// pans snapped, no spin.
    pub fn new(home: View, size: (u32, u32)) -> Controller {
        Controller::with_freedom(home, size, Freedom::Full)
    }

    /// As [`Controller::new`] with `freedom`.
    pub fn with_freedom(home: View, size: (u32, u32), freedom: Freedom) -> Controller {
        let centre = [f64::from(size.0) / 2.0, f64::from(size.1) / 2.0];
        Controller {
            view: home,
            home,
            centre,
            cursor: centre,
            drag: None,
            carry: [0.0; 2],
            shift: false,
            freedom,
            fractional: false,
            spin: false,
        }
    }

    /// The home view.
    pub fn home(&self) -> &View {
        &self.home
    }

    /// What the scene lets the view do.
    pub fn freedom(&self) -> Freedom {
        self.freedom
    }

    /// Whether pans are fractional (`f`).
    pub fn fractional(&self) -> bool {
        self.fractional
    }

    /// Sets fractional pans on or off (kept across a scene switch);
    /// turning them on moves the carried remainder into the next pan.
    pub fn set_fractional(&mut self, on: bool) {
        self.fractional = on;
    }

    /// Whether the view spins (`space`).
    pub fn spinning(&self) -> bool {
        self.spin
    }

    /// One displayed frame of spin: with spin on, rotates by [`SPIN_DEG`]
    /// clockwise about the window centre; whether the view changed.
    pub fn tick(&mut self) -> bool {
        self.spin && self.view.rotate_about(SPIN_DEG.to_radians(), self.centre)
    }

    /// The pan's remainder carried to the next pan event, px.
    pub fn carry(&self) -> [f64; 2] {
        self.carry
    }

    /// A pan by `d` px snapped to whole pixels (design/013, Q2): the
    /// whole pixels of carry + d move t, the rest is carried. With
    /// fractional pans on, carry + d moves t exactly and nothing is
    /// carried.
    fn pan(&mut self, d: [f64; 2]) {
        if !d.iter().all(|v| v.is_finite()) {
            return;
        }
        let total = [self.carry[0] + d[0], self.carry[1] + d[1]];
        if self.fractional {
            if self.view.pan_by(total) {
                self.carry = [0.0; 2];
            }
            return;
        }
        let whole = [total[0].round(), total[1].round()];
        if whole.iter().any(|v| v.abs() > MAX_TRANSLATION) {
            return;
        }
        if self.view.pan_whole([whole[0] as i64, whole[1] as i64]) {
            self.carry = [total[0] - whole[0], total[1] - whole[1]];
        }
    }

    /// Applies `input`; whether the view changed.
    pub fn apply(&mut self, input: Input) -> bool {
        let before = self.view;
        match input {
            Input::Cursor { x, y } => {
                if x.is_finite() && y.is_finite() {
                    if let Some(last) = self.drag {
                        self.pan([x - last[0], y - last[1]]);
                        self.drag = Some([x, y]);
                    }
                    self.cursor = [x, y];
                }
            }
            Input::LeftButton(down) => self.drag = down.then_some(self.cursor),
            Input::PixelScroll { dx, dy } => self.pan([dx, dy]),
            Input::LineScroll { lines } => {
                self.view
                    .zoom_about(WHEEL_ZOOM_PER_LINE.powf(lines), self.cursor);
            }
            Input::Pinch { delta } => {
                self.view.zoom_about(1.0 + delta, self.cursor);
            }
            Input::Rotate { degrees } => {
                if self.freedom == Freedom::Full {
                    self.view.rotate_about(-degrees.to_radians(), self.cursor);
                }
            }
            Input::DoubleTap => self.reset(),
            Input::Shift(down) => self.shift = down,
            Input::Key(key) => self.key(key),
        }
        self.view != before
    }

    fn reset(&mut self) {
        self.view = self.home;
        self.carry = [0.0; 2];
    }

    fn key(&mut self, key: Key) {
        let step = if self.shift { SHIFT_PAN } else { 1 };
        let turn = KEY_ROTATE_DEG.to_radians() * if self.shift { SHIFT_ROTATE } else { 1.0 };
        let full = self.freedom == Freedom::Full;
        match key {
            Key::Left => _ = self.view.pan_whole([-step, 0]),
            Key::Right => _ = self.view.pan_whole([step, 0]),
            Key::Up => _ = self.view.pan_whole([0, -step]),
            Key::Down => _ = self.view.pan_whole([0, step]),
            Key::ZoomIn => _ = self.view.zoom_about(KEY_ZOOM, self.centre),
            Key::ZoomOut => _ = self.view.zoom_about(1.0 / KEY_ZOOM, self.centre),
            Key::RotateLeft if full => _ = self.view.rotate_about(-turn, self.centre),
            Key::RotateRight if full => _ = self.view.rotate_about(turn, self.centre),
            Key::ShearLeft if full => _ = self.view.shear_about(-KEY_SHEAR, self.centre),
            Key::ShearRight if full => _ = self.view.shear_about(KEY_SHEAR, self.centre),
            Key::Spin => self.spin = full && !self.spin,
            Key::RotateLeft | Key::RotateRight | Key::ShearLeft | Key::ShearRight => {}
            Key::Fractional => self.fractional = !self.fractional,
            Key::Reset => self.reset(),
        }
    }
}

/// The window title's fields (design/013, "The readout"). The figures
/// are informal; benchmarks are the harness's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Readout {
    /// The scene's name, with `(loading)` while it is parsed.
    pub scene: String,
    /// What is shown of it and what became of its blur, for a scene with
    /// animations to choose from (`crate::cards::show`).
    pub animation: Option<String>,
    /// The renderer's name.
    pub renderer: String,
    /// The tile size, px.
    pub tile: u32,
    /// The last frame's kind; `None` before the first.
    pub kind: Option<FrameKind>,
    /// Fills prepared for the last frame.
    pub prepared: usize,
    /// Wall time from the frame's start to `wait()` returning, ms: the CPU's
    /// work and the GPU's. The title calls it `frame`.
    pub cpu_ms: f64,
    /// The render's GPU time (seam H1), ms; `None` when not reported. Of the
    /// scene `cards` it is that of every render and every pass of the frame.
    pub gpu_ms: Option<f64>,
    /// What the effects cost (`crate::cards::cost`); `None` unless the demo
    /// was asked (`--costs`).
    pub costs: Option<String>,
    /// The zoom as a multiple of the home view's.
    pub zoom: f64,
    /// The rotation, degrees.
    pub rotation_deg: f64,
    /// The last error, if any.
    pub error: Option<String>,
    /// Oversized fills drawn clipped in the last frame (design/013,
    /// "Clipping oversized fills").
    pub clipped: usize,
    /// Kept segments of those fills shortened to R7's vertex range, each
    /// end rounded (design/013's step 4, Q8): the pixels they cross may
    /// differ from the unclipped fill's by a coverage level or so.
    pub shortened: usize,
}

impl Readout {
    /// The fields of `view` relative to `home`: zoom and rotation.
    pub fn set_view(&mut self, view: &View, home: &View) {
        self.zoom = view.scale / home.scale;
        self.rotation_deg = (view.angle - home.angle).to_degrees();
    }

    /// The title: `spinext-timing demo: SCENE | RENDERER T16 | KIND, N
    /// prepared | frame X ms (gpu Y ms) | zoom Zx, rotation R deg`, then `|
    /// error: E` when there is one. When the last frame drew clipped
    /// fills, `N prepared` is followed by `, C clipped (S shortened)`. An
    /// animation is `| ANIMATION` right after the scene.
    ///
    /// With the effects' costs, which only the scene `cards` has: `SCENE |
    /// ANIMATION | RENDERER T16 | frame X ms (gpu Y ms)`, then the error and
    /// last `| COSTS`. A window shows some 200 characters and cuts off the
    /// rest, so the costs, which are long, must not push out an error, and
    /// what says nothing of that scene makes room: it has no view to zoom or
    /// turn, and its rasters are in no cost.
    pub fn title(&self) -> String {
        let kind = self.kind.map_or("no frame".to_string(), |k| k.to_string());
        let gpu = self
            .gpu_ms
            .map_or("-".to_string(), |g| format!("{g:.2} ms"));
        let clipped = if self.clipped > 0 || self.shortened > 0 {
            format!(", {} clipped ({} shortened)", self.clipped, self.shortened)
        } else {
            String::new()
        };
        let animation = self.animation.as_ref();
        let animation = animation.map_or(String::new(), |a| format!(" | {a}"));
        let mut t = if self.costs.is_some() {
            format!(
                "{}{animation} | {} T{} | frame {:.2} ms (gpu {gpu})",
                self.scene, self.renderer, self.tile, self.cpu_ms,
            )
        } else {
            format!(
                "spinext-timing demo: {}{animation} | {} T{} | {kind}, {} prepared{clipped} | \
                 frame {:.2} ms (gpu {gpu}) | zoom {}x, rotation {:.1} deg",
                self.scene,
                self.renderer,
                self.tile,
                self.prepared,
                self.cpu_ms,
                show_zoom(self.zoom),
                self.rotation_deg,
            )
        };
        if let Some(e) = &self.error {
            t.push_str(" | error: ");
            t.push_str(e);
        }
        if let Some(costs) = &self.costs {
            t.push_str(" | ");
            t.push_str(costs);
        }
        t
    }
}

/// A zoom multiple to three significant figures, in scientific notation
/// from 10^4.
fn show_zoom(z: f64) -> String {
    if (1e-3..1e4).contains(&z) {
        let digits = (2 - z.log10().floor() as i32).max(0) as usize;
        format!("{z:.digits$}")
    } else {
        format!("{z:.2e}")
    }
}

#[cfg(test)]
mod tests {
    //! Mutations, each run and restored (D-19):
    //! - `zoom_about` without the `+ c` on t's x: caught by
    //!   `zoom_and_rotation_keep_the_cursor_point`.
    //! - `Controller::pan` dropping the carry (`self.carry = [0.0; 2]`):
    //!   caught by `snapped_pans_carry_their_remainder`.
    //! - `zoom_about` without the clamp: caught by
    //!   `the_clamp_holds_over_random_events`.
    //! - `map_clip` without t's fraction: caught by
    //!   `window_rectangles_map_and_round`.
    //! - `shear_about` keeping t (the centre not fixed): caught by
    //!   `shear_keeps_the_centre_and_forms_l`.
    //! - the rotation gesture applied on [`Freedom::PanZoom`]: caught by
    //!   `pan_zoom_refuses_rotation_shear_and_spin`.
    //! - `Guard::holds` keeping G until the view's edge reaches it (`> 0`
    //!   for `> 1`): caught by
    //!   `the_guard_moves_with_pans_and_is_made_again_at_its_edge`.

    use super::*;

    const SIZE: (u32, u32) = (1280, 800);

    fn home() -> View {
        View::home([0.0, 0.0, 200.0, 200.0], SIZE).unwrap()
    }

    fn close(a: [f64; 2], b: [f64; 2], tol: f64) -> bool {
        (a[0] - b[0]).abs() <= tol && (a[1] - b[1]).abs() <= tol
    }

    /// A small seeded generator (SplitMix64).
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }

        /// Uniform in [lo, hi).
        fn range(&mut self, lo: f64, hi: f64) -> f64 {
            lo + (hi - lo) * (self.next() >> 11) as f64 / (1u64 << 53) as f64
        }

        fn input(&mut self) -> Input {
            match self.next() % 9 {
                0 => Input::Cursor {
                    x: self.range(0.0, 1280.0),
                    y: self.range(0.0, 800.0),
                },
                1 => Input::LeftButton(self.next().is_multiple_of(2)),
                2 => Input::PixelScroll {
                    dx: self.range(-40.0, 40.0),
                    dy: self.range(-40.0, 40.0),
                },
                3 => Input::LineScroll {
                    lines: self.range(-30.0, 30.0),
                },
                4 => Input::Pinch {
                    delta: self.range(-0.9, 20.0),
                },
                5 => Input::Rotate {
                    degrees: self.range(-90.0, 90.0),
                },
                6 => Input::Shift(self.next().is_multiple_of(2)),
                7 => Input::DoubleTap,
                _ => Input::Key(
                    [
                        Key::Left,
                        Key::Right,
                        Key::Up,
                        Key::Down,
                        Key::ZoomIn,
                        Key::ZoomOut,
                        Key::RotateLeft,
                        Key::RotateRight,
                        Key::Reset,
                    ][(self.next() % 9) as usize],
                ),
            }
        }
    }

    /// Zoom and rotation, by gesture, wheel and key, keep the scene point
    /// under the cursor (or the window centre, for keys) at the same
    /// pixel, to 10⁻⁹ px.
    #[test]
    fn zoom_and_rotation_keep_the_cursor_point() {
        let mut rng = Rng(7);
        for _ in 0..2000 {
            let mut c = Controller::new(home(), SIZE);
            // Somewhere off home first.
            for _ in 0..5 {
                c.apply(rng.input());
            }
            let cursor = [rng.range(0.0, 1280.0), rng.range(0.0, 800.0)];
            c.apply(Input::Cursor {
                x: cursor[0],
                y: cursor[1],
            });
            c.apply(Input::LeftButton(false));
            let (fixed, input) = match rng.next() % 5 {
                0 => (cursor, Input::Pinch { delta: 0.37 }),
                1 => (cursor, Input::Rotate { degrees: 33.0 }),
                2 => (cursor, Input::LineScroll { lines: -2.0 }),
                3 => ([640.0, 400.0], Input::Key(Key::ZoomOut)),
                _ => ([640.0, 400.0], Input::Key(Key::RotateRight)),
            };
            let p = c.view.unapply(fixed);
            c.apply(input);
            let tol = 1e-9_f64.max(1e-15 * c.view.translation()[0].abs());
            assert!(
                close(c.view.apply(p), fixed, tol),
                "{input:?}: {:?} moved to {:?}",
                fixed,
                c.view.apply(p)
            );
        }
    }

    /// A whole-pixel pan is a move and changes offsets only, every phase
    /// bit for bit; a fractional translation, a zoom and a rotation are
    /// transform changes; no change is unchanged; no previous frame is a
    /// full redraw.
    #[test]
    fn frame_kinds() {
        let mut rng = Rng(11);
        for _ in 0..500 {
            let v = View::new(
                rng.range(0.01, 100.0),
                rng.range(-3.0, 3.0),
                [rng.range(-1e4, 1e4), rng.range(-1e4, 1e4)],
            )
            .unwrap();
            let anchors: Vec<[f64; 2]> = (0..20)
                .map(|_| [rng.range(-500.0, 500.0), rng.range(-500.0, 500.0)])
                .collect();
            let mut moved = v;
            let d = [(rng.next() % 41) as i64 - 20, (rng.next() % 41) as i64 - 20];
            assert!(moved.pan_whole(d));
            let want = if d == [0, 0] {
                FrameKind::Unchanged
            } else {
                FrameKind::Move
            };
            assert_eq!(frame_kind(Some(&v), &moved), want);
            for a in &anchors {
                let (p, q) = (place(&v, *a).unwrap(), place(&moved, *a).unwrap());
                assert_eq!(p.phase.map(f64::to_bits), q.phase.map(f64::to_bits));
                assert_eq!([q.offset[0] - p.offset[0], q.offset[1] - p.offset[1]], d);
            }
            let mut frac = v;
            frac.frac[0] = if frac.frac[0] > 0.0 { 0.25 } else { -0.25 };
            let mut zoomed = v;
            zoomed.zoom_about(1.001, [3.0, 4.0]);
            let mut turned = v;
            turned.rotate_about(0.001, [3.0, 4.0]);
            for w in [frac, zoomed, turned] {
                assert_eq!(frame_kind(Some(&v), &w), FrameKind::TransformChange);
            }
            assert_eq!(frame_kind(None, &v), FrameKind::FullRedraw);
        }
    }

    /// Snapped pans move t by whole pixels and carry the rest: the whole
    /// pixels moved plus the remainder carried equal the deltas' sum; a
    /// drag's pans are snapped the same way.
    #[test]
    fn snapped_pans_carry_their_remainder() {
        let mut rng = Rng(3);
        let mut c = Controller::new(home(), SIZE);
        let start = c.view;
        let mut sum = [0.0f64; 2];
        for _ in 0..10_000 {
            let (dx, dy) = (rng.range(-3.0, 3.0), rng.range(-3.0, 3.0));
            sum = [sum[0] + dx, sum[1] + dy];
            let before = c.view;
            c.apply(Input::PixelScroll { dx, dy });
            assert_eq!(c.view.frac, before.frac, "a snapped pan keeps the phase");
            assert!(c.carry().iter().all(|v| v.abs() <= 0.5));
        }
        let moved = [
            (c.view.whole[0] - start.whole[0]) as f64 + c.carry()[0],
            (c.view.whole[1] - start.whole[1]) as f64 + c.carry()[1],
        ];
        assert!(close(moved, sum, 1e-9), "{moved:?} against {sum:?}");

        // A drag from (10.3, 20.6) to (15.9, 18.0) by way of (12.2, 19.9).
        let mut c = Controller::new(home(), SIZE);
        c.apply(Input::Cursor { x: 10.3, y: 20.6 });
        c.apply(Input::LeftButton(true));
        c.apply(Input::Cursor { x: 12.2, y: 19.9 });
        c.apply(Input::Cursor { x: 15.9, y: 18.0 });
        c.apply(Input::LeftButton(false));
        c.apply(Input::Cursor { x: 400.0, y: 400.0 });
        let w = [
            (c.view.whole[0] - start.whole[0]) as f64 + c.carry()[0],
            (c.view.whole[1] - start.whole[1]) as f64 + c.carry()[1],
        ];
        assert!(close(w, [5.6, -2.6], 1e-9), "{w:?}");
    }

    /// Placement reproduces L·p + t: a point p of a fill anchored at a,
    /// drawn as L·(p − a + L⁻¹·f) + d, lands at L·p + t to 10⁻⁹ px.
    #[test]
    fn placement_reproduces_the_view() {
        let mut rng = Rng(5);
        for _ in 0..5000 {
            let v = View::new(
                rng.range(0.001, 1000.0),
                rng.range(-4.0, 4.0),
                [rng.range(-1e5, 1e5), rng.range(-1e5, 1e5)],
            )
            .unwrap();
            let a = [rng.range(-300.0, 300.0), rng.range(-300.0, 300.0)];
            let p = [a[0] + rng.range(-10.0, 10.0), a[1] + rng.range(-10.0, 10.0)];
            let pl = place(&v, a).unwrap();
            assert!(pl.phase.iter().all(|f| f.abs() <= 0.5));
            let s = v.inverse_linear(pl.phase);
            let q = v.linear([p[0] - a[0] + s[0], p[1] - a[1] + s[1]]);
            let got = [q[0] + pl.offset[0] as f64, q[1] + pl.offset[1] as f64];
            let want = v.apply(p);
            let tol = 1e-9;
            assert!(close(got, want, tol), "{got:?} against {want:?}");
        }
    }

    /// Reset, by key and by double tap, gives the home view, which fits
    /// the home rectangle to the window and centres it.
    #[test]
    fn reset_gives_home() {
        let h = home();
        assert_eq!(h.scale, 4.0);
        assert!(close(h.apply([100.0, 100.0]), [640.0, 400.0], 0.0));
        assert!(close(h.apply([0.0, 0.0]), [240.0, 0.0], 0.0));
        let mut rng = Rng(9);
        for reset in [Input::Key(Key::Reset), Input::DoubleTap] {
            let mut c = Controller::new(h, SIZE);
            for _ in 0..50 {
                c.apply(rng.input());
            }
            c.apply(Input::LeftButton(false));
            c.apply(reset);
            assert_eq!(c.view, h);
            assert_eq!(c.carry(), [0.0; 2]);
        }
    }

    /// Over seeded random event sequences the zoom stays within the clamp
    /// and the view stays finite, with |t| within its bound; extreme
    /// zooms stop at the clamp.
    #[test]
    fn the_clamp_holds_over_random_events() {
        let mut rng = Rng(13);
        for _ in 0..200 {
            let mut c = Controller::new(home(), SIZE);
            for _ in 0..500 {
                c.apply(rng.input());
                let v = c.view;
                assert!((MIN_SCALE..=MAX_SCALE).contains(&v.scale), "{v:?}");
                assert!((-PI..PI).contains(&v.angle));
                assert!(v.translation().iter().all(|t| t.abs() <= MAX_TRANSLATION));
            }
        }
        let mut c = Controller::new(home(), SIZE);
        for _ in 0..200 {
            c.apply(Input::Pinch { delta: 1e6 });
        }
        assert_eq!(c.view.scale, MAX_SCALE);
        for _ in 0..200 {
            c.apply(Input::Pinch { delta: -0.999_999 });
        }
        assert_eq!(c.view.scale, MIN_SCALE);
        // Not finite, or a factor that is not positive: nothing changes.
        let before = c.view;
        for bad in [f64::NAN, f64::INFINITY, -1.0] {
            assert!(!c.apply(Input::Pinch { delta: bad }));
        }
        assert_eq!(c.view, before);
    }

    /// Equal event sequences give equal views, bit for bit.
    #[test]
    fn equal_events_give_equal_views() {
        let events: Vec<Input> = {
            let mut rng = Rng(17);
            (0..3000).map(|_| rng.input()).collect()
        };
        let run = || {
            let mut c = Controller::new(home(), SIZE);
            for e in &events {
                c.apply(*e);
            }
            c
        };
        let (a, b) = (run(), run());
        assert_eq!(a, b);
        assert_eq!(
            [a.view.scale.to_bits(), a.view.angle.to_bits()],
            [b.view.scale.to_bits(), b.view.angle.to_bits()]
        );
    }

    /// The title has each field, and the error last.
    #[test]
    fn readout_title() {
        let mut r = Readout {
            scene: "tiger".into(),
            renderer: "metal".into(),
            tile: 16,
            kind: Some(FrameKind::Move),
            prepared: 0,
            cpu_ms: 1.234,
            gpu_ms: Some(0.5),
            ..Readout::default()
        };
        let mut v = home();
        v.zoom_about(2.0, [0.0, 0.0]);
        v.rotate_about(-PI / 2.0, [0.0, 0.0]);
        r.set_view(&v, &home());
        assert_eq!(
            r.title(),
            "spinext-timing demo: tiger | metal T16 | move, 0 prepared | frame 1.23 ms (gpu \
             0.50 ms) | zoom 2.00x, rotation -90.0 deg"
        );
        r.error = Some("R17".into());
        r.zoom = 123_456.0;
        assert!(
            r.title()
                .ends_with("zoom 1.23e5x, rotation -90.0 deg | error: R17")
        );
    }

    /// dm2's view logic: the shear keys keep the window centre's scene
    /// point there (10⁻⁹ px), keep |s| ≤ 1, and give L = z·R_θ·H_s with
    /// L⁻¹ its inverse; a shear is a transform change.
    #[test]
    fn shear_keeps_the_centre_and_forms_l() {
        let mut rng = Rng(21);
        for _ in 0..500 {
            let mut c = Controller::new(home(), SIZE);
            for _ in 0..5 {
                c.apply(rng.input());
            }
            c.apply(Input::LeftButton(false));
            let before = c.view;
            let p = c.view.unapply([640.0, 400.0]);
            let key = if rng.next().is_multiple_of(2) {
                Key::ShearLeft
            } else {
                Key::ShearRight
            };
            assert!(c.apply(Input::Key(key)));
            let tol = 1e-9_f64.max(1e-15 * c.view.translation()[0].abs());
            assert!(close(c.view.apply(p), [640.0, 400.0], tol));
            assert_eq!(
                frame_kind(Some(&before), &c.view),
                FrameKind::TransformChange
            );
            let v = c.view;
            let (sn, cs) = v.angle.sin_cos();
            let r = [[v.scale * cs, -v.scale * sn], [v.scale * sn, v.scale * cs]];
            let want = [
                [r[0][0], r[0][0] * v.shear + r[0][1]],
                [r[1][0], r[1][0] * v.shear + r[1][1]],
            ];
            let m = v.matrix();
            for i in 0..2 {
                for j in 0..2 {
                    assert!(
                        (m[i][j] - want[i][j]).abs() <= 1e-12 * v.scale,
                        "{m:?} {want:?}"
                    );
                }
            }
            let q = [rng.range(-50.0, 50.0), rng.range(-50.0, 50.0)];
            let back = v.inverse_linear(v.linear(q));
            assert!(close(back, q, 1e-9), "{back:?} against {q:?}");
        }
        let mut c = Controller::new(home(), SIZE);
        for _ in 0..30 {
            c.apply(Input::Key(Key::ShearRight));
        }
        assert_eq!(c.view.shear, MAX_SHEAR);
        assert!(!c.apply(Input::Key(Key::ShearRight)));
        for _ in 0..20 {
            c.apply(Input::Key(Key::ShearLeft));
        }
        assert_eq!(c.view.shear, 0.0);
        assert_eq!(c.view.matrix(), home().matrix());
    }

    /// A multi-app scene's controller refuses rotation (gesture and keys),
    /// shear and spin, and still pans and zooms; on a bench scene spin
    /// rotates 1° clockwise per tick about the window centre until the
    /// key is pressed again.
    #[test]
    fn pan_zoom_refuses_rotation_shear_and_spin() {
        let h = View::home([0.0, 0.0, 1280.0, 800.0], SIZE).unwrap();
        let mut c = Controller::with_freedom(h, SIZE, Freedom::PanZoom);
        for i in [
            Input::Rotate { degrees: 30.0 },
            Input::Key(Key::RotateLeft),
            Input::Key(Key::RotateRight),
            Input::Key(Key::ShearLeft),
            Input::Key(Key::ShearRight),
            Input::Key(Key::Spin),
        ] {
            assert!(!c.apply(i), "{i:?}");
        }
        assert!(!c.spinning());
        assert!(!c.tick());
        assert!(c.apply(Input::Key(Key::ZoomIn)));
        assert!(c.apply(Input::Key(Key::Left)));
        assert!(c.apply(Input::PixelScroll { dx: 3.0, dy: 1.0 }));
        assert_eq!((c.view.angle, c.view.shear), (0.0, 0.0));

        let mut c = Controller::new(home(), SIZE);
        c.apply(Input::Key(Key::Spin));
        assert!(c.spinning());
        let p = c.view.unapply([640.0, 400.0]);
        for n in 1..=10 {
            assert!(c.tick());
            assert!((c.view.angle - (n as f64).to_radians()).abs() < 1e-12);
            assert!(close(c.view.apply(p), [640.0, 400.0], 1e-9));
        }
        c.apply(Input::Key(Key::Spin));
        let v = c.view;
        assert!(!c.tick());
        assert_eq!(c.view, v);
    }

    /// With fractional pans on (`f`), a pan moves t exactly, the carried
    /// remainder included, and is a transform change; off again, pans
    /// snap.
    #[test]
    fn fractional_pans_move_t_exactly() {
        let mut c = Controller::new(home(), SIZE);
        c.apply(Input::PixelScroll {
            dx: 0.25,
            dy: -0.375,
        });
        assert_eq!(c.carry(), [0.25, -0.375]);
        c.apply(Input::Key(Key::Fractional));
        assert!(c.fractional());
        let before = c.view;
        c.apply(Input::PixelScroll { dx: 1.5, dy: 0.0 });
        assert_eq!(c.carry(), [0.0; 2]);
        let (a, b) = (before.translation(), c.view.translation());
        assert!(close([b[0] - a[0], b[1] - a[1]], [1.75, -0.375], 1e-12));
        assert_eq!(
            frame_kind(Some(&before), &c.view),
            FrameKind::TransformChange
        );
        assert!(c.view.frac.iter().all(|f| f.abs() <= 0.5));
        c.apply(Input::Key(Key::Fractional));
        let before = c.view;
        c.apply(Input::PixelScroll { dx: 2.25, dy: 0.0 });
        assert_eq!(c.view.frac, before.frac);
        assert_eq!(frame_kind(Some(&before), &c.view), FrameKind::Move);
    }

    /// Window rectangles by hand and under whole-pixel pans: scale 1.5, t
    /// = (10.25, −3.25), (0, 0, 10, 10) maps to x 10.25..25.25 → 10..25 and
    /// y −3.25..11.75 → −3..12; a pan of (7, −2) moves it by exactly that;
    /// a rotation or a shear gives none.
    #[test]
    fn window_rectangles_map_and_round() {
        let v = View::new(1.5, 0.0, [10.25, -3.25]).unwrap();
        assert_eq!(map_clip(&v, [0, 0, 10, 10]), Some([10, -3, 25, 12]));
        let mut rng = Rng(23);
        for _ in 0..1000 {
            let v = View::new(
                rng.range(0.01, 50.0),
                0.0,
                [rng.range(-1e4, 1e4), rng.range(-1e4, 1e4)],
            )
            .unwrap();
            let r = [0, 1, 2, 3].map(|_| (rng.next() % 4000) as i64 - 2000);
            let m = map_clip(&v, r).unwrap();
            for (k, e) in r.iter().enumerate() {
                let exact = v.scale * *e as f64 + v.translation()[k % 2];
                assert!((m[k] as f64 - exact).abs() <= 0.5 + 1e-9, "{m:?} {r:?}");
            }
            let mut p = v;
            let d = [(rng.next() % 41) as i64 - 20, (rng.next() % 41) as i64 - 20];
            p.pan_whole(d);
            let n = map_clip(&p, r).unwrap();
            assert_eq!(n, [m[0] + d[0], m[1] + d[1], m[2] + d[0], m[3] + d[1]]);
        }
        let mut rot = v;
        rot.rotate_about(1e-3, [0.0, 0.0]);
        let mut sh = v;
        sh.shear_about(0.05, [0.0, 0.0]);
        assert_eq!(
            (map_clip(&rot, [0; 4]), map_clip(&sh, [0; 4])),
            (None, None)
        );
    }

    /// The tile cycle, the command keys and dm2's view keys.
    #[test]
    fn tile_cycle_and_keys() {
        assert_eq!((next_tile(16), next_tile(8), next_tile(4)), (8, 4, 16));
        assert_eq!(next_tile(7), 16);
        for (s, c) in [
            ("1", Command::Scene(1)),
            ("3", Command::Scene(3)),
            ("5", Command::Scene(5)),
            ("c", Command::Renderer(RendererKind::Cpu)),
            ("s", Command::Renderer(RendererKind::Simd)),
            ("m", Command::Renderer(RendererKind::Metal)),
            ("t", Command::Tile),
        ] {
            assert_eq!(Command::from_char(s), Some(c), "{s}");
            assert_eq!(Key::from_char(s), None, "{s}");
        }
        for s in ["0", "6", "x", "=", ""] {
            assert_eq!(Command::from_char(s), None, "{s}");
        }
        for (s, k) in [
            (",", Key::ShearLeft),
            (".", Key::ShearRight),
            (" ", Key::Spin),
            ("f", Key::Fractional),
        ] {
            assert_eq!(Key::from_char(s), Some(k), "{s}");
        }
        assert_eq!(
            [RendererKind::Cpu, RendererKind::Simd, RendererKind::Metal].map(RendererKind::name),
            ["cpu", "simd", "metal"]
        );
    }

    /// G is the surface grown by half its size on each side, moves with
    /// whole-pixel pans, holds while every edge of the view is more than
    /// one pixel inside it and not after, and no longer applies once L or
    /// t's fraction changes.
    #[test]
    fn the_guard_moves_with_pans_and_is_made_again_at_its_edge() {
        let v = home();
        let g = Guard::around(&v, SIZE);
        assert_eq!(g.rect(&v), Some([-640, -400, 1920, 1200]));
        assert_eq!(g.origin(&v), Some([640, 400]));
        assert!(g.holds(&v, SIZE));
        let odd = Guard::around(&v, (257, 301));
        assert_eq!(odd.rect(&v), Some([-129, -151, 386, 452]));
        for (pan, holds) in [
            ([638, 0], true),
            ([639, 0], false),
            ([-638, 0], true),
            ([-639, 0], false),
            ([0, 398], true),
            ([0, 399], false),
            ([0, -398], true),
            ([0, -399], false),
            ([-638, 398], true),
        ] {
            let mut p = v;
            assert!(p.pan_whole(pan));
            assert_eq!(g.holds(&p, SIZE), holds, "{pan:?}");
            let r = g.rect(&p).unwrap();
            assert_eq!(
                r,
                [-640 + pan[0], -400 + pan[1], 1920 + pan[0], 1200 + pan[1]]
            );
            assert_eq!(g.origin(&p), Some([640 + pan[0], 400 + pan[1]]));
        }
        let mut z = v;
        z.zoom_about(1.25, [3.0, 4.0]);
        let mut f = v;
        f.pan_by([0.25, 0.0]);
        let mut r = v;
        r.rotate_about(0.1, [640.0, 400.0]);
        for changed in [z, f, r] {
            assert_eq!(g.rect(&changed), None);
            assert!(!g.holds(&changed, SIZE));
        }
    }

    /// With the costs the title is short, and they come last, after an error;
    /// unasked, it is as it was, the error last.
    ///
    /// Catches: an empty field in the title of every scene; an error that the
    /// costs push out of the window.
    #[test]
    fn the_title_has_the_costs_if_asked() {
        let mut r = Readout {
            scene: "cards".into(),
            renderer: "metal".into(),
            tile: 16,
            zoom: 1.0,
            animation: Some("still: panel blur kept".into()),
            cpu_ms: 5.0,
            gpu_ms: Some(3.0),
            error: Some("render".into()),
            ..Readout::default()
        };
        let without = r.title();
        assert!(without.ends_with("rotation 0.0 deg | error: render"));
        r.costs = Some("made in this frame".into());
        let start = "cards | still: panel blur kept | metal T16 | frame 5.00 ms (gpu 3.00 ms)";
        let with = format!("{start} | error: render | made in this frame");
        assert_eq!(r.title(), with);
        r.error = None;
        assert_eq!(r.title(), format!("{start} | made in this frame"));
    }

    /// The title's counter: clipped fills and shortened segments follow
    /// the prepared count when there are any, and are absent otherwise.
    #[test]
    fn the_title_counts_clipped_fills() {
        let mut r = Readout {
            scene: "paris".into(),
            renderer: "cpu".into(),
            tile: 8,
            kind: Some(FrameKind::TransformChange),
            prepared: 412,
            ..Readout::default()
        };
        assert!(!r.title().contains("clipped"));
        r.clipped = 7;
        r.shortened = 2;
        assert!(
            r.title()
                .contains("| transform change, 412 prepared, 7 clipped (2 shortened) | frame"),
            "{}",
            r.title()
        );
    }
}
