// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The demo's second step without a window (design/013, "The view and
//! the input", "Clips", D-61), on every host. Expected values are worked
//! by hand from the design's formulas, never read back from the function
//! under test:
//!
//! - the shear: L = z·R_θ·H_s, H_s = [[1, s], [0, 1]], |s| ≤ 1, the scene
//!   point at the window centre fixed (10⁻⁹ px);
//! - spin: 1° per displayed frame about the window centre, stopped by the
//!   second press;
//! - fractional pans: on, a pan is a transform change and t moves by the
//!   exact delta; off again, moves of whole pixels;
//! - the key table's rows `,` `.` space `f` `1` to `5` `c` `s` `m` `t`,
//!   and the tile cycle 16, 8, 4, 16;
//! - multi-app scenes (Q3): rotation, shear and spin refused; window
//!   rectangles mapped by zoom and pan and rounded to the nearest pixel,
//!   exact under whole-pixel pans;
//! - `--size` (D-61): 256 to 2048 a side, the argument twice refused.

use spinext_timing::demo::scenes::by_key;
use spinext_timing::demo::view::{
    Command, Controller, FrameKind, Freedom, Input, Key, RendererKind, View, frame_kind, map_clip,
    next_tile,
};
use spinext_timing::demo::{parse_demo_args, parse_size};

const SIZE: (u32, u32) = (320, 200);
const CENTRE: [f64; 2] = [160.0, 100.0];

/// L = z·R_θ·H_s by the design, worked here: R_θ = [[cos, −sin], [sin,
/// cos]] (θ clockwise on the screen, y down), H_s = [[1, s], [0, 1]].
fn l_of(v: &View) -> [[f64; 2]; 2] {
    let (s, c) = v.angle.sin_cos();
    let z = v.scale;
    let r = [[z * c, -z * s], [z * s, z * c]];
    let h = v.shear;
    [
        [r[0][0], r[0][0] * h + r[0][1]],
        [r[1][0], r[1][0] * h + r[1][1]],
    ]
}

fn t_of(v: &View) -> [f64; 2] {
    [v.whole[0] as f64 + v.frac[0], v.whole[1] as f64 + v.frac[1]]
}

/// L·p + t, worked here.
fn map(v: &View, p: [f64; 2]) -> [f64; 2] {
    let l = l_of(v);
    let t = t_of(v);
    [
        l[0][0] * p[0] + l[0][1] * p[1] + t[0],
        l[1][0] * p[0] + l[1][1] * p[1] + t[1],
    ]
}

/// L⁻¹·(q − t), by Cramer's rule, worked here.
fn unmap(v: &View, q: [f64; 2]) -> [f64; 2] {
    let l = l_of(v);
    let t = t_of(v);
    let (x, y) = (q[0] - t[0], q[1] - t[1]);
    let det = l[0][0] * l[1][1] - l[0][1] * l[1][0];
    [
        (l[1][1] * x - l[0][1] * y) / det,
        (-l[1][0] * x + l[0][0] * y) / det,
    ]
}

/// SplitMix64, a small seeded generator of our own.
struct Mix(u64);

impl Mix {
    fn unit(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        (z >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// A zoomed, rotated, fractionally translated starting view.
fn start() -> View {
    View::new(2.5, 30f64.to_radians(), [100.25, -40.375]).unwrap()
}

/// A shear of 0.3 about the window centre: L becomes z·R_θ·H_0.3 (each
/// entry to 10⁻¹² relative), det L stays z², and the scene point at the
/// centre stays there (10⁻⁹ px). The `,` and `.` keys shear by ∓0.05
/// about the centre likewise, and successive shears add.
#[test]
fn the_shear_keeps_the_centre() {
    let mut v = start();
    let p = unmap(&v, CENTRE);
    assert!(v.shear_about(0.3, CENTRE));
    assert_eq!(v.shear, 0.3);
    let (s, c) = (30f64.to_radians()).sin_cos();
    let z = 2.5;
    let want = [[z * c, z * c * 0.3 - z * s], [z * s, z * s * 0.3 + z * c]];
    let got = v.matrix();
    for i in 0..2 {
        for j in 0..2 {
            assert!(
                (got[i][j] - want[i][j]).abs() <= 1e-12 * z,
                "L[{i}][{j}] = {}, want {}",
                got[i][j],
                want[i][j]
            );
        }
    }
    let det = got[0][0] * got[1][1] - got[0][1] * got[1][0];
    assert!((det - z * z).abs() < 1e-9, "det {det}");
    assert!(dist(map(&v, p), CENTRE) < 1e-9, "{:?}", map(&v, p));
    // Another point moves as L·p + t says, and the view's own map agrees.
    let q = [3.0, -7.5];
    assert!(dist(v.apply(q), map(&v, q)) < 1e-9);

    // The keys, about the window centre, from a rotated home.
    let mut ctl = Controller::new(start(), SIZE);
    ctl.apply(Input::Cursor { x: 17.0, y: 190.0 });
    let p = unmap(&ctl.view, CENTRE);
    assert!(ctl.apply(Input::Key(Key::ShearRight)));
    assert!((ctl.view.shear - 0.05).abs() < 1e-15);
    assert!(dist(map(&ctl.view, p), CENTRE) < 1e-9);
    assert!(ctl.apply(Input::Key(Key::ShearRight)));
    assert!((ctl.view.shear - 0.1).abs() < 1e-15);
    assert!(dist(map(&ctl.view, p), CENTRE) < 1e-9);
    for _ in 0..3 {
        assert!(ctl.apply(Input::Key(Key::ShearLeft)));
    }
    assert!((ctl.view.shear + 0.05).abs() < 1e-15);
    assert!(dist(map(&ctl.view, p), CENTRE) < 1e-9);
    // A shear is a transform change.
    let before = ctl.view;
    ctl.apply(Input::Key(Key::ShearLeft));
    assert_eq!(
        frame_kind(Some(&before), &ctl.view),
        FrameKind::TransformChange
    );
}

/// |s| ≤ 1: forty presses of `.` reach s = 1 and no further (the last
/// presses leave the view unchanged), forty of `,` reach −1; a single
/// shear of 5 gives 1. The centre's scene point stays throughout.
#[test]
fn the_shear_is_bounded() {
    let mut ctl = Controller::new(start(), SIZE);
    let p = unmap(&ctl.view, CENTRE);
    for _ in 0..40 {
        ctl.apply(Input::Key(Key::ShearRight));
        assert!(ctl.view.shear.abs() <= 1.0, "{}", ctl.view.shear);
        assert!(dist(map(&ctl.view, p), CENTRE) < 1e-9);
    }
    assert!((ctl.view.shear - 1.0).abs() < 1e-12, "{}", ctl.view.shear);
    let held = ctl.view;
    assert!(!ctl.apply(Input::Key(Key::ShearRight)));
    assert_eq!(ctl.view, held);
    for _ in 0..80 {
        ctl.apply(Input::Key(Key::ShearLeft));
        assert!(ctl.view.shear.abs() <= 1.0, "{}", ctl.view.shear);
    }
    assert!((ctl.view.shear + 1.0).abs() < 1e-12, "{}", ctl.view.shear);
    assert!(dist(map(&ctl.view, p), CENTRE) < 1e-9);

    let mut v = start();
    let p = unmap(&v, [40.0, 30.0]);
    v.shear_about(5.0, [40.0, 30.0]);
    assert_eq!(v.shear, 1.0);
    assert!(dist(map(&v, p), [40.0, 30.0]) < 1e-9);
    v.shear_about(-7.0, [40.0, 30.0]);
    assert_eq!(v.shear, -1.0);
    assert!(dist(map(&v, p), [40.0, 30.0]) < 1e-9);
}

/// Spin: space turns it on (the view itself unchanged); each displayed
/// frame then rotates by 1° clockwise about the window centre, whose
/// scene point stays (10⁻⁹ px); the second press stops it, and frames
/// after it change nothing. Off, a frame changes nothing.
#[test]
fn spin_turns_one_degree_a_frame_until_pressed_again() {
    let mut ctl = Controller::new(start(), SIZE);
    ctl.apply(Input::Cursor { x: 5.0, y: 6.0 });
    assert!(!ctl.tick());
    let a0 = ctl.view.angle;
    let p = unmap(&ctl.view, CENTRE);
    assert!(!ctl.apply(Input::Key(Key::Spin)));
    assert!(ctl.spinning());
    for n in 1..=5 {
        let before = ctl.view;
        assert!(ctl.tick());
        let want = a0 + f64::from(n).to_radians();
        assert!((ctl.view.angle - want).abs() < 1e-12, "frame {n}");
        assert_eq!(ctl.view.scale, before.scale);
        assert!(dist(map(&ctl.view, p), CENTRE) < 1e-9, "frame {n}");
        assert_eq!(
            frame_kind(Some(&before), &ctl.view),
            FrameKind::TransformChange
        );
    }
    ctl.apply(Input::Key(Key::Spin));
    assert!(!ctl.spinning());
    let stopped = ctl.view;
    for _ in 0..3 {
        assert!(!ctl.tick());
    }
    assert_eq!(ctl.view, stopped);
    // On again from there, and the angle wraps into [−π, π) after a full
    // turn and more.
    ctl.apply(Input::Key(Key::Spin));
    for _ in 0..400 {
        ctl.tick();
        assert!((-std::f64::consts::PI..std::f64::consts::PI).contains(&ctl.view.angle));
    }
    let want = (a0 + 405f64.to_radians()) - 2.0 * std::f64::consts::PI;
    assert!((ctl.view.angle - want).abs() < 1e-9, "{}", ctl.view.angle);
    assert!(dist(map(&ctl.view, p), CENTRE) < 1e-9);
}

/// Fractional pans: `f` turns them on; a pan is then a transform change
/// and t moves by the exact delta; over many pans t's change is their
/// sum. `f` again turns them off: pans move whole pixels (a move), the
/// remainder carried, t's fraction unchanged bit for bit.
#[test]
fn fractional_pans_on_and_off() {
    let mut ctl = Controller::new(start(), SIZE);
    assert!(!ctl.fractional());
    ctl.apply(Input::Key(Key::Fractional));
    assert!(ctl.fractional());
    let before = ctl.view;
    assert!(ctl.apply(Input::PixelScroll { dx: 0.3, dy: -0.7 }));
    let (t0, t1) = (t_of(&before), t_of(&ctl.view));
    assert!((t1[0] - t0[0] - 0.3).abs() < 1e-12, "{t0:?} {t1:?}");
    assert!((t1[1] - t0[1] + 0.7).abs() < 1e-12, "{t0:?} {t1:?}");
    assert_eq!(
        frame_kind(Some(&before), &ctl.view),
        FrameKind::TransformChange
    );
    assert_eq!(
        (ctl.view.scale, ctl.view.angle),
        (before.scale, before.angle)
    );
    // A left drag of a quarter pixel likewise.
    let before = ctl.view;
    ctl.apply(Input::Cursor { x: 50.0, y: 50.0 });
    ctl.apply(Input::LeftButton(true));
    ctl.apply(Input::Cursor { x: 50.25, y: 49.5 });
    ctl.apply(Input::LeftButton(false));
    let (t0, t1) = (t_of(&before), t_of(&ctl.view));
    assert!((t1[0] - t0[0] - 0.25).abs() < 1e-12);
    assert!((t1[1] - t0[1] + 0.5).abs() < 1e-12);
    assert_eq!(
        frame_kind(Some(&before), &ctl.view),
        FrameKind::TransformChange
    );
    // Many pans: t's change is their sum.
    let t0 = t_of(&ctl.view);
    let mut sum = [0.0f64; 2];
    let mut rng = Mix(7);
    for _ in 0..500 {
        let d = [rng.unit() * 3.0 - 1.5, rng.unit() - 0.5];
        ctl.apply(Input::PixelScroll { dx: d[0], dy: d[1] });
        sum = [sum[0] + d[0], sum[1] + d[1]];
    }
    let t1 = t_of(&ctl.view);
    assert!((t1[0] - t0[0] - sum[0]).abs() < 1e-9);
    assert!((t1[1] - t0[1] - sum[1]).abs() < 1e-9);
    assert_eq!(ctl.carry(), [0.0, 0.0]);

    // Off again: whole pixels, the rest carried.
    ctl.apply(Input::Key(Key::Fractional));
    assert!(!ctl.fractional());
    let before = ctl.view;
    ctl.apply(Input::PixelScroll { dx: 0.3, dy: 0.3 });
    assert_eq!(ctl.view, before, "0.3 px carried, no move");
    ctl.apply(Input::PixelScroll { dx: 0.3, dy: -0.9 });
    assert_eq!(frame_kind(Some(&before), &ctl.view), FrameKind::Move);
    assert_eq!(
        [
            ctl.view.whole[0] - before.whole[0],
            ctl.view.whole[1] - before.whole[1]
        ],
        [1, -1]
    );
    assert_eq!(
        ctl.view.frac.map(f64::to_bits),
        before.frac.map(f64::to_bits)
    );
    // 0.6 − 1 = −0.4 and −0.6 + 1 = 0.4 carried.
    let c = ctl.carry();
    assert!(
        (c[0] + 0.4).abs() < 1e-12 && (c[1] - 0.4).abs() < 1e-12,
        "{c:?}"
    );
    // The carried remainder goes into the next pan once fractional pans
    // are on again: t moves by carry + delta, so the pans sum to the
    // input.
    ctl.apply(Input::Key(Key::Fractional));
    let before = ctl.view;
    ctl.apply(Input::PixelScroll { dx: 0.1, dy: 0.1 });
    let (t0, t1) = (t_of(&before), t_of(&ctl.view));
    assert!((t1[0] - t0[0] + 0.3).abs() < 1e-12, "{t0:?} {t1:?}");
    assert!((t1[1] - t0[1] - 0.5).abs() < 1e-12, "{t0:?} {t1:?}");
}

/// The key table's remaining rows and the tile cycle.
#[test]
fn the_key_table() {
    for (s, k) in [
        (",", Key::ShearLeft),
        (".", Key::ShearRight),
        (" ", Key::Spin),
        ("f", Key::Fractional),
    ] {
        assert_eq!(Key::from_char(s), Some(k), "{s:?}");
        assert_eq!(Command::from_char(s), None, "{s:?}");
    }
    for (s, n, name) in [
        ("1", 1, "glyph"),
        ("2", 2, "line"),
        ("3", 3, "paragraph"),
        ("4", 4, "tiger"),
        ("5", 5, "paris"),
    ] {
        assert_eq!(Command::from_char(s), Some(Command::Scene(n)), "{s}");
        assert_eq!(by_key(n).unwrap().name, name);
    }
    for (s, r, name) in [
        ("c", RendererKind::Cpu, "cpu"),
        ("s", RendererKind::Simd, "simd"),
        ("m", RendererKind::Metal, "metal"),
    ] {
        assert_eq!(Command::from_char(s), Some(Command::Renderer(r)), "{s}");
        assert_eq!(r.name(), name);
        assert_eq!(Key::from_char(s), None, "{s}");
    }
    assert_eq!(Command::from_char("t"), Some(Command::Tile));
    for s in ["6", "0", "x", "", "f", ","] {
        assert_eq!(Command::from_char(s), None, "{s:?}");
    }
    assert_eq!(next_tile(16), 8);
    assert_eq!(next_tile(8), 4);
    assert_eq!(next_tile(4), 16);
    let mut t = 16;
    let mut seen = Vec::new();
    for _ in 0..6 {
        t = next_tile(t);
        seen.push(t);
    }
    assert_eq!(seen, [8, 4, 16, 8, 4, 16]);
}

/// A multi-app scene's controller (Q3) refuses rotation, shear and spin,
/// by every input that does them and with shift held: the view unchanged
/// and no spin; it takes pans and zoom.
#[test]
fn multiapp_refuses_rotation_shear_and_spin() {
    let home = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
    let mut ctl = Controller::with_freedom(home, SIZE, Freedom::PanZoom);
    assert_eq!(ctl.freedom(), Freedom::PanZoom);
    ctl.apply(Input::Cursor { x: 70.0, y: 40.0 });
    for shift in [false, true] {
        ctl.apply(Input::Shift(shift));
        for input in [
            Input::Key(Key::RotateLeft),
            Input::Key(Key::RotateRight),
            Input::Key(Key::ShearLeft),
            Input::Key(Key::ShearRight),
            Input::Key(Key::Spin),
            Input::Rotate { degrees: 15.0 },
            Input::Rotate { degrees: -0.5 },
        ] {
            let before = ctl.view;
            assert!(!ctl.apply(input), "{input:?}");
            assert_eq!(ctl.view, before, "{input:?}");
            assert!(!ctl.spinning(), "{input:?}");
            assert!(!ctl.tick(), "{input:?}");
        }
    }
    ctl.apply(Input::Shift(false));
    assert!(ctl.apply(Input::Key(Key::ZoomIn)));
    assert!(ctl.apply(Input::Pinch { delta: 0.5 }));
    assert!(ctl.apply(Input::PixelScroll { dx: 3.0, dy: 4.0 }));
    assert!(ctl.apply(Input::Key(Key::Left)));
    assert_eq!((ctl.view.angle, ctl.view.shear), (0.0, 0.0));
    assert!((ctl.view.scale - 1.25 * 1.5).abs() < 1e-12);
    // The full scenes take all three.
    let mut full = Controller::new(home, SIZE);
    assert!(full.apply(Input::Key(Key::RotateLeft)));
    assert!(full.apply(Input::Key(Key::ShearLeft)));
    full.apply(Input::Key(Key::Spin));
    assert!(full.spinning() && full.tick());
}

/// Window rectangles under a zoom and pan, by hand: each edge mapped by
/// z·x + t and rounded to the nearest pixel.
///
/// z = 1.5, t = (10.25, −3.3): (4, 6, 21, 31) maps to (16.25, 5.7,
/// 41.75, 43.2), so (16, 6, 42, 43); (−21, −8, −3, 2) maps to (−21.25,
/// −15.3, 5.75, −0.3), so (−21, −15, 6, 0).
#[test]
fn window_rectangles_by_hand() {
    let v = View::new(1.5, 0.0, [10.25, -3.3]).unwrap();
    assert_eq!(map_clip(&v, [4, 6, 21, 31]), Some([16, 6, 42, 43]));
    assert_eq!(map_clip(&v, [-21, -8, -3, 2]), Some([-21, -15, 6, 0]));
    // The identity maps a rectangle to itself.
    let id = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
    assert_eq!(map_clip(&id, [-5, 7, 300, 199]), Some([-5, 7, 300, 199]));
    // A zoom of 0.8 about (640, 400) from the identity: z = 0.8, t =
    // (128, 80); (100, 50, 333, 251) maps to (208, 120, 394.4, 280.8),
    // so (208, 120, 394, 281).
    let mut out = id;
    assert!(out.zoom_about(0.8, [640.0, 400.0]));
    assert_eq!(
        map_clip(&out, [100, 50, 333, 251]),
        Some([208, 120, 394, 281])
    );
    // A negative edge from a negative t: z = 2, t = (−37.4, −12.8):
    // (3, 4, 10, 9) maps to (−31.4, −4.8, −17.4, 5.2), so (−31, −5, −17,
    // 5).
    let neg = View::new(2.0, 0.0, [-37.4, -12.8]).unwrap();
    assert_eq!(map_clip(&neg, [3, 4, 10, 9]), Some([-31, -5, -17, 5]));
}

/// A half-pixel edge: z = 1.5, t = 0, (1, −3, 5, 7) maps to (1.5, −4.5,
/// 7.5, 10.5); each edge is one of its two nearest pixels, and a
/// whole-pixel pan moves every edge by exactly the pan, ties included.
#[test]
fn half_pixel_edges_and_whole_pixel_pans() {
    let v = View::new(1.5, 0.0, [0.0, 0.0]).unwrap();
    let r = map_clip(&v, [1, -3, 5, 7]).unwrap();
    for (got, lo) in r.iter().zip([1, -5, 7, 10]) {
        assert!(*got == lo || *got == lo + 1, "{r:?}");
    }
    let mut p = v;
    assert!(p.pan_whole([7, -3]));
    let q = map_clip(&p, [1, -3, 5, 7]).unwrap();
    assert_eq!(q, [r[0] + 7, r[1] - 3, r[2] + 7, r[3] - 3]);
    // Exact under whole-pixel pans from views with fractional t too,
    // over many views and rectangles.
    let mut rng = Mix(11);
    let mut next = || rng.unit();
    for _ in 0..2000 {
        let z = 0.25 + 3.0 * next();
        let t = [2000.0 * next() - 1000.0, 2000.0 * next() - 1000.0];
        let v = View::new(z, 0.0, t).unwrap();
        let r = [
            (600.0 * next() - 300.0) as i64,
            (600.0 * next() - 300.0) as i64,
            (600.0 * next()) as i64,
            (600.0 * next()) as i64,
        ];
        let d = [
            (400.0 * next() - 200.0) as i64,
            (400.0 * next() - 200.0) as i64,
        ];
        let a = map_clip(&v, r).unwrap();
        // Each edge within half a pixel of z·x + t.
        for (k, e) in a.iter().enumerate() {
            let exact = z * r[k] as f64 + t[k % 2];
            assert!((*e as f64 - exact).abs() <= 0.5 + 1e-9, "{e} {exact}");
        }
        let mut p = v;
        assert!(p.pan_whole(d));
        let b = map_clip(&p, r).unwrap();
        assert_eq!(b, [a[0] + d[0], a[1] + d[1], a[2] + d[0], a[3] + d[1]]);
    }
}

/// A rotated or sheared view maps no window rectangle.
#[test]
fn rotated_or_sheared_rectangles_are_refused() {
    let mut rot = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
    assert!(rot.rotate_about(0.01, [10.0, 10.0]));
    assert_eq!(map_clip(&rot, [0, 0, 10, 10]), None);
    let mut sh = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
    assert!(sh.shear_about(0.05, [10.0, 10.0]));
    assert_eq!(map_clip(&sh, [0, 0, 10, 10]), None);
}

/// `--size` (D-61, its upper end raised at Josh's word on 2026-12-23):
/// each side 256 to 4096; anything past the ends refused; the argument
/// twice refused.
#[test]
fn sizes_per_d61() {
    for (v, want) in [
        ("256x256", (256, 256)),
        ("2048x2048", (2048, 2048)),
        ("256x2048", (256, 2048)),
        ("2048x256", (2048, 256)),
        ("1024x768", (1024, 768)),
        ("1600x1600", (1600, 1600)),
        ("3456x1944", (3456, 1944)),
        ("4096x4096", (4096, 4096)),
        ("256x4096", (256, 4096)),
        ("4096x256", (4096, 256)),
    ] {
        assert_eq!(parse_size(v), Ok(want), "{v}");
    }
    for bad in [
        "8192x800",
        "800x8192",
        "8192x8192",
        "4097x4096",
        "4096x4097",
        "255x256",
        "256x255",
        "0x0",
        "1280x800 ",
        "1280,800",
    ] {
        assert!(parse_size(bad).is_err(), "{bad}");
    }
    let args = |a: &[&str]| parse_demo_args(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    assert_eq!(args(&["--size", "512x300"]).unwrap().size, (512, 300));
    assert!(args(&["--size", "512x300", "--size", "512x300"]).is_err());
    assert!(args(&["--size", "512x300", "--size", "600x400"]).is_err());
    assert!(args(&["--size", "4097x800"]).is_err());
}
