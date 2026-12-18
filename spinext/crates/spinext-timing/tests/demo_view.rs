// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The demo's view logic without a window (design/013, "The view and the
//! input", "From a view to a frame", Testing plan's view bullet), on
//! every host. Expected positions are worked by hand from the design's
//! formulas: a zoom by z about c sets L ← z·L, t ← z·(t − c) + c; a
//! rotation by θ about c sets L ← R_θ·L, t ← R_θ·(t − c) + c; placement
//! c_i = L·a_i + t, d_i = round(c_i), f_i = c_i − d_i.
//!
//! - zoom and rotation keep the point under the cursor fixed (10⁻⁹ px),
//!   by hand and over random views;
//! - a whole-pixel pan is a move and changes only offsets (L and every
//!   phase bit for bit); fractional pans, zooms, rotations are transform
//!   changes;
//! - snapping's carried remainders sum to the input;
//! - placement by hand and L·p + t reproduced to 10⁻⁹ px;
//! - reset gives home; the clamp over seeded random events; equal events
//!   give equal views;
//! - the input table's mapping; the title's fields.

use std::f64::consts::PI;

use spinext_timing::demo::view::{
    Controller, FrameKind, Input, KEY_ROTATE_DEG, KEY_ZOOM, Key, MAX_SCALE, MAX_TRANSLATION,
    MIN_SCALE, Readout, SHIFT_PAN, SHIFT_ROTATE, View, WHEEL_ZOOM_PER_LINE, frame_kind, place,
};

const SIZE: (u32, u32) = (1280, 800);
const CENTRE: [f64; 2] = [640.0, 400.0];

/// Tiger's home: the 200 × 200 `viewBox` fitted to 1280 × 800, scale
/// min(1280/200, 800/200) = 4, centred: t = (640 − 4·100, 400 − 4·100).
fn home() -> View {
    View::home([0.0, 0.0, 200.0, 200.0], SIZE).unwrap()
}

/// L from the view's fields, by the design: z·R_θ.
fn l_of(v: &View) -> [[f64; 2]; 2] {
    let (s, c) = v.angle.sin_cos();
    [[v.scale * c, -v.scale * s], [v.scale * s, v.scale * c]]
}

/// t from the view's fields.
fn t_of(v: &View) -> [f64; 2] {
    [v.whole[0] as f64 + v.frac[0], v.whole[1] as f64 + v.frac[1]]
}

/// L·p + t, worked here.
fn map(v: &View, p: [f64; 2]) -> [f64; 2] {
    let (l, t) = (l_of(v), t_of(v));
    [
        l[0][0] * p[0] + l[0][1] * p[1] + t[0],
        l[1][0] * p[0] + l[1][1] * p[1] + t[1],
    ]
}

/// L⁻¹·(q − t), worked here.
fn unmap(v: &View, q: [f64; 2]) -> [f64; 2] {
    let (l, t) = (l_of(v), t_of(v));
    let det = l[0][0] * l[1][1] - l[0][1] * l[1][0];
    let (x, y) = (q[0] - t[0], q[1] - t[1]);
    [
        (l[1][1] * x - l[0][1] * y) / det,
        (-l[1][0] * x + l[0][0] * y) / det,
    ]
}

fn close(a: [f64; 2], b: [f64; 2], tol: f64) -> bool {
    (a[0] - b[0]).abs() <= tol && (a[1] - b[1]).abs() <= tol
}

/// SplitMix64, a small seeded generator of our own.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }

    fn event(&mut self) -> Input {
        let keys = [
            Key::Left,
            Key::Right,
            Key::Up,
            Key::Down,
            Key::ZoomIn,
            Key::ZoomOut,
            Key::RotateLeft,
            Key::RotateRight,
            Key::Reset,
        ];
        match self.next() % 10 {
            0 => Input::Cursor {
                x: self.range(-100.0, 1400.0),
                y: self.range(-100.0, 900.0),
            },
            1 => Input::LeftButton(self.next().is_multiple_of(2)),
            2 => Input::PixelScroll {
                dx: self.range(-500.0, 500.0),
                dy: self.range(-500.0, 500.0),
            },
            3 => Input::LineScroll {
                lines: self.range(-100.0, 100.0),
            },
            4 => Input::Pinch {
                delta: self.range(-0.99, 1000.0),
            },
            5 => Input::Rotate {
                degrees: self.range(-720.0, 720.0),
            },
            6 => Input::Shift(self.next().is_multiple_of(2)),
            7 => Input::DoubleTap,
            _ => Input::Key(keys[(self.next() % 9) as usize]),
        }
    }
}

/// The home view by hand: scale 4, t = (240, 0), unrotated; and a home
/// rectangle wider than tall fits the width.
#[test]
fn home_by_hand() {
    let h = home();
    assert_eq!(h.scale, 4.0);
    assert_eq!(h.angle, 0.0);
    assert_eq!(t_of(&h), [240.0, 0.0]);
    let wide = View::home([-50.0, 10.0, 350.0, 110.0], SIZE).unwrap();
    // min(1280/400, 800/100) = 3.2; centre (150, 60) at (640, 400).
    assert_eq!(wide.scale, 3.2);
    assert!(close(
        t_of(&wide),
        [640.0 - 3.2 * 150.0, 400.0 - 3.2 * 60.0],
        1e-12
    ));
}

/// A pinch of 0.5 at the cursor (100, 300) from home: scale 6, t =
/// 1.5·((240, 0) − (100, 300)) + (100, 300) = (310, −150); the scene
/// point under the cursor, ((100 − 240)/4, 300/4) = (−35, 75), stays at
/// the cursor.
#[test]
fn zoom_about_the_cursor_by_hand() {
    let mut c = Controller::new(home(), SIZE);
    c.apply(Input::Cursor { x: 100.0, y: 300.0 });
    assert!(c.apply(Input::Pinch { delta: 0.5 }));
    assert_eq!(c.view.scale, 6.0);
    assert!(close(t_of(&c.view), [310.0, -150.0], 1e-9), "{:?}", c.view);
    assert!(close(map(&c.view, [-35.0, 75.0]), [100.0, 300.0], 1e-9));
}

/// A two-finger rotation of +90° (counter-clockwise on the screen, as
/// `winit` reports it) at the cursor (100, 300) from home: the cursor's
/// scene point stays; the scene point 10 px right of the cursor,
/// (−32.5, 75), goes 10 px above it, to (100, 290), since y grows
/// downward.
#[test]
fn rotation_about_the_cursor_by_hand() {
    let mut c = Controller::new(home(), SIZE);
    c.apply(Input::Cursor { x: 100.0, y: 300.0 });
    assert!(c.apply(Input::Rotate { degrees: 90.0 }));
    assert!(close(map(&c.view, [-35.0, 75.0]), [100.0, 300.0], 1e-9));
    let q = map(&c.view, [-32.5, 75.0]);
    assert!(close(q, [100.0, 290.0], 1e-9), "{q:?}");
    // The `]` key turns clockwise on the screen by 0.5° about the window
    // centre: the point 100 px right of the centre goes to
    // centre + 100·(cos 0.5°, sin 0.5°), below the centre's row.
    let mut c = Controller::new(home(), SIZE);
    let p = unmap(&c.view, [740.0, 400.0]);
    c.apply(Input::Key(Key::RotateRight));
    let a = 0.5f64.to_radians();
    let want = [640.0 + 100.0 * a.cos(), 400.0 + 100.0 * a.sin()];
    assert!(close(map(&c.view, p), want, 1e-9), "{:?}", map(&c.view, p));
    assert!(close(map(&c.view, unmap(&home(), CENTRE)), CENTRE, 1e-9));
    // `[` the other way.
    let mut c = Controller::new(home(), SIZE);
    c.apply(Input::Key(Key::RotateLeft));
    let want = [640.0 + 100.0 * a.cos(), 400.0 - 100.0 * a.sin()];
    assert!(close(map(&c.view, p), want, 1e-9));
}

/// Zoom and rotation, by every input that does them, keep the scene
/// point under the cursor (the window centre for keys) at its pixel to
/// 10⁻⁹ px, over random starting views reached by random events.
#[test]
fn zoom_and_rotation_keep_the_cursor_point() {
    let mut rng = Rng(0x5eed_0001);
    for n in 0..3000 {
        let mut c = Controller::new(home(), SIZE);
        // A modest wander from home, so that |t| stays small enough for
        // 10⁻⁹ px to be within f64's reach.
        for _ in 0..4 {
            let e = match rng.next() % 4 {
                0 => Input::Pinch {
                    delta: rng.range(-0.5, 2.0),
                },
                1 => Input::Rotate {
                    degrees: rng.range(-180.0, 180.0),
                },
                2 => Input::PixelScroll {
                    dx: rng.range(-300.0, 300.0),
                    dy: rng.range(-300.0, 300.0),
                },
                _ => Input::Cursor {
                    x: rng.range(0.0, 1280.0),
                    y: rng.range(0.0, 800.0),
                },
            };
            c.apply(e);
        }
        let cursor = [rng.range(0.0, 1280.0), rng.range(0.0, 800.0)];
        c.apply(Input::Cursor {
            x: cursor[0],
            y: cursor[1],
        });
        let (fixed, e) = match n % 8 {
            0 => (cursor, Input::Pinch { delta: 0.37 }),
            1 => (cursor, Input::Pinch { delta: -0.2 }),
            2 => (cursor, Input::Rotate { degrees: 33.0 }),
            3 => (cursor, Input::LineScroll { lines: 3.0 }),
            4 => (CENTRE, Input::Key(Key::ZoomIn)),
            5 => (CENTRE, Input::Key(Key::ZoomOut)),
            6 => (CENTRE, Input::Key(Key::RotateLeft)),
            _ => (CENTRE, Input::Key(Key::RotateRight)),
        };
        let p = unmap(&c.view, fixed);
        let before = c.view;
        assert!(c.apply(e), "{e:?} changed nothing");
        let got = map(&c.view, p);
        assert!(
            close(got, fixed, 1e-9),
            "{e:?} from {before:?}: {fixed:?} went to {got:?}"
        );
    }
}

/// Each input of the table: the factor of each zoom, the angle of each
/// rotation, the pixels of each pan, shift's multiples, reset.
#[test]
fn the_input_table() {
    let h = home();
    let ratio = |e: Input, shift: bool| {
        let mut c = Controller::new(h, SIZE);
        c.apply(Input::Cursor { x: 333.0, y: 222.0 });
        c.apply(Input::Shift(shift));
        c.apply(e);
        c.view
    };
    // Mouse wheel: 1.1 per line, about the cursor.
    let v = ratio(Input::LineScroll { lines: 2.0 }, false);
    let r = v.scale / h.scale;
    assert!((r.ln().abs() - 2.0 * 1.1f64.ln()).abs() < 1e-12, "{r}");
    assert_eq!(WHEEL_ZOOM_PER_LINE, 1.1);
    let w = ratio(Input::LineScroll { lines: -2.0 }, false);
    assert!(
        (w.scale / h.scale * r - 1.0).abs() < 1e-12,
        "wheel directions"
    );
    // Pinch: 1 + delta.
    assert!((ratio(Input::Pinch { delta: 0.25 }, false).scale - 5.0).abs() < 1e-12);
    // Keys `=` and `-`: 1.25 about the window centre.
    assert_eq!(KEY_ZOOM, 1.25);
    assert!((ratio(Input::Key(Key::ZoomIn), false).scale - 5.0).abs() < 1e-12);
    assert!((ratio(Input::Key(Key::ZoomOut), false).scale - 3.2).abs() < 1e-12);
    // `[` and `]`: 0.5°, shift 10 times that.
    assert_eq!((KEY_ROTATE_DEG, SHIFT_ROTATE), (0.5, 10.0));
    for (key, sign) in [(Key::RotateRight, 1.0), (Key::RotateLeft, -1.0)] {
        for (shift, deg) in [(false, 0.5), (true, 5.0)] {
            let a = ratio(Input::Key(key), shift).angle;
            assert!((a - sign * f64::to_radians(deg)).abs() < 1e-15, "{key:?}");
        }
    }
    // A two-finger rotation of d degrees turns by d counter-clockwise on
    // the screen: θ (clockwise positive, y down) by −d.
    let a = ratio(Input::Rotate { degrees: 12.0 }, false).angle;
    assert!((a + 12f64.to_radians()).abs() < 1e-15, "{a}");
    // Arrows: 1 px, shift 50, along their axes, opposite in pairs; no
    // change of L or phase.
    assert_eq!(SHIFT_PAN, 50);
    for (shift, step) in [(false, 1i64), (true, 50)] {
        let d = |k: Key| {
            let v = ratio(Input::Key(k), shift);
            assert_eq!((v.scale, v.angle, v.frac), (h.scale, h.angle, h.frac));
            [v.whole[0] - h.whole[0], v.whole[1] - h.whole[1]]
        };
        let (l, r, u, dn) = (d(Key::Left), d(Key::Right), d(Key::Up), d(Key::Down));
        assert_eq!(l, [-r[0], -r[1]]);
        assert_eq!(u, [-dn[0], -dn[1]]);
        assert_eq!(r[1], 0);
        assert_eq!(r[0].abs(), step);
        assert_eq!(dn[0], 0);
        assert_eq!(dn[1].abs(), step);
    }
    // Two-finger scroll and left drag pan, whole pixels.
    let v = ratio(Input::PixelScroll { dx: 7.0, dy: -4.0 }, false);
    assert_eq!([v.whole[0] - h.whole[0], v.whole[1] - h.whole[1]], [7, -4]);
    let mut c = Controller::new(h, SIZE);
    c.apply(Input::Cursor { x: 50.0, y: 60.0 });
    c.apply(Input::LeftButton(true));
    c.apply(Input::Cursor { x: 53.0, y: 52.0 });
    c.apply(Input::LeftButton(false));
    c.apply(Input::Cursor { x: 500.0, y: 500.0 });
    assert_eq!(
        [c.view.whole[0] - h.whole[0], c.view.whole[1] - h.whole[1]],
        [3, -8]
    );
    // Moving the cursor without the button pans nothing.
    assert!(!c.apply(Input::Cursor { x: 10.0, y: 10.0 }));
    // The characters of the keys this step has.
    for (s, k) in [
        ("=", Key::ZoomIn),
        ("-", Key::ZoomOut),
        ("[", Key::RotateLeft),
        ("]", Key::RotateRight),
        ("0", Key::Reset),
    ] {
        assert_eq!(Key::from_char(s), Some(k), "{s}");
    }
    for s in ["x", "1", "a", ""] {
        assert_eq!(Key::from_char(s), None, "{s}");
    }
}

/// Placement by hand. Scale 2, unrotated, t = (10.25, −3.5), anchor
/// (1.1, 0.2): c = (12.45, −3.1), d = (12, −3), f = (0.45, −0.1); and
/// the identity with anchor (2.7, −1.3): d = (3, −1), f = (−0.3, −0.3).
#[test]
fn placement_by_hand() {
    let v = View::new(2.0, 0.0, [10.25, -3.5]).unwrap();
    let p = place(&v, [1.1, 0.2]).unwrap();
    assert_eq!(p.offset, [12, -3]);
    assert!(close(p.phase, [0.45, -0.1], 1e-12), "{p:?}");
    let id = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
    let p = place(&id, [2.7, -1.3]).unwrap();
    assert_eq!(p.offset, [3, -1]);
    assert!(close(p.phase, [-0.3, -0.3], 1e-12), "{p:?}");
    // Rotated by 90° clockwise on the screen (θ = π/2), scale 3, t =
    // (100, 50): L·(2, 1) = 3·(−1, 2) = (−3, 6), c = (97, 56) exactly
    // to rounding.
    let r = View::new(3.0, PI / 2.0, [100.0, 50.0]).unwrap();
    let p = place(&r, [2.0, 1.0]).unwrap();
    assert_eq!(p.offset, [97, 56]);
    assert!(close(p.phase, [0.0, 0.0], 1e-12), "{p:?}");
}

/// Placement reproduces L·p + t: a point p of a fill anchored at a,
/// prepared as L·(p − a + L⁻¹·f) and placed at d, lands at L·p + t to
/// 10⁻⁹ px; the phase is within half a pixel and d is c rounded.
#[test]
fn placement_reproduces_the_view() {
    let mut rng = Rng(0x5eed_0002);
    for _ in 0..20_000 {
        let v = View::new(
            rng.range(0.01, 500.0),
            rng.range(-PI, PI),
            [rng.range(-5e4, 5e4), rng.range(-5e4, 5e4)],
        )
        .unwrap();
        let a = [rng.range(-200.0, 200.0), rng.range(-200.0, 200.0)];
        let p = [a[0] + rng.range(-5.0, 5.0), a[1] + rng.range(-5.0, 5.0)];
        let pl = place(&v, a).unwrap();
        let c = map(&v, a);
        assert!(pl.phase.iter().all(|f| f.abs() <= 0.5), "{pl:?}");
        assert_eq!(
            [pl.offset[0] as f64, pl.offset[1] as f64],
            [(c[0] - pl.phase[0]).round(), (c[1] - pl.phase[1]).round()]
        );
        assert!(
            close(
                [
                    pl.offset[0] as f64 + pl.phase[0],
                    pl.offset[1] as f64 + pl.phase[1]
                ],
                c,
                1e-9
            ),
            "{v:?} {a:?}: {pl:?} against {c:?}"
        );
        // L⁻¹·f by hand, then L·(p − a + L⁻¹·f) + d.
        let s = unmap(&View::new(v.scale, v.angle, [0.0, 0.0]).unwrap(), pl.phase);
        let l = l_of(&v);
        let q = [p[0] - a[0] + s[0], p[1] - a[1] + s[1]];
        let got = [
            l[0][0] * q[0] + l[0][1] * q[1] + pl.offset[0] as f64,
            l[1][0] * q[0] + l[1][1] * q[1] + pl.offset[1] as f64,
        ];
        assert!(
            close(got, map(&v, p), 1e-9),
            "{got:?} against {:?}",
            map(&v, p)
        );
    }
}

/// A whole-pixel pan is a move: L, and every anchor's phase, equal bit
/// for bit, offsets moved by the pan; a fractional pan, a zoom and a
/// rotation are transform changes; equal views are unchanged; no
/// previous view is a full redraw.
#[test]
fn frame_kinds() {
    let mut rng = Rng(0x5eed_0003);
    for _ in 0..2000 {
        let v = View::new(
            rng.range(0.01, 100.0),
            rng.range(-PI, PI),
            [rng.range(-1e4, 1e4), rng.range(-1e4, 1e4)],
        )
        .unwrap();
        let d = [
            (rng.next() % 201) as i64 - 100,
            (rng.next() % 201) as i64 - 100,
        ];
        // By the controller: arrows and whole-pixel scrolls.
        let mut c = Controller::new(v, SIZE);
        c.apply(Input::PixelScroll {
            dx: d[0] as f64,
            dy: d[1] as f64,
        });
        let moved = c.view;
        let want = if d == [0, 0] {
            FrameKind::Unchanged
        } else {
            FrameKind::Move
        };
        assert_eq!(frame_kind(Some(&v), &moved), want);
        assert_eq!(
            l_of(&v).map(|r| r.map(f64::to_bits)),
            l_of(&moved).map(|r| r.map(f64::to_bits))
        );
        assert_eq!(
            v.matrix().map(|r| r.map(f64::to_bits)),
            moved.matrix().map(|r| r.map(f64::to_bits))
        );
        for _ in 0..10 {
            let a = [rng.range(-500.0, 500.0), rng.range(-500.0, 500.0)];
            let (p, q) = (place(&v, a).unwrap(), place(&moved, a).unwrap());
            assert_eq!(p.phase.map(f64::to_bits), q.phase.map(f64::to_bits));
            assert_eq!([q.offset[0] - p.offset[0], q.offset[1] - p.offset[1]], d);
        }
        let mut arrow = Controller::new(v, SIZE);
        arrow.apply(Input::Key(Key::Down));
        assert_eq!(frame_kind(Some(&v), &arrow.view), FrameKind::Move);

        // A fractional pan: t moved by a fraction of a pixel.
        let t = t_of(&v);
        let frac = View::new(v.scale, v.angle, [t[0] + 0.375, t[1] - 0.125]).unwrap();
        let mut zoomed = Controller::new(v, SIZE);
        zoomed.apply(Input::Pinch { delta: 0.01 });
        let mut turned = Controller::new(v, SIZE);
        turned.apply(Input::Rotate { degrees: 0.1 });
        let mut keyzoom = Controller::new(v, SIZE);
        keyzoom.apply(Input::Key(Key::ZoomIn));
        for w in [frac, zoomed.view, turned.view, keyzoom.view] {
            assert_eq!(
                frame_kind(Some(&v), &w),
                FrameKind::TransformChange,
                "{w:?}"
            );
        }
        assert_eq!(frame_kind(Some(&v), &v), FrameKind::Unchanged);
        assert_eq!(frame_kind(None, &v), FrameKind::FullRedraw);
    }
}

/// Snapping by hand: three scrolls of 0.4 px move t by 1 whole pixel and
/// carry 0.2 (0.4 → 0 + 0.4; 0.8 → 1 − 0.2; 0.2 → 0 + 0.2); over random
/// scrolls the whole pixels moved plus the carry equal the sum of the
/// deltas, and every phase is kept.
#[test]
fn snapping_carries_the_remainder() {
    let mut c = Controller::new(home(), SIZE);
    let h = home();
    for _ in 0..3 {
        c.apply(Input::PixelScroll { dx: 0.4, dy: -0.4 });
    }
    assert_eq!(
        [c.view.whole[0] - h.whole[0], c.view.whole[1] - h.whole[1]],
        [1, -1]
    );
    assert!(close(c.carry(), [0.2, -0.2], 1e-12), "{:?}", c.carry());

    let mut rng = Rng(0x5eed_0004);
    let mut c = Controller::new(h, SIZE);
    let mut sum = [0.0f64; 2];
    for _ in 0..20_000 {
        let d = [rng.range(-2.0, 2.0), rng.range(-2.0, 2.0)];
        sum = [sum[0] + d[0], sum[1] + d[1]];
        c.apply(Input::PixelScroll { dx: d[0], dy: d[1] });
        assert_eq!(c.view.frac.map(f64::to_bits), h.frac.map(f64::to_bits));
        assert!(c.carry().iter().all(|r| r.abs() <= 0.5));
    }
    let moved = [
        (c.view.whole[0] - h.whole[0]) as f64 + c.carry()[0],
        (c.view.whole[1] - h.whole[1]) as f64 + c.carry()[1],
    ];
    assert!(close(moved, sum, 1e-9), "{moved:?} against {sum:?}");
}

/// Reset, by `0` and by the double tap, gives the home view exactly,
/// from anywhere random events lead.
#[test]
fn reset_gives_home() {
    let mut rng = Rng(0x5eed_0005);
    for n in 0..200 {
        let mut c = Controller::new(home(), SIZE);
        for _ in 0..40 {
            c.apply(rng.event());
        }
        c.apply(if n % 2 == 0 {
            Input::Key(Key::Reset)
        } else {
            Input::DoubleTap
        });
        assert_eq!(c.view, home());
        assert_eq!(*c.home(), home());
        assert_eq!(c.carry(), [0.0, 0.0]);
    }
}

/// The clamp holds over seeded random event sequences: the zoom within
/// [MIN_SCALE, MAX_SCALE] (the top 2^32 px per unit), the angle in
/// [−π, π), t finite and within its bound; long pinches stop at the
/// clamp; invalid factors change nothing.
#[test]
fn the_clamp_holds_over_random_events() {
    assert_eq!(MAX_SCALE, 2f64.powi(32));
    let mut rng = Rng(0x5eed_0006);
    for _ in 0..300 {
        let mut c = Controller::new(home(), SIZE);
        for _ in 0..400 {
            c.apply(rng.event());
            let v = c.view;
            assert!(v.scale >= MIN_SCALE && v.scale <= MAX_SCALE, "{v:?}");
            assert!(v.angle >= -PI && v.angle < PI, "{v:?}");
            let t = t_of(&v);
            assert!(
                t.iter()
                    .all(|x| x.is_finite() && x.abs() <= MAX_TRANSLATION)
            );
            assert!(v.frac.iter().all(|f| f.abs() <= 0.5));
        }
    }
    let mut c = Controller::new(home(), SIZE);
    for _ in 0..100 {
        c.apply(Input::LineScroll { lines: 50.0 });
        c.apply(Input::Pinch { delta: 1e3 });
    }
    assert!(c.view.scale == MAX_SCALE || c.view.scale == MIN_SCALE);
    for _ in 0..100 {
        c.apply(Input::Pinch { delta: 1e3 });
    }
    assert_eq!(c.view.scale, MAX_SCALE);
    let before = c.view;
    for bad in [f64::NAN, f64::INFINITY, -1.0, -2.0] {
        assert!(!c.apply(Input::Pinch { delta: bad }), "{bad}");
    }
    assert!(!c.apply(Input::Rotate { degrees: f64::NAN }));
    assert_eq!(c.view, before);
}

/// Equal event sequences give equal views, bit for bit.
#[test]
fn equal_events_give_equal_views() {
    for seed in [1u64, 2, 3] {
        let events: Vec<Input> = {
            let mut rng = Rng(seed);
            (0..5000).map(|_| rng.event()).collect()
        };
        let run = || {
            let mut c = Controller::new(home(), SIZE);
            for e in &events {
                c.apply(*e);
            }
            c
        };
        let (a, b) = (run(), run());
        let bits = |v: &View| {
            (
                v.scale.to_bits(),
                v.angle.to_bits(),
                v.whole,
                v.frac.map(f64::to_bits),
            )
        };
        assert_eq!(bits(&a.view), bits(&b.view));
        assert_eq!(a.carry().map(f64::to_bits), b.carry().map(f64::to_bits));
        assert_eq!(a, b);
    }
}

/// The title's fields (design/013, "The readout"): scene, renderer, T,
/// the last frame's kind, fills prepared, CPU time, GPU time, zoom as a
/// multiple of home, rotation, the last error.
#[test]
fn the_title_fields() {
    let h = home();
    let mut v = h;
    v.zoom_about(3.0, [0.0, 0.0]);
    v.rotate_about(30f64.to_radians(), [0.0, 0.0]);
    let mut r = Readout {
        scene: "tiger".into(),
        renderer: "metal".into(),
        tile: 16,
        kind: Some(FrameKind::TransformChange),
        prepared: 182,
        cpu_ms: 2.5,
        gpu_ms: Some(0.75),
        error: None,
        ..Readout::default()
    };
    r.set_view(&v, &h);
    assert!((r.zoom - 3.0).abs() < 1e-12);
    assert!((r.rotation_deg - 30.0).abs() < 1e-9);
    let t = r.title();
    for part in [
        "tiger",
        "metal",
        "T16",
        "transform change",
        "182 prepared",
        "2.50 ms",
        "0.75 ms",
        "3.00x",
        "30.0 deg",
    ] {
        assert!(t.contains(part), "{t:?} lacks {part:?}");
    }
    assert!(!t.contains("error"));
    r.error = Some("rasterize: something".into());
    r.kind = Some(FrameKind::Move);
    let t = r.title();
    assert!(
        t.contains("move") && t.ends_with("error: rasterize: something"),
        "{t}"
    );
    for (k, s) in [
        (FrameKind::Unchanged, "unchanged"),
        (FrameKind::Move, "move"),
        (FrameKind::TransformChange, "transform change"),
        (FrameKind::FullRedraw, "full redraw"),
    ] {
        assert_eq!(k.to_string(), s);
    }
}
