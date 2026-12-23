// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Image items without a picture (design/024, step i6): what is refused and
//! that the renderer never sees it, what an item damages, and the facts
//! about Vello the design names. The pictures are in `tests/images.rs`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use shapeland_damage::{Damage, PixelRect};
use shapeland_frameloop::FrameLoop;

use crate::gpu::{Gpu, GpuError};
use crate::renderer::{RenderTarget, Renderer, VelloRenderer};
use crate::{
    Color, Engine, ImageDesc, ImageError, ImageItem, ImageKind, ImageSupport, Item, MAX_IMAGE_M,
    MAX_IMAGE_ORIGIN, MAX_IMAGE_SIDE, MAX_IMAGE_TEXELS, Refusal, Scene, SceneError, SceneImageId,
    SceneItem, SceneSpec, Shape, TexelRect,
};

const PHOTO: SceneImageId = SceneImageId(3);
const GLYPH: SceneImageId = SceneImageId(8);
const ABSENT: SceneImageId = SceneImageId(5);
const PHOTO_DESC: ImageDesc = ImageDesc {
    width: 12,
    height: 9,
    kind: ImageKind::Color,
};
const GLYPH_DESC: ImageDesc = ImageDesc {
    width: 12,
    height: 9,
    kind: ImageKind::Coverage,
};
const INK: Color = Color::rgb(0.1, 0.2, 0.3);
const DISC: Shape = Shape::Circle {
    cx: 14.0,
    cy: 12.0,
    radius: 5.5,
};

fn desc_of(id: SceneImageId) -> Option<ImageDesc> {
    match id {
        PHOTO => Some(PHOTO_DESC),
        GLYPH => Some(GLYPH_DESC),
        _ => None,
    }
}

fn photo() -> ImageItem {
    ImageItem::new(PHOTO, PHOTO_DESC, (10, 7))
}

fn glyph() -> ImageItem {
    ImageItem {
        color: Some(INK),
        ..ImageItem::new(GLYPH, GLYPH_DESC, (10, 7))
    }
}

fn fill() -> Item {
    Item {
        shape: DISC,
        color: INK,
    }
}

/// The items a plain renderer can take.
fn plain_items() -> Vec<ImageItem> {
    vec![
        photo(),
        ImageItem {
            origin: (-MAX_IMAGE_ORIGIN, MAX_IMAGE_ORIGIN),
            ..photo()
        },
        ImageItem {
            source: TexelRect::new(3, 2, 7, 9),
            ..photo()
        },
        ImageItem {
            shape: Some(DISC),
            opaque: true,
            ..photo()
        },
    ]
}

/// The items only a scaled renderer can take.
fn scaled_items() -> Vec<ImageItem> {
    vec![
        ImageItem { m: 1, ..photo() },
        ImageItem {
            m: MAX_IMAGE_M,
            ..photo()
        },
        ImageItem {
            opacity: 0.999,
            ..photo()
        },
        ImageItem {
            opacity: 0.0,
            ..photo()
        },
        glyph(),
        ImageItem {
            m: 2,
            opacity: 0.5,
            ..glyph()
        },
    ]
}

/// The items no renderer can take, each with its one fault.
fn faulty_items() -> Vec<(ImageItem, Refusal)> {
    let source = |u0, v0, u1, v1| ImageItem {
        source: TexelRect::new(u0, v0, u1, v1),
        ..photo()
    };
    let origin = |x, y| ImageItem {
        origin: (x, y),
        ..photo()
    };
    let opacity = |opacity| ImageItem { opacity, ..photo() };
    vec![
        (
            ImageItem {
                image: ABSENT,
                ..photo()
            },
            Refusal::UnknownImage(ABSENT),
        ),
        (source(0, 0, 13, 9), Refusal::SourceOutsideImage),
        (source(0, 0, 12, 10), Refusal::SourceOutsideImage),
        (source(12, 0, u32::MAX, 9), Refusal::SourceOutsideImage),
        (
            ImageItem {
                m: MAX_IMAGE_M + 1,
                ..photo()
            },
            Refusal::Enlargement(MAX_IMAGE_M + 1),
        ),
        (
            ImageItem {
                m: u8::MAX,
                ..photo()
            },
            Refusal::Enlargement(u8::MAX),
        ),
        (origin(MAX_IMAGE_ORIGIN + 1, 0), Refusal::Origin),
        (origin(0, -MAX_IMAGE_ORIGIN - 1), Refusal::Origin),
        (origin(i32::MIN, 0), Refusal::Origin),
        (opacity(1.001), Refusal::Opacity),
        (opacity(-0.001), Refusal::Opacity),
        (opacity(f32::NAN), Refusal::Opacity),
        (
            ImageItem {
                color: Some(INK),
                ..photo()
            },
            Refusal::Color,
        ),
        (
            ImageItem {
                color: None,
                ..glyph()
            },
            Refusal::Color,
        ),
    ]
}

fn scene_of(items: &[ImageItem]) -> Scene {
    Scene {
        background: INK,
        items: items.iter().map(|&item| item.into()).collect(),
    }
}

const ALL_SUPPORT: [ImageSupport; 3] = [
    ImageSupport::None,
    ImageSupport::Plain,
    ImageSupport::Scaled,
];

// ---- What is refused, without a renderer ----

#[test]
fn support_words_are_in_order() {
    assert!(ImageSupport::None < ImageSupport::Plain);
    assert!(ImageSupport::Plain < ImageSupport::Scaled);
}

#[test]
#[ignore = "i6"]
fn an_item_needs_the_least_word_that_draws_it() {
    for item in plain_items() {
        assert_eq!(
            item.needs(ImageKind::Color),
            ImageSupport::Plain,
            "{item:?}"
        );
    }
    for item in scaled_items() {
        let kind = desc_of(item.image).expect("held").kind;
        assert_eq!(item.needs(kind), ImageSupport::Scaled, "{item:?}");
    }
    // The kind and the colour each count alone.
    let colorless = ImageItem {
        color: None,
        ..glyph()
    };
    assert_eq!(colorless.needs(ImageKind::Coverage), ImageSupport::Scaled);
    let colored = ImageItem {
        color: Some(INK),
        ..photo()
    };
    assert_eq!(colored.needs(ImageKind::Color), ImageSupport::Scaled);
}

#[test]
#[ignore = "i6"]
fn check_takes_what_the_word_covers_and_refuses_the_rest() {
    let cases = plain_items()
        .into_iter()
        .map(|item| (item, ImageSupport::Plain))
        .chain(
            scaled_items()
                .into_iter()
                .map(|item| (item, ImageSupport::Scaled)),
        );
    for (item, needs) in cases {
        for support in ALL_SUPPORT {
            let expected = if needs <= support {
                Ok(())
            } else {
                Err(SceneError {
                    item: 0,
                    refusal: Refusal::Unsupported { needs, support },
                })
            };
            let got = scene_of(&[item]).check(support, desc_of);
            assert_eq!(got, expected, "{item:?} on {support:?}");
        }
    }
}

#[test]
#[ignore = "i6"]
fn check_refuses_a_faulty_item_on_every_renderer() {
    for (item, refusal) in faulty_items() {
        for support in ALL_SUPPORT {
            assert_eq!(
                scene_of(&[item]).check(support, desc_of),
                Err(SceneError { item: 0, refusal }),
                "{item:?} on {support:?}"
            );
        }
    }
}

#[test]
#[ignore = "i6"]
fn check_names_the_first_item_refused_and_passes_fills() {
    let mut scene = scene_of(&[photo(), glyph(), ImageItem { m: 9, ..photo() }]);
    scene.items.insert(0, fill().into());
    let error = |item, refusal| Err(SceneError { item, refusal });
    let unsupported = |needs, support| Refusal::Unsupported { needs, support };
    use ImageSupport::{None, Plain, Scaled};
    assert_eq!(
        scene.check(None, desc_of),
        error(1, unsupported(Plain, None))
    );
    assert_eq!(
        scene.check(Plain, desc_of),
        error(2, unsupported(Scaled, Plain))
    );
    assert_eq!(
        scene.check(Scaled, desc_of),
        error(3, Refusal::Enlargement(9))
    );
    scene.items.truncate(1);
    assert_eq!(scene.check(None, desc_of), Ok(()));
}

/// An empty source is in order wherever it lies, but the other checks hold.
#[test]
#[ignore = "i6"]
fn check_takes_an_empty_source_rectangle() {
    let empty = |u0, v0, u1, v1| ImageItem {
        source: TexelRect::new(u0, v0, u1, v1),
        ..photo()
    };
    for item in [
        empty(0, 0, 0, 0),
        empty(4, 4, 4, 9),
        empty(7, 4, 5, 9),
        empty(40, 40, 40, 50),
    ] {
        assert_eq!(
            scene_of(&[item]).check(ImageSupport::Plain, desc_of),
            Ok(()),
            "{item:?}"
        );
        let absent = ImageItem {
            image: ABSENT,
            ..item
        };
        assert_eq!(
            scene_of(&[absent]).check(ImageSupport::Plain, desc_of),
            Err(SceneError {
                item: 0,
                refusal: Refusal::UnknownImage(ABSENT)
            })
        );
    }
}

// ---- What an item damages ----

/// Whether some one rect of `damage` holds each pixel of `r`.
fn covers(damage: &Damage, r: PixelRect) -> bool {
    let Damage::Rects(list) = damage else {
        return true;
    };
    (r.y0..r.y1).all(|y| {
        (r.x0..r.x1).all(|x| {
            let pixel = PixelRect::new(x, y, x + 1, y + 1);
            list.as_slice().iter().any(|d| d.contains(pixel))
        })
    })
}

#[test]
#[ignore = "i6"]
fn bounds_are_the_footprint() {
    assert_eq!(photo().bounds(), PixelRect::new(10, 7, 22, 16));
    let cut = ImageItem {
        source: TexelRect::new(3, 2, 7, 9),
        origin: (-5, -6),
        ..photo()
    };
    assert_eq!(cut.bounds(), PixelRect::new(-5, -6, -1, 1));
    assert_eq!(
        ImageItem { m: 3, ..cut }.bounds(),
        PixelRect::new(-5, -6, 27, 50)
    );
}

#[test]
#[ignore = "i6"]
fn bounds_with_a_shape_hold_its_pixels_inside_the_footprint() {
    // The disc spans x 8.5 to 19.5 and y 6.5 to 17.5.
    let item = ImageItem {
        shape: Some(DISC),
        ..photo()
    };
    let bounds = item.bounds();
    assert!(
        photo().bounds().contains(bounds),
        "{bounds:?} leaves the footprint"
    );
    assert!(bounds.contains(PixelRect::new(10, 7, 20, 16)), "{bounds:?}");
    assert!(
        bounds.x1 < 22,
        "{bounds:?} is the footprint, not cut to the shape"
    );

    let rect = Shape::Rect {
        x0: 12.25,
        y0: 9.75,
        x1: 14.5,
        y1: 11.25,
    };
    let bounds = ImageItem {
        shape: Some(rect),
        ..photo()
    }
    .bounds();
    assert!(
        bounds.contains(PixelRect::new(11, 8, 16, 13)),
        "rounded outward, and a pixel more: {bounds:?}"
    );
    assert!(
        PixelRect::new(10, 7, 17, 14).contains(bounds),
        "too wide: {bounds:?}"
    );

    let elsewhere = Shape::Rect {
        x0: 100.0,
        y0: 100.0,
        x1: 120.0,
        y1: 120.0,
    };
    let item = ImageItem {
        shape: Some(elsewhere),
        ..photo()
    };
    assert!(item.bounds().is_empty());
}

#[test]
#[ignore = "i6"]
fn bounds_of_an_extreme_item_do_not_panic() {
    let widest = ImageItem {
        source: TexelRect::new(0, 0, MAX_IMAGE_SIDE, MAX_IMAGE_SIDE),
        origin: (MAX_IMAGE_ORIGIN, -MAX_IMAGE_ORIGIN),
        m: MAX_IMAGE_M,
        ..photo()
    };
    let side = 1 << 21;
    let at = MAX_IMAGE_ORIGIN;
    assert_eq!(
        widest.bounds(),
        PixelRect::new(at, -at, at + side, -at + side)
    );
    let refused = ImageItem {
        source: TexelRect::new(0, 0, u32::MAX, u32::MAX),
        origin: (i32::MAX - 1, i32::MIN),
        m: u8::MAX,
        ..photo()
    };
    let bounds = refused.bounds();
    assert_eq!((bounds.x0, bounds.x1), (i32::MAX - 1, i32::MAX));
    assert_eq!((bounds.y0, bounds.y1), (i32::MIN, i32::MAX));
}

#[test]
#[ignore = "i6"]
fn damage_covers_the_old_and_the_new_place() {
    let old = photo();
    let near = ImageItem {
        origin: (13, 9),
        ..old
    };
    let far = ImageItem {
        origin: (200, 90),
        ..old
    };
    for new in [near, far] {
        let damage = ImageItem::damage(Some(&old), Some(&new));
        assert!(covers(&damage, old.bounds()), "old place: {damage:?}");
        assert!(covers(&damage, new.bounds()), "new place: {damage:?}");
    }
    let screen = PixelRect::new(-1000, -1000, 1000, 1000);
    let damage = ImageItem::damage(Some(&old), Some(&far));
    assert_eq!(
        damage.area_within(screen),
        old.bounds().area() + far.bounds().area(),
        "nothing between two places apart"
    );
}

#[test]
#[ignore = "i6"]
fn damage_of_adding_removing_and_rewriting_is_the_items_place() {
    let item = photo();
    let screen = PixelRect::new(-1000, -1000, 1000, 1000);
    for (what, damage) in [
        ("added", ImageItem::damage(None, Some(&item))),
        ("removed", ImageItem::damage(Some(&item), None)),
        ("rewritten", ImageItem::damage(Some(&item), Some(&item))),
    ] {
        assert!(covers(&damage, item.bounds()), "{what}: {damage:?}");
        assert_eq!(damage.area_within(screen), item.bounds().area(), "{what}");
    }
    assert!(ImageItem::damage(None, None).is_empty());
}

#[test]
#[ignore = "i6"]
fn an_empty_source_rectangle_damages_nothing() {
    for source in [
        TexelRect::new(4, 4, 4, 9),
        TexelRect::new(4, 4, 9, 4),
        TexelRect::new(9, 0, 4, 9),
    ] {
        for shape in [None, Some(DISC)] {
            let empty = ImageItem {
                source,
                shape,
                ..photo()
            };
            assert!(empty.bounds().is_empty(), "{empty:?}");
            assert!(ImageItem::damage(None, Some(&empty)).is_empty());
            assert_eq!(
                ImageItem::damage(Some(&photo()), Some(&empty)),
                ImageItem::damage(Some(&photo()), None)
            );
        }
    }
}

// ---- What the renderer sees ----

#[derive(Default)]
struct Log {
    renders: RefCell<Vec<Scene>>,
    puts: RefCell<Vec<(SceneImageId, ImageDesc, Vec<u8>)>>,
    drops: RefCell<Vec<SceneImageId>>,
    /// While set, the renderer has no room for any image.
    no_room: Cell<bool>,
}

/// A renderer that draws nothing and writes down what it is given.
struct Recorder {
    support: ImageSupport,
    log: Rc<Log>,
}

impl Renderer for Recorder {
    fn render(&mut self, scene: &Scene, _: &mut RenderTarget<'_>, _: &Damage) {
        self.log.renders.borrow_mut().push(scene.clone());
    }

    fn resize(&mut self, _: &Gpu, _: u32, _: u32) {}

    fn image_support(&self) -> ImageSupport {
        self.support
    }

    fn put_image(
        &mut self,
        _: &Gpu,
        id: SceneImageId,
        desc: ImageDesc,
        bytes: &[u8],
    ) -> Result<(), ImageError> {
        if self.log.no_room.get() {
            return Err(ImageError::Size {
                width: desc.width,
                height: desc.height,
            });
        }
        self.log.puts.borrow_mut().push((id, desc, bytes.to_vec()));
        Ok(())
    }

    fn drop_image(&mut self, _: &Gpu, id: SceneImageId) {
        self.log.drops.borrow_mut().push(id);
    }
}

/// A renderer that knows nothing of images: the methods it had before them.
struct FillsOnly;

impl Renderer for FillsOnly {
    fn render(&mut self, _: &Scene, _: &mut RenderTarget<'_>, _: &Damage) {}
    fn resize(&mut self, _: &Gpu, _: u32, _: u32) {}
}

/// A GPU, or `None` (loudly) when the machine has none.
fn gpu() -> Option<Gpu> {
    match Gpu::headless() {
        Ok(gpu) => Some(gpu),
        Err(GpuError::NoAdapter) => {
            eprintln!("SKIPPED: no usable GPU adapter; GPU test not run");
            None
        }
        Err(e) => panic!("GPU setup failed for a reason other than a missing adapter: {e}"),
    }
}

fn engine_with(renderer: Box<dyn Renderer>) -> Option<Engine> {
    let format = wgpu::TextureFormat::Rgba8Unorm;
    Some(Engine::with_renderer(gpu()?, renderer, format, 64, 48))
}

fn recorder(support: ImageSupport) -> Option<(Engine, Rc<Log>)> {
    let log = Rc::new(Log::default());
    let renderer = Recorder {
        support,
        log: log.clone(),
    };
    Some((engine_with(Box::new(renderer))?, log))
}

fn bytes_of(desc: ImageDesc) -> Vec<u8> {
    vec![255; desc.width as usize * desc.height as usize * desc.kind.texel_bytes()]
}

/// What a renderer lacks is said by its word, never asked of it: one that
/// implements no image method still draws fills, through today's
/// `run_frame`.
#[test]
fn a_renderer_without_image_methods_is_complete() {
    let Some(mut engine) = engine_with(Box::new(FillsOnly)) else {
        return;
    };
    assert_eq!(engine.image_support(), ImageSupport::None);
    let spec = SceneSpec {
        background: INK,
        items: vec![fill()],
    };
    engine.run_frame(&mut FrameLoop::new(), &spec, Damage::Full);
    assert_eq!(engine.counters().frames, 1);

    let gpu = gpu().expect("there was one");
    assert_eq!(
        FillsOnly.put_image(&gpu, PHOTO, PHOTO_DESC, &bytes_of(PHOTO_DESC)),
        Err(ImageError::Unsupported {
            kind: ImageKind::Color,
            support: ImageSupport::None
        })
    );
}

/// `run_frame`'s fills reach the renderer as they are, in order.
#[test]
fn run_frame_passes_its_fills_on() {
    let Some((mut engine, log)) = recorder(ImageSupport::None) else {
        return;
    };
    let other = Item {
        color: Color::rgb(0.9, 0.0, 0.0),
        ..fill()
    };
    let spec = SceneSpec {
        background: INK,
        items: vec![fill(), other],
    };
    engine.run_frame(&mut FrameLoop::new(), &spec, Damage::Full);
    let expected = Scene {
        background: INK,
        items: vec![SceneItem::Fill(fill()), SceneItem::Fill(other)],
    };
    assert_eq!(*log.renders.borrow(), [expected]);
}

#[test]
#[ignore = "i6"]
fn a_refused_scene_never_reaches_the_renderer() {
    for support in [ImageSupport::Plain, ImageSupport::Scaled] {
        let Some((mut engine, log)) = recorder(support) else {
            return;
        };
        let photo_id = engine
            .create_image(PHOTO_DESC, &bytes_of(PHOTO_DESC))
            .expect("a colour image");
        // A plain renderer holds no coverage image, so an item cannot name
        // one: `coverage_images_are_refused_at_creation`.
        let glyph_id = match support {
            ImageSupport::Scaled => Some(
                engine
                    .create_image(GLYPH_DESC, &bytes_of(GLYPH_DESC))
                    .expect("a coverage image"),
            ),
            _ => None,
        };
        let renamed = |item: ImageItem| match item.image {
            PHOTO => Some(ImageItem {
                image: photo_id,
                ..item
            }),
            GLYPH => glyph_id.map(|image| ImageItem { image, ..item }),
            _ => None,
        };
        let mut fl = FrameLoop::<2>::new();
        let good = scene_of(&[renamed(photo()).expect("held")]);
        engine
            .run_scene(&mut fl, &good, Damage::Full)
            .expect("a plain item");

        let mut refused: Vec<(ImageItem, Refusal)> = faulty_items();
        if support == ImageSupport::Plain {
            let needs = ImageSupport::Scaled;
            refused.extend(
                scaled_items()
                    .into_iter()
                    .map(|item| (item, Refusal::Unsupported { needs, support })),
            );
        }
        let counters = format!("{:?}", engine.counters());
        let mut tried = 0;
        for (item, refusal) in refused {
            let Some(item) = renamed(item) else {
                continue;
            };
            // Behind a good item, so that the whole scene is seen to stop.
            let scene = scene_of(&[good_item(&good), item]);
            let got = engine.run_scene(&mut fl, &scene, Damage::Full);
            assert_eq!(
                got.map(|_| ()),
                Err(SceneError { item: 1, refusal }),
                "{item:?}"
            );
            tried += 1;
        }
        assert!(tried >= 10, "{tried} items tried");
        assert_eq!(log.renders.borrow().len(), 1, "a refused scene was drawn");
        assert_eq!(fl.frames_produced(), 1, "the loop advanced");
        assert_eq!(format!("{:?}", engine.counters()), counters);

        // The next good scene goes through, unchanged.
        engine
            .run_scene(&mut fl, &good, Damage::Full)
            .expect("still a plain item");
        assert_eq!(*log.renders.borrow(), [good.clone(), good]);
    }
}

fn good_item(scene: &Scene) -> ImageItem {
    match scene.items[0] {
        SceneItem::Image(item) => item,
        SceneItem::Fill(_) => unreachable!("an image item"),
    }
}

/// On a renderer that can do it, an item arrives with every field as given.
#[test]
#[ignore = "i6"]
fn a_scaled_renderer_gets_each_item_unchanged() {
    let Some((mut engine, log)) = recorder(ImageSupport::Scaled) else {
        return;
    };
    let photo_id = engine
        .create_image(PHOTO_DESC, &bytes_of(PHOTO_DESC))
        .expect("a colour image");
    let glyph_id = engine
        .create_image(GLYPH_DESC, &bytes_of(GLYPH_DESC))
        .expect("a coverage image");
    let mut items = plain_items();
    items.extend(scaled_items());
    for item in &mut items {
        item.image = if item.image == PHOTO {
            photo_id
        } else {
            glyph_id
        };
    }
    let mut scene = scene_of(&items);
    scene.items.insert(2, fill().into());
    engine
        .run_scene(&mut FrameLoop::new(), &scene, Damage::Full)
        .expect("all within the word");
    assert_eq!(*log.renders.borrow(), [scene]);
}

#[test]
#[ignore = "i6"]
fn coverage_images_are_refused_at_creation() {
    use ImageKind::{Color, Coverage};
    use ImageSupport::{None, Plain, Scaled};
    for (support, kind, taken) in [
        (None, Color, false),
        (None, Coverage, false),
        (Plain, Color, true),
        (Plain, Coverage, false),
        (Scaled, Color, true),
        (Scaled, Coverage, true),
    ] {
        let Some((mut engine, log)) = recorder(support) else {
            return;
        };
        let desc = ImageDesc { kind, ..PHOTO_DESC };
        let got = engine.create_image(desc, &bytes_of(desc));
        if taken {
            assert!(got.is_ok(), "{kind:?} on {support:?}: {got:?}");
            assert_eq!(log.puts.borrow().len(), 1);
        } else {
            assert_eq!(got, Err(ImageError::Unsupported { kind, support }));
            assert!(log.puts.borrow().is_empty(), "the renderer was asked");
        }
    }
}

#[test]
#[ignore = "i6"]
fn a_faulty_image_never_reaches_the_renderer() {
    let Some((mut engine, log)) = recorder(ImageSupport::Scaled) else {
        return;
    };
    // The bytes are not looked at before the size, so none are made here.
    for (width, height) in [
        (0, 4),
        (4, 0),
        (MAX_IMAGE_SIDE + 1, 1),
        (1, MAX_IMAGE_SIDE + 1),
        (MAX_IMAGE_SIDE, MAX_IMAGE_TEXELS / MAX_IMAGE_SIDE + 1),
        (u32::MAX, u32::MAX),
    ] {
        let desc = ImageDesc {
            width,
            height,
            kind: ImageKind::Color,
        };
        assert_eq!(
            engine.create_image(desc, &[]),
            Err(ImageError::Size { width, height })
        );
    }
    for desc in [PHOTO_DESC, GLYPH_DESC] {
        let expected = bytes_of(desc).len();
        for got in [0, expected - 1, expected + 1] {
            assert_eq!(
                engine.create_image(desc, &vec![0; got]),
                Err(ImageError::Bytes { expected, got })
            );
        }
    }
    assert!(log.puts.borrow().is_empty());

    let id = engine
        .create_image(PHOTO_DESC, &bytes_of(PHOTO_DESC))
        .expect("in order");
    let expected = bytes_of(PHOTO_DESC).len();
    assert_eq!(
        engine.write_image(id, &[0; 7]),
        Err(ImageError::Bytes { expected, got: 7 })
    );
    assert_eq!(log.puts.borrow().len(), 1, "the refused write arrived");
}

#[test]
#[ignore = "i6"]
fn an_image_is_put_written_and_released_by_one_id() {
    let Some((mut engine, log)) = recorder(ImageSupport::Plain) else {
        return;
    };
    let first = bytes_of(PHOTO_DESC);
    let second = vec![0; first.len()];
    let id = engine.create_image(PHOTO_DESC, &first).expect("in order");
    engine.write_image(id, &second).expect("held");
    assert_eq!(
        *log.puts.borrow(),
        [(id, PHOTO_DESC, first.clone()), (id, PHOTO_DESC, second)]
    );

    engine.release_image(id).expect("held");
    assert_eq!(*log.drops.borrow(), [id]);
    assert_eq!(engine.release_image(id), Err(ImageError::Unknown(id)));
    assert_eq!(engine.write_image(id, &first), Err(ImageError::Unknown(id)));
    let scene = scene_of(&[ImageItem::new(id, PHOTO_DESC, (0, 0))]);
    let mut fl = FrameLoop::<2>::new();
    assert_eq!(
        engine.run_scene(&mut fl, &scene, Damage::Full).map(|_| ()),
        Err(SceneError {
            item: 0,
            refusal: Refusal::UnknownImage(id)
        })
    );
    assert_eq!(log.drops.borrow().len(), 1);
    assert_eq!(log.puts.borrow().len(), 2);
    assert!(log.renders.borrow().is_empty());

    let next = engine.create_image(PHOTO_DESC, &first).expect("in order");
    assert_ne!(next, id, "an id is never given out again");
}

/// A renderer without room refuses: a new image is then not held, and an
/// old one keeps its texels and can still be drawn.
#[test]
#[ignore = "i6"]
fn a_renderer_without_room_leaves_the_images_as_they_were() {
    let Some((mut engine, log)) = recorder(ImageSupport::Plain) else {
        return;
    };
    let bytes = bytes_of(PHOTO_DESC);
    let id = engine.create_image(PHOTO_DESC, &bytes).expect("in order");
    let no_room = ImageError::Size {
        width: PHOTO_DESC.width,
        height: PHOTO_DESC.height,
    };
    log.no_room.set(true);
    assert_eq!(engine.create_image(PHOTO_DESC, &bytes), Err(no_room));
    assert_eq!(engine.write_image(id, &bytes), Err(no_room));
    let scene = scene_of(&[ImageItem::new(id, PHOTO_DESC, (0, 0))]);
    engine
        .run_scene(&mut FrameLoop::new(), &scene, Damage::Full)
        .expect("still held");
}

// ---- Vello ----

/// A window's surface is often BGRA; the image's bytes are RGBA on both.
#[test]
#[ignore = "i6"]
fn an_image_keeps_its_channels_on_a_bgra_target() {
    let Some(gpu) = gpu() else {
        return;
    };
    let format = wgpu::TextureFormat::Bgra8Unorm;
    let renderer = Box::new(VelloRenderer::new(&gpu, format, 64, 48));
    let mut engine = Engine::with_renderer(gpu, renderer, format, 64, 48);
    let texel = [200, 100, 50, 255];
    let id = engine
        .create_image(PHOTO_DESC, &texel.repeat(12 * 9))
        .expect("in order");
    let scene = scene_of(&[ImageItem::new(id, PHOTO_DESC, (10, 7))]);
    let report = engine
        .run_scene(&mut FrameLoop::new(), &scene, Damage::Full)
        .expect("a plain item");
    let got = engine.read_image(report.current);
    assert!(got.bgra);
    let got = got.to_rgba();
    let at = (8 * 64 + 11) * 4;
    assert_eq!(got.data[at..at + 4], texel);
}

/// Vello, as the design read it (section 8). If one of these fails after a
/// change of the Vello revision, what Vello reports may change with it.
mod vello_facts {
    use vello_common::encode::{EncodeExt, EncodedPaint};
    use vello_common::kurbo::Affine;
    use vello_common::paint::{Image, ImageId, ImageSource};
    use vello_common::peniko::{Extend, ImageQuality, ImageSampler};

    fn encode(alpha: f32, transform: Affine) -> ImageQuality {
        let image = Image {
            image: ImageSource::opaque_id(ImageId::new(0)),
            sampler: ImageSampler {
                x_extend: Extend::Pad,
                y_extend: Extend::Pad,
                quality: ImageQuality::Medium,
                alpha,
            },
        };
        let mut paints = Vec::new();
        image.encode_into(&mut paints, transform, None);
        match &paints[0] {
            EncodedPaint::Image(image) => image.sampler.quality,
            other => panic!("not an image: {other:?}"),
        }
    }

    /// Why it is plain and not scaled, and why the engine refuses first.
    #[test]
    #[should_panic(expected = "Applying opacity to image commands")]
    fn vello_panics_on_an_image_with_an_opacity() {
        encode(0.5, Affine::IDENTITY);
    }

    /// Why a plain item shows its texels and no mixture of them.
    #[test]
    fn vello_reads_one_texel_at_a_whole_pixel_offset() {
        let whole = Affine::translate((-7.0, 12.0));
        assert_eq!(encode(1.0, whole), ImageQuality::Low);
        let half = Affine::translate((0.5, 0.0));
        assert_eq!(encode(1.0, half), ImageQuality::Medium);
    }
}

/// CLAUDE.md: nothing outside the renderer may depend on Vello's types.
/// Only the adapter's file names them, and none of its public lines does.
#[test]
fn no_vello_type_leaves_the_crate() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = 0;
    for entry in std::fs::read_dir(src).expect("the sources") {
        let path = entry.expect("an entry").path();
        let name = path.file_name().expect("a name").to_string_lossy();
        if name == "image_tests.rs" {
            continue;
        }
        files += 1;
        let text = std::fs::read_to_string(&path).expect("a source file");
        for line in text.lines().map(str::trim_start) {
            let names_vello = line.contains("vello_common") || line.contains("vello_hybrid");
            if line.starts_with("//") || !names_vello {
                continue;
            }
            assert!(name == "renderer.rs", "{name}: {line}");
            assert!(!line.starts_with("pub "), "{name}: {line}");
        }
    }
    assert!(files >= 7, "{files} files read");
}
