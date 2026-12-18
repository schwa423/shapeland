// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The demo's view and its input (design/013, "The view and the input",
//! "From a view to a frame"): pure logic, compiled on every host and
//! tested without a window.
//!
//! A [`View`] maps scene units to pixels, x ↦ L·x + t, with L = z·R_θ
//! (this step has no shear). t is kept as a whole part and a fraction,
//! so that a whole-pixel pan changes the whole part only and leaves
//! every phase bit for bit ([`place`]). A [`Controller`] applies
//! [`Input`] events to a view: pans snapped to whole pixels with the
//! remainder carried, zoom and rotation about the cursor (or the window
//! centre for keys), the zoom clamped to [`MIN_SCALE`] to [`MAX_SCALE`].
//! [`frame_kind`] names what a change of view costs (design/012's frame
//! kinds), and [`Readout`] is the window title's text.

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
/// The largest |t| a view keeps, px: well inside f64's exact integers and
/// i64's range. A pan, zoom or rotation that would go beyond it leaves the
/// view unchanged.
pub const MAX_TRANSLATION: f64 = 1.0e15;

/// A view: x ↦ L·x + t from scene units to pixels, L = `scale`·R_`angle`,
/// t = `whole` + `frac`.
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
    /// The view of `scale` and `angle` (radians) whose translation is `t`;
    /// `None` when an argument is not finite, `scale` is not positive, or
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

    /// L, row by row: [[z·cos θ, −z·sin θ], [z·sin θ, z·cos θ]].
    pub fn matrix(&self) -> [[f64; 2]; 2] {
        let (s, c) = self.angle.sin_cos();
        let (zc, zs) = (self.scale * c, self.scale * s);
        // `0.0 - zs` rather than `-zs`: +0 when θ is 0, as the identity's.
        [[zc, 0.0 - zs], [zs, zc]]
    }

    /// L·v.
    pub fn linear(&self, v: [f64; 2]) -> [f64; 2] {
        let m = self.matrix();
        [
            m[0][0] * v[0] + m[0][1] * v[1],
            m[1][0] * v[0] + m[1][1] * v[1],
        ]
    }

    /// L⁻¹·v = R_−θ·v / z.
    pub fn inverse_linear(&self, v: [f64; 2]) -> [f64; 2] {
        let (s, c) = self.angle.sin_cos();
        [
            (c * v[0] + s * v[1]) / self.scale,
            (c * v[1] - s * v[0]) / self.scale,
        ]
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
        };
        true
    }

    /// Rotates by `radians` about pixel `c`: L ← R·L, t ← R·(t − c) + c.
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
    /// Every fill new: the first frame, or the scene's fills replaced.
    FullRedraw,
}

impl fmt::Display for FrameKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            FrameKind::Unchanged => "unchanged",
            FrameKind::Move => "move",
            FrameKind::TransformChange => "transform change",
            FrameKind::FullRedraw => "full redraw",
        })
    }
}

/// The kind of the frame that shows `next` after a frame that showed
/// `prev` with the same fills: [`FrameKind::FullRedraw`] without one;
/// [`FrameKind::Unchanged`] when the views are equal bit for bit;
/// [`FrameKind::Move`] when z, θ and t's fraction are equal bit for bit
/// (so L and every phase are) and only t's whole pixels differ;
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
}

impl Key {
    /// The key a character names: `=` (or `+`), `-` (or `_`), `[` (or
    /// `{`), `]` (or `}`), `0` (or `)`), each with and without shift on a
    /// US layout; `None` for any other.
    pub fn from_char(s: &str) -> Option<Key> {
        Some(match s {
            "=" | "+" => Key::ZoomIn,
            "-" | "_" => Key::ZoomOut,
            "[" | "{" => Key::RotateLeft,
            "]" | "}" => Key::RotateRight,
            "0" | ")" => Key::Reset,
            _ => return None,
        })
    }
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
/// events: the cursor, the drag, the pan's carried remainder, shift.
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
}

impl Controller {
    /// A controller at `home` for a window of `size` pixels, the cursor at
    /// the window's centre.
    pub fn new(home: View, size: (u32, u32)) -> Controller {
        let centre = [f64::from(size.0) / 2.0, f64::from(size.1) / 2.0];
        Controller {
            view: home,
            home,
            centre,
            cursor: centre,
            drag: None,
            carry: [0.0; 2],
            shift: false,
        }
    }

    /// The home view.
    pub fn home(&self) -> &View {
        &self.home
    }

    /// The pan's remainder carried to the next pan event, px.
    pub fn carry(&self) -> [f64; 2] {
        self.carry
    }

    /// A pan by `d` px snapped to whole pixels (design/013, Q2): the
    /// whole pixels of carry + d move t, the rest is carried.
    fn pan(&mut self, d: [f64; 2]) {
        if !d.iter().all(|v| v.is_finite()) {
            return;
        }
        let total = [self.carry[0] + d[0], self.carry[1] + d[1]];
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
                self.view.rotate_about(-degrees.to_radians(), self.cursor);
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
        match key {
            Key::Left => _ = self.view.pan_whole([-step, 0]),
            Key::Right => _ = self.view.pan_whole([step, 0]),
            Key::Up => _ = self.view.pan_whole([0, -step]),
            Key::Down => _ = self.view.pan_whole([0, step]),
            Key::ZoomIn => _ = self.view.zoom_about(KEY_ZOOM, self.centre),
            Key::ZoomOut => _ = self.view.zoom_about(1.0 / KEY_ZOOM, self.centre),
            Key::RotateLeft => _ = self.view.rotate_about(-turn, self.centre),
            Key::RotateRight => _ = self.view.rotate_about(turn, self.centre),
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
    /// The renderer's name.
    pub renderer: String,
    /// The tile size, px.
    pub tile: u32,
    /// The last frame's kind; `None` before the first.
    pub kind: Option<FrameKind>,
    /// Fills prepared for the last frame.
    pub prepared: usize,
    /// Wall time on the CPU from the frame's start to `wait()` returning,
    /// ms.
    pub cpu_ms: f64,
    /// The render's GPU time (seam H1), ms; `None` when not reported.
    pub gpu_ms: Option<f64>,
    /// The zoom as a multiple of the home view's.
    pub zoom: f64,
    /// The rotation, degrees.
    pub rotation_deg: f64,
    /// The last error, if any.
    pub error: Option<String>,
}

impl Readout {
    /// The fields of `view` relative to `home`: zoom and rotation.
    pub fn set_view(&mut self, view: &View, home: &View) {
        self.zoom = view.scale / home.scale;
        self.rotation_deg = (view.angle - home.angle).to_degrees();
    }

    /// The title: `spinext-timing demo: SCENE | RENDERER T16 | KIND, N
    /// prepared | cpu X ms, gpu Y ms | zoom Zx, rotation R deg`, then `|
    /// error: E` when there is one.
    pub fn title(&self) -> String {
        let kind = self.kind.map_or("no frame".to_string(), |k| k.to_string());
        let gpu = self
            .gpu_ms
            .map_or("-".to_string(), |g| format!("{g:.2} ms"));
        let mut t = format!(
            "spinext-timing demo: {} | {} T{} | {kind}, {} prepared | cpu {:.2} ms, gpu {gpu} | \
             zoom {}x, rotation {:.1} deg",
            self.scene,
            self.renderer,
            self.tile,
            self.prepared,
            self.cpu_ms,
            show_zoom(self.zoom),
            self.rotation_deg,
        );
        if let Some(e) = &self.error {
            t.push_str(" | error: ");
            t.push_str(e);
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
            "spinext-timing demo: tiger | metal T16 | move, 0 prepared | cpu 1.23 ms, gpu 0.50 \
             ms | zoom 2.00x, rotation -90.0 deg"
        );
        r.error = Some("R17".into());
        r.zoom = 123_456.0;
        assert!(
            r.title()
                .ends_with("zoom 1.23e5x, rotation -90.0 deg | error: R17")
        );
    }
}
