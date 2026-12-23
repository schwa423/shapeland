// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Headless GPU tests of image items (design/024, step i6).
//!
//! The central assertion is design/002's: a frame redrawn inside its damage
//! equals a full redraw, pixel for pixel, here with images in it. Each
//! frame of a run is compared, not only the last, and each must also change
//! the picture, so that a renderer drawing nothing cannot pass. A few tests
//! compare with the texels themselves. On GPU-less machines all skip loudly.

use shapeland_render::damage::{Damage, PixelRect};
use shapeland_render::frameloop::FrameLoop;
use shapeland_render::{
    Color, Engine, GpuError, ImageDesc, ImageItem, ImageKind, ImageSupport, Item, Pixels, Scene,
    SceneImageId, SceneItem, Shape, TexelRect, pixels_match,
};

const W: u32 = 320;
const H: u32 = 240;

const BACKGROUND: Color = Color::rgb(0.08, 0.10, 0.13);

/// A headless engine, or `None` (loudly) when the machine has no GPU.
fn engine(width: u32, height: u32) -> Option<Engine> {
    match Engine::headless(width, height) {
        Ok(e) => Some(e),
        Err(GpuError::NoAdapter) => {
            eprintln!("SKIPPED: no usable GPU adapter; GPU integration test not run");
            None
        }
        Err(e) => panic!("GPU setup failed for a reason other than a missing adapter: {e}"),
    }
}

/// How the alpha of a test picture's texels runs.
#[derive(Clone, Copy, PartialEq)]
enum Alpha {
    Opaque,
    /// From 0 to 255 over the picture, the colours premultiplied.
    Mixed,
}

/// A picture no two of whose neighbouring texels are alike, so that a shift
/// by one texel or a mixture of two shows.
fn picture(width: u32, height: u32, seed: u32, alpha: Alpha) -> (ImageDesc, Vec<u8>) {
    let mut bytes = Vec::new();
    for v in 0..height {
        for u in 0..width {
            let i = v * width + u;
            let a = match alpha {
                Alpha::Opaque => 255,
                Alpha::Mixed => (i * 37 + seed) % 256,
            };
            for c in [u * 53 + v * 11, v * 71 + u * 5, (u ^ v) * 29] {
                let straight = (c + seed * 97) % 256;
                bytes.push(((straight * a + 127) / 255) as u8);
            }
            bytes.push(a as u8);
        }
    }
    let desc = ImageDesc {
        width,
        height,
        kind: ImageKind::Color,
    };
    (desc, bytes)
}

fn scene(items: Vec<SceneItem>) -> Scene {
    Scene {
        background: BACKGROUND,
        items,
    }
}

/// An engine that redraws inside the damage, and a second that redraws each
/// frame in full. Scenes name the first one's images.
struct Pair {
    partial: Engine,
    frames: FrameLoop<2>,
    full: Engine,
    /// Each image's id in `partial` and in `full`.
    ids: Vec<(SceneImageId, SceneImageId)>,
    last: Option<Pixels>,
}

impl Pair {
    fn new() -> Option<Self> {
        let mut partial = engine(W, H)?;
        partial.set_check_blits(true);
        Some(Self {
            partial,
            frames: FrameLoop::new(),
            full: engine(W, H)?,
            ids: Vec::new(),
            last: None,
        })
    }

    fn create(&mut self, (desc, bytes): &(ImageDesc, Vec<u8>)) -> SceneImageId {
        let id = self.partial.create_image(*desc, bytes).expect("in order");
        let in_full = self.full.create_image(*desc, bytes).expect("in order");
        self.ids.push((id, in_full));
        id
    }

    fn in_full(&self, id: SceneImageId) -> SceneImageId {
        let found = self.ids.iter().find(|(partial, _)| *partial == id);
        found.expect("an image of this pair").1
    }

    fn write(&mut self, id: SceneImageId, bytes: &[u8]) {
        let in_full = self.in_full(id);
        self.partial.write_image(id, bytes).expect("held");
        self.full.write_image(in_full, bytes).expect("held");
    }

    fn release(&mut self, id: SceneImageId) {
        let in_full = self.in_full(id);
        self.partial.release_image(id).expect("held");
        self.full.release_image(in_full).expect("held");
    }

    fn redraw(&mut self, scene: &Scene) -> Pixels {
        let mut scene = scene.clone();
        for item in &mut scene.items {
            if let SceneItem::Image(item) = item {
                item.image = self.in_full(item.image);
            }
        }
        let report = self
            .full
            .run_scene(&mut FrameLoop::new(), &scene, Damage::Full)
            .expect("a scene Vello can draw");
        self.full.read_image(report.current)
    }

    /// One frame both ways: the same pixels, and not the last frame's.
    fn step(&mut self, label: &str, scene: &Scene, damage: Damage) -> Pixels {
        let got = self.same(label, scene, damage);
        assert!(
            self.last.as_ref() != Some(&got),
            "{label}: the frame changed nothing, so it shows nothing"
        );
        self.last = Some(got.clone());
        got
    }

    /// One frame both ways: the same pixels.
    fn same(&mut self, label: &str, scene: &Scene, damage: Damage) -> Pixels {
        let report = self
            .partial
            .run_scene(&mut self.frames, scene, damage)
            .expect("a scene Vello can draw");
        let got = self.partial.read_image(report.current);
        let full = self.redraw(scene);
        pixels_match(&got, &full, &format!("images-{label}"))
            .unwrap_or_else(|e| panic!("{label}: not a full redraw: {e}"));
        got
    }
}

/// A rectangle whose edges fall between pixels.
fn panel() -> SceneItem {
    SceneItem::Fill(Item {
        shape: Shape::Rect {
            x0: 40.3,
            y0: 30.6,
            x1: 150.7,
            y1: 120.2,
        },
        color: Color::rgb(0.94, 0.53, 0.24),
    })
}

fn disc_at(cx: f64, cy: f64) -> SceneItem {
    SceneItem::Fill(Item {
        shape: Shape::Circle {
            cx,
            cy,
            radius: 24.0,
        },
        color: Color {
            a: 0.7,
            ..Color::rgb(0.2, 0.8, 0.4)
        },
    })
}

/// The item over a fill and under another.
fn between(item: ImageItem) -> Scene {
    scene(vec![panel(), item.into(), disc_at(120.4, 80.9)])
}

fn without() -> Scene {
    scene(vec![panel(), disc_at(120.4, 80.9)])
}

/// A translucent image, and an opaque one stated so and not.
const USES: [(Alpha, bool); 3] = [
    (Alpha::Mixed, false),
    (Alpha::Opaque, false),
    (Alpha::Opaque, true),
];

/// Added, moved by whole pixels near and far, and removed.
#[test]
fn an_image_added_moved_and_removed_equals_a_full_redraw() {
    let Some(mut pair) = Pair::new() else {
        return;
    };
    for (alpha, opaque) in USES {
        let photo = picture(67, 45, 1, alpha);
        let id = pair.create(&photo);
        let mut item = ImageItem {
            opaque,
            ..ImageItem::new(id, photo.0, (61, 47))
        };
        pair.same("before", &without(), Damage::Full);
        pair.step(
            "added",
            &between(item),
            ImageItem::damage(None, Some(&item)),
        );
        for (dx, dy) in [(1, 0), (0, -1), (7, 3), (-13, 22), (150, 90), (-160, -100)] {
            let old = item;
            item.origin = (old.origin.0 + dx, old.origin.1 + dy);
            let damage = ImageItem::damage(Some(&old), Some(&item));
            pair.step("moved", &between(item), damage);
        }
        pair.step("removed", &without(), ImageItem::damage(Some(&item), None));
        // The second image catches up with the first by a blit alone.
        pair.same("after", &without(), Damage::EMPTY);
        pair.last = None;
    }
}

/// New content three ways: written into the image, another image of another
/// size in its place, and another part of the same image.
#[test]
fn an_image_replaced_by_new_content_equals_a_full_redraw() {
    let Some(mut pair) = Pair::new() else {
        return;
    };
    let photo = picture(67, 45, 1, Alpha::Mixed);
    let id = pair.create(&photo);
    let item = ImageItem::new(id, photo.0, (61, 47));
    pair.step("first", &between(item), Damage::Full);

    let in_place = ImageItem::damage(Some(&item), Some(&item));
    for seed in 2..6 {
        pair.write(id, &picture(67, 45, seed, Alpha::Mixed).1);
        pair.step("written", &between(item), in_place);
    }
    // Twice between two frames: the last write is what shows.
    pair.write(id, &picture(67, 45, 7, Alpha::Opaque).1);
    let last = picture(67, 45, 8, Alpha::Opaque);
    pair.write(id, &last.1);
    let got = pair.step("written twice", &scene(vec![item.into()]), Damage::Full);
    let empty = pair.redraw(&scene(vec![]));
    assert_shows(&got, &item, &last, &empty);
    pair.step("back", &between(item), Damage::Full);

    let other = picture(90, 31, 9, Alpha::Opaque);
    let other_id = pair.create(&other);
    let swapped = ImageItem::new(other_id, other.0, (61, 47));
    let damage = ImageItem::damage(Some(&item), Some(&swapped));
    pair.step("swapped", &between(swapped), damage);

    let part = ImageItem {
        source: TexelRect::new(20, 5, 77, 28),
        ..swapped
    };
    let damage = ImageItem::damage(Some(&swapped), Some(&part));
    pair.step("another part", &between(part), damage);

    // An image made where a released one was shows none of its texels.
    pair.release(id);
    let again = picture(67, 45, 7, Alpha::Opaque);
    let again_id = pair.create(&again);
    let again_item = ImageItem::new(again_id, again.0, (61, 47));
    let damage = ImageItem::damage(Some(&part), Some(&again_item));
    pair.step("after a release", &between(again_item), damage);
}

/// Partly and wholly beyond each edge of the surface, and back.
#[test]
fn an_image_across_the_surfaces_edge_equals_a_full_redraw() {
    let Some(mut pair) = Pair::new() else {
        return;
    };
    for alpha in [Alpha::Mixed, Alpha::Opaque] {
        let photo = picture(67, 45, 3, alpha);
        let id = pair.create(&photo);
        let mut item = ImageItem {
            opaque: alpha == Alpha::Opaque,
            ..ImageItem::new(id, photo.0, (100, 100))
        };
        pair.step("inside", &between(item), Damage::Full);
        let (w, h) = (W as i32, H as i32);
        for origin in [
            (-30, 100),
            (-66, -44),
            (150, -20),
            (w - 1, 60),
            (w - 40, h - 11),
            (90, h - 1),
        ] {
            let old = item;
            item.origin = origin;
            let damage = ImageItem::damage(Some(&old), Some(&item));
            pair.step("across an edge", &between(item), damage);
        }
        let old = item;
        item.origin = (-67, 20);
        let damage = ImageItem::damage(Some(&old), Some(&item));
        let gone = pair.step("outside", &between(item), damage);
        let empty = pair.redraw(&without());
        pixels_match(&gone, &empty, "images-outside").expect("nothing of it is left");
        pair.last = None;
    }
}

/// Other items move over and under an image that stays, so that the damage
/// cuts through it, in one rectangle and in several.
#[test]
fn damage_that_cuts_through_an_image_equals_a_full_redraw() {
    let Some(mut pair) = Pair::new() else {
        return;
    };
    for (alpha, opaque) in USES {
        let photo = picture(130, 90, 4, alpha);
        let id = pair.create(&photo);
        let item = ImageItem {
            opaque,
            ..ImageItem::new(id, photo.0, (81, 63))
        };
        let under = |t: i32| (75.0 + 4.3 * f64::from(t), 70.0 + 3.1 * f64::from(t));
        let over = |t: i32| (220.0 - 6.7 * f64::from(t), 90.0 + 2.9 * f64::from(t));
        let at = |t: i32| {
            let (under, over) = (under(t), over(t));
            scene(vec![
                disc_at(under.0, under.1),
                item.into(),
                disc_at(over.0, over.1),
            ])
        };
        let reach = |(cx, cy): (f64, f64)| {
            let reach = 24.0 + 2.0;
            PixelRect::new(
                (cx - reach).floor() as i32,
                (cy - reach).floor() as i32,
                (cx + reach).ceil() as i32,
                (cy + reach).ceil() as i32,
            )
        };
        pair.step("start", &at(0), Damage::Full);
        for t in 1..12 {
            let mut damage = Damage::EMPTY;
            for place in [under(t - 1), under(t), over(t - 1), over(t)] {
                damage.add(reach(place));
            }
            pair.step("cut through", &at(t), damage);
        }
        pair.last = None;
    }
}

/// Damage smaller than the change: the new content shows inside it and the
/// old stays outside, to the pixel. A target of at most 64 pixels a side is
/// redrawn in exactly the damage given.
#[test]
fn an_image_is_redrawn_inside_the_damage_and_nowhere_else() {
    let (w, h) = (64, 48);
    let Some(mut e) = engine(w, h) else {
        return;
    };
    let old = picture(40, 30, 1, Alpha::Mixed);
    let new = picture(40, 30, 2, Alpha::Mixed);
    let id = e.create_image(old.0, &old.1).expect("in order");
    let shown = scene(vec![ImageItem::new(id, old.0, (9, 6)).into()]);
    let mut frames = FrameLoop::<2>::new();
    let mut draw = |e: &mut Engine, damage| {
        let report = e.run_scene(&mut frames, &shown, damage).expect("plain");
        e.read_image(report.current)
    };
    let before = draw(&mut e, Damage::Full);
    e.write_image(id, &new.1).expect("held");
    let cut = PixelRect::new(15, 3, 38, 21);
    let mut damage = Damage::EMPTY;
    damage.add(cut);
    let partial = draw(&mut e, damage);
    let after = draw(&mut e, Damage::Full);
    assert!(before != after);

    let mut expected = before;
    for y in cut.y0..cut.y1 {
        let row = |x: i32| ((y * w as i32 + x) * 4) as usize;
        let span = row(cut.x0)..row(cut.x1);
        expected.data[span.clone()].copy_from_slice(&after.data[span]);
    }
    pixels_match(&partial, &expected, "images-inside-only").expect("new inside, old outside");
}

/// An image cut to a shape, smaller than its footprint and reaching beyond
/// it, moved with its shape and then the picture moved behind it.
#[test]
fn an_image_with_a_shape_equals_a_full_redraw() {
    let Some(mut pair) = Pair::new() else {
        return;
    };
    let photo = picture(67, 45, 5, Alpha::Mixed);
    let id = pair.create(&photo);
    let shaped = |origin: (i32, i32), shape| ImageItem {
        shape: Some(shape),
        ..ImageItem::new(id, photo.0, origin)
    };
    let circle = |cx, cy, radius| Shape::Circle { cx, cy, radius };
    let mut item = shaped((61, 47), circle(90.3, 70.8, 17.4));
    pair.step("shaped", &between(item), Damage::Full);
    for next in [
        shaped((66, 49), circle(95.3, 72.8, 17.4)),
        shaped((52, 40), circle(95.3, 72.8, 17.4)),
        shaped((52, 40), circle(60.2, 45.1, 30.0)),
        shaped((130, 101), circle(175.9, 130.5, 24.5)),
        shaped(
            (130, 101),
            Shape::Rect {
                x0: 120.5,
                y0: 110.25,
                x1: 170.75,
                y1: 160.5,
            },
        ),
    ] {
        let damage = ImageItem::damage(Some(&item), Some(&next));
        pair.step("shaped, moved", &between(next), damage);
        item = next;
    }
}

fn pixel(pixels: &Pixels, x: i32, y: i32) -> [u8; 4] {
    let at = (y as usize * pixels.width as usize + x as usize) * 4;
    pixels.data[at..at + 4].try_into().expect("four bytes")
}

/// Checks every pixel: the texel an opaque item puts there, and elsewhere
/// the background.
fn assert_shows(got: &Pixels, item: &ImageItem, photo: &(ImageDesc, Vec<u8>), empty: &Pixels) {
    let source = item.source;
    for y in 0..got.height as i32 {
        for x in 0..got.width as i32 {
            let u = x - item.origin.0 + source.u0 as i32;
            let v = y - item.origin.1 + source.v0 as i32;
            let inside = (source.u0 as i32..source.u1 as i32).contains(&u)
                && (source.v0 as i32..source.v1 as i32).contains(&v);
            let expected = if inside {
                let at = (v as usize * photo.0.width as usize + u as usize) * 4;
                photo.1[at..at + 4].try_into().expect("four bytes")
            } else {
                pixel(empty, x, y)
            };
            assert_eq!(pixel(got, x, y), expected, "({x}, {y}) of {item:?}");
        }
    }
}

/// One engine, one scene, in full.
fn draw(e: &mut Engine, scene: &Scene) -> Pixels {
    let report = e
        .run_scene(&mut FrameLoop::new(), scene, Damage::Full)
        .expect("a scene Vello can draw");
    e.read_image(report.current)
}

/// Vello is plain, and a plain item shows the source rectangle's texels as
/// they are, at the origin, with none of their neighbours in the image.
#[test]
fn an_opaque_image_shows_its_texels() {
    let Some(mut e) = engine(W, H) else {
        return;
    };
    assert_eq!(e.image_support(), ImageSupport::Plain);
    let photo = picture(67, 45, 6, Alpha::Opaque);
    let id = e.create_image(photo.0, &photo.1).expect("in order");
    let empty = draw(&mut e, &scene(vec![]));
    let whole = ImageItem::new(id, photo.0, (61, 47));
    let part = ImageItem {
        source: TexelRect::new(11, 9, 40, 33),
        ..whole
    };
    for item in [
        whole,
        ImageItem {
            opaque: true,
            ..whole
        },
        part,
        ImageItem {
            origin: (-20, -13),
            ..part
        },
        ImageItem {
            origin: (W as i32 - 9, H as i32 - 8),
            ..part
        },
        ImageItem {
            source: TexelRect::new(66, 44, 67, 45),
            ..whole
        },
    ] {
        let got = draw(&mut e, &scene(vec![item.into()]));
        assert_shows(&got, &item, &photo, &empty);
    }
}

/// Two images and two uses of one, in one frame, in list order.
#[test]
fn images_are_drawn_in_list_order() {
    let Some(mut e) = engine(W, H) else {
        return;
    };
    let a = picture(40, 40, 1, Alpha::Opaque);
    let b = picture(50, 20, 2, Alpha::Opaque);
    let a_id = e.create_image(a.0, &a.1).expect("in order");
    let b_id = e.create_image(b.0, &b.1).expect("in order");
    let first = ImageItem::new(a_id, a.0, (10, 10));
    let second = ImageItem::new(b_id, b.0, (30, 30));
    let third = ImageItem {
        opaque: true,
        ..ImageItem::new(a_id, a.0, (60, 40))
    };
    let got = draw(
        &mut e,
        &scene(vec![first.into(), second.into(), third.into()]),
    );
    let texel = |photo: &(ImageDesc, Vec<u8>), u: usize, v: usize| {
        let at = (v * photo.0.width as usize + u) * 4;
        <[u8; 4]>::try_from(&photo.1[at..at + 4]).expect("four bytes")
    };
    assert_eq!(pixel(&got, 12, 12), texel(&a, 2, 2), "the first alone");
    assert_eq!(pixel(&got, 35, 35), texel(&b, 5, 5), "second over first");
    assert_eq!(pixel(&got, 65, 45), texel(&a, 5, 5), "third over second");

    // Under and over a fill.
    let cover = SceneItem::Fill(Item {
        shape: Shape::Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 320.0,
            y1: 240.0,
        },
        color: Color::rgb(1.0, 0.0, 0.0),
    });
    let got = draw(&mut e, &scene(vec![first.into(), cover, third.into()]));
    assert_eq!(pixel(&got, 12, 12), [255, 0, 0, 255], "under the fill");
    assert_eq!(pixel(&got, 65, 45), texel(&a, 5, 5), "over the fill");
}

/// The use's word changes nothing when it is true, and a texel of alpha 0
/// or 128 is blended when it is not said.
#[test]
fn a_translucent_image_is_blended_and_a_true_opaque_changes_nothing() {
    let Some(mut e) = engine(W, H) else {
        return;
    };
    let photo = picture(67, 45, 6, Alpha::Opaque);
    let id = e.create_image(photo.0, &photo.1).expect("in order");
    let said = ImageItem {
        opaque: true,
        ..ImageItem::new(id, photo.0, (61, 47))
    };
    let unsaid = ImageItem {
        opaque: false,
        ..said
    };
    let (said, unsaid) = (draw(&mut e, &between(said)), draw(&mut e, &between(unsaid)));
    pixels_match(&said, &unsaid, "images-opaque-said").expect("a true statement");

    let desc = ImageDesc {
        width: 2,
        height: 1,
        kind: ImageKind::Color,
    };
    let id = e
        .create_image(desc, &[0, 0, 0, 0, 128, 0, 0, 128])
        .expect("in order");
    let white = Scene {
        background: Color::rgb(1.0, 1.0, 1.0),
        items: vec![ImageItem::new(id, desc, (5, 5)).into()],
    };
    let got = draw(&mut e, &white);
    assert_eq!(pixel(&got, 5, 5), [255; 4]);
    let [r, g, b, a] = pixel(&got, 6, 5);
    assert_eq!((r, a), (255, 255), "premultiplied, not multiplied again");
    for c in [g, b] {
        assert!(c.abs_diff(127) <= 1, "{c}");
    }
}

/// A false `opaque` may show anything where the image is, but the same in
/// a redraw inside the damage as in a full one.
#[test]
fn a_false_opaque_still_equals_a_full_redraw() {
    let Some(mut pair) = Pair::new() else {
        return;
    };
    let photo = picture(67, 45, 8, Alpha::Mixed);
    let id = pair.create(&photo);
    let mut item = ImageItem {
        opaque: true,
        ..ImageItem::new(id, photo.0, (61, 47))
    };
    pair.step("wrongly opaque", &between(item), Damage::Full);
    for origin in [(66, 41), (-9, 200), (100, 60)] {
        let old = item;
        item.origin = origin;
        let damage = ImageItem::damage(Some(&old), Some(&item));
        pair.step("wrongly opaque, moved", &between(item), damage);
    }
}

/// Outside the footprint nothing is drawn, however far the shape reaches.
#[test]
fn a_shape_cuts_the_footprint_and_never_widens_it() {
    let Some(mut e) = engine(W, H) else {
        return;
    };
    let photo = picture(67, 45, 6, Alpha::Opaque);
    let id = e.create_image(photo.0, &photo.1).expect("in order");
    let empty = draw(&mut e, &scene(vec![]));
    let part = ImageItem {
        source: TexelRect::new(11, 9, 40, 33),
        ..ImageItem::new(id, photo.0, (61, 47))
    };
    // Beyond the footprint on every side: the footprint, whole.
    let wide = ImageItem {
        shape: Some(Shape::Circle {
            cx: 75.0,
            cy: 60.0,
            radius: 60.0,
        }),
        ..part
    };
    let got = draw(&mut e, &scene(vec![wide.into()]));
    assert_shows(&got, &wide, &photo, &empty);
    // On whole pixels inside it: that rectangle of it, the origin kept.
    let narrow = ImageItem {
        shape: Some(Shape::Rect {
            x0: 65.0,
            y0: 50.0,
            x1: 80.0,
            y1: 64.0,
        }),
        ..part
    };
    let got = draw(&mut e, &scene(vec![narrow.into()]));
    let same = ImageItem {
        source: TexelRect::new(15, 12, 30, 26),
        origin: (65, 50),
        ..part
    };
    assert_shows(&got, &same, &photo, &empty);
}

/// The part of the pixel `(x, y)` a shape covers, sampled 16 × 16.
fn coverage(shape: Shape, x: i32, y: i32) -> f64 {
    let at = |origin: i32, i: u32| f64::from(origin) + (f64::from(i) + 0.5) / 16.0;
    let mut inside = 0;
    for j in 0..16 {
        for i in 0..16 {
            let (px, py) = (at(x, i), at(y, j));
            let hit = match shape {
                Shape::Rect { x0, y0, x1, y1 } => px >= x0 && px < x1 && py >= y0 && py < y1,
                Shape::Circle { cx, cy, radius } => (px - cx).hypot(py - cy) < radius,
            };
            inside += u32::from(hit);
        }
    }
    f64::from(inside) / 256.0
}

/// An image cut to a shape shows the shape itself, not the box around it:
/// its texel where the shape covers a pixel, nothing where it does not, and
/// a mixture by the part covered at the shape's edge.
#[test]
fn a_shaped_image_shows_its_shape_and_not_the_box_around_it() {
    let Some(mut e) = engine(W, H) else {
        return;
    };
    // One colour, far from the background in every channel.
    let texel: [u8; 4] = [250, 200, 150, 255];
    let desc = ImageDesc {
        width: 67,
        height: 45,
        kind: ImageKind::Color,
    };
    let id = e
        .create_image(desc, &texel.repeat(67 * 45))
        .expect("in order");
    let empty = draw(&mut e, &scene(vec![]));
    let circle = |cx, cy, radius| Shape::Circle { cx, cy, radius };
    for shape in [
        circle(90.0, 70.0, 10.0),
        circle(95.3, 68.6, 17.4),
        Shape::Rect {
            x0: 65.5,
            y0: 50.25,
            x1: 80.75,
            y1: 64.0,
        },
    ] {
        let item = ImageItem {
            shape: Some(shape),
            ..ImageItem::new(id, desc, (61, 47))
        };
        let got = draw(&mut e, &scene(vec![item.into()]));
        let (mut whole, mut none, mut edge) = (0, 0, 0);
        for y in 47..92 {
            for x in 61..128 {
                let covered = coverage(shape, x, y);
                let (got, below) = (pixel(&got, x, y), pixel(&empty, x, y));
                if covered == 1.0 {
                    whole += 1;
                } else if covered == 0.0 {
                    none += 1;
                } else {
                    edge += 1;
                }
                // Exact where no edge is near. At a rectangle's edge, coverage
                // and blend each round; a curve is flattened, which strays
                // from it by up to a quarter of a pixel.
                let slack = match shape {
                    // A curve may graze a pixel between the samples.
                    Shape::Circle { .. } if covered == 0.0 => 4.0,
                    Shape::Rect { .. } if covered == 0.0 || covered == 1.0 => 0.0,
                    Shape::Rect { .. } => 3.0,
                    Shape::Circle { cx, cy, radius } => {
                        let (dx, dy) = (f64::from(x) + 0.5 - cx, f64::from(y) + 0.5 - cy);
                        if dx.hypot(dy) < radius - 1.25 {
                            0.0
                        } else {
                            80.0
                        }
                    }
                };
                for c in 0..4 {
                    let (below, above) = (f64::from(below[c]), f64::from(texel[c]));
                    let expected = below + covered * (above - below);
                    assert!(
                        (f64::from(got[c]) - expected).abs() <= slack,
                        "({x}, {y}) channel {c} of {shape:?}: {} for {expected}",
                        got[c]
                    );
                }
            }
        }
        assert!(whole > 100 && none > 100 && edge > 20, "{shape:?}");
    }

    // The same in exact words, away from every tolerance.
    let item = ImageItem {
        shape: Some(circle(90.0, 70.0, 10.0)),
        ..ImageItem::new(id, desc, (61, 47))
    };
    let got = draw(&mut e, &scene(vec![item.into()]));
    assert_eq!(pixel(&got, 90, 70), texel, "the middle");
    assert_eq!(pixel(&got, 81, 61), pixel(&empty, 81, 61), "the corner");
}

/// What follows a shaped image in the list is not cut to its shape.
#[test]
fn a_shape_cuts_its_own_image_and_nothing_after_it() {
    let Some(mut e) = engine(W, H) else {
        return;
    };
    let photo = picture(67, 45, 6, Alpha::Opaque);
    let id = e.create_image(photo.0, &photo.1).expect("in order");
    let fill = SceneItem::Fill(Item {
        shape: Shape::Rect {
            x0: 200.0,
            y0: 150.0,
            x1: 230.0,
            y1: 170.0,
        },
        color: Color::rgb(1.0, 0.0, 0.0),
    });
    let later = ImageItem::new(id, photo.0, (150, 20));
    for shape in [
        Shape::Circle {
            cx: 90.3,
            cy: 70.8,
            radius: 12.0,
        },
        Shape::Rect {
            x0: 65.5,
            y0: 50.25,
            x1: 80.75,
            y1: 64.0,
        },
        Shape::Rect {
            x0: 65.0,
            y0: 50.0,
            x1: 80.0,
            y1: 64.0,
        },
        // Beside its image, which then draws nothing.
        Shape::Circle {
            cx: 300.0,
            cy: 200.0,
            radius: 5.0,
        },
    ] {
        let shaped = ImageItem {
            shape: Some(shape),
            ..ImageItem::new(id, photo.0, (61, 47))
        };
        let got = draw(&mut e, &scene(vec![shaped.into(), fill, later.into()]));
        for y in 150..170 {
            for x in 200..230 {
                assert_eq!(
                    pixel(&got, x, y),
                    [255, 0, 0, 255],
                    "({x}, {y}) of the fill after {shape:?}"
                );
            }
        }
        for (y, v) in (20..65).zip(0_usize..) {
            for (x, u) in (150..217).zip(0_usize..) {
                let at = (v * 67 + u) * 4;
                assert_eq!(
                    pixel(&got, x, y),
                    photo.1[at..at + 4],
                    "({x}, {y}) of the image after {shape:?}"
                );
            }
        }
    }
}

#[test]
fn an_empty_source_rectangle_draws_nothing() {
    let Some(mut pair) = Pair::new() else {
        return;
    };
    let photo = picture(67, 45, 1, Alpha::Opaque);
    let id = pair.create(&photo);
    let expected = pair.step("without", &without(), Damage::Full);
    for source in [
        TexelRect::new(0, 0, 0, 0),
        TexelRect::new(5, 5, 5, 40),
        TexelRect::new(5, 5, 60, 5),
        TexelRect::new(50, 5, 20, 40),
        TexelRect::new(500, 500, 500, 600),
    ] {
        for shape in [
            None,
            Some(Shape::Circle {
                cx: 80.0,
                cy: 60.0,
                radius: 30.0,
            }),
        ] {
            let item = ImageItem {
                source,
                shape,
                ..ImageItem::new(id, photo.0, (61, 47))
            };
            let got = pair.same("empty", &between(item), Damage::Full);
            pixels_match(&got, &expected, "images-empty").expect("draws nothing");
        }
    }
}

/// `Engine::resize` makes a renderer anew today; the images outlive it.
#[test]
fn images_are_kept_over_a_resize() {
    let Some(mut e) = engine(W, H) else {
        return;
    };
    let photo = picture(67, 45, 1, Alpha::Opaque);
    let old = e.create_image(photo.0, &photo.1).expect("in order");
    let released = e.create_image(photo.0, &photo.1).expect("in order");
    e.release_image(released).expect("held");
    draw(
        &mut e,
        &scene(vec![ImageItem::new(old, photo.0, (5, 5)).into()]),
    );

    let mut frames = FrameLoop::<2>::new();
    e.resize(&mut frames, 200, 150);
    let empty = draw(&mut e, &scene(vec![]));
    let item = ImageItem::new(old, photo.0, (20, 30));
    let got = draw(&mut e, &scene(vec![item.into()]));
    assert_eq!((got.width, got.height), (200, 150));
    assert_shows(&got, &item, &photo, &empty);

    // And can still be written, released and joined by others.
    let new = picture(67, 45, 2, Alpha::Opaque);
    e.write_image(old, &new.1).expect("held");
    let got = draw(&mut e, &scene(vec![item.into()]));
    assert_shows(&got, &item, &new, &empty);
    let other = e.create_image(photo.0, &photo.1).expect("in order");
    e.release_image(old).expect("held");
    let item = ImageItem::new(other, photo.0, (20, 30));
    let got = draw(&mut e, &scene(vec![item.into()]));
    assert_shows(&got, &item, &photo, &empty);
}

/// The interface's limits are wider than a renderer's may be: a long image
/// is drawn, or refused with an error, and never a panic.
#[test]
fn the_longest_image_is_drawn_or_refused() {
    let Some(mut e) = engine(W, H) else {
        return;
    };
    for (width, height) in [(8192, 2), (2, 8192), (5000, 3)] {
        let photo = picture(width, height, 1, Alpha::Opaque);
        let Ok(id) = e.create_image(photo.0, &photo.1) else {
            continue;
        };
        let empty = draw(&mut e, &scene(vec![]));
        let end = (W as i32 - width as i32, H as i32 - height as i32);
        for origin in [(0, 0), end] {
            let item = ImageItem::new(id, photo.0, origin);
            let got = draw(&mut e, &scene(vec![item.into()]));
            assert_shows(&got, &item, &photo, &empty);
        }
    }
}
