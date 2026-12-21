// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `baselines` translation, pixel difference and `vello_cpu` frame
//! (design/009 goal 6 and step t7, D-90), macOS and feature `baselines`
//! only, no GPU.
//!
//! - The translation of `demo_frames2.rs`'s snippet scene under two views,
//!   by hand: eight fills in paint order with their colours and fill
//!   rules, its one group (opacity 140) a layer around its two fills, the
//!   composed transform taking every point of every path where the view
//!   puts the scene point; nothing culled; a group clip refused; Tiger's
//!   list (when its file is found) without a layer.
//! - The pixel difference on buffers built by hand.
//! - `vello_cpu`'s frames of the snippet (one thread and eight) against
//!   `cpu`'s within the check's bound, and outside it with the largest
//!   fill dropped or with the view's transform left out. Preconditions,
//!   checked on `cpu` alone: the dropped fill and the left-out transform
//!   each change well over the bound's share of pixels.
//!
//! The faithful frames' `diff_mean` and `diff_share_over_32` are printed
//! (`--nocapture`), since they tell how far below the bound
//! antialiasing and blending differences stay.

#![cfg(all(target_os = "macos", feature = "baselines"))]

use spinext_core::{FillRule, PathCommand, Point, SurfaceSize, Target, TileSize};
use spinext_testkit::scene::{FillId, clip_of};
use spinext_timing::demo::frame::{DemoScene, Stage, load_scene};
use spinext_timing::demo::scenes::{Home, TIGER, stroke_level};
use spinext_timing::demo::view::{RendererKind, View};
use spinext_timing::workloads::baselines::{
    DIFF_BOUND, Diff, Entry, FillEntry, pixel_diff, translate, vello_cpu_frame,
};
use spinext_timing::workloads::bench::{BENCH_SCENES_VAR, bench_file, read_bench};

/// `demo_frames2.rs`'s snippet scene: fills, a filled and stroked cubic,
/// an opacity group holding a fill with `fill-opacity` and a stroke with
/// round caps and joins, an open polyline stroke with miter joins, an
/// even-odd ring, a quadratic.
const SNIPPET: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 160 110">
  <rect x="9" y="11" width="47" height="31" fill="#b02818"/>
  <path d="M 64 14 C 108 0 118 52 72 58 Z" fill="#1848b8" stroke="#0c0c0c" stroke-width="3" stroke-linejoin="round"/>
  <g opacity="0.55">
    <ellipse cx="40" cy="74" rx="24" ry="15" fill="#18a038" fill-opacity="0.7"/>
    <path d="M 12 96 L 70 80 L 118 98" fill="none" stroke="#7a3c00" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/>
  </g>
  <path d="M 84 70 L 104 62 L 112 84 L 96 76" fill="none" stroke="#5a0090" stroke-width="2.25" stroke-linejoin="miter"/>
  <path d="M 124 12 h 26 v 60 h -26 Z M 130 24 h 14 v 36 h -14 Z" fill="#d89800" fill-rule="evenodd"/>
  <path d="M 120 100 Q 140 70 156 104 Z" fill="#006070"/>
</svg>"##;

fn snippet() -> DemoScene {
    load_scene("snippet", SNIPPET, Home::SceneSize, 1).unwrap()
}

/// The snippet's fills in paint order, by hand: RGB, opacity (0 to 1),
/// fill rule, and whether it is in the opacity group.
const HAND: [([u8; 3], f32, FillRule, bool); 8] = [
    ([0xb0, 0x28, 0x18], 1.0, FillRule::NonZero, false), // rect
    ([0x18, 0x48, 0xb8], 1.0, FillRule::NonZero, false), // cubic, filled
    ([0x0c, 0x0c, 0x0c], 1.0, FillRule::NonZero, false), // cubic's stroke
    ([0x18, 0xa0, 0x38], 0.7, FillRule::NonZero, true),  // ellipse
    ([0x7a, 0x3c, 0x00], 1.0, FillRule::NonZero, true),  // polyline stroke
    ([0x5a, 0x00, 0x90], 1.0, FillRule::NonZero, false), // miter stroke
    ([0xd8, 0x98, 0x00], 1.0, FillRule::EvenOdd, false), // ring
    ([0x00, 0x60, 0x70], 1.0, FillRule::NonZero, false), // quadratic
];

/// The snippet's group's opacity: 0.55 as a byte.
const GROUP_OPACITY: u8 = 140;

/// The snippet's own size: its rectangle covers 47 × 31 of its pixels
/// at the identity, about 8.3%, and 94 × 62, about 33%, under [`near`].
const SIZE: SurfaceSize = SurfaceSize::new(160, 110);

/// The identity view.
fn identity() -> View {
    View::new(1.0, 0.0, [0.0, 0.0]).unwrap()
}

/// A zoom of 2 about the rectangle's corner (9, 11): the view under
/// which the rectangle is dropped.
fn near() -> View {
    let mut v = identity();
    assert!(v.zoom_about(2.0, [9.0, 11.0]));
    v
}

/// A zoom of 1.7 and a rotation of 30° about the surface's centre.
fn turned() -> View {
    let mut v = identity();
    assert!(v.zoom_about(1.7, [80.0, 55.0]));
    assert!(v.rotate_about(30f64.to_radians(), [80.0, 55.0]));
    v
}

/// `cpu`'s frame of `scene` under `view` (the first preparation).
fn cpu_frame(scene: &DemoScene, view: &View) -> Vec<u8> {
    let mut stage = Stage::new(RendererKind::Cpu).unwrap();
    let mut target = Target::new(SIZE);
    stage
        .draw_into(scene, view, scene.background, TileSize::T16, &mut target)
        .unwrap();
    target.into_bytes()
}

/// The share of pixels with a channel differing by more than 32,
/// computed here, for the preconditions.
fn share_over_32(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let n = a
        .chunks(4)
        .zip(b.chunks(4))
        .filter(|(p, q)| p.iter().zip(*q).any(|(x, y)| x.abs_diff(*y) > 32))
        .count();
    n as f64 / (a.len() / 4) as f64
}

/// Where a transform in `kurbo`'s coefficient order takes `p`.
fn apply(t: &[f64; 6], p: Point) -> [f64; 2] {
    [
        t[0] * p.x + t[2] * p.y + t[4],
        t[1] * p.x + t[3] * p.y + t[5],
    ]
}

/// Every point of a path, control points included.
fn points(cmds: &[PathCommand]) -> Vec<Point> {
    cmds.iter()
        .flat_map(|c| match *c {
            PathCommand::MoveTo(p) | PathCommand::LineTo(p) => vec![p],
            PathCommand::QuadTo(c, p) => vec![c, p],
            PathCommand::CubicTo(c1, c2, p) => vec![c1, c2, p],
            PathCommand::Close => vec![],
        })
        .collect()
}

fn fills<'a>(entries: &'a [Entry<'a>]) -> Vec<&'a FillEntry<'a>> {
    entries
        .iter()
        .filter_map(|e| match e {
            Entry::Fill(f) => Some(f),
            _ => None,
        })
        .collect()
}

/// The hand list matches the loaded snippet (so that the translation's
/// tests below rest on what the loader gives): eight instances in that
/// order with those colours, opacities and rules, one group of opacity
/// 140 without a clip holding the ellipse and the polyline stroke.
#[test]
fn the_snippet_is_as_the_hand_list_says() {
    let s = snippet();
    let f = &s.desc.frame;
    assert_eq!(f.instances.len(), HAND.len());
    assert_eq!(f.groups.len(), 1);
    assert_eq!(f.groups[0].opacity, GROUP_OPACITY);
    assert_eq!(f.groups[0].clip, None);
    for (k, (inst, (rgb, op, rule, grouped))) in f.instances.iter().zip(HAND).enumerate() {
        assert_eq!(inst.color.a, 255, "fill {k}");
        assert_eq!([inst.color.r, inst.color.g, inst.color.b], rgb, "fill {k}");
        assert!(
            (f32::from(inst.opacity) / 255.0 - op).abs() <= 0.6 / 255.0,
            "fill {k}"
        );
        assert_eq!(s.desc.fills[&inst.fill].rule, rule, "fill {k}");
        assert_eq!(inst.group, u32::from(grouped), "fill {k}");
    }
}

/// The preconditions of the `vello_cpu` tests below, on `cpu` alone:
/// dropping the rectangle changes more than twice the bound's share of
/// pixels under [`near`], and the turned view's frame differs from the
/// identity's by more than twice the bound's share.
#[test]
fn the_dropped_fill_and_the_left_out_view_change_many_pixels() {
    let s = snippet();
    let mut less = s.clone();
    less.desc.frame.instances.remove(0);
    let dropped = share_over_32(&cpu_frame(&s, &near()), &cpu_frame(&less, &near()));
    let whole = cpu_frame(&s, &identity());
    let turned_share = share_over_32(&cpu_frame(&s, &turned()), &whole);
    println!("cpu: rectangle dropped {dropped:.4}, view left out {turned_share:.4}");
    assert!(dropped > 2.0 * DIFF_BOUND, "{dropped}");
    assert!(turned_share > 2.0 * DIFF_BOUND, "{turned_share}");
}

/// The snippet's list under the identity and the turned view, by hand:
/// fills 0 to 2, the group's layer around fills 3 and 4, fills 5 to 7;
/// each fill's id, path (the scene's own), rule and straight colour; the
/// composed transform taking every point p of fill k's path to where the
/// view puts a_k + p (a_k its anchor), and the rectangle's first point
/// to where the view puts the scene point (9, 11).
#[test]
#[ignore = "t7b"]
fn snippet_list_by_hand() {
    let s = snippet();
    for view in [identity(), turned()] {
        let list = translate(&s, &view).unwrap();
        assert_eq!(list.len(), HAND.len() + 2, "{view:?}");
        assert_eq!(
            list[3],
            Entry::PushLayer {
                group: 1,
                opacity: GROUP_OPACITY
            }
        );
        assert_eq!(list[6], Entry::PopLayer);
        let got = fills(&list);
        assert_eq!(got.len(), HAND.len());
        for (k, (f, (rgb, op, rule, _))) in got.iter().zip(HAND).enumerate() {
            let inst = &s.desc.frame.instances[k];
            assert_eq!(f.fill, inst.fill, "fill {k}");
            assert!(
                std::ptr::eq(f.path, &s.desc.fills[&inst.fill].path),
                "fill {k}: not the scene's path"
            );
            assert_eq!(f.rule, rule, "fill {k}");
            for c in 0..3 {
                assert!(
                    (f.color[c] - f32::from(rgb[c]) / 255.0).abs() < 1e-6,
                    "fill {k}: {:?}",
                    f.color
                );
            }
            assert!(
                (f.color[3] - op).abs() <= 0.6 / 255.0,
                "fill {k}: {:?}",
                f.color
            );
            let a = s.anchors[&inst.fill];
            let pts = points(&f.path.commands);
            assert!(!pts.is_empty(), "fill {k}");
            for p in pts {
                let got = apply(&f.transform, p);
                let want = view.apply([a[0] + p.x, a[1] + p.y]);
                assert!(
                    (got[0] - want[0]).abs() < 1e-9 && (got[1] - want[1]).abs() < 1e-9,
                    "fill {k} point {p:?}: {got:?} against {want:?}"
                );
            }
        }
        let rect = got[0];
        let PathCommand::MoveTo(p) = rect.path.commands[0] else {
            panic!("the rectangle starts with a move")
        };
        let corner = apply(&rect.transform, p);
        let want = view.apply([9.0, 11.0]);
        assert!(
            (corner[0] - want[0]).abs() < 1e-9 && (corner[1] - want[1]).abs() < 1e-9,
            "{corner:?} against {want:?}"
        );
    }
}

/// Nothing is culled: a view that puts the whole snippet far off the
/// surface still gives every fill and the layer.
#[test]
#[ignore = "t7b"]
fn nothing_is_culled() {
    let s = snippet();
    let away = View::new(1.0, 0.0, [100_000.0, -50_000.0]).unwrap();
    let list = translate(&s, &away).unwrap();
    assert_eq!(list.len(), HAND.len() + 2);
    assert_eq!(fills(&list).len(), HAND.len());
}

/// A group clip is an error.
#[test]
#[ignore = "t7b"]
fn a_group_clip_is_an_error() {
    let mut s = snippet();
    s.desc.frame.groups[0].clip = Some(clip_of(FillId(0), 0, 0));
    assert!(translate(&s, &identity()).is_err());
}

/// Tiger's list at its home view on 1280 × 800, when its file is found:
/// one fill entry per instance, in order, and no layer.
#[test]
#[ignore = "t7b"]
fn tiger_has_no_layer() {
    let var = std::env::var_os(BENCH_SCENES_VAR);
    let (path, _) = bench_file(&TIGER, var.as_deref());
    if !path.exists() {
        println!("Tiger's file is not found; skipped");
        return;
    }
    let (bytes, _) = read_bench(&TIGER, var.as_deref()).unwrap();
    let text = String::from_utf8(bytes).unwrap();
    let first = load_scene(TIGER.name, &text, TIGER.home, 0).unwrap();
    let home = View::home(first.home, (1280, 800)).unwrap();
    let scene = match stroke_level(home.scale) {
        0 => first,
        level => load_scene(TIGER.name, &text, TIGER.home, level).unwrap(),
    };
    let list = translate(&scene, &home).unwrap();
    assert!(
        list.iter().all(|e| matches!(e, Entry::Fill(_))),
        "a layer in Tiger's list"
    );
    let ids: Vec<FillId> = fills(&list).iter().map(|f| f.fill).collect();
    let want: Vec<FillId> = scene.desc.frame.instances.iter().map(|i| i.fill).collect();
    assert_eq!(ids, want);
    println!("Tiger: {} fills", ids.len());
}

/// The difference on buffers built by hand: equal buffers give 0 and 0;
/// one channel of one pixel off by 33 counts in the share, by 32 does
/// not; the mean is per channel; lengths that differ or are not whole
/// pixels give `None`.
#[test]
#[ignore = "t7b"]
fn pixel_diff_by_hand() {
    let n = 10usize;
    let a: Vec<u8> = (0..n * 4).map(|i| (i * 7 % 200) as u8).collect();
    assert_eq!(
        pixel_diff(&a, &a),
        Some(Diff {
            mean: 0.0,
            share_over_32: 0.0
        })
    );
    for (off, share) in [(33u8, 1.0 / n as f64), (32, 0.0)] {
        let mut b = a.clone();
        b[4 * 3 + 2] += off;
        let d = pixel_diff(&b, &a).unwrap();
        assert!((d.share_over_32 - share).abs() < 1e-12, "{off}: {d:?}");
        let mean = f64::from(off) / (4 * n) as f64;
        assert!((d.mean - mean).abs() < 1e-12, "{off}: {d:?}");
        // Symmetric, and a darker channel counts as a lighter one.
        assert_eq!(pixel_diff(&a, &b), Some(d));
    }
    let mut c = a.clone();
    for p in c.chunks_mut(4).take(5) {
        p[0] = p[0].wrapping_add(100);
        p[3] = p[3].wrapping_add(40);
    }
    let d = pixel_diff(&c, &a).unwrap();
    assert!((d.share_over_32 - 0.5).abs() < 1e-12, "{d:?}");
    assert_eq!(pixel_diff(&a, &a[..36]), None);
    assert_eq!(pixel_diff(&a[..38], &a[..38]), None);
}

/// `vello_cpu`'s frame of `list` on the snippet's surface.
fn vello_cpu(s: &DemoScene, list: &[Entry<'_>], threads: u16) -> Vec<u8> {
    vello_cpu_frame(list, s.background, SIZE, threads).unwrap()
}

/// `vello_cpu`, one thread and eight, against `cpu` on the snippet
/// under the identity and the turned view: within the bound (the values
/// printed).
#[test]
#[ignore = "t7b"]
fn vello_cpu_frames_within_the_bound() {
    let s = snippet();
    for (name, view) in [("identity", identity()), ("turned", turned())] {
        let want = cpu_frame(&s, &view);
        let list = translate(&s, &view).unwrap();
        for threads in [1, 8] {
            let d = pixel_diff(&vello_cpu(&s, &list, threads), &want).unwrap();
            println!(
                "vello_cpu t{threads} {name}: diff_mean {:.4}, diff_share_over_32 {:.4}",
                d.mean, d.share_over_32
            );
            assert!(d.share_over_32 <= DIFF_BOUND, "t{threads} {name}: {d:?}");
        }
    }
}

/// `vello_cpu` outside the bound with the rectangle's entry dropped
/// (under [`near`]), and with the view's transform left out (the identity's list against
/// `cpu`'s frame under the turned view).
#[test]
#[ignore = "t7b"]
fn vello_cpu_outside_the_bound_when_wrong() {
    let s = snippet();
    let want = cpu_frame(&s, &near());
    let mut list = translate(&s, &near()).unwrap();
    let rect = s.desc.frame.instances[0].fill;
    let before = list.len();
    list.retain(|e| !matches!(e, Entry::Fill(f) if f.fill == rect));
    assert_eq!(list.len(), before - 1);
    let d = pixel_diff(&vello_cpu(&s, &list, 1), &want).unwrap();
    println!("vello_cpu rectangle dropped: {d:?}");
    assert!(d.share_over_32 > DIFF_BOUND, "{d:?}");

    let want = cpu_frame(&s, &turned());
    let list = translate(&s, &identity()).unwrap();
    let d = pixel_diff(&vello_cpu(&s, &list, 1), &want).unwrap();
    println!("vello_cpu view left out: {d:?}");
    assert!(d.share_over_32 > DIFF_BOUND, "{d:?}");
}
