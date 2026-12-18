// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! From a view to a frame (design/013, "From a view to a frame"), macOS
//! only (it needs the renderers' crates): a scene loaded by the corpus
//! loader and anchored ([`load_scene`]), a multi-app scene anchored
//! ([`multiapp_scene`]), the frame builder ([`build_frame`]), generic
//! over the renderer so that tests draw the same frame with `cpu`,
//! `simd` and `metal` without a window, and the renderer the demo holds
//! with its rasters ([`Stage`]): a switch drops the old renderer with its
//! rasters, and `cpu` and `simd` draw into a [`Target`]
//! ([`Stage::draw_into`]).
//!
//! Each fill is prepared with M = L and its path, already relative to
//! its anchor, shifted by L⁻¹·f; each instance is placed at offset d.
//! A raster is kept per (fill, L, f) compared bit for bit, so a move
//! frame prepares nothing; a raster no longer used is returned to the
//! caller, which releases it after the new frame is issued. A multi-app
//! instance clips to its window rectangle mapped by the view and rounded
//! ([`window_clip`]); a bench-scene instance to the whole surface.
//!
//! The demo's frames ([`build_frame_guarded`], [`Stage`]) add design/013's
//! guard rectangle G ([`Guard`]), kept in the [`RasterCache`]: a fill
//! whose transformed control-point box misses G is culled (no raster, no
//! instance), an oversized fill meeting G is clipped to it on the CPU
//! ([`super::clip`]) and placed at G's origin O, every other fill is
//! prepared whole. [`build_frame`] alone does neither: every fill is
//! prepared as specified, and one R17 refuses is an error.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::hash::{BuildHasherDefault, Hasher};

use spinext_core::{
    Color, Fill, Frame, Group, GroupClip, Instance, PreparedFill, RasterId, Rect, Renderer,
    SurfaceSize, Target, TileSize, Transform,
};
use spinext_cpu::CpuRenderer;
use spinext_metal::renderer::MetalRenderer;
use spinext_metal::renderer::testing::Hooks;
use spinext_simd::SimdRenderer;
use spinext_testkit::corpus::{self, ClipPaths};
use spinext_testkit::multiapp::{Config, Granularity, MultiApp};
use spinext_testkit::scene::{FillId, SceneDesc, anchor_fills, from_corpus, map_points};

use super::clip::{self, OVERSIZED_PX, Region};
use super::scenes::{Home, MultiAppKind, stroke_tolerance};
use super::view::{FrameKind, Guard, RendererKind, View, frame_kind, map_clip, place};

/// What a scene's instances clip to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clips {
    /// The whole surface (the bench scenes).
    Surface,
    /// Each instance's own rectangle, a window's at the home view, mapped
    /// by the view ([`window_clip`]): the multi-app scenes.
    Windows,
}

/// A scene as the demo draws it: the corpus loader's fills, each
/// anchored, with its home rectangle.
#[derive(Clone, Debug)]
pub struct DemoScene {
    /// The scene's name.
    pub name: String,
    /// The fills (paths relative to their anchors, identity transforms)
    /// and the frame naming them, as `from_corpus` makes it.
    pub desc: SceneDesc,
    /// Each fill's anchor a, scene units.
    pub anchors: BTreeMap<FillId, [f64; 2]>,
    /// The home rectangle (x0, y0, x1, y1), scene units.
    pub home: [f64; 4],
    /// The stroke outlines' level ([`super::scenes::stroke_level`]); 0
    /// for a scene without strokes to remake.
    pub level: i32,
    /// What its instances clip to.
    pub clips: Clips,
    /// The background the window draws it on.
    pub background: Color,
}

/// Loads the SVG document `text` as the scene `name`: the corpus loader
/// with strokes outlined at `level`'s tolerance and `clip-path`s mapped
/// where exact, `from_corpus`, then every fill anchored.
pub fn load_scene(name: &str, text: &str, home: Home, level: i32) -> Result<DemoScene, String> {
    let scene =
        corpus::load_svg_str_with_tolerance(text, None, ClipPaths::Map, stroke_tolerance(level))
            .map_err(|e| format!("scene {name}: {e}"))?;
    let mut desc = from_corpus(&scene);
    let anchors = anchor_fills(&mut desc)
        .into_iter()
        .map(|(id, a)| (id, [a.x, a.y]))
        .collect();
    let home = match home {
        Home::SceneSize => [0.0, 0.0, f64::from(scene.width), f64::from(scene.height)],
        Home::Rect(r) => r,
    };
    Ok(DemoScene {
        name: name.to_string(),
        desc,
        anchors,
        home,
        level,
        clips: Clips::Surface,
        background: Color::WHITE,
    })
}

/// The multi-app scene of `kind` on a surface of `size`, as the stage
/// blocks build it (`workloads/stages.rs` `multiapp`: synthetic glyphs,
/// square windows, no file), every fill anchored; its home rectangle is
/// the surface, so its home view is the identity, and its instances clip
/// to their windows ([`Clips::Windows`]).
pub fn multiapp_scene(
    name: &str,
    kind: MultiAppKind,
    size: SurfaceSize,
) -> Result<DemoScene, String> {
    let granularity = match kind {
        MultiAppKind::Glyph => Granularity::Glyph,
        MultiAppKind::Line => Granularity::Line,
        MultiAppKind::Paragraph => Granularity::Paragraph,
    };
    let mut app = MultiApp::new(Config {
        size,
        granularity,
        ..Config::default()
    })
    .map_err(|e| format!("scene {name}: {e:?}"))?;
    let mut desc = app.scene().0;
    let anchors = anchor_fills(&mut desc)
        .into_iter()
        .map(|(id, a)| (id, [a.x, a.y]))
        .collect();
    let background = desc.frame.background;
    Ok(DemoScene {
        name: name.to_string(),
        desc,
        anchors,
        home: [0.0, 0.0, f64::from(size.width), f64::from(size.height)],
        level: 0,
        clips: Clips::Windows,
        background,
    })
}

/// A multi-app instance's clip `clip` (its window's rectangle at the home
/// view) under `view` on a surface of `size`: [`map_clip`], each edge
/// then clamped to the surface (which leaves the pixels it covers there
/// unchanged and keeps it within R7's range). `None` for a view with a
/// rotation or a shear, which a multi-app scene refuses.
pub fn window_clip(view: &View, clip: Rect, size: SurfaceSize) -> Option<Rect> {
    let r = map_clip(view, [clip.x0, clip.y0, clip.x1, clip.y1].map(i64::from))?;
    let (w, h) = (i64::from(size.width), i64::from(size.height));
    let c = |v: i64, hi: i64| v.clamp(0, hi) as i32;
    Some(Rect::new(c(r[0], w), c(r[1], h), c(r[2], w), c(r[3], h)))
}

/// A raster's key: its fill, L and phase, bit for bit, and for a clipped
/// fill its offset from G's origin, d − O (which with L and the phase
/// fixes the clipped polygon, G being the same shape around O always).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Key {
    fill: FillId,
    l: [u64; 4],
    phase: [u64; 2],
    clip: Option<[i64; 2]>,
}

/// The hasher of the builder's maps: FxHash's word step (a rotate, an
/// xor and a multiply per 8 bytes) with a final rotate that brings the
/// product's well-mixed high bits down to the bits a table indexes by.
/// Much cheaper than the standard library's SipHash on a 72-byte [`Key`];
/// no defence against chosen keys, which these are not (the demo's own
/// fills, L and phases).
#[derive(Clone, Copy, Debug, Default)]
struct WordHasher(u64);

impl WordHasher {
    #[inline]
    fn add(&mut self, w: u64) {
        self.0 = (self.0.rotate_left(5) ^ w).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Hasher for WordHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for w in words {
            self.add(u64::from_le_bytes(*w));
        }
        if !rest.is_empty() {
            let mut b = [0u8; 8];
            b[..rest.len()].copy_from_slice(rest);
            self.add(u64::from_le_bytes(b));
        }
    }

    #[inline]
    fn write_u8(&mut self, v: u8) {
        self.add(u64::from(v));
    }

    #[inline]
    fn write_u32(&mut self, v: u32) {
        self.add(u64::from(v));
    }

    #[inline]
    fn write_u64(&mut self, v: u64) {
        self.add(v);
    }

    #[inline]
    fn write_usize(&mut self, v: usize) {
        self.add(v as u64);
    }

    #[inline]
    fn finish(&self) -> u64 {
        self.0.rotate_left(26)
    }
}

/// A map hashed by [`WordHasher`].
type WordMap<K, V> = HashMap<K, V, BuildHasherDefault<WordHasher>>;

/// A raster the cache holds: its id, and for a clipped fill the kept
/// segments step 4 shortened.
#[derive(Clone, Copy, Debug)]
struct Held {
    id: RasterId,
    shortened: usize,
}

/// Each fill's transformed control-point box (`None` for no points) under
/// one L, bit for bit.
#[derive(Debug, Default)]
struct Boxes {
    l: [u64; 4],
    of: WordMap<FillId, Option<[f64; 4]>>,
}

/// What identifies a scene to the fast path: its address, its instance
/// list's, the counts, its stroke level and clips. A scene whose fills are
/// replaced is cleared first ([`RasterCache::take_all`]); this catches a
/// different scene given to the same cache without that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SceneMark {
    at: usize,
    instances: (usize, usize),
    groups: usize,
    fills: usize,
    level: i32,
    clips: Clips,
}

impl SceneMark {
    fn of(scene: &DemoScene) -> SceneMark {
        let f = &scene.desc.frame;
        SceneMark {
            at: std::ptr::from_ref(scene) as usize,
            instances: (f.instances.as_ptr() as usize, f.instances.len()),
            groups: f.groups.len(),
            fills: scene.desc.fills.len(),
            level: scene.level,
            clips: scene.clips,
        }
    }
}

/// The last frame built on a cache, for the next one when it is a move
/// (design/013: a whole-pixel pan within G keeps every key, culling and
/// clipping decision and raster, and moves every offset by the pan).
#[derive(Debug)]
struct Last {
    scene: SceneMark,
    view: View,
    size: SurfaceSize,
    guarded: bool,
    frame: Frame,
    /// Each frame instance's index in the scene's instances (a multi-app
    /// scene's only: its clips are mapped again).
    sources: Vec<usize>,
    culled: usize,
    clipped: usize,
    shortened: usize,
}

/// The rasters the frames hold, by key; the guard rectangle of the last
/// guarded frame; each fill's transformed control-point box for the last
/// L they were computed under; the last frame, for a move to shift.
#[derive(Debug, Default)]
pub struct RasterCache {
    rasters: WordMap<Key, Held>,
    guard: Option<Guard>,
    boxes: Boxes,
    last: Option<Last>,
    /// The move frame's shift is off: every frame takes the full pass
    /// (the tests' reference).
    full_only: bool,
    /// Whether the last frame built was a move's shift.
    shifted: bool,
}

impl RasterCache {
    /// An empty cache.
    pub fn new() -> RasterCache {
        RasterCache::default()
    }

    /// How many rasters it holds.
    pub fn len(&self) -> usize {
        self.rasters.len()
    }

    /// Whether it holds none.
    pub fn is_empty(&self) -> bool {
        self.rasters.is_empty()
    }

    /// Empties it, returning every raster, for the caller to release
    /// (when the scene's fills are replaced); the guard rectangle, the
    /// boxes and the last frame go too.
    pub fn take_all(&mut self) -> Vec<RasterId> {
        self.guard = None;
        self.boxes = Boxes::default();
        self.last = None;
        self.rasters.drain().map(|(_, h)| h.id).collect()
    }

    /// The guard rectangle of the last guarded frame, if any.
    pub fn guard(&self) -> Option<&Guard> {
        self.guard.as_ref()
    }
}

/// A frame built for a view.
#[derive(Clone, Debug)]
pub struct Built {
    /// The frame, damage over the whole surface.
    pub frame: Frame,
    /// Fills prepared and rasterized for it.
    pub prepared: usize,
    /// Segments of those fills, as prepared (clipped fills' after
    /// clipping).
    pub segments: usize,
    /// Rasters the frame no longer uses: release them after the frame is
    /// issued.
    pub stale: Vec<RasterId>,
    /// Instances culled: their fill's box misses G (guarded frames).
    pub culled: usize,
    /// Distinct clipped rasters the frame draws (guarded frames).
    pub clipped: usize,
    /// Kept segments of those rasters shortened by step 4 (design/013,
    /// Q8).
    pub shortened: usize,
    /// Whether G was made for this frame (the first guarded frame, a
    /// transform change, or a pan that brought the view within a pixel of
    /// G's edge).
    pub reguarded: bool,
}

/// What an error names: an instance or a group of the scene's frame. Made
/// into text only on the error path.
#[derive(Clone, Copy, Debug)]
enum Who {
    Instance(usize),
    Group(usize),
}

impl fmt::Display for Who {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Who::Instance(n) => write!(f, "instance {n}"),
            Who::Group(n) => write!(f, "group {n}"),
        }
    }
}

/// A placement's offset as R12's i32, or an error naming `what`.
fn offset_i32(d: [i64; 2], what: Who) -> Result<(i32, i32), String> {
    match (i32::try_from(d[0]), i32::try_from(d[1])) {
        (Ok(x), Ok(y)) => Ok((x, y)),
        _ => Err(format!("{what}: offset {d:?} out of range")),
    }
}

/// Builds the frame of `scene` under `view` on a surface of `size` with
/// `background`, rasterizing with `renderer` the fills `cache` lacks:
/// every instance and group clip of the scene's frame is placed
/// ([`place`]) at its fill's anchor plus its own offset; a (fill, L,
/// phase) the cache lacks is prepared (M = L, the path shifted by
/// L⁻¹·f) and all of them rasterized in one `rasterize_all`. Bench-scene
/// instances clip to the whole surface, multi-app ones to their window
/// rectangles mapped ([`window_clip`]). On success the cache holds the
/// frame's rasters only, and [`Built::stale`] the others; on an error
/// (an offset out of range, a fill R17 refuses, a multi-app scene under a
/// rotation or shear, a batch the renderer refuses) the cache and the renderer are as they were.
///
/// A move after a frame built on the same cache for the same scene and
/// size (the view differing by whole pixels only, [`FrameKind::Move`])
/// is the last frame with every offset moved by the pan: the frame the
/// full pass would build, without its per-instance work.
///
/// No culling and no clipping: [`build_frame_guarded`] adds them.
pub fn build_frame<R: Renderer + ?Sized>(
    scene: &DemoScene,
    view: &View,
    size: SurfaceSize,
    background: Color,
    renderer: &mut R,
    cache: &mut RasterCache,
) -> Result<Built, String> {
    build(scene, view, size, background, renderer, cache, false)
}

/// [`build_frame`] with design/013's guard rectangle G, the demo's frame:
/// G is the cache's when it still serves the view ([`Guard::holds`]),
/// else made again around it ([`Guard::around`]); an instance whose
/// fill's transformed control-point box misses G is culled (no raster, no
/// instance); an oversized fill ([`clip::OVERSIZED_PX`]) meeting G, or
/// used as a group clip, is clipped to G ([`clip::clip_fill`]) and placed
/// at G's origin O; every other fill is prepared as [`build_frame`]
/// prepares it. Group clips are never culled. On an error the cache
/// (G included) and the renderer are as they were. A move within G
/// (G not made again) shifts the last frame, as [`build_frame`]'s does:
/// with L, every phase and G's place relative to the scene unchanged,
/// every culling and clipping decision is the last frame's.
pub fn build_frame_guarded<R: Renderer + ?Sized>(
    scene: &DemoScene,
    view: &View,
    size: SurfaceSize,
    background: Color,
    renderer: &mut R,
    cache: &mut RasterCache,
) -> Result<Built, String> {
    build(scene, view, size, background, renderer, cache, true)
}

/// Where a frame's key's raster comes from: the cache (held already) or
/// the `n`th fill prepared for the frame.
#[derive(Clone, Copy, Debug)]
enum Source {
    Cached(Held),
    Fresh(usize),
}

/// A fill placed for the frame: its key's index in the frame's list and
/// its offset; `None` when culled.
type Placed = Option<(usize, (i32, i32))>;

#[allow(clippy::too_many_arguments)]
fn build<R: Renderer + ?Sized>(
    scene: &DemoScene,
    view: &View,
    size: SurfaceSize,
    background: Color,
    renderer: &mut R,
    cache: &mut RasterCache,
    guarded: bool,
) -> Result<Built, String> {
    if let Some(b) = shift(scene, view, size, background, cache, guarded) {
        cache.shifted = true;
        return Ok(b);
    }
    cache.shifted = false;
    // The full pass replaces the last frame on success; on an error there
    // is none to shift.
    cache.last = None;
    let built = full(scene, view, size, background, renderer, cache, guarded)?;
    if !cache.full_only {
        let sources = match scene.clips {
            Clips::Surface => Vec::new(),
            Clips::Windows => built.1,
        };
        cache.last = Some(Last {
            scene: SceneMark::of(scene),
            view: *view,
            size,
            guarded,
            frame: built.0.frame.clone(),
            sources,
            culled: built.0.culled,
            clipped: built.0.clipped,
            shortened: built.0.shortened,
        });
    }
    Ok(built.0)
}

/// A move's frame: the last one with every instance's and group clip's
/// offset moved by the pan (a multi-app instance's clip mapped again, as
/// [`window_clip`] maps it, which its clamping to the surface needs),
/// when `view` is a move from the last frame's view of the same scene and
/// size and, guarded, G still holds. Nothing is hashed, prepared or
/// released. `None` (the full pass to run) otherwise, or when an offset
/// or clip would leave its range: the full pass then reports it.
fn shift(
    scene: &DemoScene,
    view: &View,
    size: SurfaceSize,
    background: Color,
    cache: &mut RasterCache,
    guarded: bool,
) -> Option<Built> {
    if cache.full_only {
        return None;
    }
    let last = cache.last.as_mut()?;
    if last.guarded != guarded
        || last.size != size
        || last.scene != SceneMark::of(scene)
        || frame_kind(Some(&last.view), view) != FrameKind::Move
    {
        return None;
    }
    if guarded && !cache.guard?.holds(view, (size.width, size.height)) {
        return None;
    }
    let pan = |a: usize| -> Option<i32> {
        i32::try_from(view.whole[a].checked_sub(last.view.whole[a])?).ok()
    };
    let (px, py) = (pan(0)?, pan(1)?);
    // From here the last frame is changed in place: on a failure it is
    // dropped, and the full pass runs.
    let moved = (|| -> Option<()> {
        let frame = &mut last.frame;
        for (i, inst) in frame.instances.iter_mut().enumerate() {
            inst.dx = inst.dx.checked_add(px)?;
            inst.dy = inst.dy.checked_add(py)?;
            if scene.clips == Clips::Windows {
                let n = *last.sources.get(i)?;
                inst.clip = window_clip(view, scene.desc.frame.instances.get(n)?.clip, size)?;
            }
        }
        for g in &mut frame.groups {
            if let Some(c) = &mut g.clip {
                c.dx = c.dx.checked_add(px)?;
                c.dy = c.dy.checked_add(py)?;
            }
        }
        frame.background = background;
        Some(())
    })();
    if moved.is_none() {
        cache.last = None;
        return None;
    }
    last.view = *view;
    Some(Built {
        frame: last.frame.clone(),
        prepared: 0,
        segments: 0,
        stale: Vec::new(),
        culled: last.culled,
        clipped: last.clipped,
        shortened: last.shortened,
        reguarded: false,
    })
}

/// The full pass: every instance placed, culled and clipped, keyed, and
/// the fills the cache lacks prepared. Returns the frame and, per frame
/// instance, its index in the scene's instances.
#[allow(clippy::too_many_arguments)]
fn full<R: Renderer + ?Sized>(
    scene: &DemoScene,
    view: &View,
    size: SurfaceSize,
    background: Color,
    renderer: &mut R,
    cache: &mut RasterCache,
    guarded: bool,
) -> Result<(Built, Vec<usize>), String> {
    let m = view.matrix();
    let l = [m[0][0], m[0][1], m[1][0], m[1][1]].map(f64::to_bits);
    let dims = (size.width, size.height);
    let (guard, reguarded) = match cache.guard {
        Some(g) if guarded && g.holds(view, dims) => (Some(g), false),
        _ if guarded => (Some(Guard::around(view, dims)), true),
        _ => (None, false),
    };
    // G and O under this view, device px.
    let region = match guard {
        Some(g) => Some((
            g.rect(view).ok_or("the guard rectangle does not apply")?,
            g.origin(view).ok_or("the guard rectangle does not apply")?,
        )),
        None => None,
    };
    let mut wanted: Vec<(Key, Source)> = Vec::new();
    let mut index: WordMap<Key, usize> = WordMap::default();
    let mut fresh: Vec<PreparedFill> = Vec::new();
    let mut fresh_shortened: Vec<usize> = Vec::new();
    // Boxes computed for this frame: those the cache lacks under this L
    // (every fill's after a change of L).
    let mut boxes: WordMap<FillId, Option<[f64; 4]>> = WordMap::default();
    let same_l = cache.boxes.l == l;
    let mut culled = 0;
    // Places `fill` at its anchor plus (dx, dy): culled (guarded, `cull`
    // set, its box missing G), clipped (guarded, oversized) or whole.
    let mut placed =
        |fill: FillId, dx: i32, dy: i32, cull: bool, what: Who| -> Result<Placed, String> {
            let a = scene
                .anchors
                .get(&fill)
                .ok_or_else(|| format!("{what}: no anchor for {fill}"))?;
            let f = scene
                .desc
                .fills
                .get(&fill)
                .ok_or_else(|| format!("{what}: no {fill}"))?;
            if f.transform != Transform::IDENTITY {
                return Err(format!(
                    "{what}: {fill} has a transform; the demo's fills have none"
                ));
            }
            let p = place(view, [a[0] + f64::from(dx), a[1] + f64::from(dy)])
                .ok_or_else(|| format!("{what}: no placement for {fill}"))?;
            // Guarded: the fill's box under L (cached per L), culling and the
            // oversized test.
            let mut clip_at: Option<[i64; 4]> = None;
            let mut origin = [0i64; 2];
            if let Some((g, o)) = region {
                let b = match same_l.then(|| cache.boxes.of.get(&fill)).flatten() {
                    Some(b) => *b,
                    None => *boxes
                        .entry(fill)
                        .or_insert_with(|| clip::transformed_box(&f.path, m)),
                };
                let Some(b) = b else {
                    // No points: nothing to draw.
                    return Ok(None);
                };
                if b.iter().any(|v| v.is_nan()) {
                    return Err(format!("{what}: {fill} has a point that is not finite"));
                }
                let c = [
                    p.offset[0] as f64 + p.phase[0],
                    p.offset[1] as f64 + p.phase[1],
                ];
                let misses = c[0] + b[2] < g[0] as f64
                    || c[0] + b[0] > g[2] as f64
                    || c[1] + b[3] < g[1] as f64
                    || c[1] + b[1] > g[3] as f64;
                if cull && misses {
                    return Ok(None);
                }
                if b.iter().any(|v| v.abs() > OVERSIZED_PX) {
                    clip_at = Some(g);
                    origin = o;
                }
            }
            let key = Key {
                fill,
                l,
                phase: p.phase.map(f64::to_bits),
                clip: clip_at.map(|_| [p.offset[0] - origin[0], p.offset[1] - origin[1]]),
            };
            let k = match index.entry(key) {
                Entry::Occupied(e) => *e.get(),
                Entry::Vacant(e) => {
                    let source = match cache.rasters.get(&key) {
                        Some(h) => Source::Cached(*h),
                        None => {
                            let s = view.inverse_linear(p.phase);
                            match clip_at {
                                Some(g) => {
                                    let c = clip::clip_fill(
                                        &f.path,
                                        f.rule,
                                        m,
                                        s,
                                        &Region {
                                            guard: g,
                                            origin,
                                            offset: p.offset,
                                        },
                                    )
                                    .map_err(|e| format!("{what}: clipping {fill}: {e}"))?;
                                    fresh.push(c.fill);
                                    fresh_shortened.push(c.shortened);
                                }
                                None => {
                                    let path = map_points(&f.path, |q| {
                                        spinext_core::Point::new(q.x + s[0], q.y + s[1])
                                    });
                                    let fill = Fill {
                                        path,
                                        rule: f.rule,
                                        transform: Transform::new(
                                            m[0][0], m[0][1], m[1][0], m[1][1],
                                        ),
                                    };
                                    fresh.push(
                                        spinext_core::prepare(&fill)
                                            .map_err(|e| format!("{what}: {e:?}"))?,
                                    );
                                    fresh_shortened.push(0);
                                }
                            }
                            Source::Fresh(fresh.len() - 1)
                        }
                    };
                    e.insert(wanted.len());
                    wanted.push((key, source));
                    wanted.len() - 1
                }
            };
            let offset = if clip_at.is_some() { origin } else { p.offset };
            Ok(Some((k, offset_i32(offset, what)?)))
        };
    let surface = Rect::of_surface(size);
    let mut instances = Vec::with_capacity(scene.desc.frame.instances.len());
    let mut sources = Vec::new();
    for (n, inst) in scene.desc.frame.instances.iter().enumerate() {
        let Some((k, (dx, dy))) = placed(inst.fill, inst.dx, inst.dy, true, Who::Instance(n))?
        else {
            culled += 1;
            continue;
        };
        let clip = match scene.clips {
            Clips::Surface => surface,
            Clips::Windows => {
                sources.push(n);
                window_clip(view, inst.clip, size).ok_or_else(|| {
                    format!(
                        "instance {n}: a multi-app scene takes pans and zoom only, not rotation \
                         or shear"
                    )
                })?
            }
        };
        instances.push((k, inst, dx, dy, clip));
    }
    let mut groups = Vec::with_capacity(scene.desc.frame.groups.len());
    for (n, g) in scene.desc.frame.groups.iter().enumerate() {
        let clip = match g.clip {
            Some(c) => {
                let fill = FillId(c.raster.0);
                let what = Who::Group(n + 1);
                match placed(fill, c.dx, c.dy, false, what)? {
                    Some(p) => Some(p),
                    None => return Err(format!("{what}: its clip {fill} has no points")),
                }
            }
            None => None,
        };
        groups.push((g, clip));
    }
    let prepared = fresh.len();
    let segments = fresh.iter().map(|f| f.segments.len()).sum();
    let ids = renderer
        .rasterize_all(&fresh)
        .map_err(|e| format!("rasterize: {e:?}"))?;
    let fresh_held: Vec<Held> = ids
        .into_iter()
        .zip(fresh_shortened)
        .map(|(id, shortened)| Held { id, shortened })
        .collect();
    let mut kept: WordMap<Key, Held> =
        WordMap::with_capacity_and_hasher(wanted.len(), Default::default());
    // Each key's raster, by its index in `wanted`.
    let mut raster: Vec<RasterId> = Vec::with_capacity(wanted.len());
    let (mut clipped, mut shortened) = (0, 0);
    for (key, source) in &wanted {
        let held = match *source {
            Source::Cached(h) => h,
            Source::Fresh(i) => fresh_held[i],
        };
        if key.clip.is_some() {
            clipped += 1;
            shortened += held.shortened;
        }
        kept.insert(*key, held);
        raster.push(held.id);
    }
    let stale = std::mem::replace(&mut cache.rasters, kept)
        .into_iter()
        .filter(|(k, _)| !cache.rasters.contains_key(k))
        .map(|(_, h)| h.id)
        .collect();
    if guarded {
        cache.guard = guard;
        if same_l {
            cache.boxes.of.extend(boxes);
        } else {
            cache.boxes = Boxes { l, of: boxes };
        }
    }
    let frame = Frame {
        size,
        background,
        instances: instances
            .into_iter()
            .map(|(k, inst, dx, dy, clip)| Instance {
                raster: raster[k],
                dx,
                dy,
                color: inst.color,
                opacity: inst.opacity,
                clip,
                group: inst.group,
            })
            .collect(),
        groups: groups
            .into_iter()
            .map(|(g, clip)| Group {
                parent: g.parent,
                opacity: g.opacity,
                clip: clip.map(|(k, (dx, dy))| GroupClip {
                    raster: raster[k],
                    dx,
                    dy,
                }),
            })
            .collect(),
        damage: vec![surface],
    };
    Ok((
        Built {
            frame,
            prepared,
            segments,
            stale,
            culled,
            clipped,
            shortened,
            reguarded,
        },
        sources,
    ))
}

/// One of the demo's renderers.
pub enum DemoRenderer {
    /// `spinext-cpu`.
    Cpu(CpuRenderer),
    /// `spinext-simd`.
    Simd(SimdRenderer),
    /// `spinext-metal`, its stage probe off.
    Metal(Box<MetalRenderer>),
}

impl DemoRenderer {
    /// A new renderer of `kind`, holding no rasters; `metal` fails without
    /// a Metal device.
    pub fn new(kind: RendererKind) -> Result<DemoRenderer, String> {
        Ok(match kind {
            RendererKind::Cpu => DemoRenderer::Cpu(CpuRenderer::new()),
            RendererKind::Simd => DemoRenderer::Simd(SimdRenderer::new()),
            RendererKind::Metal => {
                let mut r = MetalRenderer::new().ok_or("no Metal device")?;
                r.set_probe(false)?;
                DemoRenderer::Metal(Box::new(r))
            }
        })
    }

    /// Its kind.
    pub fn kind(&self) -> RendererKind {
        match self {
            DemoRenderer::Cpu(_) => RendererKind::Cpu,
            DemoRenderer::Simd(_) => RendererKind::Simd,
            DemoRenderer::Metal(_) => RendererKind::Metal,
        }
    }

    /// It as a [`Renderer`].
    pub fn renderer(&mut self) -> &mut dyn Renderer {
        match self {
            DemoRenderer::Cpu(r) => r,
            DemoRenderer::Simd(r) => r,
            DemoRenderer::Metal(r) => r.as_mut(),
        }
    }
}

/// The renderer the demo draws with and the rasters it holds for the
/// frames (design/013, "Renderers and presentation": one renderer at a
/// time; a switch drops the old one with its rasters and makes every
/// raster again).
pub struct Stage {
    renderer: DemoRenderer,
    cache: RasterCache,
}

impl Stage {
    /// A stage on a new renderer of `kind`.
    pub fn new(kind: RendererKind) -> Result<Stage, String> {
        Ok(Stage {
            renderer: DemoRenderer::new(kind)?,
            cache: RasterCache::new(),
        })
    }

    /// The renderer's kind.
    pub fn kind(&self) -> RendererKind {
        self.renderer.kind()
    }

    /// The renderer.
    pub fn renderer(&mut self) -> &mut DemoRenderer {
        &mut self.renderer
    }

    /// The rasters the last frame kept.
    pub fn cache(&self) -> &RasterCache {
        &self.cache
    }

    /// Switches to a new renderer of `kind`, even of the same kind: the
    /// new one is made first (on failure nothing changes), then the old
    /// one is dropped with every raster it held and the cache emptied, so
    /// the next frame rasterizes every fill again on the new one.
    pub fn switch(&mut self, kind: RendererKind) -> Result<(), String> {
        let next = DemoRenderer::new(kind)?;
        self.renderer = next;
        self.cache = RasterCache {
            full_only: self.cache.full_only,
            ..RasterCache::new()
        };
        Ok(())
    }

    /// Releases every raster the cache holds (the scene's fills are being
    /// replaced); the first release error, after trying them all.
    pub fn clear(&mut self) -> Result<(), String> {
        let ids = self.cache.take_all();
        self.release(&ids)
    }

    /// Releases `ids`; the first error, after trying them all.
    pub fn release(&mut self, ids: &[RasterId]) -> Result<(), String> {
        let r = self.renderer.renderer();
        let mut first = Ok(());
        for id in ids {
            if let Err(e) = r.release(*id)
                && first.is_ok()
            {
                first = Err(format!("release: {e:?}"));
            }
        }
        first
    }

    /// [`build_frame_guarded`] on this stage's renderer and rasters: the
    /// demo's frame, with culling and clipping against G.
    pub fn build(
        &mut self,
        scene: &DemoScene,
        view: &View,
        size: SurfaceSize,
        background: Color,
    ) -> Result<Built, String> {
        build_frame_guarded(
            scene,
            view,
            size,
            background,
            self.renderer.renderer(),
            &mut self.cache,
        )
    }

    /// The frame of `scene` under `view` drawn by `cpu` or `simd` into
    /// `target` (whose size is the frame's) at tile size `tile`: built,
    /// rendered, then its stale rasters released. On `metal`, an error:
    /// it renders in place. On a render error the target is unchanged
    /// (R7), the frame's rasters stay in the cache and the stale ones are
    /// released.
    pub fn draw_into(
        &mut self,
        scene: &DemoScene,
        view: &View,
        background: Color,
        tile: TileSize,
        target: &mut Target,
    ) -> Result<Built, String> {
        if self.kind() == RendererKind::Metal {
            return Err("metal renders in place, not into a target".into());
        }
        let built = self.build(scene, view, target.size(), background)?;
        let rendered = self
            .renderer
            .renderer()
            .render(&built.frame, tile, target)
            .map_err(|e| format!("render: {e:?}"));
        let released = self.release(&built.stale);
        rendered?;
        released?;
        Ok(built)
    }
}

#[cfg(test)]
mod tests {
    //! Mutation, run and restored (D-19): `build_frame` preparing the
    //! path without its shift by L⁻¹·f (`q.x + 0.0 * s[0]`, likewise y):
    //! caught by `anchored_rectangle_draws_as_unanchored`. `Stage::switch`
    //! keeping the old cache: caught by `a_switch_drops_the_rasters`.
    //! dm3: culling off: caught by `culling_on_synthetic_boxes`; a clipped
    //! raster placed at d instead of O: caught by
    //! `clipped_fills_draw_as_unclipped`.
    //! dm5, each caught by `the_fast_path_builds_the_full_pass_frames`:
    //! `shift` not checking that G holds (a move that makes G again
    //! shifted); a move's dy not moved; a multi-app instance's clip not
    //! mapped again on a move; the last frame kept after an error frame.
    //! A group clip's dx, or its dy, not moved by `shift`: caught by
    //! `the_fast_path_moves_group_clips`.

    use super::*;

    /// A snippet scene written for the tests: fills, a stroke with a fill
    /// on one path, an opacity group, an arc.
    pub(crate) const SNIPPET: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 80">
  <rect x="5" y="5" width="40" height="30" fill="#c03020"/>
  <path d="M 50 10 C 90 0 95 40 60 45 Z" fill="#2050c0" stroke="#000" stroke-width="2"/>
  <g opacity="0.6">
    <circle cx="30" cy="55" r="18" fill="#20a040"/>
    <path d="M 10 70 L 90 60" stroke="#804000" stroke-width="3" stroke-linecap="round"/>
  </g>
  <path d="M 60 70 A 15 8 30 1 1 85 72" fill="none" stroke="#6000a0" stroke-width="1.5"/>
</svg>"##;

    pub(crate) const SIZE: SurfaceSize = SurfaceSize::new(320, 200);

    pub(crate) fn snippet() -> DemoScene {
        load_scene("snippet", SNIPPET, Home::SceneSize, 1).unwrap()
    }

    /// The views the GPU test draws: home, a zoom of 1.7, a rotation of
    /// 30°, a fractional translation, all three together.
    pub(crate) fn views(scene: &DemoScene) -> Vec<(&'static str, View)> {
        let home = View::home(scene.home, (SIZE.width, SIZE.height)).unwrap();
        let c = [160.0, 100.0];
        let mut zoom = home;
        zoom.zoom_about(1.7, [101.3, 37.9]);
        let mut rot = home;
        rot.rotate_about(30f64.to_radians(), c);
        let mut frac = home;
        frac.frac = [0.3125, -0.21];
        let mut all = zoom;
        all.rotate_about(-30f64.to_radians(), [40.0, 170.0]);
        all.frac = [-0.4, 0.15];
        vec![
            ("home", home),
            ("zoom 1.7", zoom),
            ("rotation 30", rot),
            ("fractional translation", frac),
            ("all", all),
        ]
    }

    pub(crate) fn cpu_frame(
        r: &mut CpuRenderer,
        scene: &DemoScene,
        view: &View,
        cache: &mut RasterCache,
    ) -> (Vec<u8>, Built) {
        let built = build_frame(scene, view, SIZE, Color::WHITE, r, cache).unwrap();
        let mut target = Target::new(SIZE);
        r.render(&built.frame, TileSize::T16, &mut target).unwrap();
        for id in &built.stale {
            r.release(*id).unwrap();
        }
        (target.into_bytes(), built)
    }

    /// The anchored scene under the home view draws what the corpus
    /// loader's scene draws at the same scale, where both are exact: a
    /// rectangle with whole-pixel edges under a whole scale.
    #[test]
    fn anchored_rectangle_draws_as_unanchored() {
        let text = r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="40">
            <rect x="3" y="5" width="20" height="17" fill="#c03020"/>
            <rect x="30.25" y="9.5" width="11" height="20.75" fill="#2050c0" opacity="0.5"/>
            </svg>"##;
        let scene = load_scene("rects", text, Home::SceneSize, 0).unwrap();
        let mut r = CpuRenderer::new();
        let view = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
        let built = build_frame(
            &scene,
            &view,
            SurfaceSize::new(64, 40),
            Color::TRANSPARENT,
            &mut r,
            &mut RasterCache::new(),
        )
        .unwrap();
        let mut got = Target::new(SurfaceSize::new(64, 40));
        r.render(&built.frame, TileSize::T16, &mut got).unwrap();
        let plain = from_corpus(&corpus::load_svg_str(text, None).unwrap());
        let mut want = Target::new(SurfaceSize::new(64, 40));
        let ids = r
            .rasterize_all(
                &plain
                    .fills
                    .values()
                    .map(|f| spinext_core::prepare(f).unwrap())
                    .collect::<Vec<_>>(),
            )
            .unwrap();
        let map = plain.fills.keys().copied().zip(ids).collect();
        r.render(&plain.to_frame(&map).unwrap(), TileSize::T16, &mut want)
            .unwrap();
        assert!(got.as_bytes() == want.as_bytes());
    }

    /// A whole-pixel pan prepares nothing, keeps every raster, and moves
    /// the pixels by the pan; a zoom prepares every fill again and
    /// releases the old rasters.
    #[test]
    fn a_whole_pixel_pan_moves_the_pixels() {
        let scene = snippet();
        let mut r = CpuRenderer::new();
        let mut cache = RasterCache::new();
        for (name, view) in views(&scene) {
            let (a, first) = cpu_frame(&mut r, &scene, &view, &mut cache);
            assert!(first.prepared > 0, "{name}");
            let mut moved = view;
            moved.pan_whole([7, -3]);
            let (b, second) = cpu_frame(&mut r, &scene, &moved, &mut cache);
            assert_eq!((second.prepared, second.stale.len()), (0, 0), "{name}");
            let (w, h) = (SIZE.width as usize, SIZE.height as usize);
            for y in 3..h {
                for x in 0..w - 7 {
                    let (i, j) = (4 * (y * w + x), 4 * ((y - 3) * w + x + 7));
                    assert_eq!(a[i..i + 4], b[j..j + 4], "{name} at ({x}, {y})");
                }
            }
            let mut zoomed = view;
            zoomed.zoom_about(1.01, [0.0, 0.0]);
            let n = cache.len();
            let (_, third) = cpu_frame(&mut r, &scene, &zoomed, &mut cache);
            assert_eq!((third.prepared, third.stale.len()), (n, n), "{name}");
        }
    }

    /// A fill R17 refuses gives an error and leaves the cache and the
    /// renderer as they were.
    #[test]
    fn an_invalid_fill_is_an_error() {
        let scene = snippet();
        let mut r = CpuRenderer::new();
        let mut cache = RasterCache::new();
        let home = View::home(scene.home, (SIZE.width, SIZE.height)).unwrap();
        cpu_frame(&mut r, &scene, &home, &mut cache);
        let n = cache.len();
        let mut deep = home;
        deep.zoom_about(1e5, [160.0, 100.0]);
        let e = build_frame(&scene, &deep, SIZE, Color::WHITE, &mut r, &mut cache).unwrap_err();
        assert!(
            e.contains("ControlPoint") || e.contains("OutOfRange"),
            "{e}"
        );
        assert_eq!(cache.len(), n);
        let (_, again) = cpu_frame(&mut r, &scene, &home, &mut cache);
        assert_eq!(again.prepared, 0);
    }

    /// Tiger, when its file is present and checks (else a skip line and
    /// a pass): 182 fills (130 fills, 52 stroke outlines) in one group, a
    /// home rectangle of 200 × 200 units, the home view at 4 px per unit
    /// (stroke level 1), and its frame built by `cpu` with every fill
    /// prepared.
    #[test]
    fn tiger_loads_when_present() {
        use super::super::scenes::{TIGER, read_checked, stroke_level, workspace_root};
        let path = workspace_root().join(TIGER.path);
        let bytes = match read_checked(&TIGER, &path) {
            Ok(b) => b,
            Err(e) => {
                println!("SKIPPED: tiger_loads_when_present: {e}");
                return;
            }
        };
        let text = String::from_utf8(bytes).unwrap();
        let size = SurfaceSize::new(1280, 800);
        let first = load_scene("tiger", &text, TIGER.home, 0).unwrap();
        assert_eq!(first.home, [0.0, 0.0, 200.0, 200.0]);
        let home = View::home(first.home, (size.width, size.height)).unwrap();
        assert_eq!((home.scale, stroke_level(home.scale)), (4.0, 1));
        let scene = load_scene("tiger", &text, TIGER.home, 1).unwrap();
        assert_eq!(scene.desc.fills.len(), 182);
        assert_eq!(scene.desc.frame.instances.len(), 182);
        // design/013 says no groups; `usvg` keeps the file's `g` as one,
        // of opacity 255 and no clip, holding every fill.
        let groups: Vec<_> = scene
            .desc
            .frame
            .groups
            .iter()
            .map(|g| (g.parent, g.opacity, g.clip))
            .collect();
        assert_eq!(groups, vec![(0, 255, None)]);
        assert!(scene.desc.frame.instances.iter().all(|i| i.group == 1));
        let mut r = CpuRenderer::new();
        let built = build_frame(
            &scene,
            &home,
            size,
            Color::WHITE,
            &mut r,
            &mut RasterCache::new(),
        )
        .unwrap();
        assert_eq!(built.prepared, 182);
        let mut target = Target::new(size);
        r.render(&built.frame, TileSize::T16, &mut target).unwrap();
        assert!(
            target
                .as_bytes()
                .chunks(4)
                .any(|p| p != [255, 255, 255, 255])
        );
    }

    /// The snippet scene through the frame builder, `metal` equal to
    /// `cpu` byte for byte under each view; GPU, only with
    /// `SPINEXT_REQUIRE_METAL=1` (otherwise a skip line and a pass).
    #[test]
    fn gpu_snippet_frames_equal_cpu() {
        if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none() {
            println!("SKIPPED: gpu_snippet_frames_equal_cpu: SPINEXT_REQUIRE_METAL is not set");
            return;
        }
        let scene = snippet();
        let mut cpu = CpuRenderer::new();
        let mut metal = spinext_metal::renderer::MetalRenderer::new().expect("a Metal device");
        let (mut cpu_cache, mut metal_cache) = (RasterCache::new(), RasterCache::new());
        for (name, view) in views(&scene) {
            let (want, built) = cpu_frame(&mut cpu, &scene, &view, &mut cpu_cache);
            assert!(
                want.chunks(4).any(|p| p != [255, 255, 255, 255]),
                "{name}: blank"
            );
            let got = build_frame(
                &scene,
                &view,
                SIZE,
                Color::WHITE,
                &mut metal,
                &mut metal_cache,
            )
            .unwrap();
            assert_eq!(got.prepared, built.prepared, "{name}");
            let token = metal
                .render_in_place(&got.frame, TileSize::T16, &got.frame.damage)
                .unwrap();
            let pixels = token.pixels();
            for id in got.stale {
                metal.release(id).unwrap();
            }
            if pixels != want {
                let i = pixels.iter().zip(&want).position(|(a, b)| a != b).unwrap();
                panic!("{name}: metal differs from cpu at pixel {}", i / 4);
            }
        }
    }

    /// The views dm2's renderer tests draw: dm1's, a shear of 0.3 about
    /// the centre, and a shear with a fractional translation and a
    /// rotation.
    fn sheared_views(scene: &DemoScene) -> Vec<(&'static str, View)> {
        let mut v = views(scene);
        let home = View::home(scene.home, (SIZE.width, SIZE.height)).unwrap();
        let mut shear = home;
        assert!(shear.shear_about(0.3, [160.0, 100.0]));
        let mut mixed = shear;
        mixed.rotate_about(0.4, [100.0, 50.0]);
        mixed.zoom_about(1.3, [200.0, 120.0]);
        mixed.frac = [0.37, -0.11];
        v.push(("shear 0.3", shear));
        v.push(("shear, rotation, zoom, fraction", mixed));
        v
    }

    /// Draws `view` on `stage` into a fresh target of `size`.
    fn staged(
        stage: &mut Stage,
        scene: &DemoScene,
        view: &View,
        size: SurfaceSize,
    ) -> (Vec<u8>, Built) {
        let mut target = Target::new(size);
        let built = stage
            .draw_into(scene, view, scene.background, TileSize::T8, &mut target)
            .unwrap();
        (target.into_bytes(), built)
    }

    /// The snippet through [`Stage::draw_into`]: `simd` equal to `cpu`
    /// byte for byte under the identity-scale home, a zoom of 1.7, a
    /// rotation of 30°, a fractional translation, a shear of 0.3 and all
    /// of them, and after a whole-pixel pan of each (a move frame).
    #[test]
    fn simd_snippet_frames_equal_cpu() {
        let scene = snippet();
        let mut cpu = Stage::new(RendererKind::Cpu).unwrap();
        let mut simd = Stage::new(RendererKind::Simd).unwrap();
        for (name, view) in sheared_views(&scene) {
            let mut panned = view;
            assert!(panned.pan_whole([4, -3]));
            for v in [view, panned] {
                let (want, a) = staged(&mut cpu, &scene, &v, SIZE);
                let (got, b) = staged(&mut simd, &scene, &v, SIZE);
                assert!(
                    want.chunks(4).filter(|p| *p != [255; 4]).count() > 500,
                    "{name}"
                );
                assert_eq!(a.prepared, b.prepared, "{name}");
                assert!(got == want, "{name}: simd differs from cpu");
            }
        }
    }

    /// A renderer switch drops the old renderer with its rasters: the
    /// cache is empty after it and the next frame prepares every fill
    /// again, drawing the same bytes; a scene's `clear` empties it too.
    #[test]
    fn a_switch_drops_the_rasters() {
        let scene = snippet();
        let home = View::home(scene.home, (SIZE.width, SIZE.height)).unwrap();
        let mut stage = Stage::new(RendererKind::Cpu).unwrap();
        let (first, a) = staged(&mut stage, &scene, &home, SIZE);
        let n = stage.cache().len();
        assert!(n > 0 && a.prepared == n);
        let (_, again) = staged(&mut stage, &scene, &home, SIZE);
        assert_eq!(again.prepared, 0);
        for kind in [RendererKind::Simd, RendererKind::Cpu, RendererKind::Cpu] {
            stage.switch(kind).unwrap();
            assert_eq!(stage.kind(), kind);
            assert!(stage.cache().is_empty());
            let (bytes, b) = staged(&mut stage, &scene, &home, SIZE);
            assert_eq!(b.prepared, n);
            assert!(bytes == first);
        }
        stage.clear().unwrap();
        assert!(stage.cache().is_empty());
        let (_, c) = staged(&mut stage, &scene, &home, SIZE);
        assert_eq!(c.prepared, n);
    }

    const MULTI: SurfaceSize = SurfaceSize::new(1280, 800);

    /// A multi-app scene's frame: at home (the identity) each instance
    /// clips to its own window rectangle within the surface; under a zoom
    /// of 2 about the origin, to that rectangle doubled and clamped;
    /// under a rotation or a shear, an error with the cache unchanged.
    #[test]
    fn multiapp_clips_are_mapped() {
        let scene = multiapp_scene("glyph", MultiAppKind::Glyph, MULTI).unwrap();
        assert_eq!(scene.clips, Clips::Windows);
        let home = View::home(scene.home, (MULTI.width, MULTI.height)).unwrap();
        assert_eq!(home, View::new(1.0, 0.0, [0.0, 0.0]).unwrap());
        let mut r = CpuRenderer::new();
        let mut cache = RasterCache::new();
        let built =
            build_frame(&scene, &home, MULTI, scene.background, &mut r, &mut cache).unwrap();
        let surface = Rect::of_surface(MULTI);
        let mut windows = 0;
        for (got, inst) in built
            .frame
            .instances
            .iter()
            .zip(&scene.desc.frame.instances)
        {
            let c = inst.clip;
            let want = Rect::new(
                c.x0.clamp(0, 1280),
                c.y0.clamp(0, 800),
                c.x1.clamp(0, 1280),
                c.y1.clamp(0, 800),
            );
            assert_eq!(got.clip, want);
            windows += usize::from(c != surface);
        }
        assert!(windows > 100, "{windows} instances clip to a window");
        let mut zoom = home;
        zoom.zoom_about(2.0, [0.0, 0.0]);
        let z = build_frame(&scene, &zoom, MULTI, scene.background, &mut r, &mut cache).unwrap();
        for (got, inst) in z.frame.instances.iter().zip(&scene.desc.frame.instances) {
            let c = inst.clip;
            let d = |v: i32, hi: i32| (2 * v).clamp(0, hi);
            assert_eq!(
                got.clip,
                Rect::new(d(c.x0, 1280), d(c.y0, 800), d(c.x1, 1280), d(c.y1, 800))
            );
        }
        let n = cache.len();
        let mut rot = zoom;
        rot.rotate_about(0.01, [640.0, 400.0]);
        let mut sh = zoom;
        sh.shear_about(0.05, [640.0, 400.0]);
        for v in [rot, sh] {
            let e =
                build_frame(&scene, &v, MULTI, scene.background, &mut r, &mut cache).unwrap_err();
            assert!(e.contains("pans and zoom only"), "{e}");
            assert_eq!(cache.len(), n);
        }
    }

    /// The multi-app views the renderer tests draw: a zoom of 1.7 about a
    /// point, then a whole-pixel pan of it, and a zoom out with a
    /// fractional translation.
    fn multiapp_views() -> Vec<(&'static str, View)> {
        let mut zoom = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
        assert!(zoom.zoom_about(1.7, [413.3, 287.9]));
        let mut panned = zoom;
        assert!(panned.pan_whole([-37, 21]));
        let mut out = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
        assert!(out.zoom_about(0.8, [640.0, 400.0]));
        out.frac = [0.31, -0.42];
        vec![
            ("zoom 1.7", zoom),
            ("zoom 1.7 panned", panned),
            ("zoom 0.8 fractional", out),
        ]
    }

    /// Each multi-app scene zoomed: `simd` equal to `cpu` byte for byte.
    #[test]
    fn simd_multiapp_zoomed_equal_cpu() {
        for (name, kind) in [
            ("glyph", MultiAppKind::Glyph),
            ("line", MultiAppKind::Line),
            ("paragraph", MultiAppKind::Paragraph),
        ] {
            let scene = multiapp_scene(name, kind, MULTI).unwrap();
            let mut cpu = Stage::new(RendererKind::Cpu).unwrap();
            let mut simd = Stage::new(RendererKind::Simd).unwrap();
            for (what, v) in multiapp_views() {
                let (want, _) = staged(&mut cpu, &scene, &v, MULTI);
                let (got, _) = staged(&mut simd, &scene, &v, MULTI);
                assert!(got == want, "{name} {what}: simd differs from cpu");
            }
        }
    }

    /// The sheared snippet views and the zoomed Glyph scene on `metal`
    /// (render in place, T8), equal to `cpu` byte for byte; GPU, only with
    /// `SPINEXT_REQUIRE_METAL=1` (otherwise a skip line and a pass).
    #[test]
    fn gpu_sheared_and_multiapp_frames_equal_cpu() {
        if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none() {
            println!(
                "SKIPPED: gpu_sheared_and_multiapp_frames_equal_cpu: SPINEXT_REQUIRE_METAL is not set"
            );
            return;
        }
        let mut metal = Stage::new(RendererKind::Metal).expect("a Metal device");
        let mut cpu = Stage::new(RendererKind::Cpu).unwrap();
        let snippet = snippet();
        let glyph = multiapp_scene("glyph", MultiAppKind::Glyph, MULTI).unwrap();
        let cases: Vec<(&DemoScene, SurfaceSize, &'static str, View)> = sheared_views(&snippet)
            .into_iter()
            .map(|(n, v)| (&snippet, SIZE, n, v))
            .chain(
                multiapp_views()
                    .into_iter()
                    .map(|(n, v)| (&glyph, MULTI, n, v)),
            )
            .collect();
        let mut last: Option<&str> = None;
        for (scene, size, name, view) in cases {
            if last != Some(&scene.name) {
                cpu.clear().unwrap();
                metal.clear().unwrap();
                last = Some(&scene.name);
            }
            let (want, _) = staged(&mut cpu, scene, &view, size);
            let built = metal.build(scene, &view, size, scene.background).unwrap();
            let DemoRenderer::Metal(r) = metal.renderer() else {
                unreachable!()
            };
            let token = r
                .render_in_place(&built.frame, TileSize::T8, &built.frame.damage)
                .unwrap();
            let pixels = token.pixels();
            drop(token);
            metal.release(&built.stale).unwrap();
            if pixels != want {
                let n = pixels
                    .chunks(4)
                    .zip(want.chunks(4))
                    .filter(|(a, b)| a != b)
                    .count();
                panic!(
                    "{} {name}: metal differs from cpu at {n} pixels",
                    scene.name
                );
            }
        }
    }

    /// Rectangles written for the culling test, on a 64 × 48 surface
    /// under the identity: inside; wholly left of G (x −32 to 96, y −24
    /// to 72); touching G's left edge; straddling it; far away; below.
    const BOXES: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="48">
  <rect x="10" y="10" width="10" height="10" fill="#c03020"/>
  <rect x="-50" y="0" width="10" height="10" fill="#c03020"/>
  <rect x="-42" y="0" width="10" height="10" fill="#c03020"/>
  <rect x="-40" y="5" width="10" height="10" fill="#c03020"/>
  <rect x="500" y="500" width="10" height="10" fill="#c03020"/>
  <rect x="20" y="73" width="10" height="10" fill="#c03020"/>
</svg>"##;

    /// Culling on synthetic boxes: a fill whose box misses G has no
    /// instance and no raster; one touching or crossing G is kept. G
    /// moves with whole-pixel pans (the same fills culled, nothing
    /// prepared) until the view comes within a pixel of its edge, when it
    /// is made again around the view and the fills culled change.
    #[test]
    fn culling_on_synthetic_boxes() {
        let scene = load_scene("boxes", BOXES, Home::SceneSize, 0).unwrap();
        let size = SurfaceSize::new(64, 48);
        let mut r = CpuRenderer::new();
        let mut cache = RasterCache::new();
        let view = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
        let built =
            build_frame_guarded(&scene, &view, size, Color::WHITE, &mut r, &mut cache).unwrap();
        assert_eq!((built.culled, built.prepared, built.clipped), (3, 3, 0));
        assert!(built.reguarded);
        assert_eq!(built.frame.instances.len(), 3);
        assert_eq!(cache.len(), 3);
        assert_eq!(cache.guard().unwrap().rect(&view), Some([-32, -24, 96, 72]));
        // A pan of 30 px right: G moves with it (x −2 to 126), the view's
        // left edge is 2 px inside; the same fills are culled.
        let mut panned = view;
        assert!(panned.pan_whole([30, 0]));
        let b =
            build_frame_guarded(&scene, &panned, size, Color::WHITE, &mut r, &mut cache).unwrap();
        assert_eq!(
            (b.culled, b.prepared, b.stale.len(), b.reguarded),
            (3, 0, 0, false)
        );
        // One more pixel: within one pixel of G's edge, so G is made
        // again around the view (x −32 to 96 on the surface, −63 to 65 in
        // the scene): the box at x −50 to −40 is kept now, the one at
        // y 73 to 83 still culled.
        assert!(panned.pan_whole([1, 0]));
        let c =
            build_frame_guarded(&scene, &panned, size, Color::WHITE, &mut r, &mut cache).unwrap();
        assert!(c.reguarded);
        assert_eq!((c.culled, c.prepared), (2, 1));
        // The unguarded builder culls nothing.
        let all = build_frame(
            &scene,
            &view,
            size,
            Color::WHITE,
            &mut r,
            &mut RasterCache::new(),
        )
        .unwrap();
        assert_eq!((all.culled, all.frame.instances.len()), (0, 6));
    }

    /// The snippet zoomed until its largest fills are oversized (between
    /// 2^14 and 2^15 px from their anchors, so R17 still accepts them):
    /// the guarded frame clips them and draws exactly what the unguarded
    /// one draws; a whole-pixel pan within G is then a move (nothing
    /// prepared); a zoom far past R17 draws without an error.
    #[test]
    fn clipped_fills_draw_as_unclipped() {
        let scene = snippet();
        let home = View::home(scene.home, (SIZE.width, SIZE.height)).unwrap();
        let mut view = home;
        assert!(view.zoom_about(240.0, [160.0, 162.0]));
        let mut r = CpuRenderer::new();
        let (mut guarded, mut plain) = (RasterCache::new(), RasterCache::new());
        let draw = |r: &mut CpuRenderer, built: &Built| {
            let mut t = Target::new(SIZE);
            r.render(&built.frame, TileSize::T16, &mut t).unwrap();
            for id in &built.stale {
                r.release(*id).unwrap();
            }
            t.into_bytes()
        };
        let a =
            build_frame_guarded(&scene, &view, SIZE, Color::WHITE, &mut r, &mut guarded).unwrap();
        let want_built =
            build_frame(&scene, &view, SIZE, Color::WHITE, &mut r, &mut plain).unwrap();
        assert!(a.clipped > 0, "{} clipped", a.clipped);
        assert_eq!(a.shortened, 0);
        let (got, want) = (draw(&mut r, &a), draw(&mut r, &want_built));
        assert!(want.chunks(4).any(|p| p != [255; 4]));
        assert!(got == want, "the clipped frame differs from the unclipped");
        let mut panned = view;
        assert!(panned.pan_whole([9, -7]));
        let b =
            build_frame_guarded(&scene, &panned, SIZE, Color::WHITE, &mut r, &mut guarded).unwrap();
        assert_eq!((b.prepared, b.stale.len(), b.reguarded), (0, 0, false));
        assert_eq!(b.clipped, a.clipped);
        let want_b = build_frame(&scene, &panned, SIZE, Color::WHITE, &mut r, &mut plain).unwrap();
        assert!(draw(&mut r, &b) == draw(&mut r, &want_b));
        for factor in [1e3, 1e6, 1e9] {
            let mut deep = home;
            assert!(deep.zoom_about(factor, [101.3, 77.9]));
            let d = build_frame_guarded(&scene, &deep, SIZE, Color::WHITE, &mut r, &mut guarded)
                .unwrap_or_else(|e| panic!("zoom {factor}: {e}"));
            draw(&mut r, &d);
        }
    }

    /// A fast-path stage and a reference stage that takes the full pass
    /// on every frame, both on `cpu`, drawing the same frames.
    struct Pair {
        fast: Stage,
        full: Stage,
        tile: TileSize,
        /// The fast stage's last frame's rasters, instance by instance.
        last: Option<Vec<RasterId>>,
    }

    impl Pair {
        fn new() -> Pair {
            let mut full = Stage::new(RendererKind::Cpu).unwrap();
            full.cache.full_only = true;
            Pair {
                fast: Stage::new(RendererKind::Cpu).unwrap(),
                full,
                tile: TileSize::T16,
                last: None,
            }
        }

        /// Draws `view` of `scene` on both; the frames, counts and pixels
        /// are equal, and the fast stage shifted the last frame exactly
        /// when `shifted` (then keeping its rasters, preparing nothing).
        fn frame(&mut self, scene: &DemoScene, view: &View, size: SurfaceSize, shifted: bool) {
            let what = format!("{} {view:?}", scene.name);
            let (mut a, mut b) = (Target::new(size), Target::new(size));
            let fast = self
                .fast
                .draw_into(scene, view, scene.background, self.tile, &mut a)
                .unwrap();
            assert_eq!(self.fast.cache.shifted, shifted, "{what}");
            let full = self
                .full
                .draw_into(scene, view, scene.background, self.tile, &mut b)
                .unwrap();
            assert!(!self.full.cache.shifted, "{what}");
            assert!(fast.frame == full.frame, "{what}: the frames differ");
            let counts = |b: &Built| {
                let mut stale = b.stale.clone();
                stale.sort();
                (
                    b.prepared,
                    b.segments,
                    stale,
                    b.culled,
                    b.clipped,
                    b.shortened,
                    b.reguarded,
                )
            };
            assert_eq!(counts(&fast), counts(&full), "{what}");
            assert!(a.as_bytes() == b.as_bytes(), "{what}: the pixels differ");
            assert!(
                a.as_bytes().chunks(4).any(|p| p != [255; 4]),
                "{what}: blank"
            );
            let ids: Vec<RasterId> = fast.frame.instances.iter().map(|i| i.raster).collect();
            if shifted {
                assert_eq!(self.last.as_ref(), Some(&ids), "{what}: rasters not kept");
                assert_eq!((fast.prepared, fast.stale.len()), (0, 0), "{what}");
            }
            self.last = Some(ids);
        }

        fn switch(&mut self, kind: RendererKind) {
            self.fast.switch(kind).unwrap();
            self.full.switch(kind).unwrap();
            assert!(self.full.cache.full_only);
        }

        fn clear(&mut self) {
            self.fast.clear().unwrap();
            self.full.clear().unwrap();
        }
    }

    /// The fast path against the full pass, frame for frame (dm5): moves,
    /// a zoom, moves, a move that makes G again, a renderer switch, a
    /// scene switch, a tile change, fractional pans, a deep zoom whose
    /// fills are clipped, a multi-app scene with an error frame. A move
    /// shifts the last frame only after a frame of the same scene, size
    /// and renderer that did not fail.
    #[test]
    fn the_fast_path_builds_the_full_pass_frames() {
        let snippet = snippet();
        let mut p = Pair::new();
        let home = View::home(snippet.home, (SIZE.width, SIZE.height)).unwrap();
        let mut v = home;
        p.frame(&snippet, &v, SIZE, false);
        for d in [[5, -3], [-40, 7], [0, 1]] {
            assert!(v.pan_whole(d));
            p.frame(&snippet, &v, SIZE, true);
        }
        assert!(v.zoom_about(1.3, [101.0, 77.0]));
        p.frame(&snippet, &v, SIZE, false);
        for d in [[9, 9], [-3, 0]] {
            assert!(v.pan_whole(d));
            p.frame(&snippet, &v, SIZE, true);
        }
        // G reaches 160 px past the surface's left edge: a pan of 158
        // more brings the view within a pixel of it, and G is made again.
        assert!(v.pan_whole([158, 0]));
        p.frame(&snippet, &v, SIZE, false);
        assert!(v.pan_whole([-2, 4]));
        p.frame(&snippet, &v, SIZE, true);
        // A renderer switch: the next frame, even a move, is a full pass.
        p.switch(RendererKind::Simd);
        assert!(v.pan_whole([1, 1]));
        p.frame(&snippet, &v, SIZE, false);
        p.switch(RendererKind::Cpu);
        p.frame(&snippet, &v, SIZE, false);
        // A tile change draws the same view again: a full pass.
        p.tile = TileSize::T4;
        p.frame(&snippet, &v, SIZE, false);
        assert!(v.pan_whole([3, -2]));
        p.frame(&snippet, &v, SIZE, true);
        // Fractional pans: each a transform change.
        for d in [[0.25, 0.0], [0.5, -0.75]] {
            assert!(v.pan_by(d));
            p.frame(&snippet, &v, SIZE, false);
        }
        assert!(v.pan_whole([-6, 2]));
        p.frame(&snippet, &v, SIZE, true);
        // A deep zoom: oversized fills clipped to G, kept by moves.
        let mut deep = home;
        assert!(deep.zoom_about(240.0, [160.0, 162.0]));
        p.frame(&snippet, &deep, SIZE, false);
        for d in [[9, -7], [-30, 12]] {
            assert!(deep.pan_whole(d));
            p.frame(&snippet, &deep, SIZE, true);
        }
        // A scene switch (the cache cleared): a full pass, then moves.
        let glyph = multiapp_scene("glyph", MultiAppKind::Glyph, MULTI).unwrap();
        p.clear();
        let mut g = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
        assert!(g.zoom_about(1.7, [413.3, 287.9]));
        p.frame(&glyph, &g, MULTI, false);
        for d in [[-37, 21], [400, -300]] {
            assert!(g.pan_whole(d));
            p.frame(&glyph, &g, MULTI, true);
        }
        // An error frame (a rotation, which a multi-app scene refuses):
        // the move after it is a full pass.
        let mut rot = g;
        assert!(rot.rotate_about(0.01, [640.0, 400.0]));
        p.fast
            .build(&glyph, &rot, MULTI, glyph.background)
            .unwrap_err();
        p.full
            .build(&glyph, &rot, MULTI, glyph.background)
            .unwrap_err();
        assert!(g.pan_whole([5, 5]));
        p.frame(&glyph, &g, MULTI, false);
        assert!(g.pan_whole([-5, 0]));
        p.frame(&glyph, &g, MULTI, true);
        // Another scene, equal but not the same, given to the same cache
        // without a clear: a full pass.
        p.clear();
        p.frame(&snippet, &home, SIZE, false);
        let other = snippet.clone();
        let mut moved = home;
        assert!(moved.pan_whole([1, 0]));
        p.frame(&other, &moved, SIZE, false);
        assert!(moved.pan_whole([1, 0]));
        p.frame(&other, &moved, SIZE, true);
    }

    /// A scene written for the test whose frame has group clips: a
    /// `clip-path` on a group (the loader maps it to the group's clip),
    /// one nested in another.
    const CLIPPED: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 80">
  <clipPath id="c"><circle cx="40" cy="40" r="25"/></clipPath>
  <clipPath id="d"><rect x="30" y="20" width="50" height="30"/></clipPath>
  <rect x="0" y="0" width="100" height="80" fill="#e0e0f0"/>
  <g clip-path="url(#c)">
    <rect x="10" y="10" width="60" height="60" fill="#c03020"/>
    <g clip-path="url(#d)" opacity="0.7">
      <rect x="20" y="15" width="70" height="50" fill="#2050c0"/>
    </g>
  </g>
</svg>"##;

    /// The fast path against the full pass on a scene with group clips:
    /// moves in x and in y move the clips with the instances (frames,
    /// clip offsets and pixels equal), across a zoom, a deep zoom whose
    /// fills are clipped to G, and a move that makes G again.
    #[test]
    fn the_fast_path_moves_group_clips() {
        let scene = load_scene("clipped", CLIPPED, Home::SceneSize, 0).unwrap();
        let clips = scene
            .desc
            .frame
            .groups
            .iter()
            .filter(|g| g.clip.is_some())
            .count();
        assert!(clips >= 2, "{clips} group clips");
        let home = View::home(scene.home, (SIZE.width, SIZE.height)).unwrap();
        let mut zoom = home;
        assert!(zoom.zoom_about(1.6, [140.0, 90.0]));
        let mut deep = home;
        assert!(deep.zoom_about(240.0, [128.0, 100.0]));
        let mut p = Pair::new();
        for start in [home, zoom, deep] {
            let mut v = start;
            p.frame(&scene, &v, SIZE, false);
            let mut before: Vec<GroupClip> = p_clips(&p);
            for d in [[7, 0], [0, -5], [-11, 9]] {
                assert!(v.pan_whole(d));
                p.frame(&scene, &v, SIZE, true);
                let after = p_clips(&p);
                assert_eq!(after.len(), before.len());
                for (a, b) in before.iter().zip(&after) {
                    assert_eq!(
                        (b.dx - a.dx, b.dy - a.dy, b.raster),
                        (d[0] as i32, d[1] as i32, a.raster)
                    );
                }
                before = after;
            }
        }
        // A pan that makes G again (160 px past the surface's left edge).
        let mut v = home;
        p.frame(&scene, &v, SIZE, false);
        assert!(v.pan_whole([159, 0]));
        p.frame(&scene, &v, SIZE, false);
        assert!(v.pan_whole([0, 3]));
        p.frame(&scene, &v, SIZE, true);
    }

    /// The fast stage's last frame's group clips.
    fn p_clips(p: &Pair) -> Vec<GroupClip> {
        let last = p.fast.cache.last.as_ref().expect("a last frame");
        last.frame.groups.iter().filter_map(|g| g.clip).collect()
    }

    /// The fast path's own guard: a move whose offsets leave i32's range
    /// falls back to the full pass, which reports it, and the cache is as
    /// it was; the next move is a full pass too.
    #[test]
    fn a_move_out_of_range_is_the_full_pass_error() {
        let scene = snippet();
        let mut r = CpuRenderer::new();
        let mut cache = RasterCache::new();
        let home = View::home(scene.home, (SIZE.width, SIZE.height)).unwrap();
        build_frame(&scene, &home, SIZE, Color::WHITE, &mut r, &mut cache).unwrap();
        let n = cache.len();
        let mut far = home;
        assert!(far.pan_whole([i64::from(i32::MAX), 0]));
        let e = build_frame(&scene, &far, SIZE, Color::WHITE, &mut r, &mut cache).unwrap_err();
        assert!(e.contains("out of range"), "{e}");
        assert!(!cache.shifted && cache.last.is_none());
        assert_eq!(cache.len(), n);
        let mut back = home;
        assert!(back.pan_whole([2, 0]));
        build_frame(&scene, &back, SIZE, Color::WHITE, &mut r, &mut cache).unwrap();
        assert!(!cache.shifted);
    }
}
