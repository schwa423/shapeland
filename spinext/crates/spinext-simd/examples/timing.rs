// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Timing of `simd` against `cpu`, `vello_cpu` and resvg.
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
//! The baselines keep nothing between frames, so each is timed on one
//! whole frame from a scene already parsed or already built: `vello_cpu`
//! from a translation of the frame into its drawing calls (at 1 thread,
//! and with 2, 4 and 8 worker threads), and resvg from the parsed SVG file
//! of a corpus entry. Their bytes are not asserted; the file records, as
//! comments, how far each baseline's frame is from `cpu`'s.
//!
//! Each time is the median of `--runs` runs (31 by default, at least 30)
//! after 3 untimed ones; the minimum and maximum are kept in the row.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::hint::black_box;
use std::path::{Path as FsPath, PathBuf};
use std::process::Command;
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

    let mut notes = vec![
        "forma not timed: forma-render 0.1.3 builds on its own only with its default gpu feature, whose wgpu 0.14 \
         cannot be resolved together with this workspace's wgpu 29"
            .to_owned(),
    ];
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
            "  renderer (cpu, simd, vello_cpu, resvg, or spinext_core for prepare); kernels (simd's row kernels: scalar or vector);",
            "  threads (worker threads; for vello_cpu above 1, worker threads besides the calling thread);",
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
