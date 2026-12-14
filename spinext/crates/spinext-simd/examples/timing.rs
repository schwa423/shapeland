// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Timing of `simd` against `cpu`, `vello_cpu`, Forma and resvg.
//!
//! ```text
//! cargo run --release -p spinext-simd --example simd-timing -- OUT.tsv [--png DIR] [--runs N]
//! ```
//!
//! Writes one tab-separated row per measurement to `OUT.tsv`, after `#`
//! comment lines naming the commit, date, machine, its thread count, the
//! load average at start and end, and what each column means. Progress
//! goes to standard error; nothing else is printed. With `--png DIR` it
//! also writes, per scene, `cpu`'s whole frame and each baseline's frame
//! as PNG files, for checking the baselines' translations by eye.
//!
//! Scenes: the three multi-app granularities at the generator's default
//! 1280 × 800, the same three with rounded window clips (radius
//! [`WINDOW_RADIUS`]), and five corpus entries (left out with a note when
//! the corpus is absent).
//!
//! For `cpu`, and for `simd` with scalar and with vector kernels at 1, 2,
//! 4 and 8 threads, each a measurement of its own:
//!
//! - "rasterize": every fill of the scene, prepared beforehand, rasterized
//!   on a renderer that holds no rasters, made before the timed region;
//! - "render": the frame rendered from rasters made beforehand, onto a
//!   (0, 0, 0, 0) target allocated before the timed region, at tile sizes
//!   4, 8 and 16, with damage over the whole surface and, for the
//!   multi-app scenes, with two partial damage rectangles.
//!
//! Also "prepare": every fill of the scene prepared (transformed and
//! flattened into segments) by `spinext_core::prepare`, which all Spinext
//! renderers share; it is timed once per scene.
//!
//! Before timing a setting on a scene, it renders each tile size and
//! damage once and asserts that `simd`'s bytes equal `cpu`'s.
//!
//! The baselines are each timed on one whole frame from a scene already
//! parsed or already built: `vello_cpu` from a translation of the frame
//! into its drawing calls (at 1 thread, and with 2, 4 and 8 worker
//! threads); Forma from a translation of the frame into a composition of
//! layers, built before the timed region, in a rayon pool of 1, 2, 4 and
//! 8 threads that the program builds; and resvg from the parsed SVG file
//! of a corpus entry. Their bytes are not asserted; the file records, as
//! comments, how far each baseline's frame is from `cpu`'s.
//!
//! Forma's timed region is its renderer's first render of a new
//! composition, on a new renderer, into a zeroed buffer, without a buffer
//! layer cache, so nothing from an earlier frame is reused. It holds line
//! generation (each layer's lines moved by its translation and made into
//! pixel-segment generators), segment generation (rasterizing the lines
//! into pixel segments), sorting the segments, and painting every tile
//! (clearing, coverage, clips, blending and writing sRGB bytes). Path
//! building is not in it: Forma flattens a path's curves into lines when
//! the path is inserted into a layer, while the composition is built. The
//! output's comment lines list where the translation approximates the
//! frame ([`FORMA_NOTES`]).
//!
//! Each time is the median of `--runs` runs (31 by default, at least 30)
//! after 3 untimed ones; the minimum and maximum are kept in the row.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::hint::black_box;
use std::path::{Path as FsPath, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use spinext_core::{
    Color, Fill, FillRule, Frame, Path, PathCommand, Point as CorePoint, PreparedFill, RasterId,
    Rect, Renderer, SurfaceSize, Target, TileSize,
};
use spinext_cpu::CpuRenderer;
use spinext_simd::{Kernels, SimdRenderer};
use spinext_testkit::corpus;
use spinext_testkit::goldens;
use spinext_testkit::multiapp::{Config, Granularity, MultiApp, WINDOW_RADIUS};
use spinext_testkit::scene::{FillId, SceneDesc, clip_fill, fill_bounds};
use vello_cpu::kurbo::{self, Affine, BezPath};

/// Untimed runs before the timed ones.
const WARMUP: usize = 3;

/// Timed runs per measurement by default.
const DEFAULT_RUNS: usize = 31;

/// The fewest timed runs allowed.
const MIN_RUNS: usize = 30;

/// Thread counts for the multithreaded renderers.
const THREADS: [usize; 4] = [1, 2, 4, 8];

/// Corpus entries, in increasing order of prepared segments.
const CORPUS: [&str; 5] = [
    "painting/fill/icc-color.svg",
    "painting/fill-opacity/nested.svg",
    "painting/stroke-dasharray/even-count.svg",
    "painting/opacity/group-opacity.svg",
    "painting/stroke/control-points-clamping-1.svg",
];

// ------------------------------------------------------------- measuring

/// The median, minimum and maximum of a measurement's timed runs, in
/// microseconds.
#[derive(Clone, Copy, Debug)]
struct Stats {
    median: f64,
    min: f64,
    max: f64,
}

/// Runs `body` [`WARMUP`] times untimed and then `runs` times timed, each
/// on a fresh state from `setup`. Only `body` is timed: `setup`, and
/// dropping the state afterwards, are outside the timed region.
fn measure<S>(runs: usize, mut setup: impl FnMut() -> S, mut body: impl FnMut(&mut S)) -> Stats {
    let mut times = Vec::with_capacity(runs);
    for i in 0..WARMUP + runs {
        let mut state = setup();
        let start = Instant::now();
        body(&mut state);
        let elapsed = start.elapsed();
        black_box(&state);
        drop(state);
        if i >= WARMUP {
            times.push(elapsed.as_secs_f64() * 1e6);
        }
    }
    times.sort_by(f64::total_cmp);
    Stats {
        median: times[times.len() / 2],
        min: times[0],
        max: times[times.len() - 1],
    }
}

// ---------------------------------------------------------------- scenes

/// A scene to time.
struct Scene {
    name: String,
    desc: SceneDesc,
    /// The corpus entry's SVG file, for resvg.
    svg: Option<PathBuf>,
    /// Whether the partial damages are timed (the multi-app scenes).
    partial: bool,
}

/// Two partial damages: a window-sized rectangle (a quarter of the
/// surface) and a 32 × 32 rectangle. Neither is aligned to a tile, so both
/// grow at every tile size.
fn partial_damages(size: SurfaceSize) -> [(&'static str, Rect); 2] {
    let (w, h) = (size.width as i32, size.height as i32);
    [
        (
            "window",
            Rect::new(w / 3 + 1, h / 3 + 1, w / 3 + 1 + w / 2, h / 3 + 1 + h / 2),
        ),
        (
            "32x32",
            Rect::new(w / 2 + 3, h / 2 + 5, w / 2 + 35, h / 2 + 37),
        ),
    ]
}

/// The damages timed for `scene`: the whole surface, then the partial
/// damages when the scene has them.
fn damages(scene: &Scene) -> Vec<(&'static str, Rect)> {
    let size = scene.desc.frame.size;
    let mut out = vec![("whole", Rect::of_surface(size))];
    if scene.partial {
        out.extend(partial_damages(size));
    }
    out
}

fn scenes(notes: &mut Vec<String>) -> Vec<Scene> {
    let mut out = Vec::new();
    for radius in [None, Some(WINDOW_RADIUS)] {
        for g in Granularity::ALL {
            let mut app = MultiApp::new(Config {
                granularity: g,
                ..Config::default()
            })
            .expect("synthetic glyphs need no font file");
            app.set_window_radius(radius);
            let (desc, _) = app.scene();
            let name = match radius {
                None => format!("multiapp {g:?}"),
                Some(_) => format!("multiapp {g:?} rounded"),
            };
            out.push(Scene {
                name,
                desc,
                svg: None,
                partial: true,
            });
        }
    }
    let dir = corpus::corpus_tests_dir();
    if dir.is_dir() {
        for rel in CORPUS {
            let scene = goldens::corpus_scene(&dir, rel).expect("manifest entry loads");
            let goldens::Content::Scene(desc) = scene.content else {
                unreachable!("corpus scenes are scene descriptions");
            };
            out.push(Scene {
                name: rel.to_owned(),
                desc,
                svg: Some(dir.join(rel)),
                partial: false,
            });
        }
    } else {
        notes.push(format!(
            "corpus entries left out: no corpus at {}",
            dir.display()
        ));
    }
    out
}

// ------------------------------------------------------------------- rows

/// One measurement.
struct Row {
    scene: String,
    surface: SurfaceSize,
    instances: usize,
    segments: usize,
    renderer: &'static str,
    kernels: &'static str,
    threads: usize,
    stage: &'static str,
    tile: Option<u32>,
    damage: &'static str,
    damage_rect: Option<Rect>,
    runs: usize,
    stats: Stats,
    /// For `cpu` and `simd` whole-surface renders: the rasterize median
    /// plus this render's median.
    with_rasterize: Option<f64>,
}

const COLUMNS: &str = "scene\tsurface\tinstances\tprepared_segments\trenderer\tkernels\tthreads\tstage\ttile\tdamage\tdamage_rect\truns\tmedian_us\tmin_us\tmax_us\trasterize_plus_render_us";

impl Row {
    fn line(&self) -> String {
        let opt = |v: Option<String>| v.unwrap_or_else(|| "-".to_owned());
        format!(
            "{}\t{}x{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:.1}\t{:.1}\t{:.1}\t{}",
            self.scene,
            self.surface.width,
            self.surface.height,
            self.instances,
            self.segments,
            self.renderer,
            self.kernels,
            self.threads,
            self.stage,
            opt(self.tile.map(|t| t.to_string())),
            self.damage,
            opt(self.damage_rect.map(|r| format!(
                "{}x{}@{},{}",
                r.x1 - r.x0,
                r.y1 - r.y0,
                r.x0,
                r.y0
            ))),
            self.runs,
            self.stats.median,
            self.stats.min,
            self.stats.max,
            opt(self.with_rasterize.map(|v| format!("{v:.1}"))),
        )
    }
}

/// What the rows of one scene share.
struct SceneInfo<'a> {
    name: &'a str,
    surface: SurfaceSize,
    instances: usize,
    segments: usize,
}

impl SceneInfo<'_> {
    #[allow(clippy::too_many_arguments)]
    fn row(
        &self,
        renderer: &'static str,
        kernels: &'static str,
        threads: usize,
        stage: &'static str,
        tile: Option<u32>,
        damage: (&'static str, Option<Rect>),
        runs: usize,
        stats: Stats,
    ) -> Row {
        Row {
            scene: self.name.to_owned(),
            surface: self.surface,
            instances: self.instances,
            segments: self.segments,
            renderer,
            kernels,
            threads,
            stage,
            tile,
            damage: damage.0,
            damage_rect: damage.1,
            runs,
            stats,
            with_rasterize: None,
        }
    }
}

// --------------------------------------------------------- cpu and simd

/// The bytes `cpu` renders, from a (0, 0, 0, 0) target, for each damage
/// label and tile size.
type Reference = BTreeMap<(&'static str, u32), Vec<u8>>;

/// Times one setting of `cpu` or `simd` on `scene`, appending its rows.
/// `reference` is `None` for `cpu`, which fills it; for `simd` every
/// render is first asserted equal to it.
#[allow(clippy::too_many_arguments)]
fn measure_ours<R: Renderer>(
    scene: &Scene,
    info: &SceneInfo,
    prepared: &[(FillId, PreparedFill)],
    label: (&'static str, &'static str, usize),
    make: impl Fn() -> R,
    reference: &mut Reference,
    runs: usize,
    rows: &mut Vec<Row>,
) {
    let (renderer, kernels, threads) = label;
    let raster = measure(runs, &make, |r: &mut R| {
        for (_, fill) in prepared {
            black_box(r.rasterize(black_box(fill)).expect("rasterizes"));
        }
    });
    rows.push(info.row(
        renderer,
        kernels,
        threads,
        "rasterize",
        None,
        ("-", None),
        runs,
        raster,
    ));

    let mut r = make();
    let rasters: BTreeMap<FillId, RasterId> = prepared
        .iter()
        .map(|(id, fill)| (*id, r.rasterize(fill).expect("rasterizes")))
        .collect();
    let mut frame: Frame = scene
        .desc
        .to_frame(&rasters)
        .expect("every fill rasterized");
    let size = frame.size;
    for (damage, rect) in damages(scene) {
        frame.damage = vec![rect];
        for tile in TileSize::ALL {
            let t = tile.pixels();
            let mut target = Target::new(size);
            r.render(&frame, tile, &mut target).expect("renders");
            let bytes = target.into_bytes();
            match reference.get(&(damage, t)) {
                None => {
                    reference.insert((damage, t), bytes);
                }
                Some(expected) => assert!(
                    *expected == bytes,
                    "{renderer} ({kernels}, {threads} threads) differs from cpu on {}, \
                     damage {damage}, tile size {t}",
                    scene.name
                ),
            }
            let stats = measure(
                runs,
                || Target::new(size),
                |target| {
                    r.render(black_box(&frame), tile, target).expect("renders");
                },
            );
            let damage_rect = (damage != "whole").then_some(rect);
            let mut row = info.row(
                renderer,
                kernels,
                threads,
                "render",
                Some(t),
                (damage, damage_rect),
                runs,
                stats,
            );
            if damage == "whole" {
                row.with_rasterize = Some(raster.median + stats.median);
            }
            rows.push(row);
        }
    }
}

// ------------------------------------------------------------ colours

/// A premultiplied colour with an instance opacity applied, as straight
/// (not premultiplied) sRGB-encoded components in 0..=1. `None` when the
/// result is transparent, so drawing it changes nothing.
fn straight(c: Color, opacity: u8) -> Option<[f32; 4]> {
    if c.a == 0 || opacity == 0 {
        return None;
    }
    let a = f32::from(c.a);
    Some([
        f32::from(c.r) / a,
        f32::from(c.g) / a,
        f32::from(c.b) / a,
        a / 255.0 * f32::from(opacity) / 255.0,
    ])
}

// ------------------------------------------------------- translations

/// Instance `k`'s clip rectangle when it cuts into the instance's bounds
/// (so that drawing without it would change pixels outside it), else
/// `None`. Also `None` for an instance with no points.
fn cutting_clip(desc: &SceneDesc, k: usize) -> Option<Rect> {
    let inst = &desc.frame.instances[k];
    let b = fill_bounds(&desc.fills[&inst.fill])?;
    let c = inst.clip;
    let inside = c.x0 <= b.x0 + inst.dx
        && c.y0 <= b.y0 + inst.dy
        && b.x1 + inst.dx <= c.x1
        && b.y1 + inst.dy <= c.y1;
    (!inside).then_some(c)
}

/// `path` as a kurbo path, in path units.
fn bez_path(path: &Path) -> BezPath {
    let mut out = BezPath::new();
    let p = |q: &CorePoint| kurbo::Point::new(q.x, q.y);
    for cmd in &path.commands {
        match cmd {
            PathCommand::MoveTo(a) => out.move_to(p(a)),
            PathCommand::LineTo(a) => out.line_to(p(a)),
            PathCommand::QuadTo(c, a) => out.quad_to(p(c), p(a)),
            PathCommand::CubicTo(c1, c2, a) => out.curve_to(p(c1), p(c2), p(a)),
            PathCommand::Close => out.close_path(),
        }
    }
    out
}

/// A fill's transform followed by the offset (dx, dy).
fn affine(fill: &Fill, dx: i32, dy: i32) -> Affine {
    let m = fill.transform;
    // kurbo's coefficients [a, b, c, d, e, f] map (x, y) to
    // (a·x + c·y + e, b·x + d·y + f).
    Affine::new([m.m00, m.m10, m.m01, m.m11, f64::from(dx), f64::from(dy)])
}

fn peniko_rule(rule: FillRule) -> vello_cpu::peniko::Fill {
    match rule {
        FillRule::NonZero => vello_cpu::peniko::Fill::NonZero,
        FillRule::EvenOdd => vello_cpu::peniko::Fill::EvenOdd,
    }
}

type VelloColor = vello_cpu::color::AlphaColor<vello_cpu::color::Srgb>;

/// One drawing call of a frame translated for `vello_cpu`.
enum VelloOp {
    /// Opens a group as a layer: its clip path (path index, transform,
    /// fill rule) and its opacity.
    Push {
        clip: Option<(usize, Affine, vello_cpu::peniko::Fill)>,
        opacity: f32,
    },
    /// Closes the innermost layer.
    Pop,
    /// Draws an instance: path index, transform, fill rule, colour, and
    /// its clip rectangle when that cuts into it.
    Draw {
        path: usize,
        transform: Affine,
        rule: vello_cpu::peniko::Fill,
        color: VelloColor,
        clip: Option<kurbo::Rect>,
    },
}

/// A frame translated for `vello_cpu`: paths in path units, one per fill,
/// and the calls that draw the frame.
struct VelloScene {
    paths: Vec<BezPath>,
    background: Option<VelloColor>,
    ops: Vec<VelloOp>,
}

/// Each fill's index into the list of paths of a [`VelloScene`].
fn path_indices(desc: &SceneDesc) -> BTreeMap<FillId, usize> {
    desc.fills
        .keys()
        .enumerate()
        .map(|(i, &id)| (id, i))
        .collect()
}

/// Translates `desc` for `vello_cpu`: the background as a rectangle over
/// the surface; each group that has an opacity below 255 or a clip as a
/// layer with that opacity and clip path, opened and closed as R40 opens
/// and closes groups; each instance as a path filled with its fill's
/// transform and offset, its rule, and its colour with its opacity
/// applied, under its clip rectangle when that cuts into it.
fn vello_scene(desc: &SceneDesc) -> VelloScene {
    let index = path_indices(desc);
    let paths = desc.fills.values().map(|f| bez_path(&f.path)).collect();
    let mut ops = Vec::new();
    // The open groups, outermost first, each with whether it pushed a
    // layer.
    let mut open: Vec<(u32, bool)> = Vec::new();
    for (k, inst) in desc.frame.instances.iter().enumerate() {
        let chain = desc.frame.chain(inst.group);
        while let Some(&(g, pushed)) = open.last() {
            let depth = open.len();
            if depth <= chain.len() && chain[depth - 1] == g {
                break;
            }
            open.pop();
            if pushed {
                ops.push(VelloOp::Pop);
            }
        }
        while open.len() < chain.len() {
            let g = chain[open.len()];
            let group = desc.frame.group(g).expect("a group of the frame");
            let pushed = group.opacity != 255 || group.clip.is_some();
            if pushed {
                let clip = clip_fill(group).map(|id| {
                    let c = group.clip.expect("a clip");
                    let fill = &desc.fills[&id];
                    (index[&id], affine(fill, c.dx, c.dy), peniko_rule(fill.rule))
                });
                ops.push(VelloOp::Push {
                    clip,
                    opacity: f32::from(group.opacity) / 255.0,
                });
            }
            open.push((g, pushed));
        }
        let Some([r, g, b, a]) = straight(inst.color, inst.opacity) else {
            continue;
        };
        let fill = &desc.fills[&inst.fill];
        ops.push(VelloOp::Draw {
            path: index[&inst.fill],
            transform: affine(fill, inst.dx, inst.dy),
            rule: peniko_rule(fill.rule),
            color: VelloColor::new([r, g, b, a]),
            clip: cutting_clip(desc, k).map(|c| {
                kurbo::Rect::new(
                    f64::from(c.x0),
                    f64::from(c.y0),
                    f64::from(c.x1),
                    f64::from(c.y1),
                )
            }),
        });
    }
    for (_, pushed) in open.into_iter().rev() {
        if pushed {
            ops.push(VelloOp::Pop);
        }
    }
    let background = straight(desc.frame.background, 255).map(VelloColor::new);
    VelloScene {
        paths,
        background,
        ops,
    }
}

/// Issues `scene`'s calls on `ctx`.
fn vello_draw(ctx: &mut vello_cpu::RenderContext, scene: &VelloScene, size: SurfaceSize) {
    if let Some(bg) = scene.background {
        ctx.set_transform(Affine::IDENTITY);
        ctx.set_fill_rule(vello_cpu::peniko::Fill::NonZero);
        ctx.set_paint(bg);
        ctx.fill_rect(&kurbo::Rect::new(
            0.0,
            0.0,
            f64::from(size.width),
            f64::from(size.height),
        ));
    }
    for op in &scene.ops {
        match op {
            VelloOp::Push { clip, opacity } => match clip {
                Some((path, transform, rule)) => {
                    ctx.set_transform(*transform);
                    ctx.set_fill_rule(*rule);
                    ctx.push_layer(Some(&scene.paths[*path]), None, Some(*opacity), None, None);
                }
                None => ctx.push_opacity_layer(*opacity),
            },
            VelloOp::Pop => ctx.pop_layer(),
            VelloOp::Draw {
                path,
                transform,
                rule,
                color,
                clip,
            } => {
                if let Some(rect) = clip {
                    ctx.set_transform(Affine::IDENTITY);
                    ctx.push_clip_rect(rect);
                }
                ctx.set_transform(*transform);
                ctx.set_fill_rule(*rule);
                ctx.set_paint(*color);
                ctx.fill_path(&scene.paths[*path]);
                if clip.is_some() {
                    ctx.pop_clip_path();
                }
            }
        }
    }
}

// ------------------------------------------------------------------ forma

/// The comment lines that say what Forma's rows time and how its
/// translation differs from the Spinext frame.
const FORMA_NOTES: [&str; 8] = [
    "forma frame: the timed region is one call of forma::CpuRenderer::render, the first render of a composition \
     built before it, on a new renderer, into a zeroed buffer, with no buffer layer cache, so nothing from an \
     earlier frame is reused; it holds line generation (each layer's lines moved by its translation and made \
     into pixel-segment generators), segment generation (the lines rasterized into pixel segments), sorting \
     (the segments by tile row, tile and layer) and painting (every tile cleared to the background, its layers' \
     coverage, clips and blending in linear light, and sRGB bytes written). Path building is not timed: Forma \
     flattens a path's curves into lines when the path is inserted into a layer, which is part of building \
     the composition",
    "forma threads: the size of a rayon pool the program builds; the whole measurement runs on a thread of it, \
     so Forma's parallel iterators and sort use that pool's threads and no others",
    "forma approximation, colour: Forma takes straight linear colour, blends in linear light and encodes sRGB \
     when it writes; colours are converted exactly from sRGB, so opaque interiors match cpu's to rounding while \
     antialiased edges and translucent colours blend differently from cpu's sRGB-encoded blending",
    "forma approximation, transparent output: where the result is not opaque Forma writes the sRGB encoding of \
     premultiplied linear colour, cpu premultiplied sRGB-encoded colour",
    "forma approximation, group opacity: Forma has no groups; each group's opacity is multiplied into the alpha \
     of every instance in it, so overlapping instances of a translucent group show through each other",
    "forma approximation, group clips: a group's clip is a clip layer applied to each instance of the group \
     rather than to the group's composited result, so translucent instances are clipped one by one and, where \
     clipped instances abut along the clip's edge, what is below shows through the antialiased seam",
    "forma approximation, more than one clip: Forma applies at most one clip to a layer; an instance with a clip \
     rectangle that cuts into it and a clipping group is clipped by one path made beforehand, the part of the \
     innermost group clip's shape inside the rectangle, flattened to within 1/64 pixel; the clips of outer \
     clipping groups are left out (counted per scene below)",
    "forma approximation, geometry: points are transformed to pixels in f64 and given to Forma as f32; Forma \
     flattens curves with its own tolerance and computes coverage on its 16 x 16 subpixel grid",
];

/// An sRGB-encoded component in 0..=1 decoded to linear light.
fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn forma_rule(rule: FillRule) -> forma::FillRule {
    match rule {
        FillRule::NonZero => forma::FillRule::NonZero,
        FillRule::EvenOdd => forma::FillRule::EvenOdd,
    }
}

/// One layer of a frame translated for Forma, in z-order (the layer's
/// order is its index).
enum FormaLayer {
    /// A clip layer: path index, offset, fill rule, and how many of the
    /// layers right after it it clips (all of them clipped draws).
    Clip {
        path: usize,
        offset: (i32, i32),
        rule: FillRule,
        clips: usize,
    },
    /// An instance: path index, offset, fill rule, straight (not
    /// premultiplied) linear colour, and whether the clip layer before it
    /// clips it.
    Draw {
        path: usize,
        offset: (i32, i32),
        rule: FillRule,
        color: forma::Color,
        clipped: bool,
    },
}

/// A frame translated for Forma. Plain data, so that it can be shared
/// with the threads of a pool; [`forma_composition`] builds Forma's
/// objects from it.
struct FormaScene {
    /// Each path with the transform from its units to pixels: one per
    /// fill, then one per clip path made for instances: a clip rectangle,
    /// or the part of a group clip's shape inside one.
    paths: Vec<(Path, spinext_core::Transform)>,
    background: forma::Color,
    layers: Vec<FormaLayer>,
    /// Drawn instances under a group with an opacity below 255, whose
    /// group opacities were multiplied into their own alpha.
    folded_opacity: usize,
    /// Drawn instances under more than one group with a clip, drawn
    /// without the clips of all but the innermost.
    dropped_clips: usize,
}

/// A rectangle's edges (x0, y0, x1, y1), in pixels.
type Edges = (i32, i32, i32, i32);

/// Which clip a run of Forma layers shares.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ClipKey {
    /// A clip path made for instances, as an index into the paths, with
    /// its fill rule: an instance clip rectangle, or the part of a group
    /// clip's shape inside one.
    Made(usize, FillRule),
    /// A group's clip.
    Group(u32),
}

/// Translates `desc` for Forma: one draw layer per drawn instance, with
/// its fill's path, transform and rule, its offset as the layer's
/// translation, and its colour with its own and its groups' opacities in
/// its alpha, converted to straight linear colour; and a clip layer
/// before each run of instances that share a clip. Forma applies at most
/// one clip to a layer, so an instance's clip is one path: its clip
/// rectangle when that cuts into it, its innermost clipping group's clip,
/// or, when it has both and the rectangle does not hold that clip's
/// shape, the part of that clip's shape inside the rectangle, flattened
/// here. Clips of outer clipping groups are left out.
///
/// Assumes every instance and group clip lies within Forma's range of
/// 2^16 × 2^15 pixels, as in the timed scenes: Forma wraps geometry
/// beyond it onto the surface, and only the clip rectangles made here are
/// clamped.
fn forma_scene(desc: &SceneDesc) -> FormaScene {
    let index = path_indices(desc);
    let mut paths: Vec<(Path, spinext_core::Transform)> = desc
        .fills
        .values()
        .map(|f| (f.path.clone(), f.transform))
        .collect();
    let size = desc.frame.size;
    let (w, h) = (size.width as i32, size.height as i32);
    // Clip paths made for instances, by clip rectangle and innermost
    // clipping group.
    let mut made: BTreeMap<(Edges, Option<u32>), (usize, FillRule)> = BTreeMap::new();
    let mut layers = Vec::new();
    let mut folded_opacity = 0;
    let mut dropped_clips = 0;
    // The clip of the run being built and the index of its clip layer.
    let mut run: Option<(ClipKey, usize)> = None;
    for (k, inst) in desc.frame.instances.iter().enumerate() {
        let chain = desc.frame.chain(inst.group);
        let mut group_opacity = 1.0f32;
        let mut clip_groups = Vec::new();
        for &g in &chain {
            let group = desc.frame.group(g).expect("a group of the frame");
            group_opacity *= f32::from(group.opacity) / 255.0;
            if group.clip.is_some() {
                clip_groups.push(g);
            }
        }
        let Some([r, g, b, a]) = straight(inst.color, inst.opacity) else {
            continue;
        };
        if group_opacity == 0.0 {
            continue;
        }
        if group_opacity < 1.0 {
            folded_opacity += 1;
        }
        let mut rect = cutting_clip(desc, k);
        // A clip rectangle that holds the innermost group clip's shape
        // changes nothing under that clip.
        if let (Some(c), Some(&g)) = (rect, clip_groups.last()) {
            let group = desc.frame.group(g).expect("a group of the frame");
            let gc = group.clip.expect("a clip");
            let id = clip_fill(group).expect("a clip");
            if let Some((x0, y0, x1, y1)) = point_bounds(&desc.fills[&id]) {
                let (dx, dy) = (f64::from(gc.dx), f64::from(gc.dy));
                if f64::from(c.x0) <= x0 + dx
                    && f64::from(c.y0) <= y0 + dy
                    && x1 + dx <= f64::from(c.x1)
                    && y1 + dy <= f64::from(c.y1)
                {
                    rect = None;
                }
            }
        }
        if clip_groups.len() > 1 {
            dropped_clips += 1;
        }
        let key = match (rect, clip_groups.last()) {
            (Some(c), group) => {
                // Only this made clip rectangle is clamped, to just past
                // the surface, which changes no pixel and keeps its
                // coordinates in Forma's range.
                let c = (
                    c.x0.clamp(-1, w + 1),
                    c.y0.clamp(-1, h + 1),
                    c.x1.clamp(-1, w + 1),
                    c.y1.clamp(-1, h + 1),
                );
                let g = group.copied();
                let i = *made.entry((c, g)).or_insert_with(|| {
                    let (path, rule) = match g {
                        None => (polygons_path(&[rect_polygon(c)]), FillRule::NonZero),
                        Some(g) => {
                            let group = desc.frame.group(g).expect("a group of the frame");
                            let gc = group.clip.expect("a clip");
                            let fill = &desc.fills[&clip_fill(group).expect("a clip")];
                            let cut: Vec<Vec<(f64, f64)>> = flatten(fill, gc.dx, gc.dy)
                                .into_iter()
                                .map(|poly| clip_polygon(poly, c))
                                .collect();
                            (polygons_path(&cut), fill.rule)
                        }
                    };
                    paths.push((path, spinext_core::Transform::IDENTITY));
                    (paths.len() - 1, rule)
                });
                Some(ClipKey::Made(i.0, i.1))
            }
            (None, Some(&g)) => Some(ClipKey::Group(g)),
            (None, None) => None,
        };
        let clipped = match key {
            None => {
                run = None;
                false
            }
            Some(key) => {
                match run {
                    Some((current, at)) if current == key => {
                        let FormaLayer::Clip { clips, .. } = &mut layers[at] else {
                            unreachable!("a run starts with its clip layer");
                        };
                        *clips += 1;
                    }
                    _ => {
                        let (path, offset, rule) = match key {
                            ClipKey::Made(i, rule) => (i, (0, 0), rule),
                            ClipKey::Group(g) => {
                                let group = desc.frame.group(g).expect("a group of the frame");
                                let id = clip_fill(group).expect("a clip");
                                let c = group.clip.expect("a clip");
                                (index[&id], (c.dx, c.dy), desc.fills[&id].rule)
                            }
                        };
                        run = Some((key, layers.len()));
                        layers.push(FormaLayer::Clip {
                            path,
                            offset,
                            rule,
                            clips: 1,
                        });
                    }
                }
                true
            }
        };
        let fill = &desc.fills[&inst.fill];
        layers.push(FormaLayer::Draw {
            path: index[&inst.fill],
            offset: (inst.dx, inst.dy),
            rule: fill.rule,
            color: forma::Color {
                r: srgb_to_linear(r),
                g: srgb_to_linear(g),
                b: srgb_to_linear(b),
                a: a * group_opacity,
            },
            clipped,
        });
    }
    let background = match straight(desc.frame.background, 255) {
        Some([r, g, b, a]) => forma::Color {
            r: srgb_to_linear(r),
            g: srgb_to_linear(g),
            b: srgb_to_linear(b),
            a,
        },
        None => forma::Color {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        },
    };
    FormaScene {
        paths,
        background,
        layers,
        folded_opacity,
        dropped_clips,
    }
}

/// The closed polygons, in pixels, of `fill` placed at (dx, dy), its
/// curves flattened to within 1/64 pixel.
fn flatten(fill: &Fill, dx: i32, dy: i32) -> Vec<Vec<(f64, f64)>> {
    let path = affine(fill, dx, dy) * bez_path(&fill.path);
    let mut out: Vec<Vec<(f64, f64)>> = Vec::new();
    kurbo::flatten(&path, 1.0 / 64.0, |el| match el {
        kurbo::PathEl::MoveTo(p) => out.push(vec![(p.x, p.y)]),
        kurbo::PathEl::LineTo(p) => out
            .last_mut()
            .expect("a subpath starts with a move")
            .push((p.x, p.y)),
        kurbo::PathEl::ClosePath => {}
        _ => unreachable!("flattening leaves only lines"),
    });
    out
}

/// The closed polygon `poly` cut to the rectangle (x0, y0, x1, y1), one
/// edge at a time (Sutherland and Hodgman). The result can run along the
/// rectangle's edges where the polygon left it, but every point inside
/// the rectangle keeps its winding number, so under either fill rule the
/// result covers what the polygon covers inside the rectangle.
fn clip_polygon(poly: Vec<(f64, f64)>, rect: Edges) -> Vec<(f64, f64)> {
    let (x0, y0, x1, y1) = (
        f64::from(rect.0),
        f64::from(rect.1),
        f64::from(rect.2),
        f64::from(rect.3),
    );
    // Each edge as the signed distance inside it, and the point where a
    // segment crosses it.
    type Inside = fn((f64, f64), f64) -> f64;
    let edges: [(Inside, f64); 4] = [
        (|p, v| p.0 - v, x0),
        (|p, v| v - p.0, x1),
        (|p, v| p.1 - v, y0),
        (|p, v| v - p.1, y1),
    ];
    let mut poly = poly;
    for (inside, v) in edges {
        let mut out = Vec::with_capacity(poly.len() + 4);
        for (i, &b) in poly.iter().enumerate() {
            let a = poly[(i + poly.len() - 1) % poly.len()];
            let (da, db) = (inside(a, v), inside(b, v));
            if (da >= 0.0) != (db >= 0.0) {
                let t = da / (da - db);
                out.push((a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1)));
            }
            if db >= 0.0 {
                out.push(b);
            }
        }
        poly = out;
    }
    poly
}

/// The rectangle (x0, y0, x1, y1) as a polygon; no points when it is
/// empty.
fn rect_polygon(r: Edges) -> Vec<(f64, f64)> {
    if r.2 <= r.0 || r.3 <= r.1 {
        return Vec::new();
    }
    let (x0, y0, x1, y1) = (
        f64::from(r.0),
        f64::from(r.1),
        f64::from(r.2),
        f64::from(r.3),
    );
    vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
}

/// Closed polygons as one path; polygons of fewer than three points are
/// left out, as they cover nothing.
fn polygons_path(polys: &[Vec<(f64, f64)>]) -> Path {
    let mut path = Path::new();
    for poly in polys.iter().filter(|p| p.len() >= 3) {
        path.move_to(poly[0].0, poly[0].1);
        for &(x, y) in &poly[1..] {
            path.line_to(x, y);
        }
        path.close();
    }
    path
}

/// The bounds (x0, y0, x1, y1) of `fill`'s points, control points
/// included, in pixels; they hold the fill's shape. `None` for a path
/// with no points.
fn point_bounds(fill: &Fill) -> Option<(f64, f64, f64, f64)> {
    let m = fill.transform;
    let mut out: Option<(f64, f64, f64, f64)> = None;
    for cmd in &fill.path.commands {
        let points: &[CorePoint] = match cmd {
            PathCommand::MoveTo(a) | PathCommand::LineTo(a) => std::slice::from_ref(a),
            PathCommand::QuadTo(c, a) => &[*c, *a],
            PathCommand::CubicTo(c1, c2, a) => &[*c1, *c2, *a],
            PathCommand::Close => &[],
        };
        for q in points {
            let (x, y) = (m.m00 * q.x + m.m01 * q.y, m.m10 * q.x + m.m11 * q.y);
            out = Some(match out {
                None => (x, y, x, y),
                Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
            });
        }
    }
    out
}

/// `path` with `m` applied to every point, control points included, as a
/// Forma path, in pixels.
fn forma_path(path: &Path, m: spinext_core::Transform) -> forma::Path {
    let p = |q: &CorePoint| {
        forma::Point::new(
            (m.m00 * q.x + m.m01 * q.y) as f32,
            (m.m10 * q.x + m.m11 * q.y) as f32,
        )
    };
    let mut b = forma::PathBuilder::new();
    for cmd in &path.commands {
        match cmd {
            PathCommand::MoveTo(a) => b.move_to(p(a)),
            PathCommand::LineTo(a) => b.line_to(p(a)),
            PathCommand::QuadTo(c, a) => b.quad_to(p(c), p(a)),
            PathCommand::CubicTo(c1, c2, a) => b.cubic_to(p(c1), p(c2), p(a)),
            // Forma closes every contour when the next one starts and when
            // the path is built.
            PathCommand::Close => &mut b,
        };
    }
    b.build()
}

/// Builds `scene` as a new Forma composition: its paths, flattened into
/// lines as each is inserted into its layers, and its layers with their
/// properties and translations.
fn forma_composition(scene: &FormaScene) -> forma::Composition {
    let paths: Vec<forma::Path> = scene.paths.iter().map(|(p, m)| forma_path(p, *m)).collect();
    let mut composition = forma::Composition::new();
    for (i, layer) in scene.layers.iter().enumerate() {
        let (path, offset, rule, func) = match layer {
            FormaLayer::Clip {
                path,
                offset,
                rule,
                clips,
            } => (*path, *offset, *rule, forma::Func::Clip(*clips)),
            FormaLayer::Draw {
                path,
                offset,
                rule,
                color,
                clipped,
            } => (
                *path,
                *offset,
                *rule,
                forma::Func::Draw(forma::Style {
                    is_clipped: *clipped,
                    fill: forma::Fill::Solid(*color),
                    blend_mode: forma::BlendMode::Over,
                }),
            ),
        };
        let mut l = composition.create_layer();
        l.insert(&paths[path]).set_props(forma::Props {
            fill_rule: forma_rule(rule),
            func,
        });
        if offset != (0, 0) {
            l.set_transform(
                forma::GeomPresTransform::try_from([
                    1.0,
                    0.0,
                    0.0,
                    1.0,
                    offset.0 as f32,
                    offset.1 as f32,
                ])
                .expect("a translation preserves geometry"),
            );
        }
        let order = u32::try_from(i)
            .ok()
            .and_then(|o| forma::Order::new(o).ok())
            .expect("within Forma's layer limit");
        composition.insert(order, l);
    }
    composition
}

/// What one Forma frame starts from, all made outside the timed region:
/// a new renderer, a new composition of the scene, a zeroed RGBA buffer
/// and its layout.
type FormaState = (
    forma::CpuRenderer,
    forma::Composition,
    Vec<u8>,
    forma::buffer::layout::LinearLayout,
);

fn forma_state(scene: &FormaScene, size: SurfaceSize) -> FormaState {
    let (w, h) = (size.width as usize, size.height as usize);
    (
        forma::CpuRenderer::new(),
        forma_composition(scene),
        vec![0; w * h * 4],
        forma::buffer::layout::LinearLayout::new(w, w * 4, h),
    )
}

/// Forma's first render of the state's composition into its buffer, with
/// no buffer layer cache.
fn forma_render(state: &mut FormaState, background: forma::Color) {
    let (renderer, composition, buffer, layout) = state;
    renderer.render(
        composition,
        &mut forma::buffer::BufferBuilder::new(buffer, layout).build(),
        forma::RGBA,
        background,
        None,
    );
}

// ------------------------------------------------------------ comparison

/// How far `got` is from `cpu`'s bytes: the mean absolute difference per
/// channel, the largest, and the share of pixels with some channel more
/// than 16 apart.
fn difference(got: &[u8], cpu: &[u8]) -> String {
    assert_eq!(got.len(), cpu.len());
    let mut sum = 0u64;
    let mut max = 0u8;
    let mut far = 0usize;
    for (a, b) in got.as_chunks::<4>().0.iter().zip(cpu.as_chunks::<4>().0) {
        let mut pixel_max = 0;
        for (x, y) in a.iter().zip(b) {
            let d = x.abs_diff(*y);
            sum += u64::from(d);
            pixel_max = pixel_max.max(d);
        }
        max = max.max(pixel_max);
        if pixel_max > 16 {
            far += 1;
        }
    }
    format!(
        "mean |difference| per channel {:.3}, largest {max}, pixels with a channel more than 16 apart {:.3}%",
        sum as f64 / got.len() as f64,
        100.0 * far as f64 / (got.len() / 4) as f64
    )
}

/// Writes `bytes` as `<scene>-<who>.png` in `dir`.
fn write_png(dir: &FsPath, scene: &str, who: &str, size: SurfaceSize, bytes: Vec<u8>) {
    let target = Target::from_bytes(size, bytes);
    let name = format!("{}-{who}", scene.replace(' ', "_"));
    goldens::write_image(dir, &name, &target).expect("writes the image");
}

// ------------------------------------------------------------------ main

/// The trimmed standard output of a command, or `None` when it fails.
fn command(args: &[&str]) -> Option<String> {
    let out = Command::new(args[0]).args(&args[1..]).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn load_average() -> String {
    command(&["sysctl", "-n", "vm.loadavg"]).unwrap_or_else(|| "unavailable".to_owned())
}

fn machine() -> String {
    let cpu = command(&["sysctl", "-n", "machdep.cpu.brand_string"]);
    let mem = command(&["sysctl", "-n", "hw.memsize"])
        .and_then(|m| m.parse::<u64>().ok())
        .map(|m| format!("{} GiB", m >> 30));
    let os = command(&["sw_vers", "-productVersion"]);
    let build = command(&["sw_vers", "-buildVersion"]);
    let parts: Vec<String> = [
        cpu,
        mem,
        os.map(|o| format!("macOS {o} ({})", build.unwrap_or_default())),
    ]
    .into_iter()
    .flatten()
    .collect();
    if parts.is_empty() {
        "unknown".to_owned()
    } else {
        parts.join(", ")
    }
}

struct Args {
    out: PathBuf,
    png: Option<PathBuf>,
    runs: usize,
}

fn args() -> Args {
    let usage = "usage: simd-timing OUT.tsv [--png DIR] [--runs N]";
    let mut out = None;
    let mut png = None;
    let mut runs = DEFAULT_RUNS;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--png" => png = Some(PathBuf::from(it.next().expect(usage))),
            "--runs" => runs = it.next().and_then(|n| n.parse().ok()).expect(usage),
            _ if out.is_none() && !a.starts_with('-') => out = Some(PathBuf::from(a)),
            _ => panic!("{usage}"),
        }
    }
    assert!(runs >= MIN_RUNS, "--runs must be at least {MIN_RUNS}");
    Args {
        out: out.expect(usage),
        png,
        runs,
    }
}

fn main() {
    let args = args();
    let runs = args.runs;
    let mut header = Vec::new();
    header.push(
        "spinext-simd timing (spinext/crates/spinext-simd/examples/timing.rs): one row per measurement, times in microseconds"
            .to_owned(),
    );
    if cfg!(debug_assertions) {
        header.push("WARNING: a debug build; the figures are not representative".to_owned());
    }
    let commit = command(&["git", "rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".to_owned());
    let dirty =
        command(&["git", "status", "--porcelain", "--untracked-files=no"]).map(|s| !s.is_empty());
    header.push(format!(
        "commit: {commit}{}",
        match dirty {
            Some(true) => " with uncommitted changes to tracked files",
            Some(false) => "",
            None => " (working tree state unknown)",
        }
    ));
    header.push(format!(
        "date: {}",
        command(&["date", "-u", "+%Y-%m-%dT%H:%M:%SZ"]).unwrap_or_else(|| "unknown".to_owned())
    ));
    header.push(format!("machine: {}", machine()));
    header.push(format!(
        "machine threads (available_parallelism): {}",
        std::thread::available_parallelism().map_or(0, |n| n.get())
    ));
    header.push(format!(
        "rustc on PATH: {}",
        command(&["rustc", "--version"]).unwrap_or_else(|| "unknown".to_owned())
    ));
    header.push(format!(
        "load average at start (1, 5, 15 min): {}",
        load_average()
    ));
    header.push(format!(
        "runs: median, minimum and maximum of {runs} timed runs after {WARMUP} untimed"
    ));

    let mut notes = FORMA_NOTES.map(str::to_owned).to_vec();
    let mut rows = Vec::new();
    let all = scenes(&mut notes);
    for scene in &all {
        eprintln!("{}", scene.name);
        let size = scene.desc.frame.size;
        let prepared: Vec<(FillId, PreparedFill)> = scene
            .desc
            .fills
            .iter()
            .map(|(&id, fill)| (id, spinext_core::prepare(fill).expect("prepares")))
            .collect();
        let info = SceneInfo {
            name: &scene.name,
            surface: size,
            instances: scene.desc.frame.instances.len(),
            segments: prepared.iter().map(|(_, p)| p.segments.len()).sum(),
        };
        // Preparation (transform and flattening, shared by every Spinext
        // renderer), timed once per scene: the baselines' frames include
        // the equivalent work, the rasterize and render stages do not.
        let prep = measure(
            runs,
            || (),
            |()| {
                for fill in scene.desc.fills.values() {
                    black_box(spinext_core::prepare(black_box(fill)).expect("prepares"));
                }
            },
        );
        rows.push(info.row(
            "spinext_core",
            "-",
            1,
            "prepare",
            None,
            ("-", None),
            runs,
            prep,
        ));
        let mut reference = Reference::new();
        measure_ours(
            scene,
            &info,
            &prepared,
            ("cpu", "-", 1),
            CpuRenderer::new,
            &mut reference,
            runs,
            &mut rows,
        );
        for (kernels, kname) in [(Kernels::Scalar, "scalar"), (Kernels::Vector, "vector")] {
            for threads in THREADS {
                measure_ours(
                    scene,
                    &info,
                    &prepared,
                    ("simd", kname, threads),
                    || SimdRenderer::with_threads_and_kernels(threads, kernels),
                    &mut reference,
                    runs,
                    &mut rows,
                );
            }
        }
        let cpu_bytes = reference[&("whole", 16)].clone();
        if let Some(dir) = &args.png {
            write_png(dir, &scene.name, "cpu", size, cpu_bytes.clone());
        }

        // vello_cpu.
        let vs = vello_scene(&scene.desc);
        let (w, h) = (
            u16::try_from(size.width).expect("fits"),
            u16::try_from(size.height).expect("fits"),
        );
        for threads in THREADS {
            let settings = vello_cpu::RenderSettings {
                level: vello_cpu::Level::try_detect().unwrap_or(vello_cpu::Level::baseline()),
                // 0 is vello_cpu's single-threaded mode; n > 0 is n worker
                // threads besides the calling thread.
                num_threads: if threads == 1 { 0 } else { threads as u16 },
            };
            let mut ctx = vello_cpu::RenderContext::new_with(w, h, settings);
            let mut resources = vello_cpu::Resources::new();
            let mut frame = |pixmap: &mut vello_cpu::Pixmap| {
                ctx.reset();
                vello_draw(&mut ctx, &vs, size);
                ctx.flush();
                ctx.render(pixmap, &mut resources);
            };
            let stats = measure(runs, || vello_cpu::Pixmap::new(w, h), &mut frame);
            rows.push(info.row(
                "vello_cpu",
                "-",
                threads,
                "frame",
                None,
                ("whole", None),
                runs,
                stats,
            ));
            if threads == 1 {
                let mut pixmap = vello_cpu::Pixmap::new(w, h);
                frame(&mut pixmap);
                let bytes = pixmap.data_as_u8_slice().to_vec();
                notes.push(format!(
                    "vello_cpu vs cpu, {}: {}",
                    scene.name,
                    difference(&bytes, &cpu_bytes)
                ));
                if let Some(dir) = &args.png {
                    write_png(dir, &scene.name, "vello_cpu", size, bytes);
                }
            }
        }

        // Forma.
        let fs = forma_scene(&scene.desc);
        let draws = fs
            .layers
            .iter()
            .filter(|l| matches!(l, FormaLayer::Draw { .. }))
            .count();
        notes.push(format!(
            "forma translation, {}: {} layers ({} draws, {} clips); {} drawn instances with group opacity \
             folded into their alpha; {} drawn instances without the clips of outer clipping groups",
            scene.name,
            fs.layers.len(),
            draws,
            fs.layers.len() - draws,
            fs.folded_opacity,
            fs.dropped_clips
        ));
        for threads in THREADS {
            let started = Arc::new(AtomicUsize::new(0));
            let counter = Arc::clone(&started);
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .thread_name(|k| format!("forma-{k}"))
                .start_handler(move |_| {
                    counter.fetch_add(1, Ordering::SeqCst);
                })
                .build()
                .expect("starts the pool's threads");
            // Forma's parallel work is rayon's parallel iterators and sort,
            // which run on the pool of the thread that calls them: here a
            // thread of `pool`, so `threads` threads in all.
            let (stats, bytes) = pool.install(|| {
                assert_eq!(rayon::current_num_threads(), threads);
                assert!(rayon::current_thread_index().is_some());
                let stats = measure(
                    runs,
                    || forma_state(&fs, size),
                    |state| forma_render(state, fs.background),
                );
                let bytes = (threads == 1).then(|| {
                    let mut state = forma_state(&fs, size);
                    forma_render(&mut state, fs.background);
                    state.2
                });
                (stats, bytes)
            });
            assert_eq!(pool.broadcast(|_| ()).len(), threads);
            assert_eq!(started.load(Ordering::SeqCst), threads);
            rows.push(info.row(
                "forma",
                "-",
                threads,
                "frame",
                None,
                ("whole", None),
                runs,
                stats,
            ));
            if let Some(bytes) = bytes {
                notes.push(format!(
                    "forma vs cpu, {}: {}",
                    scene.name,
                    difference(&bytes, &cpu_bytes)
                ));
                if let Some(dir) = &args.png {
                    write_png(dir, &scene.name, "forma", size, bytes);
                }
            }
        }

        // resvg.
        if let Some(svg) = &scene.svg {
            let text = std::fs::read_to_string(svg).expect("reads the SVG file");
            let options = resvg::usvg::Options {
                resources_dir: svg.parent().map(FsPath::to_path_buf),
                ..resvg::usvg::Options::default()
            };
            let tree =
                resvg::usvg::Tree::from_str(&text, &options, &resvg::usvg::Resolvers::default())
                    .expect("parses");
            let ts = tree.size().to_int_size();
            let new_pixmap =
                || resvg::tiny_skia::Pixmap::new(ts.width(), ts.height()).expect("a pixmap");
            let draw = |p: &mut resvg::tiny_skia::Pixmap| {
                resvg::render(
                    &tree,
                    resvg::tiny_skia::Transform::identity(),
                    &mut p.as_mut(),
                );
            };
            let stats = measure(runs, new_pixmap, draw);
            rows.push(info.row("resvg", "-", 1, "frame", None, ("whole", None), runs, stats));
            let mut p = new_pixmap();
            draw(&mut p);
            let bytes = p.take();
            if (ts.width(), ts.height()) == (size.width, size.height) {
                notes.push(format!(
                    "resvg vs cpu, {}: {}",
                    scene.name,
                    difference(&bytes, &cpu_bytes)
                ));
                if let Some(dir) = &args.png {
                    write_png(dir, &scene.name, "resvg", size, bytes);
                }
            }
        }
    }
    header.push(format!(
        "load average at end (1, 5, 15 min): {}",
        load_average()
    ));
    header.extend(notes);
    header.extend(
        [
            "columns: scene; surface (width x height); instances; prepared_segments (sum over the scene's fills);",
            "  renderer (cpu, simd, vello_cpu, forma, resvg, or spinext_core for prepare); kernels (simd's row kernels: scalar or vector);",
            "  threads (worker threads; for vello_cpu above 1, worker threads besides the calling thread; for forma, the size of the pool it runs in);",
            "  stage (prepare: every fill transformed and flattened; rasterize: every prepared fill on a renderer",
            "  holding no rasters; render: the frame from existing rasters;",
            "  frame: a baseline's whole frame from its parsed or built scene); tile (tile size in pixels);",
            "  damage (whole surface, window or 32x32) and damage_rect (width x height at x, y, before growing to tiles);",
            "  runs; median_us, min_us, max_us; rasterize_plus_render_us (whole-surface renders of cpu and simd:",
            "  the rasterize median plus this render's median, the figure comparable with a baseline's frame)",
        ]
        .map(str::to_owned),
    );

    let mut text = String::new();
    for line in &header {
        writeln!(text, "# {line}").expect("writes to a string");
    }
    writeln!(text, "{COLUMNS}").expect("writes to a string");
    for row in &rows {
        writeln!(text, "{}", row.line()).expect("writes to a string");
    }
    std::fs::write(&args.out, text).expect("writes the output file");
    eprintln!("wrote {}", args.out.display());
}

#[cfg(test)]
mod tests {
    use super::clip_polygon;

    /// The rectangle the cases cut to.
    const RECT: (i32, i32, i32, i32) = (0, 0, 10, 10);

    /// Twice the signed area of `poly` (shoelace).
    fn twice_area(poly: &[(f64, f64)]) -> f64 {
        (0..poly.len())
            .map(|i| {
                let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
                a.0 * b.1 - b.0 * a.1
            })
            .sum()
    }

    /// `got` has the points of `want`, in some order, and the area of the
    /// polygon `want`.
    fn assert_cut(got: &[(f64, f64)], want: &[(f64, f64)]) {
        let mut g = got.to_vec();
        let mut w = want.to_vec();
        g.sort_by(|a, b| a.partial_cmp(b).expect("no NaN"));
        w.sort_by(|a, b| a.partial_cmp(b).expect("no NaN"));
        assert_eq!(g, w, "points of {got:?}");
        assert_eq!(twice_area(got), twice_area(want), "area of {got:?}");
    }

    /// A convex polygon crossing one edge of the rectangle keeps the part
    /// inside, with the two crossing points.
    ///
    /// Mutation checked: deleting the push of the crossing point in
    /// `clip_polygon()` fails this test.
    #[test]
    fn convex_crossing_one_edge() {
        let got = clip_polygon(vec![(5.0, 2.0), (15.0, 2.0), (15.0, 8.0), (5.0, 8.0)], RECT);
        assert_cut(&got, &[(5.0, 2.0), (10.0, 2.0), (10.0, 8.0), (5.0, 8.0)]);
    }

    /// A concave L crossing two edges of the rectangle keeps the L's part
    /// inside, with the four crossing points.
    ///
    /// Mutation checked: deleting the push of the crossing point in
    /// `clip_polygon()` fails this test.
    #[test]
    fn concave_crossing_two_edges() {
        let l = vec![
            (2.0, 2.0),
            (14.0, 2.0),
            (14.0, 6.0),
            (6.0, 6.0),
            (6.0, 14.0),
            (2.0, 14.0),
        ];
        let got = clip_polygon(l, RECT);
        assert_cut(
            &got,
            &[
                (2.0, 2.0),
                (10.0, 2.0),
                (10.0, 6.0),
                (6.0, 6.0),
                (6.0, 10.0),
                (2.0, 10.0),
            ],
        );
        assert_eq!(twice_area(&got), 2.0 * 48.0);
    }

    /// A polygon wholly outside the rectangle leaves no points.
    #[test]
    fn wholly_outside_is_empty() {
        let got = clip_polygon(vec![(12.0, 1.0), (20.0, 1.0), (16.0, 9.0)], RECT);
        assert!(got.is_empty(), "{got:?}");
    }

    /// A polygon wholly inside the rectangle is unchanged, point for
    /// point.
    #[test]
    fn wholly_inside_is_unchanged() {
        let poly = vec![(1.0, 1.0), (9.0, 2.0), (8.0, 9.0), (4.0, 5.0), (2.0, 8.0)];
        assert_eq!(clip_polygon(poly.clone(), RECT), poly);
    }

    /// A polygon lying along the rectangle's edges, the rectangle itself
    /// and a triangle with one side on an edge, is unchanged.
    #[test]
    fn along_the_edges_is_unchanged() {
        let square = vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        assert_eq!(clip_polygon(square.clone(), RECT), square);
        let triangle = vec![(0.0, 2.0), (0.0, 8.0), (5.0, 5.0)];
        assert_eq!(clip_polygon(triangle.clone(), RECT), triangle);
    }
}
