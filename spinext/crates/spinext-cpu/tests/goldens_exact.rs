// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The golden scenes against more than `cpu`'s own output (design/034,
//! section 1, checks 3 and 4). Two ignored tests, for the step that moves
//! the coverage rule and for any later doubt about a golden:
//!
//! - `every_golden_fill_is_within_r36_of_its_exact_area`: every fill of
//!   every golden scene, each pixel of it that the scene can show, against
//!   the exact area of the prepared polygon.
//! - `only_pixels_a_slanted_segment_enters_moved`: every golden scene
//!   against its bytes under the rule that rule I replaced.
//!
//! ```text
//! cargo test --release -p spinext-cpu --test goldens_exact -- --ignored --nocapture
//! ```
//!
//! # The replaced rule's bytes
//!
//! The goldens store hashes, so the bytes are made here. The replaced rule
//! cut a segment at every row line and every column line it crosses, each
//! cut rounded to a whole subpixel, and gave each piece's cover and area to
//! the one pixel it lies in. Under rule I a segment that lies in one pixel
//! gives that same pair (R26's note "What is as before"), so `cpu`, given
//! every segment already cut ([`cut_as_before`]), draws the replaced rule's
//! frame. That is a claim about this file as much as about `cpu`, and it is
//! checked on every scene: the frame's hash must be the golden stored in
//! commit [`BEFORE`], the last on that rule, which is read with `git show`.
//!
//! # The exact area
//!
//! A prepared polygon's vertices are on the 1/32 grid, so R36 with that
//! polygon as the original one has n_v = 0. Twice the area right of a
//! segment within a pixel is a rational number; it is computed exactly and
//! rounded down at [`SCALE`]'s 40 further bits, and the comparison adds
//! what those floors can hide, so a pass is a proof.

use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use spinext_core::{
    Color, FillRule, Frame, Instance, PreparedFill, RasterValue, Rect, Renderer, Segment,
    SurfaceSize, Target, TexelRect, TileSize,
};
use spinext_cpu::CpuRenderer;
use spinext_testkit::exact_area;
use spinext_testkit::fixtures::examples;
use spinext_testkit::flat;
use spinext_testkit::goldens::{self, Content, Golden, GoldenScene, ImageGoldenScene};
use spinext_testkit::image_scene::ImageContent;
use spinext_testkit::rng::Rng;

/// The last commit of `spinext` whose goldens and fixtures are the
/// replaced rule's.
const BEFORE: &str = "ca74b0913715c1e61328ab7d2802573c5a3ba57f";

/// The most a channel of a golden's pixel may have moved (design/034,
/// section 1, check 4).
const MAX_MOVE: u8 = 9;

/// Threads the ignored tests share their scenes over.
const THREADS: usize = 4;

// ------------------------------------------------------------------ scenes

/// A stored list of goldens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum List {
    /// `goldens.txt`: fills prepared by the first preparation.
    First,
    /// `goldens-flat.txt`: fills prepared by R19b.
    Second,
    /// `goldens-images.txt`.
    Images,
}

impl List {
    const ALL: [Self; 3] = [Self::First, Self::Second, Self::Images];

    fn file(self) -> &'static str {
        match self {
            Self::First => "goldens/goldens.txt",
            Self::Second => "goldens/goldens-flat.txt",
            Self::Images => "goldens/goldens-images.txt",
        }
    }

    /// The list's scenes, every one as prepared fills, images and a frame
    /// that names them by index. Needs the corpus.
    fn scenes(self) -> Vec<ImageGoldenScene> {
        let prepare = match self {
            Self::First => spinext_core::prepare,
            Self::Second => flat::prepare_second,
            Self::Images => return goldens::image_scenes(),
        };
        let corpus = flat::corpus_scenes()
            .expect("this test needs the corpus")
            .expect("the corpus loads");
        let scenes = goldens::builtin_scenes().into_iter().chain(corpus);
        scenes.map(|s| prepared_scene(s, prepare)).collect()
    }
}

/// `scene` with its fills prepared, as a scene with no images.
fn prepared_scene(
    scene: GoldenScene,
    prepare: fn(&spinext_core::Fill) -> Result<PreparedFill, spinext_core::Error>,
) -> ImageGoldenScene {
    let (fills, frame) = match scene.content {
        Content::Prepared { fills, frame } => (fills, frame),
        Content::Scene(desc) => {
            let ids = desc.fills.keys().zip(0..);
            let ids = ids.map(|(&f, i)| (f, spinext_core::RasterId(i))).collect();
            let prepared = desc.fills.values().map(|f| prepare(f).expect("prepares"));
            let frame = desc.to_frame(&ids).expect("every fill is there");
            (prepared.collect(), frame)
        }
    };
    ImageGoldenScene {
        name: scene.name,
        fills,
        images: Vec::new(),
        frame,
    }
}

/// The offsets each fill is placed at, by an instance or as a group's clip.
fn placements(frame: &Frame) -> BTreeMap<usize, BTreeSet<(i32, i32)>> {
    let mut out: BTreeMap<usize, BTreeSet<(i32, i32)>> = BTreeMap::new();
    let instances = frame.instances.iter().map(|i| (i.raster, i.dx, i.dy));
    let clips = frame.groups.iter().filter_map(|g| g.clip);
    for (raster, dx, dy) in instances.chain(clips.map(|c| (c.raster, c.dx, c.dy))) {
        out.entry(raster.0 as usize).or_default().insert((dx, dy));
    }
    out
}

/// The scene's bytes, which must be the same at every tile size.
fn render(scene: &ImageGoldenScene) -> Target {
    let renders = goldens::render_image_scene(&mut CpuRenderer::new(), scene)
        .unwrap_or_else(|e| panic!("{}: {e}", scene.name));
    let off = goldens::tile_disagreements(&renders);
    assert!(off.is_empty(), "{}: {}", scene.name, off[0]);
    let [(_, target), ..] = renders;
    target
}

/// Runs `job` on every item, on [`THREADS`] threads, and returns what each
/// gave, in order.
fn on_threads<T: Sync, R: Send>(items: &[T], job: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::new();
        while let Some(item) = {
            let k = next.fetch_add(1, Ordering::Relaxed);
            items.get(k).map(|item| (k, item))
        } {
            done.push((item.0, job(item.1)));
        }
        done
    };
    let mut all: Vec<(usize, R)> = std::thread::scope(|s| {
        let threads: Vec<_> = (0..THREADS).map(|_| s.spawn(work)).collect();
        threads
            .into_iter()
            .flat_map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    });
    all.sort_by_key(|r| r.0);
    all.into_iter().map(|r| r.1).collect()
}

// ---------------------------------------------------------- integer geometry

/// ⌊n / d⌋, d > 0.
fn floor(n: i128, d: i128) -> i128 {
    n.div_euclid(d)
}

/// ⌈n / d⌉, d > 0.
fn ceil(n: i128, d: i128) -> i128 {
    -(-n).div_euclid(d)
}

/// ⌊n / d + 1/2⌋, d > 0.
fn round_half_up(n: i128, d: i128) -> i128 {
    floor(2 * n + d, 2 * d)
}

/// A segment that is not horizontal, taken downward: y0 < y1, dy = y1 − y0
/// and dx = x1 − x0; s is −1 if it was turned round.
#[derive(Clone, Copy, Debug)]
struct Line {
    x0: i128,
    y0: i128,
    y1: i128,
    dx: i128,
    dy: i128,
    s: i128,
}

impl Line {
    fn of(s: &Segment) -> Option<Self> {
        let (t, sign) = if s.y0 > s.y1 {
            (s.reversed(), -1)
        } else {
            (*s, 1)
        };
        let [x0, y0, x1, y1] = [t.x0, t.y0, t.x1, t.y1].map(i128::from);
        (y0 != y1).then_some(Self {
            x0,
            y0,
            y1,
            dx: x1 - x0,
            dy: y1 - y0,
            s: sign,
        })
    }

    /// Its part with 32·j ≤ y ≤ 32·j + 32, if any: the least and the
    /// greatest x, times dy, and the part's height, which may be 0.
    fn in_row(&self, j: i128) -> Option<(i128, i128, i128)> {
        let (ya, yb) = (self.y0.max(32 * j), self.y1.min(32 * j + 32));
        let x = |y: i128| self.x0 * self.dy + self.dx * (y - self.y0);
        (ya <= yb).then(|| (x(ya).min(x(yb)), x(ya).max(x(yb)), yb - ya))
    }

    /// The columns i, first to last, for which it meets the open square of
    /// pixel (i, j); none when the last is less than the first.
    fn enters(&self, j: i128) -> (i128, i128) {
        match self.in_row(j) {
            Some((lo, hi, 1..)) => (floor(lo, 32 * self.dy), ceil(hi, 32 * self.dy) - 1),
            _ => (0, -1),
        }
    }

    /// The columns i for which it meets the closed square of pixel (i, j).
    fn touches(&self, j: i128) -> (i128, i128) {
        self.in_row(j).map_or((0, -1), |(lo, hi, _)| {
            (ceil(lo, 32 * self.dy) - 1, floor(hi, 32 * self.dy))
        })
    }

    /// Twice the area of the part of pixel (i, j) in its band and right of
    /// it, exactly, as numerator and denominator.
    fn doubled_area(&self, i: i128, j: i128) -> (i128, i128) {
        let Some((lo, hi, h)) = self.in_row(j) else {
            return (0, 1);
        };
        // Left of the line x = c, over dy·|dx| (dy when vertical).
        let d = self.dx.abs().max(1);
        let left_of = |c: i128| {
            let c = c * self.dy;
            if c <= lo {
                0
            } else if c >= hi {
                h * (2 * c - lo - hi) * d
            } else {
                // A triangle whose height at c is (c − lo) / (hi − lo) of
                // h, where hi − lo = |dx|·h (each times dy).
                (c - lo) * (c - lo)
            }
        };
        (left_of(32 * i + 32) - left_of(32 * i), self.dy * d)
    }
}

/// The columns i, first to last, for which a horizontal segment meets the
/// open square of pixel (i, j).
fn horizontal_enters(s: &Segment, j: i128) -> (i128, i128) {
    let y = i128::from(s.y0);
    let (lo, hi) = (i128::from(s.x0.min(s.x1)), i128::from(s.x0.max(s.x1)));
    if 32 * j < y && y < 32 * j + 32 {
        (floor(lo, 32), ceil(hi, 32) - 1)
    } else {
        (0, -1)
    }
}

// -------------------------------------------------------- the replaced rule

/// `fill` with every segment cut as the replaced rule cut it: at each
/// multiple of 32 strictly between its ends in y and in x, the other
/// coordinate rounded half up, in the order of the exact crossings.
fn cut_as_before(fill: &PreparedFill) -> PreparedFill {
    let mut segments = Vec::new();
    for s in &fill.segments {
        let [x0, y0, x1, y1] = [s.x0, s.y0, s.x1, s.y1].map(i128::from);
        let (dx, dy) = (x1 - x0, y1 - y0);
        // (parameter's numerator, its denominator, x, y)
        let mut points = vec![(0, 1, x0, y0), (1, 1, x1, y1)];
        let between = |a: i128, b: i128| {
            let (lo, hi) = (a.min(b), a.max(b));
            (floor(lo, 32) + 1..ceil(hi, 32)).map(|k| 32 * k)
        };
        for y in between(y0, y1) {
            let (n, d) = ((y - y0) * dy.signum(), dy.abs());
            points.push((n, d, x0 + round_half_up(dx * n, d), y));
        }
        for x in between(x0, x1) {
            let (n, d) = ((x - x0) * dx.signum(), dx.abs());
            points.push((n, d, x, y0 + round_half_up(dy * n, d)));
        }
        points.sort_by_key(|p| p.1);
        points.sort_by(|a, b| (a.0 * b.1).cmp(&(b.0 * a.1)));
        // A row line and a column line crossed in one point give it twice.
        for p in points.windows(2) {
            if (p[0].2, p[0].3) != (p[1].2, p[1].3) {
                let [a, b, c, d] =
                    [p[0].2, p[0].3, p[1].2, p[1].3].map(|v| i32::try_from(v).expect("in range"));
                segments.push(Segment::new(a, b, c, d));
            }
        }
    }
    PreparedFill {
        segments,
        rule: fill.rule,
    }
}

/// The file `path` of this workspace's testkit in commit [`BEFORE`].
fn file_before(path: &str) -> String {
    let dir = env!("CARGO_MANIFEST_DIR");
    let out = Command::new("git")
        .args(["-C", dir, "--no-pager", "show"])
        .arg(format!("{BEFORE}:spinext/crates/spinext-testkit/{path}"))
        .output()
        .expect("git runs");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{path} in {BEFORE}: {err}");
    String::from_utf8(out.stdout).expect("text")
}

/// The texels of the images of the image fixture `case` in `file`, the
/// text of `frame-image.json`, which has one case a line and an image's
/// texels in hex.
fn texels_in(file: &str, case: &str) -> Vec<Vec<u8>> {
    let name = format!("\"name\":\"{case}\"");
    let line = file.lines().find(|l| l.contains(&name)).expect("the case");
    let hex = line.split("\"texels\":\"").skip(1);
    hex.map(|t| {
        let t = &t[..t.find('"').expect("a closing quote")];
        let byte = |k: usize| u8::from_str_radix(&t[k..k + 2], 16).expect("hex");
        (0..t.len()).step_by(2).map(byte).collect()
    })
    .collect()
}

/// `scene` as it was before: its fills cut, and the images of a fixture
/// with the texels they had, since a few fixtures' images are themselves a
/// shape's coverage.
fn scene_before(scene: &ImageGoldenScene, image_fixtures: &str) -> ImageGoldenScene {
    let mut before = scene.clone();
    before.fills = scene.fills.iter().map(cut_as_before).collect();
    let case = scene.name.strip_prefix("image/");
    if let Some(case) = case.filter(|c| image_fixtures.contains(&format!("\"name\":\"{c}\""))) {
        let texels = texels_in(image_fixtures, case);
        assert_eq!(texels.len(), scene.images.len(), "{case}");
        for (image, t) in before.images.iter_mut().zip(texels) {
            assert_eq!(t.len(), image.texels.len(), "{case}");
            *image = ImageContent {
                desc: image.desc,
                texels: t.into(),
            };
        }
    }
    before
}

/// The pixels of `scene` that may have moved: those a slanted segment of a
/// placed fill enters, and those a paint reads a changed texel at.
fn may_move(scene: &ImageGoldenScene, before: &ImageGoldenScene) -> Vec<bool> {
    let (w, h) = (scene.frame.size.width, scene.frame.size.height);
    let mut may = vec![false; w as usize * h as usize];
    let (w, h) = (i128::from(w), i128::from(h));
    for (fill, offsets) in placements(&scene.frame) {
        let slanted = scene.fills[fill].segments.iter().filter_map(Line::of);
        for line in slanted.filter(|l| l.dx != 0) {
            for &(dx, dy) in &offsets {
                let (dx, dy) = (i128::from(dx), i128::from(dy));
                let rows = floor(line.y0, 32)..ceil(line.y1, 32);
                for j in rows.start.max(-dy)..rows.end.min(h - dy) {
                    let (first, last) = line.enters(j);
                    for i in first.max(-dx)..=last.min(w - dx - 1) {
                        may[((j + dy) * w + i + dx) as usize] = true;
                    }
                }
            }
        }
    }
    for paint in &scene.frame.paints {
        let k = paint.image.0 as usize;
        let (new, old) = (&scene.images[k], &before.images[k]);
        let size = (new.desc.width * new.desc.height) as usize;
        let bytes = new.texels.len() / size;
        let pairs = new.texels.chunks(bytes).zip(old.texels.chunks(bytes));
        for (t, _) in pairs.enumerate().filter(|(_, (a, b))| a != b) {
            let (u, v) = (t as u32 % new.desc.width, t as u32 / new.desc.width);
            if let Some(r) = paint.pixels_reading(TexelRect::new(u, v, u + 1, v + 1)) {
                let r = spinext_testkit::scene::intersect(r, Rect::of_surface(scene.frame.size));
                for y in r.y0..r.y1 {
                    for x in r.x0..r.x1 {
                        may[(i128::from(y) * w + i128::from(x)) as usize] = true;
                    }
                }
            }
        }
    }
    may
}

/// What one scene's comparison with its replaced bytes found.
struct Moved {
    name: String,
    pixels: usize,
    /// For each changed pixel, the most any of its channels moved, summed.
    sum: usize,
    most: u8,
    failures: Vec<String>,
}

fn compare_with_before(
    scene: &ImageGoldenScene,
    golden: Option<&Golden>,
    image_fixtures: &str,
) -> Moved {
    let name = scene.name.clone();
    let mut failures = Vec::new();
    let before = scene_before(scene, image_fixtures);
    let (old, new) = (render(&before), render(scene));
    let hash = goldens::fnv1a64(old.as_bytes());
    match golden {
        None => failures.push(format!("{name}: no golden in {BEFORE}")),
        Some(g) if g.hash != hash || g.size != old.size() => {
            failures.push(format!("{name}: {hash:016x}, golden before {g}"));
        }
        Some(_) => {}
    }
    let may = may_move(scene, &before);
    let width = old.size().width as usize;
    let (mut pixels, mut sum, mut most) = (0, 0, 0);
    let pairs = old.as_bytes().as_chunks::<4>().0.iter();
    for (k, (a, b)) in pairs.zip(new.as_bytes().as_chunks::<4>().0).enumerate() {
        if a == b {
            continue;
        }
        let by = (0..4).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0);
        pixels += 1;
        sum += usize::from(by);
        most = most.max(by);
        if by > MAX_MOVE || !may[k] {
            let (x, y) = (k % width, k / width);
            let entered = may[k];
            failures.push(format!(
                "{name} ({x}, {y}): {a:?} to {b:?}, slanted segment: {entered}"
            ));
        }
    }
    Moved {
        name,
        pixels,
        sum,
        most,
        failures,
    }
}

/// Requires `failures` empty, showing the first few.
#[track_caller]
fn assert_none(failures: &[String]) {
    let shown = &failures[..failures.len().min(12)];
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        shown.join("\n")
    );
}

/// Check 4: a pixel of a golden scene moved only where a slanted segment
/// enters it, and by at most [`MAX_MOVE`] levels. Every scene is rendered
/// at tile sizes 4, 8 and 16, which must agree (check 6), and the replaced
/// rule's bytes must have the hash stored in [`BEFORE`].
#[test]
#[ignore = "one step's check: reads the replaced goldens with git show, and needs the corpus"]
fn only_pixels_a_slanted_segment_enters_moved() {
    let image_fixtures = file_before("fixtures-image/frame-image.json");
    let mut failures = Vec::new();
    for list in List::ALL {
        let stored = goldens::parse_list(&file_before(list.file())).expect("a golden list");
        let stored: BTreeMap<&str, &Golden> = stored.iter().map(|g| (g.name.as_str(), g)).collect();
        let scenes = list.scenes();
        for name in stored.keys() {
            if !scenes.iter().any(|s| s.name == *name) {
                failures.push(format!("{name}: a golden with no scene"));
            }
        }
        let results = on_threads(&scenes, |s| {
            compare_with_before(s, stored.get(s.name.as_str()).copied(), &image_fixtures)
        });
        let moved: Vec<&Moved> = results.iter().filter(|m| m.pixels > 0).collect();
        let total: u64 = scenes
            .iter()
            .map(|s| u64::from(s.frame.size.width) * u64::from(s.frame.size.height))
            .sum();
        let pixels: usize = moved.iter().map(|m| m.pixels).sum();
        let sum: usize = moved.iter().map(|m| m.sum).sum();
        let most = moved.iter().max_by_key(|m| m.most).expect("a moved scene");
        println!(
            "{}: {} of {} scenes, {pixels} of {total} pixels moved; most {} levels ({}), mean {:.2}",
            list.file(),
            moved.len(),
            scenes.len(),
            most.most,
            most.name,
            sum as f64 / pixels as f64,
        );
        failures.extend(results.into_iter().flat_map(|m| m.failures));
    }
    assert_none(&failures);
}

// ----------------------------------------------------------- the exact area

/// One doubled square subpixel, the unit of V (R31: 2048 to a pixel), in
/// the fixed point of [`check_window`].
const SCALE: i128 = 1 << 40;

/// Whether the winding number takes at most two values in pixel (i, j),
/// and those consecutive (R36's condition), except on a set of zero area.
///
/// `row` are the lines that meet the pixel's row, `inside` those of them
/// that enter its open square, and `level` the y of the horizontal segments
/// that enter it. The pixel is cut at every y where a line that enters
/// starts, ends, or crosses another or a side of the pixel; within a slab
/// the order of the lines does not change, so one height of each slab tells
/// all its winding numbers.
fn two_consecutive(row: &[Line], inside: &[Line], level: &[i128], i: i128, j: i128) -> bool {
    let (top, bottom) = (32 * j, 32 * j + 32);
    // Heights as fractions with a positive denominator.
    let mut cuts = vec![(top, 1), (bottom, 1)];
    let mut cut = |p: i128, q: i128| {
        let (p, q) = (p * q.signum(), q.abs());
        if q != 0 && top * q < p && p < bottom * q {
            cuts.push((p, q));
        }
    };
    for &y in level {
        cut(y, 1);
    }
    for (k, a) in inside.iter().enumerate() {
        cut(a.y0, 1);
        cut(a.y1, 1);
        for x in [32 * i, 32 * i + 32] {
            cut(a.y0 * a.dx + (x - a.x0) * a.dy, a.dx);
        }
        for b in &inside[k + 1..] {
            cut(
                (b.x0 - a.x0) * a.dy * b.dy + a.dx * a.y0 * b.dy - b.dx * b.y0 * a.dy,
                a.dx * b.dy - b.dx * a.dy,
            );
        }
    }
    cuts.sort_by(|a, b| (a.0 * b.1).cmp(&(b.0 * a.1)));
    let (mut least, mut greatest) = (i128::MAX, i128::MIN);
    for slab in cuts.windows(2) {
        let ((p0, q0), (p1, q1)) = (slab[0], slab[1]);
        if p0 * q1 == p1 * q0 {
            continue;
        }
        // The mediant lies strictly between the two.
        let (p, q) = (p0 + p1, q0 + q1);
        let mut winding = 0;
        let mut crossed: Vec<(i128, i128, i128)> = Vec::new();
        for l in row.iter().filter(|l| l.y0 * q < p && p < l.y1 * q) {
            // Its x there, times dy·q.
            let x = l.x0 * l.dy * q + l.dx * (p - l.y0 * q);
            if x <= 32 * i * l.dy * q {
                winding += l.s;
            } else if x < (32 * i + 32) * l.dy * q {
                crossed.push((x, l.dy, l.s));
            }
        }
        crossed.sort_by(|a, b| (a.0 * b.1).cmp(&(b.0 * a.1)));
        least = least.min(winding);
        greatest = greatest.max(winding);
        for (k, &(x, dy, s)) in crossed.iter().enumerate() {
            winding += s;
            // Lines that coincide have no area between them.
            if crossed.get(k + 1).is_none_or(|n| n.0 * dy != x * n.1) {
                least = least.min(winding);
                greatest = greatest.max(winding);
            }
        }
    }
    greatest - least <= 1
}

/// What [`check_window`] found.
#[derive(Clone, Debug, Default)]
struct Tally {
    /// Pixels no segment enters, compared for equality (R35).
    untouched: usize,
    /// Pixels a segment enters where R36's condition holds.
    bounded: usize,
    /// Pixels a segment enters where it does not hold, not compared.
    skipped: usize,
    /// The greatest error in levels, and the greatest share of the bound
    /// where n_c > 0 (with n_c = 0 the bound is the final rounding's half
    /// level, which a tie reaches).
    worst: f64,
    share: f64,
    failures: Vec<String>,
}

impl Tally {
    fn add(&mut self, other: Self) {
        self.untouched += other.untouched;
        self.bounded += other.bounded;
        self.skipped += other.skipped;
        self.worst = self.worst.max(other.worst);
        self.share = self.share.max(other.share);
        self.failures.extend(other.failures);
    }
}

/// The exact covered share of a pixel in units of 1/2048 pixel, by the
/// fill rule, from the integral `v` of its winding number, both times
/// [`SCALE`]: exact where R36's condition holds.
fn covered(v: i128, rule: FillRule) -> i128 {
    let one = 2048 * SCALE;
    match rule {
        FillRule::NonZero => v.abs().min(one),
        FillRule::EvenOdd => {
            let v = v.abs() % (2 * one);
            v.min(2 * one - v)
        }
    }
}

/// What a pixel of a window is held against.
#[derive(Clone, Copy, Debug)]
struct Exact {
    /// The integral of the winding number, 2048·[`SCALE`] to a pixel. Up to
    /// `crossings` below the exact value.
    v: i128,
    /// The segments that enter the open square, horizontal ones included.
    entered: usize,
    /// Those among them whose share was rounded down.
    crossings: i128,
    /// R36's n_c.
    n_c: i128,
    /// Whether R36's condition holds.
    two: bool,
}

/// [`Exact`] for every pixel of `window` (raster pixels), row-major.
fn exact_window(fill: &PreparedFill, window: Rect) -> Vec<Exact> {
    let (x0, x1) = (i128::from(window.x0), i128::from(window.x1));
    let lines: Vec<Line> = fill.segments.iter().filter_map(Line::of).collect();
    let flat: Vec<&Segment> = fill.segments.iter().filter(|s| s.y0 == s.y1).collect();
    let mut out = Vec::new();
    for j in i128::from(window.y0)..i128::from(window.y1) {
        let width = (x1 - x0) as usize;
        // Whole shares start at a column and hold to the right.
        let mut whole = vec![0; width + 1];
        let mut inside: Vec<Vec<Line>> = vec![Vec::new(); width];
        let mut level: Vec<Vec<i128>> = vec![Vec::new(); width];
        let mut n_c = vec![0; width];
        let columns = |(first, last): (i128, i128)| {
            let (a, b) = (first.max(x0), last.min(x1 - 1));
            (a <= b).then(|| (a - x0) as usize..=(b - x0) as usize)
        };
        let row: Vec<Line> = lines
            .iter()
            .filter(|l| l.in_row(j).is_some())
            .copied()
            .collect();
        for l in &row {
            for c in columns(l.touches(j)).into_iter().flatten() {
                n_c[c] += 1;
            }
            let (_, _, h) = l.in_row(j).expect("in the row");
            if h == 0 {
                continue;
            }
            let (first, last) = l.enters(j);
            for c in columns((first, last)).into_iter().flatten() {
                inside[c].push(*l);
            }
            let after = (last + 1).clamp(x0, x1) - x0;
            whole[after as usize] += 64 * h * l.s;
        }
        for s in &flat {
            for c in columns(horizontal_enters(s, j)).into_iter().flatten() {
                level[c].push(s.y0.into());
            }
        }
        let mut sum = 0;
        for c in 0..width {
            sum += whole[c];
            let i = x0 + c as i128;
            let mut e = Exact {
                v: sum * SCALE,
                entered: inside[c].len() + level[c].len(),
                crossings: 0,
                n_c: n_c[c],
                two: true,
            };
            for l in &inside[c] {
                let (n, d) = l.doubled_area(i, j);
                e.v += floor(l.s * n * SCALE, d);
                e.crossings += 1;
            }
            if e.entered > 0 {
                e.two = two_consecutive(&row, &inside[c], &level[c], i, j);
            }
            out.push(e);
        }
    }
    out
}

/// Holds `got`, the coverage of the pixels of `window`, against the exact
/// area: equal where no segment enters a pixel (R35), and within R36's
/// bound, with n_v = 0, where its condition holds.
fn check_window(name: &str, fill: &PreparedFill, window: Rect, got: &[u8]) -> Tally {
    let mut t = Tally::default();
    let width = (window.x1 - window.x0) as usize;
    let exact = exact_window(fill, window);
    assert_eq!(exact.len(), got.len());
    for (k, (e, &got)) in exact.iter().zip(got).enumerate() {
        // |got − 255·A| in units of 1/(2048·SCALE) level, and what the
        // floors can hide; four times each, for the bound's quarter.
        let one = 2048 * SCALE;
        let error = (i128::from(got) * one - 255 * covered(e.v, fill.rule)).abs();
        let error = 4 * (error + 255 * e.crossings);
        // 1/2 + 255·n_c·129/8192.
        let bound = SCALE * (4 * 1024 + 255 * 129 * e.n_c);
        let at = || {
            (
                window.x0 + (k % width) as i32,
                window.y0 + (k / width) as i32,
            )
        };
        if e.entered == 0 {
            t.untouched += 1;
            if error != 0 {
                let (i, j) = at();
                t.failures.push(format!(
                    "R35: {name} pixel ({i}, {j}): {got}, V = {}",
                    e.v / SCALE
                ));
            }
        } else if e.two {
            t.bounded += 1;
            t.worst = t.worst.max(error as f64 / (4 * one) as f64);
            if e.n_c > 0 {
                t.share = t.share.max(error as f64 / bound as f64);
            }
            if error > bound {
                let (i, j) = at();
                let ideal = 255.0 * covered(e.v, fill.rule) as f64 / one as f64;
                t.failures.push(format!(
                    "R36: {name} pixel ({i}, {j}): {got}, exact {ideal:.3}, n_c {}",
                    e.n_c
                ));
            }
        } else {
            t.skipped += 1;
        }
    }
    t
}

/// The pixels of `fill`'s raster that `offsets` can show on a surface of
/// `size`, with one pixel around its bounds: the smallest rectangle that
/// holds them.
fn shown(fill: &PreparedFill, size: SurfaceSize, offsets: &BTreeSet<(i32, i32)>) -> Option<Rect> {
    let xs = || fill.segments.iter().flat_map(|s| [s.x0, s.x1]);
    let ys = || fill.segments.iter().flat_map(|s| [s.y0, s.y1]);
    let bounds = Rect::new(
        xs().min()?.div_euclid(32) - 1,
        ys().min()?.div_euclid(32) - 1,
        xs().max()?.div_euclid(32) + 2,
        ys().max()?.div_euclid(32) + 2,
    );
    let (w, h) = (size.width as i32, size.height as i32);
    let parts = offsets.iter().map(|&(dx, dy)| {
        spinext_testkit::scene::intersect(bounds, Rect::new(-dx, -dy, w - dx, h - dy))
    });
    parts.filter(|r| !r.is_empty()).reduce(|a, b| {
        Rect::new(
            a.x0.min(b.x0),
            a.y0.min(b.y0),
            a.x1.max(b.x1),
            a.y1.max(b.y1),
        )
    })
}

/// The coverage `cpu` gives the pixels of `window` of `fill`'s raster, read
/// from a white instance over a transparent surface.
fn coverage(fill: &PreparedFill, window: Rect) -> Vec<u8> {
    let size = SurfaceSize::new(
        (window.x1 - window.x0) as u32,
        (window.y1 - window.y0) as u32,
    );
    let mut r = CpuRenderer::new();
    let raster = r.rasterize(fill).expect("rasterizes");
    let mut frame = Frame::new(size, Color::TRANSPARENT);
    frame.instances.push(Instance {
        raster,
        dx: -window.x0,
        dy: -window.y0,
        color: Color::WHITE,
        opacity: 255,
        clip: Rect::of_surface(size),
        group: 0,
    });
    let mut target = Target::new(size);
    r.render(&frame, TileSize::T16, &mut target)
        .expect("renders");
    let pixels = target.as_bytes().as_chunks::<4>().0;
    pixels.iter().map(|p| p[3]).collect()
}

/// Check 3: every fill of every golden scene, each pixel of it that the
/// scene can show, against the exact area of the prepared polygon.
#[test]
#[ignore = "a few seconds in a release build, much more without; needs the corpus"]
fn every_golden_fill_is_within_r36_of_its_exact_area() {
    let mut failures = Vec::new();
    for list in List::ALL {
        let scenes = list.scenes();
        let results = on_threads(&scenes, |scene| {
            let mut t = Tally::default();
            let mut fills = 0;
            for (k, offsets) in placements(&scene.frame) {
                let fill = &scene.fills[k];
                if let Some(window) = shown(fill, scene.frame.size, &offsets) {
                    let name = format!("{} fill {k}", scene.name);
                    t.add(check_window(&name, fill, window, &coverage(fill, window)));
                    fills += 1;
                }
            }
            (fills, t)
        });
        let mut all = Tally::default();
        let mut fills = 0;
        for (n, t) in results {
            fills += n;
            all.add(t);
        }
        println!(
            "{}: {} scenes, {fills} fills; {} pixels equal by R35, {} within R36 (worst {:.3} levels, {:.3} of its bound), {} where its condition fails",
            list.file(),
            scenes.len(),
            all.untouched,
            all.bounded,
            all.worst,
            all.share,
            all.skipped,
        );
        assert!(all.untouched > 0 && all.bounded > 0);
        failures.append(&mut all.failures);
    }
    assert_none(&failures);
}

// ------------------------------------------------------ tests of the checks

/// A closed random polygon of `n` vertices within 0..=`side` subpixels.
fn polygon(rng: &mut Rng, n: usize, side: i64) -> Vec<(i32, i32)> {
    let mut at = || rng.range(0, side) as i32;
    (0..n).map(|_| (at(), at())).collect()
}

fn fill_of(polygon: &[(i32, i32)], rule: FillRule) -> PreparedFill {
    let next = polygon.iter().cycle().skip(1);
    let sides = polygon.iter().zip(next).filter(|(a, b)| a != b);
    PreparedFill {
        segments: sides
            .map(|(a, b)| Segment::new(a.0, a.1, b.0, b.1))
            .collect(),
        rule,
    }
}

/// [`cut_as_before`] on the replaced rule's worked example 9.2 and on a
/// segment whose row cut and column cut are one point: its raster values,
/// as `SPEC.md` gave them in commit [`BEFORE`].
#[test]
fn cut_fills_have_the_replaced_raster_values() {
    let value = |fill: &PreparedFill| -> RasterValue {
        let mut r = CpuRenderer::new();
        let id = r.rasterize(&cut_as_before(fill)).expect("rasterizes");
        r.raster_value(id).expect("a value")
    };
    let example = examples::example_9_2();
    let before: RasterValue = [
        (0, 0, -18, -480),
        (1, 0, 12, 384),
        (2, 0, 6, 90),
        (0, 1, -26, -832),
        (2, 1, 7, 329),
        (3, 1, 12, 384),
        (4, 1, 7, 133),
    ]
    .into_iter()
    .collect();
    let fill = example.prepared(FillRule::NonZero);
    assert_eq!(value(&fill), before);
    assert_ne!(example.value, before, "rule I gives another value");
    let diagonal = PreparedFill {
        segments: vec![Segment::new(48, 16, 16, 48)],
        rule: FillRule::NonZero,
    };
    let cut = cut_as_before(&diagonal).segments;
    let halves = [Segment::new(48, 16, 32, 32), Segment::new(32, 32, 16, 48)];
    assert_eq!(cut, halves);
}

/// [`exact_window`] against the testkit's exact-area oracle, which shares
/// no code with it: where R36's condition is said to hold, the covered
/// share is the oracle's under both rules, and where the shares differ the
/// condition is said not to hold.
#[test]
fn the_exact_window_agrees_with_the_oracle() {
    let mut rng = Rng::new(0x5EED_0D01);
    let (mut held, mut entered, mut not) = (0, 0, 0);
    for n in 0..60 {
        let points = polygon(&mut rng, 3 + n % 4, 160);
        let corners: Vec<(f64, f64)> = points
            .iter()
            .map(|p| (f64::from(p.0) / 32.0, f64::from(p.1) / 32.0))
            .collect();
        for (rule, oracle) in [
            (FillRule::NonZero, exact_area::FillRule::NonZero),
            (FillRule::EvenOdd, exact_area::FillRule::EvenOdd),
        ] {
            let areas = exact_area::exact_area(&[&corners], oracle, 5, 5).expect("a polygon");
            let window = Rect::new(0, 0, 5, 5);
            let exact = exact_window(&fill_of(&points, rule), window);
            for (k, e) in exact.iter().enumerate() {
                let (x, y) = (k as u32 % 5, k as u32 / 5);
                let ours = covered(e.v, rule) as f64 / (2048 * SCALE) as f64;
                let same = (ours - areas.approx(x, y)).abs() < 1e-9;
                assert!(same || !e.two, "{points:?} {rule:?} ({x}, {y}): {ours}");
                held += usize::from(e.two && e.entered > 1);
                entered += usize::from(e.two && e.entered == 1);
                not += usize::from(!e.two);
            }
        }
    }
    // Not vacuous: pixels with several segments on both sides of the
    // condition, and with one.
    assert!(
        held > 100 && entered > 100 && not > 100,
        "{held} {entered} {not}"
    );
}

/// [`two_consecutive`] on pixels worked by hand.
#[test]
fn r36s_condition_on_hand_made_pixels() {
    let two = |segments: &[[i32; 4]]| {
        let segments = segments.iter();
        let fill = PreparedFill {
            segments: segments
                .map(|s| Segment::new(s[0], s[1], s[2], s[3]))
                .collect(),
            rule: FillRule::NonZero,
        };
        exact_window(&fill, Rect::new(0, 0, 1, 1))[0].two
    };
    // A corner inside the pixel: 0 outside the triangle, −1 or 1 in it.
    assert!(two(&[[8, 8, 60, 20], [60, 20, 20, 60], [20, 60, 8, 8]]));
    // A bow tie inside the pixel: −1 and 1.
    assert!(!two(&[
        [4, 4, 28, 28],
        [28, 28, 28, 4],
        [28, 4, 4, 28],
        [4, 28, 4, 4]
    ]));
    // Two layers with the same border inside the pixel: 0 and −2.
    let square = [
        [8, 8, 40, 8],
        [40, 8, 40, 40],
        [40, 40, 8, 40],
        [8, 40, 8, 8],
    ];
    assert!(two(&square));
    assert!(!two(&[square, square].concat()));
    // A layer over the whole pixel and a second over a part: −1 and −2.
    let over = [
        [0, 0, 32, 0],
        [32, 0, 32, 32],
        [32, 32, 0, 32],
        [0, 32, 0, 0],
    ];
    assert!(two(&[square, over].concat()));
}

/// [`check_window`] accepts `cpu`'s coverage and refuses the same with one
/// pixel moved: by one level where no segment enters, and past R36's bound
/// where one does.
#[test]
fn the_exact_check_refuses_a_wrong_pixel() {
    let fill = examples::example_9_2().prepared(FillRule::NonZero);
    let window = Rect::new(-1, -1, 6, 3);
    let got = coverage(&fill, window);
    let t = check_window("9.2", &fill, window, &got);
    assert_none(&t.failures);
    assert_eq!((t.untouched, t.bounded, t.skipped), (20, 8, 0));
    let at = |i: usize, j: usize| (j + 1) * 7 + i + 1;
    for (pixel, moved, rule) in [
        (at(5, 1), 1, Some("R35")),
        // Exactly 207.19, with n_c = 0 (only the horizontal segment
        // enters): the bound is 1/2.
        (at(1, 1), 206, Some("R36")),
        (at(1, 1), 208, Some("R36")),
        // Exactly 193.26, with n_c = 1: the bound is 4.515.
        (at(2, 1), 188, Some("R36")),
        (at(2, 1), 189, None),
        (at(2, 1), 197, None),
        (at(2, 1), 198, Some("R36")),
    ] {
        let mut wrong = got.clone();
        wrong[pixel] = moved;
        let failures = check_window("9.2", &fill, window, &wrong).failures;
        assert_eq!(failures.len(), usize::from(rule.is_some()), "{failures:?}");
        assert!(
            rule.is_none_or(|r| failures[0].starts_with(r)),
            "{failures:?}"
        );
    }
}
