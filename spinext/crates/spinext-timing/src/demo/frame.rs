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

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use spinext_core::flat::{CheckedFlat, CheckedPlaced, FlatFigures, place_figures};
use spinext_core::flat_renderer::FlatRenderer;
use spinext_core::{
    Color, Error, Fill, Frame, Group, GroupClip, Instance, Intermediates, Path, PathCommand,
    Placed as FlatPlaced, Point, PreparedFill, Preparer, RasterId, Rect, Refusal, Renderer,
    SurfaceSize, Target, TileSize, Transform, flatten,
};
use spinext_cpu::CpuRenderer;
use spinext_metal::renderer::MetalRenderer;
use spinext_metal::renderer::testing::Hooks;
use spinext_retain::{Committed, Layer, Make, SHARED_LEVEL, Want, WordBuild};
use spinext_simd::SimdRenderer;
use spinext_testkit::corpus::{self, ClipPaths};
use spinext_testkit::flat_reference::frobenius;
use spinext_testkit::multiapp::{Config, Granularity, MultiApp};
use spinext_testkit::scene::{FillId, SceneDesc, anchor_fills, from_corpus, map_points};
use spinext_trace::{counter, scope, span};

use super::clip::{self, OVERSIZED_PX, Region};
use super::scenes::{Home, MultiAppKind, stroke_tolerance};
use super::view::{FrameKind, Guard, RendererKind, View, frame_kind, map_clip, place};

pub use super::Preparation;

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
    /// F3's box (x0, y0, x1, y1) of each fill's anchored path, path
    /// units, over every point of every command; absent for a fill with
    /// no point. Computed by [`load_scene`] and [`multiapp_scene`] for
    /// every fill of `desc.fills`, culled or not.
    pub control_boxes: BTreeMap<FillId, [f64; 4]>,
    /// design/027: the fills whose path has no curve command, as
    /// [`curve_free_fills`] finds them, group clips' fills included.
    /// Found once, by [`load_scene`] and [`multiapp_scene`]; a caller
    /// that replaces a fill's path in place finds them again, and clears
    /// the stages that drew the scene. Read only with
    /// [`Stage::set_shared_levels`] on.
    pub curve_free: BTreeSet<FillId>,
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
    let control_boxes = control_boxes(&desc);
    let curve_free = curve_free_fills(&desc);
    Ok(DemoScene {
        name: name.to_string(),
        desc,
        anchors,
        home,
        level,
        clips: Clips::Surface,
        background: Color::WHITE,
        control_boxes,
        curve_free,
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
    let control_boxes = control_boxes(&desc);
    let curve_free = curve_free_fills(&desc);
    Ok(DemoScene {
        name: name.to_string(),
        desc,
        anchors,
        home: [0.0, 0.0, f64::from(size.width), f64::from(size.height)],
        level: 0,
        clips: Clips::Windows,
        background,
        control_boxes,
        curve_free,
    })
}

/// F3's box (x0, y0, x1, y1) of every fill of `desc` with a point: over
/// every point of every command, as `flatten` takes it (the first point,
/// then each later one widening it where strictly beyond).
fn control_boxes(desc: &SceneDesc) -> BTreeMap<FillId, [f64; 4]> {
    desc.fills
        .iter()
        .filter_map(|(&id, f)| path_box(&f.path).map(|b| (id, b)))
        .collect()
}

/// design/027, "Terms": the fills of `desc` whose path is curve-free,
/// one with no `QuadTo` and no `CubicTo` command: a path of no command,
/// of moves only, or closed without a line is one; a curve whose points
/// are on one line is a curve.
pub fn curve_free_fills(desc: &SceneDesc) -> BTreeSet<FillId> {
    let curved = |c: &PathCommand| matches!(c, PathCommand::QuadTo(..) | PathCommand::CubicTo(..));
    desc.fills
        .iter()
        .filter(|(_, f)| !f.path.commands.iter().any(curved))
        .map(|(&id, _)| id)
        .collect()
}

/// design/027 section 1, "G2 under S": the placement at (`m`, `t`) of a
/// flat held at the shared level (`figures`, whose level is
/// `spinext_retain::SHARED_LEVEL`) in a frame of level `level`:
/// `place_figures`' answer, and once that succeeds
/// `Error::Refused(Refusal::Level)` for a flat that is not `empty` and
/// whose ‖M‖_F, computed as G2 computes it, exceeds `level`. It succeeds
/// exactly when placing the same path flattened at `level` does, with the
/// same placement. The demo's frames never take the refusal: M = L, and
/// the level is at least ‖L‖_F.
// Not inlined: its floats would have the layer's request, inlined around
// the miss, save more registers on every request, hits included.
#[inline(never)]
pub fn place_shared(
    figures: &FlatFigures,
    m: Transform,
    t: [f64; 2],
    level: f64,
) -> Result<FlatPlaced, Error> {
    let placed = place_figures(figures, m, t)?;
    if !figures.empty && frobenius([m.m00, m.m01, m.m10, m.m11]) > level {
        return Err(Error::Refused(Refusal::Level));
    }
    Ok(placed)
}

/// F3's box of `path`'s points, (x0, y0, x1, y1); `None` with no point.
fn path_box(path: &Path) -> Option<[f64; 4]> {
    // x_min, x_max, y_min, y_max, as F3 keeps them.
    let mut b: Option<[f64; 4]> = None;
    let mut add = |p: Point| match &mut b {
        None => b = Some([p.x, p.x, p.y, p.y]),
        Some(b) => {
            if p.x < b[0] {
                b[0] = p.x;
            }
            if p.x > b[1] {
                b[1] = p.x;
            }
            if p.y < b[2] {
                b[2] = p.y;
            }
            if p.y > b[3] {
                b[3] = p.y;
            }
        }
    };
    for c in &path.commands {
        match *c {
            PathCommand::MoveTo(p) | PathCommand::LineTo(p) => add(p),
            PathCommand::QuadTo(c, p) => {
                add(c);
                add(p);
            }
            PathCommand::CubicTo(c1, c2, p) => {
                add(c1);
                add(c2);
                add(p);
            }
            PathCommand::Close => {}
        }
    }
    b.map(|b| [b[0], b[2], b[1], b[3]])
}

/// The control box under L (design/017, "Culling and clipping"): the
/// four corners of F3's box `b` (x0, y0, x1, y1) through R18's
/// expression ([`clip::transform`]), and the box (x0, y0, x1, y1) of
/// those; NaN entries when a corner is not finite.
fn control_box_under(b: [f64; 4], l: [[f64; 2]; 2]) -> [f64; 4] {
    let mut out = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for (x, y) in [(b[0], b[1]), (b[2], b[1]), (b[0], b[3]), (b[2], b[3])] {
        let (x, y) = clip::transform(l, x, y);
        if !(x.is_finite() && y.is_finite()) {
            return [f64::NAN; 4];
        }
        out = [out[0].min(x), out[1].min(y), out[2].max(x), out[3].max(y)];
    }
    out
}

/// An instance's control box under L: [`control_box_under`] of its
/// resolved control box `control` (F3's box); `None` without one.
fn control_under(control: Option<[f64; 4]>, l: [[f64; 2]; 2]) -> Option<[f64; 4]> {
    control.map(|b| control_box_under(b, l))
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
/// fixes the clipped polygon, G being the same shape around O always);
/// under [`Preparation::Second`] for a fill not clipped, the frame's
/// level's bits, else 0. Its hash is the four other fields' in that
/// order, then the level's only when it is not 0 (a level's bits never
/// are): a level-0 key hashes as the four-field key does, so the maps'
/// iteration order, and with it the stale list's, is unchanged under
/// [`Preparation::First`]. Equality compares all five fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    fill: FillId,
    l: [u64; 4],
    phase: [u64; 2],
    clip: Option<[i64; 2]>,
    level: u64,
}

impl Hash for Key {
    // Inlined into the retention layer's map lookups, a few per instance
    // a frame: left to the compiler, an unrelated change in this crate
    // can make it an out-of-line call, about 35 ns more per instance on
    // Paris (a function of its own costs the call and the probe loop's
    // overlap of the hash with its table loads).
    #[inline(always)]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.fill.hash(state);
        self.l.hash(state);
        self.phase.hash(state);
        self.clip.hash(state);
        if self.level != 0 {
            self.level.hash(state);
        }
    }
}

/// A map hashed by the retention layer's word hasher.
type WordMap<K, V> = HashMap<K, V, WordBuild>;

/// What the cache keeps with a raster: whether its key is clipped, and
/// for a clipped fill the kept segments step 4 shortened.
#[derive(Clone, Copy, Debug)]
struct Held {
    clipped: bool,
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

/// Each instance of a scene's frame with its anchor, fill and control box,
/// found in the scene's three maps (`None` where a map lacks the fill),
/// and the maps' entries they were found in. The full pass checks it
/// against the scene in one walk of each map and of the instances, and
/// finds them again when anything differs: the fills are compared by
/// address, and since it holds every fill's `Arc`, a fill changed in place
/// has a new one; the anchors and control boxes by their bits.
#[derive(Debug, Default)]
struct Resolved {
    fills: Vec<(FillId, Arc<Fill>)>,
    anchors: Vec<(FillId, [u64; 2])>,
    control_boxes: Vec<(FillId, [u64; 4])>,
    instances: Vec<ResolvedInstance>,
    /// Per instance, its fill's entry in `control_boxes` (F3's box, path
    /// units); `None` for a fill without one.
    controls: Vec<Option<[f64; 4]>>,
    /// design/027: per instance, whether its fill is in
    /// [`DemoScene::curve_free`]. Empty until a frame with the setting on
    /// needs it ([`Resolved::mark`]), and never read with it off.
    curve_free: Vec<bool>,
}

/// An instance's fill, with its anchor and fill where the scene has them.
type ResolvedInstance = (FillId, Option<[f64; 2]>, Option<Arc<Fill>>);

impl Resolved {
    /// Each instance of `scene`'s frame resolved, by one search of each map.
    fn of(scene: &DemoScene) -> Resolved {
        let instances = &scene.desc.frame.instances;
        Resolved {
            fills: scene
                .desc
                .fills
                .iter()
                .map(|(&id, f)| (id, Arc::clone(f)))
                .collect(),
            anchors: scene
                .anchors
                .iter()
                .map(|(&id, a)| (id, a.map(f64::to_bits)))
                .collect(),
            control_boxes: scene
                .control_boxes
                .iter()
                .map(|(&id, b)| (id, b.map(f64::to_bits)))
                .collect(),
            instances: instances
                .iter()
                .map(|i| {
                    (
                        i.fill,
                        scene.anchors.get(&i.fill).copied(),
                        scene.desc.fills.get(&i.fill).cloned(),
                    )
                })
                .collect(),
            controls: instances
                .iter()
                .map(|i| scene.control_boxes.get(&i.fill).copied())
                .collect(),
            curve_free: Vec::new(),
        }
    }

    /// design/027: each instance's mark, found in `scene.curve_free` by
    /// one search an instance, unless they were found already since it
    /// was resolved.
    fn mark(&mut self, scene: &DemoScene) {
        if self.curve_free.len() != self.instances.len() {
            self.curve_free = self
                .instances
                .iter()
                .map(|(id, _, _)| scene.curve_free.contains(id))
                .collect();
        }
    }

    /// Whether it was resolved from maps and instances equal to `scene`'s.
    fn holds(&self, scene: &DemoScene) -> bool {
        let fills = &scene.desc.fills;
        let instances = &scene.desc.frame.instances;
        self.fills.len() == fills.len()
            && self.anchors.len() == scene.anchors.len()
            && self.control_boxes.len() == scene.control_boxes.len()
            && self.instances.len() == instances.len()
            && self
                .fills
                .iter()
                .zip(fills)
                .all(|((a, f), (b, g))| a == b && Arc::ptr_eq(f, g))
            && self
                .anchors
                .iter()
                .zip(&scene.anchors)
                .all(|((a, x), (b, y))| a == b && *x == y.map(f64::to_bits))
            && self
                .control_boxes
                .iter()
                .zip(&scene.control_boxes)
                .all(|((a, x), (b, y))| a == b && *x == y.map(f64::to_bits))
            && self
                .instances
                .iter()
                .zip(instances)
                .all(|((id, _, _), i)| *id == i.fill)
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
    /// The frame's counts under [`Preparation::Second`]; `None` under
    /// [`Preparation::First`]. A move shifts only a frame of its own
    /// preparation.
    second: Option<SecondBuilt>,
}

/// The rasters the frames hold, by key, in the retention layer; the
/// guard rectangle of the last guarded frame; each fill's transformed
/// control-point box for the last L they were computed under; the last
/// frame, for a move to shift.
pub struct RasterCache {
    rasters: Layer<Key, Held>,
    guard: Option<Guard>,
    boxes: Boxes,
    last: Option<Last>,
    /// The instances' anchors and fills, for the full pass.
    resolved: Resolved,
    /// The move frame's shift is off: every frame takes the full pass
    /// (the tests' reference).
    full_only: bool,
    /// Whether the last frame built was a move's shift.
    shifted: bool,
}

impl Default for RasterCache {
    fn default() -> RasterCache {
        RasterCache {
            rasters: Layer::new(),
            guard: None,
            boxes: Boxes::default(),
            last: None,
            resolved: Resolved::default(),
            full_only: false,
            shifted: false,
        }
    }
}

impl fmt::Debug for RasterCache {
    /// The fields, the layer by the number of rasters it holds.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RasterCache")
            .field("rasters", &self.rasters.len())
            .field("guard", &self.guard)
            .field("boxes", &self.boxes)
            .field("last", &self.last)
            .field("full_only", &self.full_only)
            .field("shifted", &self.shifted)
            .finish()
    }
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
        self.rasters.len() == 0
    }

    /// Empties it, returning every raster, for the caller to release
    /// (when the scene's fills are replaced); the guard rectangle, the
    /// boxes, the last frame and the instances' curve-free marks go too.
    pub fn take_all(&mut self) -> Vec<RasterId> {
        self.guard = None;
        self.boxes = Boxes::default();
        self.last = None;
        self.resolved.curve_free = Vec::new();
        self.rasters.take_all()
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

/// What an error names: an instance (by its index) or a group (by its
/// number, from 1) of the scene's frame. Made into text only on the error
/// path. The second preparation also finds an instance's curve-free mark
/// by it.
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

/// What the second preparation's misses read, the same for every miss of
/// a frame.
struct Misses<'a> {
    /// The fills to treat as refused.
    refuse: &'a [FillId],
    /// design/027: with shared levels on, each instance's curve-free mark
    /// ([`Resolved::curve_free`]) and the scene's set, for group clips.
    curve_free: Option<(&'a [bool], &'a BTreeSet<FillId>)>,
}

impl Misses<'_> {
    /// Whether the miss of `fill`, named by `what`, asks for its path at
    /// the shared level.
    fn shared(&self, what: Who, fill: FillId) -> bool {
        match (self.curve_free, what) {
            (None, _) => false,
            (Some((marks, _)), Who::Instance(n)) => marks[n],
            (Some((_, fills)), Who::Group(_)) => fills.contains(&fill),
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

/// A [`Preparation::Second`] frame's counts, beside its [`Built`] (whose
/// fields stay as they are); [`Built::prepared`] and [`Built::segments`]
/// count the fills prepared by R19 (clipped or refused) and their
/// segments.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SecondBuilt {
    /// The frame's level (the layer's after the commit).
    pub level: f64,
    /// Placed misses rasterized (`CommittedFlats::placed`).
    pub placed: usize,
    /// Their segments (`CommittedFlats::placed_segments`).
    pub placed_segments: usize,
    /// Misses not clipped that fell back to R19.
    pub refused: usize,
    /// Paths flattened and uploaded (`CommittedFlats::uploaded`).
    pub uploaded: usize,
    /// Retired flats released by this frame.
    pub flats_released: usize,
    /// `Layer::flats_held` after the frame.
    pub flats_held: usize,
    /// `Layer::flat_bytes_held` after the frame.
    pub flat_bytes_held: u64,
}

/// [`build_frame_guarded`] under [`Preparation::Second`] (design/017,
/// "The demo under the second preparation"): culling on the control box,
/// the layer's level, and a placed fill wherever the fill is not clipped
/// and not refused.
///
/// The full pass: G as [`build_frame_guarded`] makes it; the layer's
/// frame begun at ‖L‖_F (every fill has M = L); each instance and group
/// clip culled on its fill's control box under L, and oversized when
/// that box passes 2^14 px and its transformed control-point box does
/// too; a clipped fill requested with the
/// clipper (R19); any other fill requested with its flattened path at the
/// frame's level, placed at (L, its phase) when `place_figures` and
/// `validate_placed` accept it, else prepared by R19 as
/// [`build_frame_guarded`] prepares it (counted as refused). With the
/// layer's shared levels on (design/027), a fill of
/// [`DemoScene::curve_free`] is requested flattened at the shared level
/// and placed by [`place_shared`]. Then one `commit_flat`; the rasters of
/// other keys (the old level's included)
/// are [`Built::stale`], released by the caller after the render; the
/// retired flats (the old level's) are released here. A move within G
/// shifts the last frame, with no layer call: its [`SecondBuilt`]
/// carries the level and the held counts, every other count 0. On an
/// error the cache (G, the boxes and the layer's level included) and
/// the renderer are as they were.
pub fn build_frame_second<R: Intermediates + FlatRenderer>(
    scene: &DemoScene,
    view: &View,
    size: SurfaceSize,
    background: Color,
    renderer: &mut R,
    cache: &mut RasterCache,
) -> Result<(Built, SecondBuilt), String> {
    build_second(scene, view, size, background, renderer, cache, &[])
}

/// [`build_frame_second`], the fills of `refuse` treated as refused.
fn build_second<R: Intermediates + FlatRenderer + ?Sized>(
    scene: &DemoScene,
    view: &View,
    size: SurfaceSize,
    background: Color,
    renderer: &mut R,
    cache: &mut RasterCache,
    refuse: &[FillId],
) -> Result<(Built, SecondBuilt), String> {
    let (built, second) = build_with(
        scene,
        view,
        size,
        background,
        cache,
        true,
        Some(refuse),
        |layer| {
            let (committed, flats) = {
                scope!("layer_commit");
                layer
                    .commit_flat(renderer)
                    .map_err(|e| format!("rasterize: {e:?}"))?
            };
            scope!("release_due");
            let stale = layer.take_retired();
            // The demo never calls `issued`: every retiree is due, and a
            // release never waits. The rasters were taken above, so this
            // releases the retired flats only.
            let flats_released = layer
                .release_due_flat(renderer)
                .map_err(|e| format!("release: {e:?}"))?;
            let flat_bytes_held = layer
                .flat_bytes_held(renderer)
                .map_err(|e| format!("flat bytes: {e:?}"))?;
            let second = SecondBuilt {
                level: layer.level().ok_or("no level after a commit")?,
                placed: flats.placed,
                placed_segments: flats.placed_segments,
                refused: 0,
                uploaded: flats.uploaded,
                flats_released,
                flats_held: layer.flats_held(),
                flat_bytes_held,
            };
            Ok((committed, stale, Some(second)))
        },
    )?;
    Ok((built, second.ok_or("a second frame without its counts")?))
}

/// A fill placed for the frame: its key's want in the layer and its
/// offset; `None` when culled.
type Placed = Option<(Want, (i32, i32))>;

/// What a frame's commit gives: the layer's [`Committed`], the rasters
/// it retired (taken), and under [`Preparation::Second`] the frame's
/// counts but `refused`.
type Commit = (Committed<Held>, Vec<RasterId>, Option<SecondBuilt>);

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
    build_with(
        scene,
        view,
        size,
        background,
        cache,
        guarded,
        None,
        |layer| {
            let committed = {
                scope!("layer_commit");
                layer
                    .commit(renderer)
                    .map_err(|e| format!("rasterize: {e:?}"))?
            };
            let stale = layer.take_retired();
            Ok((committed, stale, None))
        },
    )
    .map(|(built, _)| built)
}

/// A frame: the move's shift when it applies, else the full pass, whose
/// commit is `commit`. `second` is `None` under [`Preparation::First`],
/// else the fills to treat as refused.
#[allow(clippy::too_many_arguments)]
fn build_with(
    scene: &DemoScene,
    view: &View,
    size: SurfaceSize,
    background: Color,
    cache: &mut RasterCache,
    guarded: bool,
    second: Option<&[FillId]>,
    commit: impl FnOnce(&mut Layer<Key, Held>) -> Result<Commit, String>,
) -> Result<(Built, Option<SecondBuilt>), String> {
    if let Some(b) = shift(
        scene,
        view,
        size,
        background,
        cache,
        guarded,
        second.is_some(),
    ) {
        cache.shifted = true;
        let counts = cache
            .last
            .as_ref()
            .and_then(|l| l.second)
            .map(|s| SecondBuilt {
                level: s.level,
                flats_held: s.flats_held,
                flat_bytes_held: s.flat_bytes_held,
                ..SecondBuilt::default()
            });
        return Ok((b, counts));
    }
    cache.shifted = false;
    // The full pass replaces the last frame on success; on an error there
    // is none to shift, and the frame's requests are dropped from the
    // layer, so it holds what it held before.
    cache.last = None;
    // To the end: with the copy kept for a move to shift.
    let mut slice = span!("full");
    let built = full(
        scene, view, size, background, cache, guarded, second, commit,
    )
    .inspect_err(|_| cache.rasters.abandon())?;
    slice.arg("instances", built.0.frame.instances.len());
    slice.arg("culled", built.0.culled);
    slice.arg("clipped", built.0.clipped);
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
            second: built.2,
        });
    }
    Ok((built.0, built.2))
}

/// A move's frame: the last one with every instance's and group clip's
/// offset moved by the pan (a multi-app instance's clip mapped again, as
/// [`window_clip`] maps it, which its clamping to the surface needs),
/// when `view` is a move from the last frame's view of the same scene and
/// size and, guarded, G still holds. Nothing is hashed, prepared or
/// released. `None` (the full pass to run) otherwise, or when an offset
/// or clip would leave its range: the full pass then reports it, or when
/// the last frame was not drawn by the preparation `second` names.
fn shift(
    scene: &DemoScene,
    view: &View,
    size: SurfaceSize,
    background: Color,
    cache: &mut RasterCache,
    guarded: bool,
    second: bool,
) -> Option<Built> {
    if cache.full_only {
        return None;
    }
    let last = cache.last.as_mut()?;
    if last.guarded != guarded
        || last.second.is_some() != second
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
    scope!("shift", items = last.frame.instances.len());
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

/// The full pass: every instance placed, culled and clipped, and its key
/// requested from the layer, which lends its `Preparer` to prepare the
/// fills it lacks; then one commit (`commit`) rasterizes them, and the
/// rasters the frame did not request are taken as stale. Under
/// [`Preparation::Second`] (`second` the fills to treat as refused) the
/// layer's frame is begun at ‖L‖_F, culling and the oversized test go by
/// the control box, and a fill not clipped is requested with its
/// flattened path ([`build_frame_second`]). Returns the frame, per frame
/// instance its index in the scene's instances, and the second
/// preparation's counts. On an error the frame's requests may be left in
/// the layer: the caller abandons them.
#[allow(clippy::too_many_arguments)]
fn full(
    scene: &DemoScene,
    view: &View,
    size: SurfaceSize,
    background: Color,
    cache: &mut RasterCache,
    guarded: bool,
    second: Option<&[FillId]>,
    commit: impl FnOnce(&mut Layer<Key, Held>) -> Result<Commit, String>,
) -> Result<(Built, Vec<usize>, Option<SecondBuilt>), String> {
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
    // Boxes computed for this frame: those the cache lacks under this L
    // (every fill's after a change of L). The control boxes under L (the
    // second preparation's) are computed per instance from its resolved
    // control box: four points through L cost less than a map's search
    // and insertion, so a fill named twice computes its box twice.
    let mut boxes: WordMap<FillId, Option<[f64; 4]>> = WordMap::default();
    let same_l = cache.boxes.l == l;
    let mut culled = 0;
    // Each instance's anchor, fill and control box: the cache's when they
    // still match the scene, else found again.
    let mut resolved = {
        scope!("resolve");
        let held = std::mem::take(&mut cache.resolved);
        if held.holds(scene) {
            held
        } else {
            Resolved::of(scene)
        }
    };
    // The second preparation: the frame's level, begun before the first
    // request from ‖L‖_F (every fill has M = L), and the misses not
    // clipped that fall back to R19.
    let level = second.map(|_| {
        cache
            .rasters
            .begin_frame(frobenius([m[0][0], m[0][1], m[1][0], m[1][1]]))
    });
    let sharing = second.is_some() && cache.rasters.shared_levels().is_some();
    if sharing {
        resolved.mark(scene);
    }
    // One reference, so that each request lends its miss closure no more
    // with shared levels than without.
    let misses = &Misses {
        refuse: second.unwrap_or(&[]),
        curve_free: sharing.then_some((&resolved.curve_free, &scene.curve_free)),
    };
    let mut refused = 0usize;
    // Places `fill`, whose anchor is `a`, whose fill is `f` and whose
    // control box is `control` (`None` where the scene lacks it), at its
    // anchor plus (dx, dy): culled (guarded, `cull` set, its box missing
    // G), clipped (guarded, oversized) or whole.
    let mut placed = |fill: FillId,
                      a: Option<&[f64; 2]>,
                      f: Option<&Fill>,
                      control: Option<[f64; 4]>,
                      dx: i32,
                      dy: i32,
                      cull: bool,
                      what: Who|
     -> Result<Placed, String> {
        let a = a.ok_or_else(|| format!("{what}: no anchor for {fill}"))?;
        let f = f.ok_or_else(|| format!("{what}: no {fill}"))?;
        if f.transform != Transform::IDENTITY {
            return Err(format!(
                "{what}: {fill} has a transform; the demo's fills have none"
            ));
        }
        let p = place(view, [a[0] + f64::from(dx), a[1] + f64::from(dy)])
            .ok_or_else(|| format!("{what}: no placement for {fill}"))?;
        // Guarded: the fill's box under L, culling and the oversized test.
        // Under the first preparation the box is the transformed
        // control-point box (cached per L); under the second it is the
        // control box (computed here), and the transformed control-point
        // box decides "oversized" only when the control box passes 2^14
        // px.
        let mut clip_at: Option<[i64; 4]> = None;
        let mut origin = [0i64; 2];
        if let Some((g, o)) = region {
            let exact = |boxes: &mut WordMap<FillId, Option<[f64; 4]>>| {
                cached(same_l, &cache.boxes.of, boxes, fill, || {
                    clip::transformed_box(&f.path, m)
                })
            };
            let b = match level {
                None => exact(&mut boxes),
                Some(_) => control_under(control, m),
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
            let reaches = |b: &[f64; 4]| b.iter().any(|v| v.abs() > OVERSIZED_PX);
            let oversized = match level {
                None => reaches(&b),
                Some(_) if !reaches(&b) => false,
                Some(_) => match exact(&mut boxes) {
                    Some(e) if e.iter().any(|v| v.is_nan()) => {
                        return Err(format!("{what}: {fill} has a point that is not finite"));
                    }
                    Some(e) => reaches(&e),
                    None => false,
                },
            };
            if oversized {
                clip_at = Some(g);
                origin = o;
            }
        }
        let key = Key {
            fill,
            l,
            phase: p.phase.map(f64::to_bits),
            clip: clip_at.map(|_| [p.offset[0] - origin[0], p.offset[1] - origin[1]]),
            level: match (level, clip_at) {
                (Some(level), None) => level.to_bits(),
                _ => 0,
            },
        };
        // Under the second preparation a fill not clipped is requested
        // with its flattened path at the frame's level and placed, each
        // validated once into its witness (design/018 section 3); refused
        // (by `place_figures`, `validate_placed`, its flattening or
        // `misses`), it is prepared by R19 as under the first. With shared
        // levels on, a miss of a curve-free fill asks for its path at the
        // shared level.
        if let (Some(_), None) = (level, clip_at) {
            let refused = &mut refused;
            let want = cache.rasters.request_with(
                key,
                |preparer, flats| -> Result<(Make, Held), String> {
                    let shared = misses.shared(what, fill);
                    let flat = if shared {
                        flats.request_flat_shared(u64::from(fill.0), || {
                            CheckedFlat::new(flatten(&f.path, f.rule, SHARED_LEVEL)?)
                        })
                    } else {
                        flats.request_flat_checked(u64::from(fill.0), |level| {
                            CheckedFlat::new(flatten(&f.path, f.rule, level)?)
                        })
                    };
                    let lm = Transform::new(m[0][0], m[0][1], m[1][0], m[1][1]);
                    let placement = match flat {
                        Ok((r, fig)) if !misses.refuse.contains(&fill) => {
                            let pl = if shared {
                                place_shared(&fig, lm, p.phase, flats.level())
                            } else {
                                place_figures(&fig, lm, p.phase)
                            };
                            match pl {
                                Ok(pl) => CheckedPlaced::new(&fig, pl).ok().map(|c| (r, c)),
                                Err(_) => None,
                            }
                        }
                        _ => None,
                    };
                    match placement {
                        Some((r, pl)) => Ok((
                            Make::PlacedChecked(r, pl),
                            Held {
                                clipped: false,
                                shortened: 0,
                            },
                        )),
                        None => {
                            *refused += 1;
                            let s = view.inverse_linear(p.phase);
                            let (prepared, held) = prepare_whole(preparer, f, m, s, what)?;
                            Ok((Make::Prepared(prepared), held))
                        }
                    }
                },
            )?;
            return Ok(Some((want, offset_i32(p.offset, what)?)));
        }
        // A miss prepares through the layer's `Preparer`; a clipped
        // fill by the clipper, which prepares on its own.
        let want = cache
            .rasters
            .request(key, |preparer| -> Result<_, String> {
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
                        let held = Held {
                            clipped: true,
                            shortened: c.shortened,
                        };
                        Ok((c.fill, held))
                    }
                    None => prepare_whole(preparer, f, m, s, what),
                }
            })?;
        let offset = if clip_at.is_some() { origin } else { p.offset };
        Ok(Some((want, offset_i32(offset, what)?)))
    };
    let surface = Rect::of_surface(size);
    let mut instances = Vec::with_capacity(scene.desc.frame.instances.len());
    let mut sources = Vec::new();
    let slice = span!("place_instances", items = scene.desc.frame.instances.len());
    for (n, (inst, ((_, a, f), &control))) in scene
        .desc
        .frame
        .instances
        .iter()
        .zip(resolved.instances.iter().zip(&resolved.controls))
        .enumerate()
    {
        let Some((k, (dx, dy))) = placed(
            inst.fill,
            a.as_ref(),
            f.as_deref(),
            control,
            inst.dx,
            inst.dy,
            true,
            Who::Instance(n),
        )?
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
    drop(slice);
    let mut groups = Vec::with_capacity(scene.desc.frame.groups.len());
    let slice = span!("place_groups", items = scene.desc.frame.groups.len());
    for (n, g) in scene.desc.frame.groups.iter().enumerate() {
        let clip = match g.clip {
            Some(c) => {
                let fill = FillId(c.raster.0);
                let what = Who::Group(n + 1);
                let a = scene.anchors.get(&fill);
                let f = scene.desc.fills.get(&fill).map(|f| &**f);
                let control = scene.control_boxes.get(&fill).copied();
                match placed(fill, a, f, control, c.dx, c.dy, false, what)? {
                    Some(p) => Some(p),
                    None => return Err(format!("{what}: its clip {fill} has no points")),
                }
            }
            None => None,
        };
        groups.push((g, clip));
    }
    drop(slice);
    let mut slice = span!("commit");
    let (committed, stale, counts) = commit(&mut cache.rasters)?;
    slice.arg("prepared", committed.prepared);
    slice.arg("segments", committed.segments);
    let flats = counts.unwrap_or_default();
    slice.arg("placed", flats.placed);
    slice.arg("uploaded", flats.uploaded);
    drop(slice);
    let counts = counts.map(|c| SecondBuilt { refused, ..c });
    scope!("assemble", items = instances.len());
    let (mut clipped, mut shortened) = (0, 0);
    for (_, held) in &committed.rasters {
        if held.clipped {
            clipped += 1;
            shortened += held.shortened;
        }
    }
    cache.resolved = resolved;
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
                raster: committed[k].0,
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
                    raster: committed[k].0,
                    dx,
                    dy,
                }),
            })
            .collect(),
        damage: vec![surface],
        paints: Vec::new(),
    };
    Ok((
        Built {
            frame,
            prepared: committed.prepared,
            segments: committed.segments,
            stale,
            culled,
            clipped,
            shortened,
            reguarded,
        },
        sources,
        counts,
    ))
}

/// A fill's box under the frame's L: the cache's (`held`) when it was
/// computed under the same L, else this frame's (`fresh`), made by
/// `make` once.
fn cached(
    same_l: bool,
    held: &WordMap<FillId, Option<[f64; 4]>>,
    fresh: &mut WordMap<FillId, Option<[f64; 4]>>,
    fill: FillId,
    make: impl FnOnce() -> Option<[f64; 4]>,
) -> Option<[f64; 4]> {
    match same_l.then(|| held.get(&fill)).flatten() {
        Some(b) => *b,
        None => *fresh.entry(fill).or_insert_with(make),
    }
}

/// A fill prepared whole by R19 (M = L, the path shifted by `s` =
/// L⁻¹·f), through the layer's `Preparer`.
fn prepare_whole(
    preparer: &mut Preparer,
    f: &Fill,
    m: [[f64; 2]; 2],
    s: [f64; 2],
    what: Who,
) -> Result<(PreparedFill, Held), String> {
    let path = map_points(&f.path, |q| Point::new(q.x + s[0], q.y + s[1]));
    let fill = Fill {
        path,
        rule: f.rule,
        transform: Transform::new(m[0][0], m[0][1], m[1][0], m[1][1]),
    };
    let prepared = preparer
        .prepare(&fill)
        .map_err(|e| format!("{what}: {e:?}"))?;
    let held = Held {
        clipped: false,
        shortened: 0,
    };
    Ok((prepared, held))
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

    /// It as a [`FlatRenderer`].
    pub fn flat(&mut self) -> &mut dyn FlatRenderer {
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
    preparation: Preparation,
    second: Option<SecondBuilt>,
    refused: Vec<FillId>,
}

impl Stage {
    /// A stage on a new renderer of `kind`, under [`Preparation::First`].
    pub fn new(kind: RendererKind) -> Result<Stage, String> {
        Stage::with_preparation(kind, Preparation::First)
    }

    /// A stage on a new renderer of `kind` under the preparation `p`.
    pub fn with_preparation(kind: RendererKind, p: Preparation) -> Result<Stage, String> {
        Ok(Stage {
            renderer: DemoRenderer::new(kind)?,
            cache: RasterCache::new(),
            preparation: p,
            second: None,
            refused: Vec::new(),
        })
    }

    /// Its preparation.
    pub fn preparation(&self) -> Preparation {
        self.preparation
    }

    /// Releases every raster and flat held (as [`Stage::clear`]), then
    /// sets `p`.
    pub fn set_preparation(&mut self, p: Preparation) -> Result<(), String> {
        let cleared = self.clear();
        self.preparation = p;
        self.second = None;
        cleared
    }

    /// The last frame's [`SecondBuilt`]; `None` under
    /// [`Preparation::First`].
    pub fn second(&self) -> Option<SecondBuilt> {
        self.second
    }

    /// The retention layer's current level.
    pub fn level(&self) -> Option<f64> {
        self.cache.rasters.level()
    }

    /// design/018 section 2 (a): sets levels kept, 1 or 2, on the
    /// stage's layer, which [`Stage::switch`] keeps for the renderer it
    /// switches to. Panics as `Layer::set_levels_kept` does. Under
    /// [`Preparation::First`] it changes nothing drawn.
    pub fn set_levels_kept(&mut self, n: u8) {
        self.cache.rasters.set_levels_kept(n);
    }

    /// design/018 section 2 (a): the stage's levels kept, its layer's.
    pub fn levels_kept(&self) -> u8 {
        self.cache.rasters.levels_kept()
    }

    /// design/027 section 5: sets, between frames, `Layer::set_shared_levels`
    /// on the stage's layer: with `Some(cap)`, the second preparation holds
    /// each fill of [`DemoScene::curve_free`] flattened once for every
    /// level, under a cap in bytes; `None`, the default, is off. The
    /// setting is kept by [`Stage::switch`], [`Stage::clear`] and
    /// [`Stage::set_preparation`]. It changes no frame's bytes, only the
    /// flat counts of [`Stage::second`]. Going off retires the shared
    /// flats, which the next frame that is not a move releases.
    pub fn set_shared_levels(&mut self, cap: Option<u64>) {
        self.cache.rasters.set_shared_levels(cap);
    }

    /// design/027: the cap in bytes when the setting is on, else `None`.
    pub fn shared_levels(&self) -> Option<u64> {
        self.cache.rasters.shared_levels()
    }

    /// design/027: the shared flats the stage's layer holds, which
    /// [`SecondBuilt::flats_held`] includes.
    pub fn flats_shared(&self) -> usize {
        self.cache.rasters.flats_shared()
    }

    /// Tests: the fills `fills` are treated as refused by the second
    /// preparation, and prepared by R19.
    #[doc(hidden)]
    pub fn refuse_fills(&mut self, fills: Vec<FillId>) {
        self.refused = fills;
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
        self.cache.rasters.forget_all();
        let RasterCache {
            rasters, full_only, ..
        } = std::mem::take(&mut self.cache);
        self.cache = RasterCache {
            rasters,
            full_only,
            ..RasterCache::new()
        };
        Ok(())
    }

    /// Releases every raster the cache holds and every flat path its layer
    /// holds (the scene's fills are being replaced); the first release
    /// error, after trying them all.
    pub fn clear(&mut self) -> Result<(), String> {
        let ids = self.cache.take_all();
        let flats = self.cache.rasters.take_all_flats();
        let rasters = self.release(&ids);
        let r = self.renderer.flat();
        let mut first = rasters;
        for id in flats {
            if let Err(e) = r.release_flat(id)
                && first.is_ok()
            {
                first = Err(format!("release_flat: {e:?}"));
            }
        }
        first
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
    /// demo's frame, with culling and clipping against G; under
    /// [`Preparation::Second`], [`build_frame_second`] (the fills given to
    /// [`Stage::refuse_fills`] treated as refused), its counts kept as
    /// [`Stage::second`].
    pub fn build(
        &mut self,
        scene: &DemoScene,
        view: &View,
        size: SurfaceSize,
        background: Color,
    ) -> Result<Built, String> {
        if self.preparation == Preparation::Second {
            let refuse = &self.refused;
            let cache = &mut self.cache;
            let (built, second) = match &mut self.renderer {
                DemoRenderer::Cpu(r) => {
                    build_second(scene, view, size, background, r, cache, refuse)
                }
                DemoRenderer::Simd(r) => {
                    build_second(scene, view, size, background, r, cache, refuse)
                }
                DemoRenderer::Metal(r) => {
                    build_second(scene, view, size, background, r.as_mut(), cache, refuse)
                }
            }?;
            self.second = Some(second);
            counter("rasters_held", self.cache.len() as u64);
            counter("flats_held", second.flats_held as u64);
            counter("flat_bytes_held", second.flat_bytes_held);
            return Ok(built);
        }
        let built = build_frame_guarded(
            scene,
            view,
            size,
            background,
            self.renderer.renderer(),
            &mut self.cache,
        )?;
        counter("rasters_held", self.cache.len() as u64);
        counter("flats_held", 0);
        counter("flat_bytes_held", 0);
        Ok(built)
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

    /// design/017's `Key` rule: a level-0 key hashes, with the layer's
    /// hasher, exactly as today's four-field key (fill, L, phase, clip,
    /// derived `Hash`) and as those four fields hashed in that order; two
    /// keys differing only in level are unequal, and a nonzero level
    /// changes the hash.
    #[test]
    fn a_level_zero_key_hashes_as_the_four_field_key() {
        use std::hash::BuildHasher;
        #[derive(Hash)]
        struct Four {
            fill: FillId,
            l: [u64; 4],
            phase: [u64; 2],
            clip: Option<[i64; 2]>,
        }
        let b = WordBuild;
        let keys = [
            Key {
                fill: FillId(7),
                l: [1.5f64, 0.0, 0.0, 1.5].map(f64::to_bits),
                phase: [0.25f64, -0.125].map(f64::to_bits),
                clip: None,
                level: 0,
            },
            Key {
                fill: FillId(123_456),
                l: [3.0f64, -0.5, 0.5, 3.0].map(f64::to_bits),
                phase: [-0.5f64, 0.5].map(f64::to_bits),
                clip: Some([-40, 1 << 33]),
                level: 0,
            },
        ];
        for k in keys {
            let four = Four {
                fill: k.fill,
                l: k.l,
                phase: k.phase,
                clip: k.clip,
            };
            assert_eq!(b.hash_one(k), b.hash_one(&four), "{k:?}");
            let mut h = b.build_hasher();
            k.fill.hash(&mut h);
            k.l.hash(&mut h);
            k.phase.hash(&mut h);
            k.clip.hash(&mut h);
            assert_eq!(b.hash_one(k), h.finish(), "{k:?}: in order");
            for level in [1.0f64, 2.0, 16.0, 0.5] {
                let leveled = Key {
                    level: level.to_bits(),
                    ..k
                };
                assert_ne!(leveled, k, "{k:?} at level {level}");
                assert_ne!(b.hash_one(leveled), b.hash_one(k), "{k:?} at {level}");
            }
            let (a, c) = (
                Key {
                    level: 2f64.to_bits(),
                    ..k
                },
                Key {
                    level: 4f64.to_bits(),
                    ..k
                },
            );
            assert_ne!(a, c);
        }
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

#[cfg(test)]
mod resolved_tests {
    //! The instances' anchors and fills found once ([`Resolved`]) against
    //! a search of each of the scene's two maps per instance.
    //!
    //! Mutations, each run and restored (D-19): `Resolved::of` taking
    //! every instance's anchor as missing: caught by all three;
    //! `holds` not comparing the fills' addresses: caught by
    //! `resolved_equals_the_searches` and
    //! `a_changed_scene_is_resolved_again`; `holds` not comparing the
    //! anchors: caught by the same two.
    //!
    //! The control boxes, resolved with them, against a search of
    //! `control_boxes`. Mutations, each run and restored (D-19):
    //! `Resolved::of` taking every control box as missing: caught by
    //! `resolved_control_boxes_equal_the_map` and
    //! `control_boxes_on_a_resolved_cache_are_the_scene_s`; `holds` not
    //! comparing the control boxes: caught by the same two;
    //! `control_under` taking L transposed: caught by
    //! `resolved_control_boxes_equal_the_map` (its rotations).

    use super::tests::{SIZE, snippet};
    use super::*;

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

        /// One time in `n`.
        fn one_in(&mut self, n: u64) -> bool {
            self.next().is_multiple_of(n)
        }
    }

    /// Every instance's resolved anchor and fill equal the two searches.
    fn assert_resolves(r: &Resolved, scene: &DemoScene) {
        assert_eq!(r.instances.len(), scene.desc.frame.instances.len());
        for (n, ((id, a, f), inst)) in r
            .instances
            .iter()
            .zip(&scene.desc.frame.instances)
            .enumerate()
        {
            assert_eq!(*id, inst.fill, "instance {n}");
            let want_a = scene.anchors.get(&inst.fill).map(|a| a.map(f64::to_bits));
            assert_eq!(a.map(|a| a.map(f64::to_bits)), want_a, "instance {n}");
            match (f, scene.desc.fills.get(&inst.fill)) {
                (Some(f), Some(g)) => assert!(Arc::ptr_eq(f, g), "instance {n}"),
                (None, None) => {}
                (f, g) => panic!("instance {n}: {f:?} against {g:?}"),
            }
        }
    }

    /// Seeded changes to a multi-app scene (anchors and fills removed,
    /// instances naming a fill the scene lacks, fills replaced, anchors
    /// moved): the resolved vector equals the searches for every
    /// instance, and a resolved vector of the scene before a change no
    /// longer holds after it.
    #[test]
    fn resolved_equals_the_searches() {
        let base =
            multiapp_scene("glyph", MultiAppKind::Glyph, SurfaceSize::new(320, 200)).unwrap();
        assert!(base.desc.frame.instances.len() > 50);
        let mut rng = Rng(83);
        let (mut no_anchor, mut no_fill) = (0, 0);
        for _ in 0..20 {
            let mut scene = base.clone();
            let ids: Vec<FillId> = scene.desc.fills.keys().copied().collect();
            for id in &ids {
                if rng.one_in(10) {
                    scene.anchors.remove(id);
                }
                if rng.one_in(10) {
                    scene.desc.fills.remove(id);
                }
            }
            for inst in &mut scene.desc.frame.instances {
                if rng.one_in(30) {
                    inst.fill = FillId(u32::MAX);
                }
            }
            let r = Resolved::of(&scene);
            assert_resolves(&r, &scene);
            assert!(r.holds(&scene));
            no_anchor += r.instances.iter().filter(|i| i.1.is_none()).count();
            no_fill += r.instances.iter().filter(|i| i.2.is_none()).count();
            // One change of each kind, each on its own.
            let id = *scene.anchors.keys().next().unwrap();
            let mut moved = scene.clone();
            moved.anchors.insert(id, [0.5, -0.5]);
            assert!(!r.holds(&moved));
            assert_resolves(&Resolved::of(&moved), &moved);
            let id = *scene.desc.fills.keys().next().unwrap();
            let mut replaced = scene.clone();
            let copy = Arc::new((*replaced.desc.fills[&id]).clone());
            replaced.desc.fills.insert(id, copy);
            assert!(!r.holds(&replaced));
            assert_resolves(&Resolved::of(&replaced), &replaced);
            let mut renamed = scene.clone();
            renamed.desc.frame.instances[0].fill = FillId(u32::MAX - 1);
            assert!(!r.holds(&renamed));
            assert_resolves(&Resolved::of(&renamed), &renamed);
        }
        assert!(no_anchor > 0 && no_fill > 0, "{no_anchor} {no_fill}");
    }

    /// design/027: a clear makes the next frame find the instances' marks
    /// again, though no fill was replaced: with the marks taken out of the
    /// scene nothing is shared; with them back, after a clear, the
    /// snippet's curve-free fills are.
    #[test]
    fn a_clear_finds_the_curve_free_marks_again() {
        let mut scene = snippet();
        let home = View::home(scene.home, (SIZE.width, SIZE.height)).unwrap();
        let marks = std::mem::take(&mut scene.curve_free);
        assert!(!marks.is_empty());
        let mut stage = Stage::with_preparation(RendererKind::Cpu, Preparation::Second).unwrap();
        stage.set_shared_levels(Some(u64::MAX));
        let built = stage.build(&scene, &home, SIZE, Color::WHITE).unwrap();
        assert_eq!(stage.flats_shared(), 0);
        stage.release(&built.stale).unwrap();
        scene.curve_free = marks;
        stage.clear().unwrap();
        stage.build(&scene, &home, SIZE, Color::WHITE).unwrap();
        assert_eq!(stage.flats_shared(), scene.curve_free.len());
    }

    /// The first instance naming `fill`.
    fn first_of(scene: &DemoScene, fill: FillId) -> usize {
        scene
            .desc
            .frame
            .instances
            .iter()
            .position(|i| i.fill == fill)
            .unwrap()
    }

    /// A missing anchor or fill is the full pass's error, as the searches
    /// gave it, on a fresh cache and on one whose last frame resolved the
    /// scene before the change; restored, the frame builds again.
    #[test]
    fn missing_entries_are_errors_at_the_frame() {
        let scene = snippet();
        let home = View::home(scene.home, (SIZE.width, SIZE.height)).unwrap();
        let mut r = CpuRenderer::new();
        let fill = scene.desc.frame.instances.last().unwrap().fill;
        let n = first_of(&scene, fill);
        for guarded in [false, true] {
            let mut cache = RasterCache::new();
            cache.full_only = true;
            let mut make = |s: &DemoScene, c: &mut RasterCache| {
                build(s, &home, SIZE, Color::WHITE, &mut r, c, guarded)
            };
            make(&scene, &mut cache).unwrap();
            let mut s = scene.clone();
            s.anchors.remove(&fill);
            let want = format!("instance {n}: no anchor for {fill}");
            assert_eq!(make(&s, &mut cache).unwrap_err(), want);
            assert_eq!(make(&s, &mut RasterCache::new()).unwrap_err(), want);
            // Both missing: the anchor is named, as before.
            s.desc.fills.remove(&fill);
            assert_eq!(make(&s, &mut cache).unwrap_err(), want);
            let mut s = scene.clone();
            s.desc.fills.remove(&fill);
            let want = format!("instance {n}: no {fill}");
            assert_eq!(make(&s, &mut cache).unwrap_err(), want);
            assert_eq!(make(&s, &mut RasterCache::new()).unwrap_err(), want);
            make(&scene, &mut cache).unwrap();
        }
    }

    /// On one cache, a scene changed in place between full passes (an
    /// anchor moved, a fill replaced by one with a transform) builds as
    /// on a fresh cache.
    #[test]
    fn a_changed_scene_is_resolved_again() {
        let mut scene = snippet();
        let home = View::home(scene.home, (SIZE.width, SIZE.height)).unwrap();
        let mut r = CpuRenderer::new();
        let mut cache = RasterCache::new();
        cache.full_only = true;
        build_frame(&scene, &home, SIZE, Color::WHITE, &mut r, &mut cache).unwrap();
        let fill = scene.desc.frame.instances[0].fill;
        let a = scene.anchors[&fill];
        scene.anchors.insert(fill, [a[0] + 3.0, a[1] - 2.0]);
        let got = build_frame(&scene, &home, SIZE, Color::WHITE, &mut r, &mut cache).unwrap();
        let mut fresh = RasterCache::new();
        let mut r2 = CpuRenderer::new();
        let want = build_frame(&scene, &home, SIZE, Color::WHITE, &mut r2, &mut fresh).unwrap();
        let offsets = |b: &Built| -> Vec<(i32, i32)> {
            b.frame.instances.iter().map(|i| (i.dx, i.dy)).collect()
        };
        assert_eq!(offsets(&got), offsets(&want));
        let f = scene.desc.fills[&fill].clone();
        scene.desc.fills.insert(
            fill,
            Arc::new(Fill {
                path: f.path.clone(),
                rule: f.rule,
                transform: Transform::new(2.0, 0.0, 0.0, 2.0),
            }),
        );
        let e = build_frame(&scene, &home, SIZE, Color::WHITE, &mut r, &mut cache).unwrap_err();
        let n = first_of(&scene, fill);
        assert_eq!(
            e,
            format!("instance {n}: {fill} has a transform; the demo's fills have none")
        );
    }

    /// The snippet with its first fill's path emptied (no point, so no
    /// control box, as `load_scene` computes them), named by an instance.
    fn with_a_pointless_fill() -> (DemoScene, FillId) {
        let mut scene = snippet();
        let id = scene.desc.frame.instances[0].fill;
        let f = (*scene.desc.fills[&id]).clone();
        scene.desc.fills.insert(
            id,
            Arc::new(Fill {
                path: Path { commands: vec![] },
                ..f
            }),
        );
        scene.control_boxes = control_boxes(&scene.desc);
        assert!(!scene.control_boxes.contains_key(&id));
        (scene, id)
    }

    /// Seeded changes to the snippet (control boxes removed, instances
    /// naming a fill the scene lacks, a fill with no point): every
    /// instance's resolved control box equals the map's, bit for bit, and
    /// under seeded views with rotation, shear and zoom its box under L
    /// equals `control_box_under` of the map's box; a resolved vector of
    /// the scene before a change of a control box no longer holds after it.
    #[test]
    fn resolved_control_boxes_equal_the_map() {
        let (base, pointless) = with_a_pointless_fill();
        let home = View::home(base.home, (SIZE.width, SIZE.height)).unwrap();
        let mut rng = Rng(17);
        let unit = |rng: &mut Rng| (rng.next() >> 11) as f64 / (1u64 << 53) as f64;
        let bits = |b: Option<[f64; 4]>| b.map(|b| b.map(f64::to_bits));
        let (mut missing, mut rotated) = (0, 0);
        for _ in 0..20 {
            let mut scene = base.clone();
            let ids: Vec<FillId> = scene.control_boxes.keys().copied().collect();
            for id in &ids {
                if rng.one_in(8) {
                    scene.control_boxes.remove(id);
                }
            }
            for inst in &mut scene.desc.frame.instances[1..] {
                if rng.one_in(10) {
                    inst.fill = FillId(u32::MAX);
                }
            }
            let r = Resolved::of(&scene);
            assert!(r.holds(&scene));
            assert_eq!(r.controls.len(), scene.desc.frame.instances.len());
            let mut views = vec![home];
            for _ in 0..4 {
                let mut v = home;
                v.zoom_about(0.25 + 8.0 * unit(&mut rng), [160.0, 100.0]);
                v.rotate_about(6.3 * unit(&mut rng), [unit(&mut rng) * 320.0, 90.0]);
                views.push(v);
            }
            for (n, (inst, &got)) in scene
                .desc
                .frame
                .instances
                .iter()
                .zip(&r.controls)
                .enumerate()
            {
                let want = scene.control_boxes.get(&inst.fill).copied();
                assert_eq!(bits(got), bits(want), "instance {n}");
                missing += usize::from(want.is_none());
                for v in &views {
                    let m = v.matrix();
                    rotated += usize::from(m[0][1] != 0.0);
                    assert_eq!(
                        bits(control_under(got, m)),
                        bits(want.map(|b| control_box_under(b, m))),
                        "instance {n} under {m:?}"
                    );
                }
            }
            assert_eq!(r.controls[0], None, "the fill {pointless} has no point");
            // A control box changed, and one removed: no longer held.
            let id = *scene.control_boxes.keys().next().unwrap();
            let mut grown = scene.clone();
            grown.control_boxes.get_mut(&id).unwrap()[2] += 1.0;
            assert!(!r.holds(&grown));
            let mut removed = scene.clone();
            removed.control_boxes.remove(&id);
            assert!(!r.holds(&removed));
        }
        assert!(missing > 20 && rotated > 0, "{missing} {rotated}");
    }

    /// Under the second preparation, on one cache whose last frame
    /// resolved the scene, a rotated frame after a change of the scene's
    /// control boxes is the fresh cache's: a box with a point that is not
    /// finite is the same error; a fill whose box is removed is culled
    /// (no points), as is the fill with no point from the start.
    #[test]
    fn control_boxes_on_a_resolved_cache_are_the_scene_s() {
        let (scene, pointless) = with_a_pointless_fill();
        let mut view = View::home(scene.home, (SIZE.width, SIZE.height)).unwrap();
        view.rotate_about(0.7, [160.0, 100.0]);
        view.zoom_about(1.3, [100.0, 60.0]);
        // A frame on `c`, whose renderer is `r`.
        let frame = |s: &DemoScene, r: &mut CpuRenderer, c: &mut RasterCache| {
            build_frame_second(s, &view, SIZE, Color::WHITE, r, c).map(|(b, _)| b)
        };
        let fresh = |s: &DemoScene| frame(s, &mut CpuRenderer::new(), &mut RasterCache::new());
        let mut r = CpuRenderer::new();
        let offsets = |b: &Built| -> Vec<(i32, i32)> {
            b.frame.instances.iter().map(|i| (i.dx, i.dy)).collect()
        };
        let mut cache = RasterCache::new();
        cache.full_only = true;
        let base = frame(&scene, &mut r, &mut cache).unwrap();
        // The pointless fill's instance, culled.
        assert!(base.culled >= 1);
        let fill = scene.desc.frame.instances.last().unwrap().fill;
        assert_ne!(fill, pointless);
        let n = first_of(&scene, fill);
        let mut nan = scene.clone();
        nan.control_boxes.get_mut(&fill).unwrap()[1] = f64::NAN;
        let want = format!("instance {n}: {fill} has a point that is not finite");
        assert_eq!(frame(&nan, &mut r, &mut cache).unwrap_err(), want);
        assert_eq!(fresh(&nan).unwrap_err(), want);
        let mut gone = scene.clone();
        gone.control_boxes.remove(&fill);
        let got = frame(&gone, &mut r, &mut cache).unwrap();
        let want = fresh(&gone).unwrap();
        let named = gone
            .desc
            .frame
            .instances
            .iter()
            .filter(|i| i.fill == fill)
            .count();
        assert_eq!(got.culled, base.culled + named);
        assert_eq!((got.culled, offsets(&got)), (want.culled, offsets(&want)));
        let again = frame(&scene, &mut r, &mut cache).unwrap();
        assert_eq!(
            (again.culled, offsets(&again)),
            (base.culled, offsets(&base))
        );
    }
}
