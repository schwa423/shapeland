// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The counts of design/020 section 2 and the `tile-copy` group, macOS and
//! the feature `app-blocks` only: `spinext-timing app-counts damage
//! --out DIR [--s2 FILE]` and `app-counts text --out DIR`
//! ([`super::app_counts`]), the per-run ratios of section 7, `app-counts
//! ratios --data DIR --out DIR`, and the blocks `tile-copy/{T} tiles; cpu;
//! b2b warm`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use spinext_core::{
    Color, Fill, RasterBytes, RasterId, RasterValue, Rect, Renderer, SurfaceSize, Target, TileSize,
};
use spinext_cpu::CpuRenderer;
use spinext_metal::metal::MTLCreateSystemDefaultDevice;
use spinext_metal::model::packed::{frame_key, segment_packed, sort_packed};
use spinext_metal::model::place::{Damage, frame_tables, place_items};
use spinext_metal::model::pool::RasterPool;
use spinext_metal::model::rasterize::{rasterize, rule_word, segments_of};
use spinext_metal::model::solid::{place_solid, segment_solid};
use spinext_testkit::corpus::FETCH_HINT;
use spinext_testkit::multiapp::{
    Config, Granularity, Interaction, MultiApp, Phase, TextSource, WindowKind, noto_sans,
};
use spinext_testkit::rng::Rng;
use spinext_testkit::scene::{FillId, InstanceDesc, SceneDesc};
use spinext_testkit::textpage::{PageConfig, Placement, TextPage};
use spinext_testkit::workload::union_area;

use crate::checksum::{Checksum, checksum_file};
use crate::stats;
use crate::tsv::{SampleRecord, SamplesFile, escape, write_table};

use super::host::{FrameFn, FrameOut, Host, Pace};

/// The columns of `DIR/damage.tsv`, in the design's order (design/020
/// section 2).
pub const DAMAGE_COLUMNS: &[&str] = &[
    "recording",
    "granularity",
    "frame",
    "startup",
    "own_tiles",
    "inh2",
    "left2",
    "inh3",
    "left3",
    "keys_own",
    "keys_own_skip",
    "keys_left2_skip",
    "keys_left3_skip",
];

/// The columns of `DIR/depth.tsv` (design/020 section 2): the columns
/// that say which recording, granularity and frame a row is, then
/// `region`, `tiles`, `keys`, `keys_skip`, `max_skip`, `hist_skip`.
pub const DEPTH_COLUMNS: &[&str] = &[
    "recording",
    "granularity",
    "frame",
    "region",
    "tiles",
    "keys",
    "keys_skip",
    "max_skip",
    "hist_skip",
];

/// The columns of `DIR/damage-summary.tsv` (design/020 section 2): a row
/// a recording and granularity; the median and maximum of `own_tiles`,
/// `left2`, `left3`, `keys_left2_skip`, `keys_left3_skip`; the share of
/// steps with `left2` of 0, at most 7, over 50.
pub const SUMMARY_COLUMNS: &[&str] = &[
    "recording",
    "granularity",
    "own_tiles_med",
    "own_tiles_max",
    "left2_med",
    "left2_max",
    "left3_med",
    "left3_max",
    "keys_left2_skip_med",
    "keys_left2_skip_max",
    "keys_left3_skip_med",
    "keys_left3_skip_max",
    "left2_zero_share",
    "left2_le7_share",
    "left2_gt50_share",
];

/// One frame's row of `DIR/damage.tsv`, its fields named as the columns
/// (the writer adds `recording` and `granularity`). With O_f the 16 × 16
/// tiles frame f's damage meets and K the swapchain's images, the
/// inherited tiles are I_f = O_(f−1) ∪ ... ∪ O_(f−K+1) and the leftover
/// I_f − O_f. Keys are counted over the whole surface by the staged
/// model, before the opaque skip (`segment_packed`) or after it
/// (`segment_solid`, the `_skip` columns).
///
/// READING (the main session's ruling on design/020 section 2): `_skip`
/// means after the skip in every column; what the skip saves inside
/// damage is `keys_own − keys_own_skip`. The row leaves `recording` and
/// `granularity` to the writer (the ruling allows either).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DamageRow {
    /// The frame, from 0.
    pub frame: u32,
    /// Frames 0 to 2: left out of the summaries.
    pub startup: bool,
    /// |O_f|.
    pub own_tiles: u64,
    /// |I_f| at K = 2.
    pub inh2: u64,
    /// |I_f − O_f| at K = 2.
    pub left2: u64,
    /// |I_f| at K = 3.
    pub inh3: u64,
    /// |I_f − O_f| at K = 3.
    pub left3: u64,
    /// Keys in O_f before the skip.
    pub keys_own: u64,
    /// Keys in O_f after the skip.
    pub keys_own_skip: u64,
    /// Keys in the leftover at K = 2 after the skip.
    pub keys_left2_skip: u64,
    /// Keys in the leftover at K = 3 after the skip.
    pub keys_left3_skip: u64,
}

/// The tile size of every count: 16 × 16.
const TILE: TileSize = TileSize::T16;

/// Frames 0 to `STARTUP - 1` are `startup`.
const STARTUP: u32 = 3;

/// The 16 × 16 tiles (column, row) of a `size` surface that `damage`
/// meets: R43's written set at T = 16, a tile cut by the surface's side
/// counting once.
pub fn tiles_of(damage: &[Rect], size: SurfaceSize) -> BTreeSet<(u32, u32)> {
    let d = Damage::of(damage, TILE, size);
    let mut out = BTreeSet::new();
    for ty in d.ty0..d.ty1 {
        for tx in d.tx0..d.tx1 {
            if d.contains(tx, ty) {
                out.insert((tx, ty));
            }
        }
    }
    out
}

/// The keys of each 16 × 16 tile of a scene placed with whole-surface
/// damage, row-major over the surface's tiles: before the opaque skip
/// (`segment_packed`'s ranges) and after it (`segment_solid`'s).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct TileKeys {
    /// Tile columns of the surface.
    width: u32,
    /// Keys a tile before the skip.
    before: Vec<u32>,
    /// Keys a tile after the skip.
    after: Vec<u32>,
}

impl TileKeys {
    fn at(&self, (tx, ty): (u32, u32)) -> usize {
        (ty * self.width + tx) as usize
    }

    /// Σ before and Σ after over `tiles`.
    fn sums<'a>(&self, tiles: impl IntoIterator<Item = &'a (u32, u32)>) -> (u64, u64) {
        tiles.into_iter().fold((0, 0), |(b, a), &t| {
            let i = self.at(t);
            (b + u64::from(self.before[i]), a + u64::from(self.after[i]))
        })
    }
}

/// The staged model's raster pool over a recording: each fill
/// rasterized once (fills are shared between a recording's scenes, so a
/// fill is known by its allocation, held here so that it stays unique).
#[derive(Default)]
struct Staged {
    pool: RasterPool,
    known: BTreeMap<usize, (Arc<Fill>, u32)>,
}

impl Staged {
    /// The scene's keys a tile ([`TileKeys`]): the staged model of
    /// `stage_timing.rs`'s composite part (`place_items`, `frame_key`,
    /// `place_solid`, `sort_packed`, then `segment_packed` and
    /// `segment_solid`) over the whole surface.
    fn tile_keys(&mut self, scene: &SceneDesc) -> Result<TileKeys, String> {
        let mut rasters: BTreeMap<FillId, RasterId> = BTreeMap::new();
        for (&id, fill) in &scene.fills {
            let at = Arc::as_ptr(fill) as usize;
            let header = match self.known.get(&at) {
                Some(&(_, h)) => h,
                None => {
                    let f =
                        spinext_core::prepare(fill).map_err(|e| format!("fill {}: {e:?}", id.0))?;
                    let (raster, _) = rasterize(&segments_of(&f), rule_word(f.rule));
                    let h = self.pool.add(raster);
                    self.known.insert(at, (fill.clone(), h));
                    h
                }
            };
            rasters.insert(id, RasterId(header));
        }
        let size = scene.frame.size;
        let mut whole = scene.clone();
        whole.frame.damage = vec![Rect::of_surface(size)];
        let frame = whole
            .to_frame(&rasters)
            .map_err(|id| format!("no fill {}", id.0))?;
        let tables = frame_tables(&frame, |r| r.0);
        let view = self.pool.view();
        let damage = Damage::of(&frame.damage, TILE, size);
        let items = place_items(&tables, view.headers, &damage, TILE, size);
        let key = frame_key(&tables, &items, &damage);
        let placed = place_solid(&items, &tables, &view, &damage, TILE, size, key);
        let sorted = sort_packed(&placed.keys, key);
        let packed = segment_packed(&sorted, &damage, key);
        let solid = segment_solid(&sorted, &placed.records, &damage, key, TILE);
        let (w, h) = (damage.width(), damage.height());
        let t = TILE.pixels();
        if (damage.tx0, damage.ty0, w, h) != (0, 0, size.width.div_ceil(t), size.height.div_ceil(t))
        {
            return Err(format!("the whole surface's damage box is {damage:?}"));
        }
        let mut out = TileKeys {
            width: w,
            ..TileKeys::default()
        };
        for ty in 0..h {
            for tx in 0..w {
                let i = damage.index(tx, ty);
                out.before.push(packed[i].end - packed[i].start);
                out.after.push(solid[i].end - solid[i].start);
            }
        }
        Ok(out)
    }
}

/// The rows of a recording's frames, and the tile keys of the frames
/// listed in `keep`.
fn count_recording(
    scenes: &[SceneDesc],
    keep: &[u32],
) -> Result<(Vec<DamageRow>, BTreeMap<u32, TileKeys>), String> {
    let mut staged = Staged::default();
    let mut own: Vec<BTreeSet<(u32, u32)>> = Vec::new();
    let mut rows = Vec::new();
    let mut kept = BTreeMap::new();
    for (f, scene) in scenes.iter().enumerate() {
        let frame = u32::try_from(f).map_err(|_| "over 2^32 frames")?;
        let keys = staged
            .tile_keys(scene)
            .map_err(|e| format!("frame {f}: {e}"))?;
        let o = tiles_of(&scene.frame.damage, scene.frame.size);
        // I_f at K images: the K − 1 frames before f.
        let inherited = |k: usize| -> BTreeSet<(u32, u32)> {
            own[f.saturating_sub(k - 1)..f]
                .iter()
                .flatten()
                .copied()
                .collect()
        };
        let (i2, i3) = (inherited(2), inherited(3));
        let left2: Vec<(u32, u32)> = i2.difference(&o).copied().collect();
        let left3: Vec<(u32, u32)> = i3.difference(&o).copied().collect();
        let (keys_own, keys_own_skip) = keys.sums(&o);
        rows.push(DamageRow {
            frame,
            startup: frame < STARTUP,
            own_tiles: o.len() as u64,
            inh2: i2.len() as u64,
            left2: left2.len() as u64,
            inh3: i3.len() as u64,
            left3: left3.len() as u64,
            keys_own,
            keys_own_skip,
            // After the skip: what a heal composites (this frame's scene).
            keys_left2_skip: keys.sums(&left2).1,
            keys_left3_skip: keys.sums(&left3).1,
        });
        if keep.contains(&frame) {
            kept.insert(frame, keys);
        }
        own.push(o);
    }
    Ok((rows, kept))
}

/// The rows of one recording's frames, in order, each scene's
/// `frame.damage` its O_f.
pub fn damage_rows(scenes: &[SceneDesc]) -> Result<Vec<DamageRow>, String> {
    count_recording(scenes, &[]).map(|(rows, _)| rows)
}

// ------------------------------------------------------------- the command

/// The arguments of `app-counts`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    /// The output directory.
    pub out: PathBuf,
    /// `--s2 FILE`: S2's `frames.tsv` to check against.
    pub s2: Option<PathBuf>,
}

/// Parses `app-counts`' arguments: `damage --out DIR [--s2 FILE]`.
pub fn parse_args(args: &[String]) -> Result<Args, String> {
    match args.first().map(String::as_str) {
        Some("damage") => {}
        Some(other) => {
            return Err(format!(
                "no subcommand {other:?} (app-counts has damage, text and ratios)"
            ));
        }
        None => return Err("usage: app-counts damage --out DIR [--s2 FILE]".into()),
    }
    let (mut out, mut s2) = (None, None);
    let mut it = args[1..].iter();
    while let Some(a) = it.next() {
        let mut value = || it.next().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "--out" => out = Some(PathBuf::from(value()?)),
            "--s2" => s2 = Some(PathBuf::from(value()?)),
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    Ok(Args {
        out: out.ok_or("--out DIR is required")?,
        s2,
    })
}

/// S2's recordings (`spinext-cpu/examples/measure.rs`): 1280 × 800,
/// seed 1, three windows, density 1, Noto Sans.
const SIZE: SurfaceSize = SurfaceSize::new(1280, 800);
/// Frames a recording, the first the state before any step.
const FRAMES: usize = 30;
/// The frames `depth.tsv` holds.
const DEPTH_FRAMES: [u32; 3] = [0, 15, 29];
/// The recordings, in `frames.tsv`'s order.
const RECORDINGS: [&str; 9] = [
    "idle",
    "typing",
    "scroll",
    "scroll_eased",
    "scroll_fractional",
    "drag",
    "fade",
    "highlight",
    "mixed",
];

/// The interactions of each step of recording `name` (steps 1 to 29),
/// given the document's and the list's window: `measure.rs`'s
/// `recordings`, restated.
fn steps(name: &str, doc: usize, list: usize) -> Vec<Vec<Interaction>> {
    use Interaction::*;
    let every = |f: &dyn Fn(usize) -> Vec<Interaction>| (1..FRAMES).map(f).collect();
    match name {
        "idle" => every(&|i| match i {
            15 => vec![Clock],
            i if i % 8 == 0 => vec![BlinkCursor],
            _ => vec![Idle],
        }),
        "typing" => every(&|_| {
            vec![Type {
                window: doc,
                chars: 1,
            }]
        }),
        "scroll" => every(&|_| {
            vec![Scroll {
                window: doc,
                pixels: 5,
            }]
        }),
        "scroll_eased" => vec![
            vec![ScrollEased {
                window: doc,
                distance: 240,
            }];
            FRAMES - 1
        ],
        "scroll_fractional" => every(&|_| {
            vec![ScrollFractional {
                window: list,
                pixels: 2.25,
            }]
        }),
        "drag" => every(&|_| {
            vec![Drag {
                window: doc,
                dx: 3,
                dy: 2,
            }]
        }),
        "fade" => vec![vec![Fade { window: doc, to: 0 }]; FRAMES - 1],
        "highlight" => every(&|_| vec![Highlight { window: list }]),
        "mixed" => every(&|i| {
            let mut v = vec![
                Type {
                    window: doc,
                    chars: 1,
                },
                Scroll {
                    window: list,
                    pixels: 4,
                },
            ];
            if i % 8 == 0 {
                v.push(BlinkCursor);
            }
            v
        }),
        _ => unreachable!("a recording of RECORDINGS"),
    }
}

/// Consecutive steps of one interaction list merged into phases
/// (`measure.rs`'s `phases`).
fn phases(steps: &[Vec<Interaction>]) -> Vec<Phase> {
    let mut out: Vec<Phase> = Vec::new();
    for s in steps {
        match out.last_mut() {
            Some(p) if &p.interactions == s => p.frames += 1,
            _ => out.push(Phase {
                interactions: s.clone(),
                frames: 1,
            }),
        }
    }
    out
}

fn granularity_name(g: Granularity) -> &'static str {
    match g {
        Granularity::Glyph => "glyph",
        Granularity::Line => "line",
        Granularity::Paragraph => "paragraph",
    }
}

/// One recording at one granularity, counted.
struct Counted {
    rows: Vec<DamageRow>,
    /// Per frame: instances and damaged pixels (`frames.tsv`'s columns).
    s2: Vec<(u64, u64)>,
    /// `depth.tsv`'s rows, without the recording and granularity.
    depth: Vec<String>,
}

fn new_app(g: Granularity, font: &std::path::Path) -> Result<MultiApp, String> {
    MultiApp::new(Config {
        size: SIZE,
        text: TextSource::Font(font.to_path_buf()),
        granularity: g,
        seed: 1,
        ..Config::default()
    })
    .map_err(|e| format!("the desktop: {e:?}"))
}

/// Records and counts `name` at `g`.
fn count_one(name: &str, g: Granularity, font: &std::path::Path) -> Result<Counted, String> {
    let mut app = new_app(g, font)?;
    let doc = app.window_of(WindowKind::Document).ok_or("no document")?;
    let list = app.window_of(WindowKind::List).ok_or("no list")?;
    let all = steps(name, doc, list);
    let mut windows: BTreeMap<u32, Vec<Rect>> = BTreeMap::new();
    windows.insert(0, app.window_rects());
    let rec = app.record(&phases(&all));
    windows.insert((FRAMES - 1) as u32, app.window_rects());
    // READING: the windows at frame 15 from a second desktop played to
    // step 15 only. A window's place and size change only by a drag, one
    // step at a time, so this is frame 15's geometry even where a phase's
    // easing (which reads the phase's length) differs from the full
    // recording's.
    let mut part = new_app(g, font)?;
    part.record(&phases(&all[..15]));
    windows.insert(15, part.window_rects());

    let scenes: Vec<SceneDesc> = rec.sequence.scenes().cloned().collect();
    if scenes.len() != FRAMES {
        return Err(format!("{} frames, not {FRAMES}", scenes.len()));
    }
    let (rows, kept) = count_recording(&scenes, &DEPTH_FRAMES)?;
    let s2 = scenes
        .iter()
        .map(|s| {
            let surface = Rect::of_surface(s.frame.size);
            (
                s.frame.instances.len() as u64,
                union_area(&s.frame.damage, surface),
            )
        })
        .collect();
    let mut depth = Vec::new();
    for f in DEPTH_FRAMES {
        let keys = &kept[&f];
        let mut regions = vec![("surface".to_string(), Rect::of_surface(SIZE))];
        for (i, &r) in windows[&f].iter().enumerate() {
            regions.push((format!("window{i}"), r));
        }
        for (region, r) in regions {
            let tiles = tiles_of(&[r], SIZE);
            let (k, k_skip) = keys.sums(&tiles);
            let mut hist: BTreeMap<u32, u64> = BTreeMap::new();
            for &t in &tiles {
                *hist.entry(keys.after[keys.at(t)]).or_default() += 1;
            }
            let max_skip = hist.keys().next_back().copied().unwrap_or(0);
            let hist: Vec<String> = hist.iter().map(|(k, n)| format!("{k}:{n}")).collect();
            // READING: `keys_skip`, `max_skip` and `hist_skip` are after
            // the opaque skip; `keys` before it.
            depth.push(format!(
                "{f}\t{region}\t{}\t{k}\t{k_skip}\t{max_skip}\t{}",
                tiles.len(),
                hist.join(",")
            ));
        }
    }
    Ok(Counted { rows, s2, depth })
}

/// `frames.tsv`'s rows at tile 16: (recording, granularity, frame) to
/// (instances, damaged_pixels, d_tiles).
type S2Rows = BTreeMap<(String, String, u32), (u64, u64, u64)>;

fn read_s2(path: &std::path::Path) -> Result<S2Rows, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("--s2: {e}"))?;
    let mut lines = text.lines();
    let header: Vec<&str> = lines
        .next()
        .ok_or("--s2: an empty file")?
        .split('\t')
        .collect();
    let col = |name: &str| {
        header
            .iter()
            .position(|&h| h == name)
            .ok_or_else(|| format!("--s2: no column {name}"))
    };
    let c = [
        col("recording")?,
        col("granularity")?,
        col("tile")?,
        col("frame")?,
        col("instances")?,
        col("damaged_pixels")?,
        col("d_tiles")?,
    ];
    let mut out = S2Rows::new();
    for (n, line) in lines.enumerate() {
        let f: Vec<&str> = line.split('\t').collect();
        let get = |i: usize| {
            f.get(c[i])
                .copied()
                .ok_or_else(|| format!("--s2: line {} is short", n + 2))
        };
        if get(2)? != "16" {
            continue;
        }
        let num = |i: usize| -> Result<u64, String> {
            get(i)?
                .parse()
                .map_err(|_| format!("--s2: line {}: {:?}", n + 2, get(i)))
        };
        let frame = u32::try_from(num(3)?).map_err(|_| "--s2: a frame over 2^32")?;
        out.insert(
            (get(0)?.to_string(), get(1)?.to_string(), frame),
            (num(4)?, num(5)?, num(6)?),
        );
    }
    Ok(out)
}

/// The median of `v` (sorted here): the middle value, or the mean of the
/// two middle values.
fn median(v: &[u64]) -> f64 {
    let mut s = v.to_vec();
    s.sort_unstable();
    let n = s.len();
    if n % 2 == 1 {
        s[n / 2] as f64
    } else {
        (s[n / 2 - 1] + s[n / 2]) as f64 / 2.0
    }
}

fn number(x: f64) -> String {
    if x.fract() == 0.0 {
        format!("{x:.0}")
    } else {
        format!("{x:.1}")
    }
}

/// A `damage-summary.tsv` row's statistics over the steps that are not
/// `startup`; `-` for each when there are none.
fn summary_stats(rows: &[DamageRow]) -> Vec<String> {
    let steps: Vec<&DamageRow> = rows.iter().filter(|r| !r.startup).collect();
    if steps.is_empty() {
        return vec!["-".to_string(); SUMMARY_COLUMNS.len() - 2];
    }
    let mut out = Vec::new();
    let columns: [fn(&DamageRow) -> u64; 5] = [
        |r| r.own_tiles,
        |r| r.left2,
        |r| r.left3,
        |r| r.keys_left2_skip,
        |r| r.keys_left3_skip,
    ];
    for c in columns {
        let v: Vec<u64> = steps.iter().map(|r| c(r)).collect();
        out.push(number(median(&v)));
        out.push(v.iter().max().copied().unwrap_or(0).to_string());
    }
    let n = steps.len() as f64;
    let share = |p: fn(u64) -> bool| {
        let k = steps.iter().filter(|r| p(r.left2)).count() as f64;
        format!("{:.3}", k / n)
    };
    out.push(share(|l| l == 0));
    out.push(share(|l| l <= 7));
    out.push(share(|l| l > 50));
    out
}

/// `app-counts damage`: every recording at every granularity counted on
/// worker threads, checked against `--s2` if given, then the three tables
/// written. Errors: `(2, ...)` for an unreadable `--s2` file, `(1, ...)`
/// for a failed count or check.
pub fn run(args: &Args) -> Result<Vec<String>, (u8, String)> {
    let s2 = match &args.s2 {
        Some(p) => Some(read_s2(p).map_err(|e| (2, e))?),
        None => None,
    };
    let font =
        noto_sans().ok_or_else(|| (1, format!("Noto Sans is not in the corpus; {FETCH_HINT}")))?;
    let start = Instant::now();
    let jobs: Vec<(&str, Granularity)> = RECORDINGS
        .iter()
        .flat_map(|&r| Granularity::ALL.map(|g| (r, g)))
        .collect();
    let results: Vec<Mutex<Option<Result<Counted, String>>>> =
        jobs.iter().map(|_| Mutex::new(None)).collect();
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(jobs.len());
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                loop {
                    let j = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&(name, g)) = jobs.get(j) else {
                        break;
                    };
                    let r = count_one(name, g, &font);
                    *results[j].lock().expect("a result slot") = Some(r);
                }
            });
        }
    });
    let mut counted = Vec::new();
    for ((name, g), r) in jobs.iter().zip(results) {
        let r = r
            .into_inner()
            .expect("a result slot")
            .expect("every job ran");
        let c = r.map_err(|e| (1, format!("{name} {}: {e}", granularity_name(*g))))?;
        counted.push(c);
    }
    let mut lines = Vec::new();
    if let Some(s2) = &s2 {
        let mut frames = 0;
        for ((name, g), c) in jobs.iter().zip(&counted) {
            let gn = granularity_name(*g);
            let in_file = s2.keys().filter(|(r, h, _)| r == name && h == gn).count();
            if in_file != c.rows.len() {
                return Err((
                    1,
                    format!(
                        "--s2: {name} {gn}: {in_file} frames in the file, {} here",
                        c.rows.len()
                    ),
                ));
            }
            for (row, &(instances, pixels)) in c.rows.iter().zip(&c.s2) {
                let want = s2.get(&(name.to_string(), gn.to_string(), row.frame));
                let got = (instances, pixels, row.own_tiles);
                if want != Some(&got) {
                    return Err((
                        1,
                        format!(
                            "--s2: {name} {gn} frame {}: (instances, damaged_pixels, own_tiles) \
                             {got:?}, the file's (instances, damaged_pixels, d_tiles at tile 16) \
                             {want:?}",
                            row.frame
                        ),
                    ));
                }
                frames += 1;
            }
        }
        lines.push(format!(
            "--s2: {frames} frames of {} recordings and granularities equal the file's \
             (instances, damaged_pixels, d_tiles at tile 16)",
            jobs.len()
        ));
    }

    let header = |c: &[&str]| format!("{}\n", c.join("\t"));
    let (mut damage, mut depth, mut summary) = (
        header(DAMAGE_COLUMNS),
        header(DEPTH_COLUMNS),
        header(SUMMARY_COLUMNS),
    );
    for ((name, g), c) in jobs.iter().zip(&counted) {
        let gn = granularity_name(*g);
        for r in &c.rows {
            // READING: `keys_own` is before the opaque skip; every `_skip`
            // column is after it (the main session's ruling).
            let _ = writeln!(
                damage,
                "{name}\t{gn}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                r.frame,
                u8::from(r.startup),
                r.own_tiles,
                r.inh2,
                r.left2,
                r.inh3,
                r.left3,
                r.keys_own,
                r.keys_own_skip,
                r.keys_left2_skip,
                r.keys_left3_skip
            );
        }
        for d in &c.depth {
            let _ = writeln!(depth, "{name}\t{gn}\t{d}");
        }
        let _ = writeln!(
            summary,
            "{name}\t{gn}\t{}",
            summary_stats(&c.rows).join("\t")
        );
    }
    std::fs::create_dir_all(&args.out).map_err(|e| (1, format!("{}: {e}", args.out.display())))?;
    for (file, text) in [
        ("damage.tsv", damage),
        ("depth.tsv", depth),
        ("damage-summary.tsv", summary),
    ] {
        let p = args.out.join(file);
        std::fs::write(&p, text).map_err(|e| (1, format!("{}: {e}", p.display())))?;
        lines.push(format!("wrote {}", p.display()));
    }
    eprintln!(
        "app-counts damage: {} recordings in {:.1} s",
        jobs.len(),
        start.elapsed().as_secs_f64()
    );
    Ok(lines)
}

// ------------------------------------------------------------------- text

/// The ems of `app-counts text`, in pixels (design/020 section 2).
pub const TEXT_EMS: [f64; 16] = [
    10.0, 12.0, 14.0, 16.0, 20.0, 24.0, 28.0, 32.0, 40.0, 48.0, 56.0, 64.0, 96.0, 128.0, 192.0,
    256.0,
];

/// The variants of `quality.tsv`, a row each, in this order: Glyph with
/// 1, 2 and 4 phases, then Line, each against Exact.
pub const QUALITY_VARIANTS: [Placement; 4] = [
    Placement::Glyph { phases: 1 },
    Placement::Glyph { phases: 2 },
    Placement::Glyph { phases: 4 },
    Placement::Line,
];

/// The columns of `DIR/quality.tsv`, in the design's order (design/020
/// section 2).
pub const QUALITY_COLUMNS: &[&str] = &[
    "em",
    "variant",
    "instances",
    "ink_px",
    "diff_px",
    "over_8",
    "over_32",
    "max_diff",
    "sum_abs",
    "rel",
    "pen_max",
    "pen_mean",
    "pen_mean_em",
    "rasters",
    "raster_bytes",
    "cell_bytes",
];

/// The columns of `DIR/concat.tsv`, in the design's order (design/020
/// section 2): `em`, then the counts.
///
/// READING: "a row an em": the design lists the counted columns; `em`
/// comes first, as `quality.tsv`'s does.
pub const CONCAT_COLUMNS: &[&str] = &[
    "em",
    "lines",
    "lines_equal",
    "instances",
    "instances_differing",
    "entries_differing",
    "first_differing",
    "line_entries",
    "instance_entries",
    "shared_px",
];

/// The line height of `app-counts text`'s page at `em` px: ⌈1.43 em⌉.
pub fn text_line_height(em: f64) -> i32 {
    (1.43 * em).ceil() as i32
}

/// `app-counts text`'s page at `em` px (design/020 section 2): 4096 ×
/// 2048, line height [`text_line_height`], as many lines as fit, glyphs
/// from `font`. Margin 20 and seed 1, as the `text` units' pages; no
/// extra lines (the count does not scroll).
pub fn text_page(em: f64, font: PathBuf) -> PageConfig {
    PageConfig {
        size: TEXT_SIZE,
        em_px: em,
        line_height: text_line_height(em),
        margin: 20,
        glyphs: None,
        extra_lines: 0,
        text: TextSource::Font(font),
        seed: 1,
    }
}

/// The surface of `app-counts text`'s page.
const TEXT_SIZE: SurfaceSize = SurfaceSize::new(4096, 2048);

/// A scene rendered on `cpu` over the whole surface: the frame, the
/// renderer that holds the scene's rasters and each fill's raster.
struct Rendered {
    scene: SceneDesc,
    target: Target,
    renderer: CpuRenderer,
    rasters: BTreeMap<FillId, RasterId>,
}

/// `page`'s scene at `p`, scroll 0, rendered on `cpu` with damage over
/// the whole surface; with `render` false, only rasterized.
fn rendered(page: &mut TextPage, p: Placement, render: bool) -> Result<Rendered, String> {
    let (mut scene, _) = page.scene(p, 0.0, 1);
    let size = scene.frame.size;
    scene.frame.damage = vec![Rect::of_surface(size)];
    let mut renderer = CpuRenderer::new();
    let fills: Vec<FillId> = scene.fills.keys().copied().collect();
    let prepared = fills
        .iter()
        .map(|f| spinext_core::prepare(&scene.fills[f]).map_err(|e| format!("fill {}: {e:?}", f.0)))
        .collect::<Result<Vec<_>, _>>()?;
    let ids = renderer
        .rasterize_all(&prepared)
        .map_err(|e| format!("rasterize: {e:?}"))?;
    let rasters: BTreeMap<FillId, RasterId> = fills.into_iter().zip(ids).collect();
    let mut target = Target::new(if render { size } else { SurfaceSize::new(1, 1) });
    if render {
        let frame = scene
            .to_frame(&rasters)
            .map_err(|id| format!("no fill {}", id.0))?;
        renderer
            .render(&frame, TileSize::T16, &mut target)
            .map_err(|e| format!("render: {e:?}"))?;
    }
    Ok(Rendered {
        scene,
        target,
        renderer,
        rasters,
    })
}

/// Each pixel's value: its red channel, which must equal its green and
/// blue (black text on white).
fn pixel_values(t: &Target) -> Result<Vec<u8>, String> {
    t.as_bytes()
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .map(|(i, &[r, g, b, _])| {
            if r == g && g == b {
                Ok(r)
            } else {
                Err(format!("pixel {i}: not grey ({r}, {g}, {b})"))
            }
        })
        .collect()
}

/// The text instances of a page's scene: every instance but the white
/// rectangle, in the scene's order.
fn text_instances(scene: &SceneDesc) -> impl Iterator<Item = &InstanceDesc> {
    scene
        .frame
        .instances
        .iter()
        .filter(|i| i.color != Color::WHITE)
}

/// One row of `DIR/quality.tsv` but `em` (the writer adds it): a
/// variant's frame against the Exact frame of the same page, both
/// rendered on `cpu` over the whole surface, compared on each pixel's
/// value (black text on white: red, green and blue are equal).
///
/// READING: `instances` and `rasters` count the text, not the page's
/// white rectangle; `rasters` is the variant's distinct text fills, each
/// rasterized once; `raster_bytes` is Σ [`spinext_core::RasterBytes::size`]
/// of each such raster's value (its pixels as entries, its rows from the
/// first to the last row holding one, plus one, as row starts);
/// `cell_bytes` is Σ width × height of the box of each raster value's
/// pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QualityRow {
    /// The variant drawn; the writer names it.
    pub variant: Placement,
    /// Text instances in the variant's frame.
    pub instances: u64,
    /// Pixels of the Exact frame below 255.
    pub ink_px: u64,
    /// Pixels where the frames differ.
    pub diff_px: u64,
    /// Pixels differing by more than 8 levels.
    pub over_8: u64,
    /// Pixels differing by more than 32 levels.
    pub over_32: u64,
    /// The largest difference, levels.
    pub max_diff: u64,
    /// Σ |variant − exact| over the pixels, levels.
    pub sum_abs: u64,
    /// `sum_abs` over the Exact frame's Σ (255 − value).
    pub rel: f64,
    /// [`TextPage::pen_error`]'s maximum, px.
    pub pen_max: f64,
    /// [`TextPage::pen_error`]'s mean, px.
    pub pen_mean: f64,
    /// `pen_mean` over the em.
    pub pen_mean_em: f64,
    /// Rasters the variant holds.
    pub rasters: u64,
    /// Their bytes.
    pub raster_bytes: u64,
    /// Their cells' bytes, an 8-bit atlas's.
    pub cell_bytes: u64,
}

/// The `quality.tsv` row of `variant` on `page`, laid out at `em_px`
/// pixels an em, at scroll 0.
pub fn quality_row(
    page: &mut TextPage,
    em_px: f64,
    variant: Placement,
) -> Result<QualityRow, String> {
    let exact = rendered(page, Placement::Exact, true)?;
    let exact = pixel_values(&exact.target)?;
    quality_against(page, em_px, variant, &exact)
}

/// [`quality_row`] against the Exact frame's pixel values `exact`.
fn quality_against(
    page: &mut TextPage,
    em_px: f64,
    variant: Placement,
    exact: &[u8],
) -> Result<QualityRow, String> {
    let mut r = rendered(page, variant, true)?;
    let values = pixel_values(&r.target)?;
    if values.len() != exact.len() {
        return Err(format!(
            "{} pixels against the Exact frame's {}",
            values.len(),
            exact.len()
        ));
    }
    let (mut ink_px, mut ink, mut diff_px, mut over_8, mut over_32, mut max_diff, mut sum_abs) =
        (0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
    for (&e, &v) in exact.iter().zip(&values) {
        ink_px += u64::from(e < 255);
        ink += u64::from(255 - e);
        let d = u64::from(e.abs_diff(v));
        diff_px += u64::from(d > 0);
        over_8 += u64::from(d > 8);
        over_32 += u64::from(d > 32);
        max_diff = max_diff.max(d);
        sum_abs += d;
    }
    let text: Vec<InstanceDesc> = text_instances(&r.scene).copied().collect();
    let fills: BTreeSet<FillId> = text.iter().map(|i| i.fill).collect();
    let (mut raster_bytes, mut cell_bytes) = (0u64, 0u64);
    for f in &fills {
        let value = r
            .renderer
            .raster_value(r.rasters[f])
            .map_err(|e| format!("raster of fill {}: {e:?}", f.0))?;
        let mut pixels = value.iter();
        let Some((i, j, _, _)) = pixels.next() else {
            raster_bytes += RasterBytes::size(0, 0);
            continue;
        };
        let (mut i0, mut i1, mut j0, mut j1) = (i, i, j, j);
        for (i, j, _, _) in pixels {
            (i0, i1, j0, j1) = (i0.min(i), i1.max(i), j0.min(j), j1.max(j));
        }
        let rows = (j1 - j0 + 1) as u64;
        raster_bytes += RasterBytes::size(value.len() as u64, rows + 1);
        cell_bytes += (i1 - i0 + 1) as u64 * rows;
    }
    let (pen_max, pen_mean) = page.pen_error(variant);
    Ok(QualityRow {
        variant,
        instances: text.len() as u64,
        ink_px,
        diff_px,
        over_8,
        over_32,
        max_diff,
        sum_abs,
        rel: sum_abs as f64 / ink as f64,
        pen_max,
        pen_mean,
        pen_mean_em: pen_mean / em_px,
        rasters: fills.len() as u64,
        raster_bytes,
        cell_bytes,
    })
}

/// One row of `DIR/concat.tsv` but `em` (the writer adds it):
/// `Glyph { phases: 4 }` against `Line` on one page at scroll 0. For each
/// line, the `raster_value` of each of its glyph instances' rasters,
/// `translated` by the instance's offset and summed (`+=`), against the
/// line instance's raster value translated by its offset.
///
/// READING: `line_entries` and `instance_entries` count raster value
/// pixels (Σ over line rasters; Σ over placed glyph instances);
/// `shared_px` counts the surface pixels where two or more placed glyph
/// instances' translated values have a pixel; `entries_differing` counts
/// the pixels where a line's sum and its line value differ.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConcatRow {
    /// Drawn lines.
    pub lines: u64,
    /// Lines whose sum equals their line value.
    pub lines_equal: u64,
    /// Glyph instances.
    pub instances: u64,
    /// Glyph instances with a pixel where their line's sum differs.
    pub instances_differing: u64,
    /// Pixels where a line's sum differs from its value.
    pub entries_differing: u64,
    /// The first difference as (line, glyph, phase): the line's index
    /// from 0, the place in that line (from 0, in `layout`'s order) of the
    /// first glyph instance whose translated value reaches a differing
    /// pixel, and its phase; by line, then by place. `None` when every
    /// line is equal. See [`line_differences`].
    pub first_differing: Option<(usize, usize, u8)>,
    /// Σ pixels of the lines' raster values.
    pub line_entries: u64,
    /// Σ pixels of the placed glyph instances' raster values.
    pub instance_entries: u64,
    /// Pixels two or more glyph instances reach.
    pub shared_px: u64,
}

/// The `concat.tsv` row of `page`. Its `lines_equal`,
/// `entries_differing`, `instances_differing` and `first_differing` are
/// [`line_differences`]' over the page's lines, top to bottom, each with
/// its glyph instances in `layout`'s order.
pub fn concat_row(page: &mut TextPage) -> Result<ConcatRow, String> {
    let mut g = rendered(page, Placement::Glyph { phases: 4 }, false)?;
    let mut l = rendered(page, Placement::Line, false)?;
    let (runs, _) = page.runs(0.0);
    let size = g.scene.frame.size;
    let lines: Vec<InstanceDesc> = text_instances(&l.scene).copied().collect();
    let glyphs: Vec<InstanceDesc> = text_instances(&g.scene).copied().collect();
    if lines.len() != runs.len() {
        return Err(format!(
            "{} line instances, {} runs",
            lines.len(),
            runs.len()
        ));
    }
    let mut row = ConcatRow {
        lines: lines.len() as u64,
        instances: glyphs.len() as u64,
        ..ConcatRow::default()
    };
    // How many glyph instances reach each pixel, up to 2: on the surface
    // in an array, off it in a map.
    let mut reach = vec![0u8; size.width as usize * size.height as usize];
    let mut reach_off: BTreeMap<(i32, i32), u8> = BTreeMap::new();
    let mut by_line: BTreeMap<i32, Vec<&InstanceDesc>> = BTreeMap::new();
    for inst in &glyphs {
        by_line.entry(inst.dy).or_default().push(inst);
    }
    for (n, (line, run)) in lines.iter().zip(runs).enumerate() {
        let value = |r: &mut Rendered, inst: &InstanceDesc| {
            r.renderer
                .raster_value(r.rasters[&inst.fill])
                .map(|v| v.translated(inst.dx, inst.dy))
                .map_err(|e| format!("raster of fill {}: {e:?}", inst.fill.0))
        };
        let want = value(&mut l, line)?;
        row.line_entries += want.len() as u64;
        let insts = by_line.remove(&line.dy).unwrap_or_default();
        let pens: Vec<f64> = run
            .glyphs
            .iter()
            .filter(|r| r.ch != ' ')
            .map(|r| r.x)
            .collect();
        if insts.len() != pens.len() {
            return Err(format!(
                "line {n}: {} glyph instances, {} glyphs in its run",
                insts.len(),
                pens.len()
            ));
        }
        let mut lv = LineValues {
            line: want,
            glyphs: Vec::with_capacity(insts.len()),
        };
        for (inst, x) in insts.into_iter().zip(pens) {
            let v = value(&mut g, inst)?;
            row.instance_entries += v.len() as u64;
            for (i, j, _, _) in v.iter() {
                let on =
                    (0..size.width as i32).contains(&i) && (0..size.height as i32).contains(&j);
                let c = if on {
                    &mut reach[j as usize * size.width as usize + i as usize]
                } else {
                    reach_off.entry((i, j)).or_default()
                };
                *c = (*c + 1).min(2);
            }
            // The instance sits at the whole pixel below its pen rounded
            // to 1/4 px; the phase is that rounding's quarters past it.
            let phase = (((x - f64::from(inst.dx)) * 4.0 + 0.5).floor() as i64).rem_euclid(4) as u8;
            lv.glyphs.push((v, phase));
        }
        let d = line_differences(std::slice::from_ref(&lv));
        row.lines_equal += d.lines_equal;
        row.entries_differing += d.entries_differing;
        row.instances_differing += d.instances_differing;
        if row.first_differing.is_none() {
            row.first_differing = d.first_differing.map(|(_, k, ph)| (n, k, ph));
        }
    }
    if !by_line.is_empty() {
        return Err(format!(
            "{} glyph instances off every line",
            by_line.values().map(Vec::len).sum::<usize>()
        ));
    }
    row.shared_px = reach
        .iter()
        .chain(reach_off.values())
        .filter(|&&c| c >= 2)
        .count() as u64;
    Ok(row)
}

/// One line of a page for [`line_differences`]: its Line raster's value
/// and its glyph instances' values with their x phases, in `layout`'s
/// order, every value already translated to the surface by its
/// instance's offset.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineValues {
    /// The line instance's raster value, translated.
    pub line: RasterValue,
    /// Each glyph instance's raster value, translated, and its x phase.
    pub glyphs: Vec<(RasterValue, u8)>,
}

/// What [`line_differences`] finds over a page's lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Differences {
    /// Lines whose glyph values' sum equals their Line value.
    pub lines_equal: u64,
    /// Pixels, over the page, at which a line's sum is not its Line value
    /// (a pixel present on one side only differs).
    pub entries_differing: u64,
    /// Glyph instances whose value reaches at least one such pixel of its
    /// line.
    pub instances_differing: u64,
    /// (line, place, phase) of the first such instance, by line then by
    /// place; `None` when no instance reaches a differing pixel.
    pub first_differing: Option<(usize, usize, u8)>,
}

/// For each line, its glyph values summed (`+=`) against its Line value
/// (design/020 section 2, `concat.tsv`, and the main session's rulings).
/// A differing pixel no instance reaches (the Line value has it, the sum
/// does not) counts in `entries_differing` only.
pub fn line_differences(lines: &[LineValues]) -> Differences {
    let mut out = Differences::default();
    for (n, lv) in lines.iter().enumerate() {
        let mut sum = RasterValue::new();
        for (v, _) in &lv.glyphs {
            sum += v;
        }
        let pixels: BTreeSet<(i32, i32)> = sum
            .iter()
            .chain(lv.line.iter())
            .map(|(i, j, _, _)| (i, j))
            .collect();
        let differing: BTreeSet<(i32, i32)> = pixels
            .into_iter()
            .filter(|&(i, j)| sum.get(i, j) != lv.line.get(i, j))
            .collect();
        if differing.is_empty() {
            out.lines_equal += 1;
            continue;
        }
        out.entries_differing += differing.len() as u64;
        for (k, (v, phase)) in lv.glyphs.iter().enumerate() {
            if v.iter().any(|(i, j, _, _)| differing.contains(&(i, j))) {
                out.instances_differing += 1;
                if out.first_differing.is_none() {
                    out.first_differing = Some((n, k, *phase));
                }
            }
        }
    }
    out
}

/// `concat.tsv`'s `first_differing` cell: `-` for `None`, else
/// `line,glyph,phase`.
pub fn first_differing_cell(first: Option<(usize, usize, u8)>) -> String {
    match first {
        None => "-".to_string(),
        Some((line, glyph, phase)) => format!("{line},{glyph},{phase}"),
    }
}

/// `quality.tsv`'s `variant` cell: `glyph-1`, `glyph-2`, `glyph-4`,
/// `line` for [`QUALITY_VARIANTS`].
pub fn variant_name(p: Placement) -> &'static str {
    match p {
        Placement::Glyph { phases: 1 } => "glyph-1",
        Placement::Glyph { phases: 2 } => "glyph-2",
        Placement::Glyph { phases: 4 } => "glyph-4",
        Placement::Glyph { .. } => "glyph-other",
        Placement::Line => "line",
        Placement::Exact => "exact",
    }
}

/// One of the two criteria of design/020 section 2 at P phases: the
/// smallest listed em from which the `glyph-P` row stays at or under the
/// reference, and what P phases save there against 4.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Criterion {
    /// `relative` or `absolute`.
    pub name: &'static str,
    /// P: 2 or 1.
    pub phases: u8,
    /// The smallest listed em E such that the `glyph-P` row at every
    /// listed em at or above E is at or under the reference; `None` when
    /// the row at the largest em is over it.
    pub from_em: Option<u32>,
    /// The `glyph-4` row's `rasters` less the `glyph-P` row's at
    /// `from_em`; 0 when `from_em` is `None`.
    pub rasters_saved: u64,
    /// The same for `raster_bytes`.
    pub raster_bytes_saved: u64,
    /// The same for `cell_bytes`.
    pub cell_bytes_saved: u64,
}

/// The two criteria over `quality.tsv`'s rows, each with the em it was
/// counted at: four entries, (`relative`, 2), (`relative`, 1),
/// (`absolute`, 2), (`absolute`, 1). The reference is the `glyph-4` row
/// at 14 px: its `rel` for `relative`, its `over_32` over its
/// `instances` for `absolute`. An error when that row is missing.
///
/// READING: the ruling writes the result as `Vec<Criterion>` and the
/// missing row as an error; the result is a `Result` to carry both.
pub fn criteria(rows: &[(u32, QualityRow)]) -> Result<Vec<Criterion>, String> {
    let glyph = |p: u8, em: u32| {
        rows.iter()
            .find(|(e, r)| *e == em && r.variant == Placement::Glyph { phases: p })
            .map(|(_, r)| r)
    };
    let reference = glyph(4, 14).ok_or("no glyph-4 row at 14 px, the criteria's reference")?;
    let mut out = Vec::new();
    for name in ["relative", "absolute"] {
        for phases in [2u8, 1] {
            // At or under the reference: `rel`, or `over_32` a glyph
            // instance (cross-multiplied, so that equal ratios are equal).
            let within = |r: &QualityRow| match name {
                "relative" => r.rel <= reference.rel,
                _ => {
                    u128::from(r.over_32) * u128::from(reference.instances)
                        <= u128::from(reference.over_32) * u128::from(r.instances)
                }
            };
            let mut ems: Vec<u32> = rows
                .iter()
                .filter(|(_, r)| r.variant == Placement::Glyph { phases })
                .map(|&(e, _)| e)
                .collect();
            ems.sort_unstable();
            ems.dedup();
            let mut from_em = None;
            for &em in ems.iter().rev() {
                if glyph(phases, em).is_some_and(within) {
                    from_em = Some(em);
                } else {
                    break;
                }
            }
            let (mut rasters_saved, mut raster_bytes_saved, mut cell_bytes_saved) = (0, 0, 0);
            if let Some(em) = from_em {
                let four = glyph(4, em).ok_or_else(|| format!("no glyph-4 row at {em} px"))?;
                let p = glyph(phases, em).expect("a row at each listed em");
                rasters_saved = four.rasters.saturating_sub(p.rasters);
                raster_bytes_saved = four.raster_bytes.saturating_sub(p.raster_bytes);
                cell_bytes_saved = four.cell_bytes.saturating_sub(p.cell_bytes);
            }
            out.push(Criterion {
                name,
                phases,
                from_em,
                rasters_saved,
                raster_bytes_saved,
                cell_bytes_saved,
            });
        }
    }
    Ok(out)
}

/// The lines [`run_text`] prints for the criteria: each entry's name,
/// phases, `from_em` and saved figures.
pub fn criteria_lines(criteria: &[Criterion]) -> Vec<String> {
    criteria
        .iter()
        .map(|c| {
            let from = c
                .from_em
                .map_or("at no listed em".to_string(), |em| format!("from {em} px"));
            format!(
                "criterion {}: {} phases suffice {from}; against 4 phases there they save {} \
                 rasters, {} raster bytes, {} cell bytes",
                c.name, c.phases, c.rasters_saved, c.raster_bytes_saved, c.cell_bytes_saved
            )
        })
        .collect()
}

/// The arguments of `app-counts text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextArgs {
    /// The output directory.
    pub out: PathBuf,
}

/// Parses `app-counts text`'s arguments after `text`: `--out DIR`.
pub fn parse_text_args(args: &[String]) -> Result<TextArgs, String> {
    let mut out = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--out" => {
                let v = it.next().ok_or_else(|| format!("{a} needs a value"))?;
                out = Some(PathBuf::from(v));
            }
            other => {
                return Err(format!(
                    "unknown argument {other:?} (usage: app-counts text --out DIR)"
                ));
            }
        }
    }
    Ok(TextArgs {
        out: out.ok_or("--out DIR is required")?,
    })
}

/// `app-counts text`: for each em of [`TEXT_EMS`], [`text_page`] with
/// Noto Sans from the corpus; `DIR/quality.tsv` (a row each of
/// [`QUALITY_VARIANTS`]) and `DIR/concat.tsv` (a row); its lines hold
/// [`criteria_lines`] of [`criteria`] over the quality rows. Errors:
/// `(1, ...)` for a missing font or a failed count.
pub fn run_text(args: &TextArgs) -> Result<Vec<String>, (u8, String)> {
    let font =
        noto_sans().ok_or_else(|| (1, format!("Noto Sans is not in the corpus; {FETCH_HINT}")))?;
    let start = Instant::now();
    let results: Vec<Mutex<Option<Result<TextCounted, String>>>> =
        TEXT_EMS.iter().map(|_| Mutex::new(None)).collect();
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(TEXT_EMS.len());
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                loop {
                    let j = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&em) = TEXT_EMS.get(j) else {
                        break;
                    };
                    let r = count_text(em, &font);
                    *results[j].lock().expect("a result slot") = Some(r);
                }
            });
        }
    });
    let mut counted = Vec::new();
    for (&em, r) in TEXT_EMS.iter().zip(results) {
        let r = r
            .into_inner()
            .expect("a result slot")
            .expect("every em ran");
        counted.push(r.map_err(|e| (1, format!("em {em}: {e}")))?);
    }

    let header = |c: &[&str]| format!("{}\n", c.join("\t"));
    let (mut quality, mut concat) = (header(QUALITY_COLUMNS), header(CONCAT_COLUMNS));
    let mut rows = Vec::new();
    let mut unequal = Vec::new();
    for (&em, c) in TEXT_EMS.iter().zip(&counted) {
        let em = em as u32;
        for r in &c.quality {
            let _ = writeln!(
                quality,
                "{em}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                variant_name(r.variant),
                r.instances,
                r.ink_px,
                r.diff_px,
                r.over_8,
                r.over_32,
                r.max_diff,
                r.sum_abs,
                r.rel,
                r.pen_max,
                r.pen_mean,
                r.pen_mean_em,
                r.rasters,
                r.raster_bytes,
                r.cell_bytes
            );
            rows.push((em, *r));
        }
        let r = &c.concat;
        let _ = writeln!(
            concat,
            "{em}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            r.lines,
            r.lines_equal,
            r.instances,
            r.instances_differing,
            r.entries_differing,
            first_differing_cell(r.first_differing),
            r.line_entries,
            r.instance_entries,
            r.shared_px
        );
        if r.lines_equal != r.lines {
            unequal.push(format!("{em} ({} of {} lines)", r.lines_equal, r.lines));
        }
    }
    std::fs::create_dir_all(&args.out).map_err(|e| (1, format!("{}: {e}", args.out.display())))?;
    let mut lines = Vec::new();
    for (file, text) in [("quality.tsv", quality), ("concat.tsv", concat)] {
        let p = args.out.join(file);
        std::fs::write(&p, text).map_err(|e| (1, format!("{}: {e}", p.display())))?;
        lines.push(format!("wrote {}", p.display()));
    }
    lines.extend(criteria_lines(&criteria(&rows).map_err(|e| (1, e))?));
    lines.push(if unequal.is_empty() {
        "concat: exact, lines_equal = lines at every em".to_string()
    } else {
        format!(
            "concat: not exact, lines_equal < lines at em {}",
            unequal.join(", ")
        )
    });
    eprintln!(
        "app-counts text: {} ems in {:.1} s",
        TEXT_EMS.len(),
        start.elapsed().as_secs_f64()
    );
    Ok(lines)
}

/// One em's rows.
struct TextCounted {
    quality: Vec<QualityRow>,
    concat: ConcatRow,
}

/// [`text_page`] at `em` counted: a [`quality_row`] a variant of
/// [`QUALITY_VARIANTS`] (the Exact frame rendered once) and the
/// [`concat_row`].
fn count_text(em: f64, font: &std::path::Path) -> Result<TextCounted, String> {
    let mut page = TextPage::new(text_page(em, font.to_path_buf())).map_err(|e| e.to_string())?;
    let exact = rendered(&mut page, Placement::Exact, true)?;
    let exact = pixel_values(&exact.target)?;
    let quality = QUALITY_VARIANTS
        .iter()
        .map(|&v| quality_against(&mut page, em, v, &exact))
        .collect::<Result<Vec<_>, _>>()?;
    let concat = concat_row(&mut page)?;
    Ok(TextCounted { quality, concat })
}

// ----------------------------------------------------------------- ratios

/// The columns of `DIR/ratios.tsv` (design/020 section 7): the pair, the
/// row, the runs, then the median, quartiles and range of the per-run
/// ratios.
///
/// READING: `pair` holds [`RatioPair::name`]; the statistics are named
/// as `compare.tsv`'s (`median`, `q1`, `q3`) and the range as its two
/// ends, `min` and `max`.
pub const RATIOS_COLUMNS: &[&str] = &["pair", "row", "runs", "median", "q1", "q3", "min", "max"];

/// One pair of [`ratio_pairs`]: the rows `rows` of block `num` over the
/// same rows of block `den`, both blocks of one run. A row may name two,
/// `strips_wall/frame_wall`: `num`'s `strips_wall` over `den`'s
/// `frame_wall`. A side of a row may be a difference of rows of its block,
/// `frame_wall-build_wall` or `frame_wall-build_wall-encode_wall`: the
/// first row less each of the others, taken a sample at a time, before the
/// median. The `/` separates the sides, then `-` a side's rows; no row's
/// name holds either.
///
/// READING: a pair names its two blocks in full and its rows; the design
/// lists the pairs by kind and unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RatioPair {
    /// The numerator's block.
    pub num: String,
    /// The denominator's block.
    pub den: String,
    /// The rows taken, in the table's order: a name, or a difference of
    /// names, in both blocks, or `{num's}/{den's}`.
    pub rows: Vec<String>,
}

impl RatioPair {
    /// The pair's `pair` cell: `{num} over {den}`.
    pub fn name(&self) -> String {
        format!("{} over {}", self.num, self.den)
    }
}

/// One row of `DIR/ratios.tsv`, its fields named as the columns. With
/// m(B, r) the median ([`crate::stats::median`], the upper median) of a
/// row's samples of block B in one run, a run's ratio is m(num, r) over
/// m(den, r); the statistics are over every run of both sides, a run of
/// side A and a run of side B never taken together.
///
/// READING: medians and quartiles in the harness's upper convention
/// ([`crate::stats::quartiles`]: the sorted ratios at 0-based ranks
/// floor(n / 4), floor(n / 2), floor(3n / 4)), as `compare.tsv`'s; both
/// sides' runs pooled (the binary against itself, design/020 section 7:
/// "16 runs a row").
#[derive(Clone, Debug, PartialEq)]
pub struct RatioRow {
    /// [`RatioPair::name`].
    pub pair: String,
    /// The row.
    pub row: String,
    /// The runs with a ratio, both sides.
    pub runs: u32,
    /// The median of the per-run ratios.
    pub median: f64,
    /// Their first quartile.
    pub q1: f64,
    /// Their third quartile.
    pub q3: f64,
    /// The smallest.
    pub min: f64,
    /// The largest.
    pub max: f64,
}

/// The fixed list of pairs `app-counts ratios` takes in every build with
/// the feature `app-blocks` (design/020 section 7), in the table's order.
/// Each group's step adds its pairs when its blocks are named (a4 to a9):
/// so far, Glyph over Line of each kind and renderer of each `text` unit,
/// then the scrolling kinds over `scroll` (`app_text`), then the
/// `first-heavy` units' paced blocks (`first_heavy::heavy_pairs`), then the
/// `game` group's hills over its Tigers (`game::hills_over_tigers`) and its
/// `phase` over `snap` (`game::phase_over_snap`).
/// [`every_ratio_pair`] adds the pairs that need `baselines` too, and those
/// two rules are read on.
pub fn ratio_pairs() -> Vec<RatioPair> {
    let mut out = super::app_text::glyph_over_line();
    out.extend(super::app_text::over_scroll());
    out.extend(super::first_heavy::heavy_pairs());
    out.extend(super::game::hills_over_tigers());
    out.extend(super::game::phase_over_snap());
    out
}

/// The fixed list of pairs [`run_ratios`] takes: [`ratio_pairs`]; in a
/// build with the feature `baselines` too the pairs of the `text-baselines`
/// blocks (`app_text_baselines::baseline_pairs`); then the pairs on which
/// D-108 reads two rules, less page-building: joining a line's rasters
/// (`app_text::concat_rule_pairs`) and, with `baselines`, the bitmap glyph
/// cache (`app_text_baselines::cache_rule_pairs`).
///
/// The `text-baselines` pairs name `text` blocks as their denominators;
/// over samples of the `text` group alone they give no row ([`ratio_rows`]).
pub fn every_ratio_pair() -> Vec<RatioPair> {
    let mut out = ratio_pairs();
    #[cfg(feature = "baselines")]
    out.extend(super::app_text_baselines::baseline_pairs());
    out.extend(super::app_text::concat_rule_pairs());
    #[cfg(feature = "baselines")]
    out.extend(super::app_text_baselines::cache_rule_pairs());
    out
}

/// How the names of the `text-baselines` group's blocks begin.
const TEXT_BASELINES_PREFIX: &str = "text-baselines/";

/// The group and the unit in the name of a block of design/020's groups,
/// `{group}/{unit}/...`; `None` for another name.
fn group_and_unit(block: &str) -> Option<(&str, &str)> {
    let mut parts = block.splitn(3, '/');
    let unit = (parts.next()?, parts.next()?);
    parts.next().map(|_| unit)
}

/// The rows of `ratios.tsv` from side A's samples `a` and side B's `b`:
/// for each pair of `pairs` and each of its rows, in order, a
/// [`RatioRow`] over the runs (of either side) that hold both blocks'
/// row. A pair whose blocks neither side holds gives no row, and nor does a
/// pair of the `text-baselines` group whose numerator's block neither side
/// holds in any row: its denominator may be a `text` block, and a comparison
/// of `text` alone is whole. A pair of two units of one group gives no row
/// where neither side holds any block of one of them: a comparison of the
/// other unit alone is whole too (`game`'s hills over its Tigers). A block
/// missing from a unit that is there stays an error. A difference of rows is
/// held by a run that holds a sample with a value in each of them.
///
/// Errors (READING: the design says nothing of a missing run or row):
/// a run that holds one of a pair's two rows and not the other (the
/// message names the side's `samples.tsv`, the run and the block that
/// lacks the row); a pair one side holds and the other does not (the
/// message names the side that lacks it). A side with fewer runs than
/// the other is not an error: `runs` counts the runs there are.
pub fn ratio_rows(
    a: &[SampleRecord],
    b: &[SampleRecord],
    pairs: &[RatioPair],
) -> Result<Vec<RatioRow>, String> {
    let sides = [("a", side_index(a)), ("b", side_index(b))];
    let blocks: BTreeSet<&str> = a.iter().chain(b).map(|s| s.block.as_str()).collect();
    let units: BTreeSet<_> = blocks.iter().filter_map(|b| group_and_unit(b)).collect();
    let mut out = Vec::new();
    for pair in pairs {
        if pair.num.starts_with(TEXT_BASELINES_PREFIX) && !blocks.contains(pair.num.as_str()) {
            continue;
        }
        if let (Some(num), Some(den)) = (group_and_unit(&pair.num), group_and_unit(&pair.den))
            && num.0 == den.0
            && !(units.contains(&num) && units.contains(&den))
        {
            continue;
        }
        for row in &pair.rows {
            let mut ratios = Vec::new();
            let mut lacking = Vec::new();
            for (side, index) in &sides {
                let got = side_ratios(side, index, pair, row)?;
                if got.is_empty() {
                    lacking.push(*side);
                }
                ratios.extend(got);
            }
            match lacking.as_slice() {
                [] => {}
                [_, _] => continue,
                [side] => {
                    return Err(format!(
                        "{side}/samples.tsv: no run holds {:?} and {:?}'s row {row:?}, which \
                         the other side's runs hold",
                        pair.num, pair.den
                    ));
                }
                _ => unreachable!("two sides"),
            }
            let q = stats::quartiles(&ratios).expect("a run with a ratio");
            let min = ratios.iter().copied().fold(f64::INFINITY, f64::min);
            let max = ratios.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            out.push(RatioRow {
                pair: pair.name(),
                row: row.clone(),
                runs: ratios.len() as u32,
                median: q.median,
                q1: q.q1,
                q3: q.q3,
                min,
                max,
            });
        }
    }
    Ok(out)
}

/// One side's present values, each with its sample's index, by block, row
/// and run.
type SideIndex<'a> = BTreeMap<(&'a str, &'a str), BTreeMap<u32, Vec<(u32, f64)>>>;

/// `samples`' present values (an absent value is left out) by block, row
/// and run.
fn side_index(samples: &[SampleRecord]) -> SideIndex<'_> {
    let mut index = SideIndex::new();
    for s in samples {
        if let Some(v) = s.value_us {
            index
                .entry((s.block.as_str(), s.row.as_str()))
                .or_default()
                .entry(s.run)
                .or_default()
                .push((s.sample, v));
        }
    }
    index
}

/// The values of `block`'s `row`, a name or a difference of names, by run;
/// a run without one is left out. A difference has a value for each sample
/// that has one in every row named.
fn side_values(index: &SideIndex<'_>, block: &str, row: &str) -> BTreeMap<u32, Vec<f64>> {
    let mut names = row.split('-');
    let first = names.next().and_then(|name| index.get(&(block, name)));
    let less: Vec<_> = names.map(|name| index.get(&(block, name))).collect();
    let mut out = BTreeMap::new();
    for (run, samples) in first.into_iter().flatten() {
        // Each row to take off, by sample; `None` where the run has none.
        let less: Option<Vec<BTreeMap<u32, f64>>> = less
            .iter()
            .map(|runs| Some(runs.as_ref()?.get(run)?.iter().copied().collect()))
            .collect();
        let Some(less) = less else { continue };
        let values: Vec<f64> = samples
            .iter()
            .filter_map(|&(sample, v)| {
                less.iter()
                    .try_fold(v, |v, row| Some(v - row.get(&sample)?))
            })
            .collect();
        if !values.is_empty() {
            out.insert(*run, values);
        }
    }
    out
}

/// The per-run ratios of `pair`'s `row` on one side, in run order: each
/// run that holds the row in both blocks gives m(num) over m(den); a run
/// holding neither gives none; a run holding one only is an error naming
/// `side`, the run and the block that lacks the row. A `row` of the form
/// `{num's}/{den's}` names each block's own; either may be a difference.
fn side_ratios(
    side: &str,
    index: &SideIndex<'_>,
    pair: &RatioPair,
    row: &str,
) -> Result<Vec<f64>, String> {
    let (num_row, den_row) = row.split_once('/').unwrap_or((row, row));
    let num = side_values(index, &pair.num, num_row);
    let den = side_values(index, &pair.den, den_row);
    let runs: BTreeSet<u32> = num.keys().chain(den.keys()).copied().collect();
    let mut ratios = Vec::with_capacity(runs.len());
    for run in runs {
        let (n, d) = match (num.get(&run), den.get(&run)) {
            (Some(n), Some(d)) => (n, d),
            (Some(_), None) => return Err(lacks(side, run, &pair.den, den_row)),
            (None, Some(_)) => return Err(lacks(side, run, &pair.num, num_row)),
            (None, None) => unreachable!("a run of either block"),
        };
        let n = stats::median(n).expect("a present value");
        let d = stats::median(d).expect("a present value");
        ratios.push(n / d);
    }
    Ok(ratios)
}

fn lacks(side: &str, run: u32, block: &str, row: &str) -> String {
    format!("{side}/samples.tsv: run {run}: block {block:?} has no {row:?} value")
}

/// The arguments of `app-counts ratios`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RatiosArgs {
    /// `--data DIR`: a comparison's directory, holding `a/samples.tsv`
    /// and `b/samples.tsv`.
    pub data: PathBuf,
    /// `--out DIR`: where `ratios.tsv` is written.
    pub out: PathBuf,
}

/// Parses `app-counts ratios`' arguments after `ratios`: `--data DIR
/// --out DIR`, both required.
pub fn parse_ratios_args(args: &[String]) -> Result<RatiosArgs, String> {
    let usage = "usage: app-counts ratios --data DIR --out DIR";
    let (mut data, mut out) = (None, None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let slot = match a.as_str() {
            "--data" => &mut data,
            "--out" => &mut out,
            other => return Err(format!("unknown argument {other:?} ({usage})")),
        };
        let v = it.next().ok_or_else(|| format!("{a} needs a value"))?;
        *slot = Some(PathBuf::from(v));
    }
    Ok(RatiosArgs {
        data: data.ok_or_else(|| format!("--data DIR is required ({usage})"))?,
        out: out.ok_or_else(|| format!("--out DIR is required ({usage})"))?,
    })
}

/// Reads `data/a/samples.tsv` and `data/b/samples.tsv` (only those: never
/// `runs.tsv` or `names.local.tsv`, D-41), writes `out/ratios.tsv` of
/// [`ratio_rows`] over `pairs` with, in its header, each side's samples
/// SHA-256 and size as `compare.tsv`'s (`a_samples_sha256`,
/// `a_samples_bytes`, `b_samples_sha256`, `b_samples_bytes`;
/// [`crate::checksum`], D-47), and returns the lines to print. Errors:
/// `(1, ...)` for a side's samples file missing, unreadable or not a
/// samples table, or a [`ratio_rows`] error, writing nothing.
pub fn write_ratios(
    data: &std::path::Path,
    out: &std::path::Path,
    pairs: &[RatioPair],
) -> Result<Vec<String>, (u8, String)> {
    let read = |side: &str| -> Result<(Vec<SampleRecord>, Checksum), (u8, String)> {
        let p = data.join(side).join("samples.tsv");
        let f = std::fs::File::open(&p).map_err(|e| (1, format!("{}: {e}", p.display())))?;
        let samples = SamplesFile::read(std::io::BufReader::new(f))
            .map_err(|e| (1, format!("{}: {e}", p.display())))?
            .samples;
        let sum = checksum_file(&p).map_err(|e| (1, e))?;
        Ok((samples, sum))
    };
    let (a, a_sum) = read("a")?;
    let (b, b_sum) = read("b")?;
    let rows = ratio_rows(&a, &b, pairs).map_err(|e| (1, format!("{}: {e}", data.display())))?;
    let mut header = a_sum.header_pairs("a_samples");
    header.extend(b_sum.header_pairs("b_samples"));
    let fields: Vec<Vec<String>> = rows
        .iter()
        .map(|r| {
            let f = |v: f64| format!("{v:.4}");
            vec![
                escape(&r.pair),
                escape(&r.row),
                r.runs.to_string(),
                f(r.median),
                f(r.q1),
                f(r.q3),
                f(r.min),
                f(r.max),
            ]
        })
        .collect();
    let mut bytes = Vec::new();
    write_table(&mut bytes, &header, RATIOS_COLUMNS, &fields)
        .map_err(|e| (1, format!("ratios.tsv: {e}")))?;
    std::fs::create_dir_all(out).map_err(|e| (1, format!("{}: {e}", out.display())))?;
    let p = out.join("ratios.tsv");
    std::fs::write(&p, bytes).map_err(|e| (1, format!("{}: {e}", p.display())))?;
    Ok(vec![format!(
        "wrote {}: {} rows of {} pairs",
        p.display(),
        rows.len(),
        pairs.len()
    )])
}

/// `app-counts ratios`: [`write_ratios`] over [`every_ratio_pair`].
pub fn run_ratios(args: &RatiosArgs) -> Result<Vec<String>, (u8, String)> {
    write_ratios(&args.data, &args.out, &every_ratio_pair())
}

// --------------------------------------------------------------- tile-copy

/// The tile counts T of the `tile-copy` blocks.
pub const TILE_COPY_TILES: [usize; 4] = [8, 64, 512, 4000];

/// The seed of the blocks' tile order.
const TILE_COPY_SEED: u64 = 1;

/// The surface of the `tile-copy` blocks.
const COPY_SIZE: SurfaceSize = SurfaceSize::new(1280, 800);

/// The name of the `tile-copy` block of `t` tiles:
/// `tile-copy/{T} tiles; cpu; b2b warm`.
pub fn tile_copy_block(t: usize) -> String {
    format!("tile-copy/{t} tiles; cpu; b2b warm")
}

/// The first `tiles` tiles of a permutation, seeded by `seed`, of the
/// 80 × 50 tiles of the 1280 × 800 surface.
pub fn tile_order(seed: u64, tiles: usize) -> Vec<(u32, u32)> {
    let (w, h) = (COPY_SIZE.width / 16, COPY_SIZE.height / 16);
    let mut all: Vec<(u32, u32)> = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).collect();
    Rng::new(seed).shuffle(&mut all);
    all.truncate(tiles);
    all
}

/// Copies the tiles of `order` from `src` to `dst`: 16 rows of 64 bytes
/// a tile (the loop of `stages.rs`'s copy block).
pub fn copy_tiles(src: &Target, dst: &mut Target, order: &[(u32, u32)]) {
    let w = src.size().width as usize;
    let (s, d) = (src.as_bytes(), dst.as_bytes_mut());
    for &(tx, ty) in order {
        let (x, y0) = (tx as usize * 16, ty as usize * 16);
        for y in y0..y0 + 16 {
            let a = 4 * (y * w + x);
            d[a..a + 64].copy_from_slice(&s[a..a + 64]);
        }
    }
}

/// The unit `tile-copy`: a block a T of [`TILE_COPY_TILES`], back to
/// back, `b2b_samples` samples, the one row `copy_wall` (µs). Each block
/// first checks one copy: the listed tiles equal the source's, every
/// other byte still 0.
pub(super) fn tile_copy_part(h: &mut Host<'_>) -> Result<(), String> {
    let n = COPY_SIZE.width as usize * COPY_SIZE.height as usize * 4;
    let src = Target::from_bytes(COPY_SIZE, (0..n).map(|i| (i % 251) as u8 | 1).collect());
    let samples = h.params.b2b_samples;
    for t in TILE_COPY_TILES {
        let block = tile_copy_block(t);
        let device =
            MTLCreateSystemDefaultDevice().ok_or_else(|| format!("{block}: no Metal device"))?;
        let order = tile_order(TILE_COPY_SEED, t);
        let mut dst = Target::new(COPY_SIZE);
        copy_tiles(&src, &mut dst, &order);
        let listed: BTreeSet<(u32, u32)> = order.iter().copied().collect();
        let w = COPY_SIZE.width as usize;
        let (s, d) = (src.as_bytes(), dst.as_bytes());
        let (s, d) = (s.as_chunks::<4>().0, d.as_chunks::<4>().0);
        for (i, (a, b)) in s.iter().zip(d).enumerate() {
            let tile = ((i % w / 16) as u32, (i / w / 16) as u32);
            let want = if listed.contains(&tile) { a } else { &[0; 4] };
            if b != want {
                return Err(format!(
                    "{block}: pixel {i} after one copy: {b:?}, not {want:?}"
                ));
            }
        }
        let items = vec![
            ("pixels".to_string(), "no GPU frame".to_string()),
            (
                "note".to_string(),
                format!(
                    "{t} tiles of a permutation (seed {TILE_COPY_SEED}) of the 4,000 tiles of \
                     1280x800, each 16 rows of 64 bytes copied from one Target to another"
                ),
            ),
        ];
        h.block(
            block,
            Pace::B2b,
            samples,
            &device,
            &mut FrameFn(|| {
                let t0 = Instant::now();
                copy_tiles(&src, &mut dst, &order);
                std::hint::black_box(&dst);
                let wall = t0.elapsed().as_secs_f64() * 1e6;
                Ok(FrameOut {
                    rows: vec![("copy_wall".to_string(), wall)],
                    gpu: None,
                    traced: None,
                })
            }),
            items,
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Arc;

    use spinext_core::{Color, Fill, FillRule, Path, Rect, SurfaceSize, Target, Transform};
    use spinext_testkit::scene::{FillId, FrameDesc, InstanceDesc, SceneDesc};

    use super::super::app_counts;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    /// Bad arguments are refused with status 2 before anything is
    /// counted or written: no subcommand, an unknown one, `damage`
    /// without `--out DIR`, `--s2` without its file, an unknown flag.
    ///
    /// READING: the statuses are `flat-counts`' (2 for bad arguments, 1
    /// for a failed check), design/020 section 1 ("CPU only as
    /// `flat-counts`") and section 2 (`--s2`: "else exit 1").
    ///
    /// Catches: an unknown flag or subcommand ignored (the counts run
    /// anyway, into a directory nobody asked for); a missing `--out`
    /// defaulted; a failed parse reported as a failed check (status 1).
    #[test]
    fn bad_arguments_are_status_2() {
        let dir = std::env::temp_dir().join("spinext-timing-app-counts-args");
        let out = dir.to_str().expect("a UTF-8 temporary directory");
        for bad in [
            &[][..],
            &["nosuch", "--out", out][..],
            &["damage"][..],
            &["damage", "--out"][..],
            &["damage", "--out", out, "--s2"][..],
            &["damage", "--out", out, "--bogus"][..],
        ] {
            match app_counts(&args(bad)) {
                Err((2, _)) => {}
                other => panic!("{bad:?}: {other:?}"),
            }
        }
        assert!(!dir.join("damage.tsv").exists(), "{}", dir.display());
    }

    /// The columns of `damage.tsv`, exactly and in order (design/020
    /// section 2).
    ///
    /// Catches: a column left out, renamed or moved; `_skip` columns
    /// written under another name.
    #[test]
    fn damage_columns() {
        assert_eq!(
            super::DAMAGE_COLUMNS,
            [
                "recording",
                "granularity",
                "frame",
                "startup",
                "own_tiles",
                "inh2",
                "left2",
                "inh3",
                "left3",
                "keys_own",
                "keys_own_skip",
                "keys_left2_skip",
                "keys_left3_skip",
            ]
        );
    }

    /// `depth.tsv` ends with the design's six columns in order; the
    /// columns before them say which recording, granularity and frame
    /// (0, 15 or 29) a row is.
    ///
    /// READING: the design lists the six counted columns and says the
    /// rows are of frames 0, 15 and 29 of each recording and
    /// granularity; it does not list the identifying columns, so the test
    /// asks only that `recording`, `granularity` and `frame` come first,
    /// in that order, as in `damage.tsv`.
    #[test]
    fn depth_columns() {
        let c = super::DEPTH_COLUMNS;
        assert_eq!(
            c.get(..3),
            Some(&["recording", "granularity", "frame"][..]),
            "{c:?}"
        );
        assert_eq!(
            c[c.len().saturating_sub(6)..],
            [
                "region",
                "tiles",
                "keys",
                "keys_skip",
                "max_skip",
                "hist_skip"
            ],
            "{c:?}"
        );
        assert_eq!(c.len(), 9, "{c:?}");
    }

    /// `damage-summary.tsv`: a row a recording and granularity, then ten
    /// columns (median and maximum of five) and three shares: fifteen
    /// columns, each named once.
    ///
    /// The design does not name the thirteen counted columns, only what
    /// they hold, nor do the rulings, so the test pins their number and
    /// that no name repeats. Not pinned: their names and order.
    ///
    /// Catches: a statistic left out or added; a recording-only key (the
    /// granularity missing).
    #[test]
    fn summary_columns() {
        let c = super::SUMMARY_COLUMNS;
        assert_eq!(c.get(..2), Some(&["recording", "granularity"][..]), "{c:?}");
        assert_eq!(c.len(), 15, "{c:?}");
        let unique: std::collections::BTreeSet<&str> = c.iter().copied().collect();
        assert_eq!(unique.len(), c.len(), "{c:?}");
    }

    /// `tiles_of` at T = 16 on 1280 × 800, by hand: a rectangle meets
    /// every tile it has a pixel in (half-open edges), rectangles' tiles
    /// are merged, the surface cuts them, an empty rectangle meets none.
    ///
    /// - (15, 0)-(17, 1): pixels 15 and 16 of row 0, tiles (0, 0), (1, 0);
    /// - (16, 16)-(32, 32): exactly tile (1, 1), not (2, 2);
    /// - (1270, 790)-(1300, 820): cut to (1270, 790)-(1280, 800), tile
    ///   (79, 49) alone;
    /// - (-5, -5)-(3, 3): cut to (0, 0)-(3, 3), tile (0, 0) again;
    /// - (40, 40)-(40, 60): empty;
    /// - the whole surface: 80 × 50 = 4,000 tiles (frame 0's `own_tiles`,
    ///   `frames.tsv`'s `d_tiles` at tile 16).
    ///
    /// Catches: closed right and bottom edges ((2, 0) and (2, 2) would be
    /// in); tiles past the surface ((80, 50)); a count of tiles per
    /// rectangle instead of a set (tile (0, 0) twice).
    #[test]
    fn tiles_of_by_hand() {
        let size = SurfaceSize::new(1280, 800);
        let got = super::tiles_of(
            &[
                Rect::new(15, 0, 17, 1),
                Rect::new(16, 16, 32, 32),
                Rect::new(1270, 790, 1300, 820),
                Rect::new(-5, -5, 3, 3),
                Rect::new(40, 40, 40, 60),
            ],
            size,
        );
        let want: BTreeSet<(u32, u32)> = [(0, 0), (1, 0), (1, 1), (79, 49)].into();
        assert_eq!(got, want);
        assert_eq!(super::tiles_of(&[Rect::of_surface(size)], size).len(), 4000);
        assert!(super::tiles_of(&[], size).is_empty());
    }

    // ------------------------------------------------ hand-made frames

    /// The hand-made surface: 64 × 48, 4 × 3 tiles of 16.
    const SIZE: SurfaceSize = SurfaceSize::new(64, 48);

    fn rect_fill(x0: f64, y0: f64, x1: f64, y1: f64) -> Arc<Fill> {
        let mut path = Path::new();
        path.move_to(x0, y0)
            .line_to(x1, y0)
            .line_to(x1, y1)
            .line_to(x0, y1)
            .close();
        Arc::new(Fill {
            path,
            rule: FillRule::NonZero,
            transform: Transform::IDENTITY,
        })
    }

    fn opaque(fill: u32, dx: i32, dy: i32, color: Color) -> InstanceDesc {
        InstanceDesc {
            fill: FillId(fill),
            dx,
            dy,
            color,
            opacity: 255,
            clip: Rect::of_surface(SIZE),
            group: 0,
        }
    }

    /// Frame f of the hand-made recording: bottom to top,
    ///
    /// - U (fill 0): (1, 1)-(63, 47), opaque, under everything: one key in
    ///   each of the 12 tiles (it reaches every tile; its edges lie inside
    ///   the outer tiles);
    /// - S (fill 1): (−8, −8)-(72, 56), past the surface on every side,
    ///   opaque colour and opacity 255 on the root: one key in each tile,
    ///   each marked solid (R41: it alone covers every pixel of every tile,
    ///   and no row of a tile holds an entry of its raster; a rectangle
    ///   starting at x = 0 would put its left edge's entries in column 0
    ///   and leave the four tiles of that column unmarked);
    /// - B (fill 2): a 4 × 4 square at `b`, opaque but covering a part of
    ///   one tile: one key there, never solid.
    ///
    /// So before the skip a tile holds 2 keys (U, S), 3 in B's tile; after
    /// it the range starts at S, the last solid key: 1 key, 2 in B's tile.
    /// The damage is `damage` as given.
    fn frame(b: (i32, i32), damage: Vec<Rect>) -> SceneDesc {
        let mut fills = BTreeMap::new();
        fills.insert(FillId(0), rect_fill(1.0, 1.0, 63.0, 47.0));
        fills.insert(FillId(1), rect_fill(-8.0, -8.0, 72.0, 56.0));
        fills.insert(FillId(2), rect_fill(0.0, 0.0, 4.0, 4.0));
        let mut f = FrameDesc::new(SIZE, Color::new(0, 0, 0, 255));
        f.instances = vec![
            opaque(0, 0, 0, Color::new(200, 30, 30, 255)),
            opaque(1, 0, 0, Color::new(240, 240, 240, 255)),
            opaque(2, b.0, b.1, Color::new(20, 20, 160, 255)),
        ];
        f.damage = damage;
        SceneDesc { fills, frame: f }
    }

    /// The tile (tx, ty) as a damage rectangle.
    fn tile(tx: i32, ty: i32) -> Rect {
        Rect::new(16 * tx, 16 * ty, 16 * tx + 16, 16 * ty + 16)
    }

    /// Five frames; B's tile and the damage O_f (tiles as (column,
    /// row)):
    ///
    /// | f | B at     | B's tile | O_f                  | |O_f| |
    /// |---|----------|----------|----------------------|-------|
    /// | 0 | (4, 4)   | (0, 0)   | all 12               | 12    |
    /// | 1 | (20, 4)  | (1, 0)   | (0, 0), (1, 0)       | 2     |
    /// | 2 | (36, 20) | (2, 1)   | (1, 0), (2, 1)       | 2     |
    /// | 3 | (52, 36) | (3, 2)   | (2, 1), (3, 2)       | 2     |
    /// | 4 | (52, 36) | (3, 2)   | (0, 2)               | 1     |
    ///
    /// (B's old and new squares in frames 1 to 3; in frame 4 nothing
    /// moves and the damage is one tile given by hand: damage is the
    /// caller's, not recomputed.) B's damage rectangles are given as whole
    /// tiles, so O_f is exactly the table's.
    fn recording() -> Vec<SceneDesc> {
        vec![
            frame((4, 4), vec![Rect::of_surface(SIZE)]),
            frame((20, 4), vec![tile(0, 0), tile(1, 0)]),
            frame((36, 20), vec![tile(1, 0), tile(2, 1)]),
            frame((52, 36), vec![tile(2, 1), tile(3, 2)]),
            frame((52, 36), vec![tile(0, 2)]),
        ]
    }

    /// The tile sets, by hand from the table above. I_f at K = 2 is
    /// O_(f−1); at K = 3, O_(f−1) ∪ O_(f−2) (frames before 0 have none).
    /// The leftover is I_f − O_f.
    ///
    /// | f | I (K=2)        | left2               | I (K=3)               | left3                 |
    /// |---|----------------|---------------------|-----------------------|-----------------------|
    /// | 0 | none: 0        | 0                   | none: 0               | 0                     |
    /// | 1 | O_0: 12        | 12 − 2 = 10         | O_0: 12               | 10                    |
    /// | 2 | O_1: 2         | (0, 0): 1           | O_1 ∪ O_0: 12         | 12 − 2 = 10           |
    /// | 3 | O_2: 2         | (1, 0): 1           | O_2 ∪ O_1 = (0, 0), (1, 0), (2, 1): 3 | (0, 0), (1, 0): 2 |
    /// | 4 | O_3: 2         | (2, 1), (3, 2): 2   | O_3 ∪ O_2 = (1, 0), (2, 1), (3, 2): 3 | 3 (none is (0, 2)) |
    ///
    /// `startup` is frames 0 to 2.
    ///
    /// Catches: a leftover taken as own less inherited (O_f − I_f: frame
    /// 1 gives 0 for 10, frame 3 at K = 3 gives 1 for 2, frame 4 gives 1
    /// for 2 and 3); K = 3 taken as K = 2 or the reverse (frames 2 to 4
    /// differ); inherited including O_f itself (frame 2 at K = 2: 3 for 2).
    #[test]
    fn hand_made_tile_sets() {
        let rows = super::damage_rows(&recording()).expect("the hand-made frames count");
        let got: Vec<(u32, bool, [u64; 5])> = rows
            .iter()
            .map(|r| {
                (
                    r.frame,
                    r.startup,
                    [r.own_tiles, r.inh2, r.left2, r.inh3, r.left3],
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                (0, true, [12, 0, 0, 0, 0]),
                (1, true, [2, 12, 10, 12, 10]),
                (2, true, [2, 2, 1, 12, 10]),
                (3, false, [2, 2, 1, 3, 2]),
                (4, false, [1, 2, 2, 3, 3]),
            ]
        );
    }

    /// The keys, by hand from `frame`'s counts (2 a tile before the skip,
    /// 3 in B's tile; 1 after it, 2 in B's tile), each over the tiles of
    /// the frame's own scene:
    ///
    /// | f | keys_own       | keys_own_skip  | keys_left2_skip          | keys_left3_skip           |
    /// |---|----------------|----------------|--------------------------|---------------------------|
    /// | 0 | 2·12 + 1 = 25  | 12 + 1 = 13    | 0                        | 0                         |
    /// | 1 | 2·2 + 1 = 5    | 2 + 1 = 3      | 10 tiles, no B: 10       | 10                        |
    /// | 2 | 5              | 3              | (0, 0), no B: 1          | 10 tiles, no B: 10        |
    /// | 3 | 5              | 3              | (1, 0), no B: 1          | (0, 0), (1, 0), no B: 2   |
    /// | 4 | (0, 2): 2      | 1              | (2, 1), (3, 2) with B: 3 | 3 tiles with B: 4         |
    ///
    /// READING (the main session's ruling on design/020 section 2,
    /// line 126): `_skip` means after the skip in every column;
    /// `keys_own` is before it, and what the skip saves inside damage is
    /// `keys_own − keys_own_skip` (12, 2, 2, 2, 1).
    ///
    /// Catches: the skip left out (`keys_own_skip` 25 for 13, the
    /// leftover columns doubled: 20 for 10, 5 for 3); the skip applied to
    /// `keys_own` too (13 for 25); the leftover's keys taken from the
    /// frame the tiles were damaged in rather than this frame's scene
    /// (frame 4's 3 would be 4: B was in (2, 1) at frame 2); keys counted
    /// over the damage's box rather than its tiles (frame 2's own tiles
    /// (1, 0), (2, 1) have a box of 4 tiles).
    #[test]
    fn hand_made_keys() {
        let rows = super::damage_rows(&recording()).expect("the hand-made frames count");
        let got: Vec<[u64; 4]> = rows
            .iter()
            .map(|r| {
                [
                    r.keys_own,
                    r.keys_own_skip,
                    r.keys_left2_skip,
                    r.keys_left3_skip,
                ]
            })
            .collect();
        assert_eq!(
            got,
            [
                [25, 13, 0, 0],
                [5, 3, 10, 10],
                [5, 3, 1, 10],
                [5, 3, 1, 2],
                [2, 1, 3, 4],
            ]
        );
    }

    // ------------------------------------------------------- tile-copy

    /// The block names and tile counts, exactly as design/020 section 2
    /// writes them (two segments).
    ///
    /// Catches: a third segment or another wording; a T list not the
    /// design's.
    #[test]
    fn tile_copy_blocks() {
        assert_eq!(super::TILE_COPY_TILES, [8, 64, 512, 4000]);
        let names: Vec<String> = super::TILE_COPY_TILES
            .iter()
            .map(|&t| super::tile_copy_block(t))
            .collect();
        assert_eq!(
            names,
            [
                "tile-copy/8 tiles; cpu; b2b warm",
                "tile-copy/64 tiles; cpu; b2b warm",
                "tile-copy/512 tiles; cpu; b2b warm",
                "tile-copy/4000 tiles; cpu; b2b warm",
            ]
        );
    }

    /// A seeded order: `tiles` distinct tiles of the 80 × 50 grid, the
    /// same for a seed, other for another seed, not the grid's row order;
    /// at 4,000 a permutation of every tile, and each shorter order its
    /// prefix.
    ///
    /// READING (the ruling's "a permutation prefix"): one seeded
    /// permutation of the 4,000 tiles, cut to `tiles`, so the blocks'
    /// T = 8 tiles are among their T = 64 tiles.
    ///
    /// Catches: repeated tiles (a copy of fewer distinct tiles than T); a
    /// tile off the surface (x ≥ 80 or y ≥ 50, an out-of-bounds copy);
    /// the seed ignored; row order (consecutive tiles in one cache line
    /// run); an order drawn afresh for each T.
    #[test]
    fn tile_order_is_a_seeded_permutation_prefix() {
        let all = super::tile_order(1, 4000);
        assert_eq!(all.len(), 4000);
        let set: BTreeSet<(u32, u32)> = all.iter().copied().collect();
        assert_eq!(set.len(), 4000, "repeated tiles");
        assert!(all.iter().all(|&(x, y)| x < 80 && y < 50));
        let row_order: Vec<(u32, u32)> =
            (0..50).flat_map(|y| (0..80).map(move |x| (x, y))).collect();
        assert_ne!(all, row_order);
        for t in super::TILE_COPY_TILES {
            let o = super::tile_order(1, t);
            assert_eq!(o, all[..t], "T = {t}");
            assert_eq!(super::tile_order(1, t), o, "T = {t}: not repeatable");
        }
        assert_ne!(super::tile_order(2, 64), all[..64], "the seed is ignored");
    }

    /// A copy writes exactly the listed tiles: 16 rows of 16 pixels each,
    /// every other byte of the target as it was. The source's bytes all
    /// differ from the target's (a pattern against zero), and the tiles
    /// are a corner, the last tile, and (5, 3) whose transpose (3, 5) is
    /// not listed.
    ///
    /// Catches: x and y swapped; 15 rows or 15 pixels a row; a stride not
    /// the surface's; the whole row of tiles or the whole target copied.
    #[test]
    fn copy_tiles_writes_exactly_the_listed_tiles() {
        let size = SurfaceSize::new(1280, 800);
        let n = 1280 * 800 * 4;
        let pattern: Vec<u8> = (0..n).map(|i| (i % 251) as u8 | 1).collect();
        let src = Target::from_bytes(size, pattern.clone());
        let mut dst = Target::new(size);
        assert!(dst.as_bytes().iter().all(|&b| b == 0));
        let order = [(0, 0), (79, 49), (5, 3)];
        super::copy_tiles(&src, &mut dst, &order);
        let listed: BTreeSet<(usize, usize)> = order
            .iter()
            .map(|&(x, y)| (x as usize, y as usize))
            .collect();
        let d = dst.as_bytes();
        for y in 0..800usize {
            for x in 0..1280usize {
                let i = 4 * (y * 1280 + x);
                let want = if listed.contains(&(x / 16, y / 16)) {
                    &pattern[i..i + 4]
                } else {
                    &[0u8; 4][..]
                };
                assert_eq!(&d[i..i + 4], want, "pixel ({x}, {y})");
            }
        }
    }
}

#[cfg(test)]
mod text_tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;

    use spinext_core::{
        Color, RasterBytes, RasterId, RasterValue, Rect, Renderer, SurfaceSize, Target, TileSize,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_testkit::multiapp::TextSource;
    use spinext_testkit::scene::{FillId, InstanceDesc, SceneDesc};
    use spinext_testkit::textpage::{PageConfig, Placement, TextPage};

    use super::super::app_counts;
    use super::{ConcatRow, QualityRow};

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    /// A small page of synthetic glyphs: 200 × 64, margin 5, line height
    /// ⌈1.43 em⌉ as `app-counts text`'s, as many lines as fit.
    fn small_page(em: f64) -> PageConfig {
        PageConfig {
            size: SurfaceSize::new(200, 64),
            em_px: em,
            line_height: (1.43 * em).ceil() as i32,
            margin: 5,
            glyphs: None,
            extra_lines: 0,
            text: TextSource::Synthetic,
            seed: 1,
        }
    }

    /// A scene's text instances: every instance but the white rectangle.
    fn text_of(scene: &SceneDesc) -> Vec<InstanceDesc> {
        scene
            .frame
            .instances
            .iter()
            .filter(|i| i.color != Color::WHITE)
            .copied()
            .collect()
    }

    /// `page`'s scene at `p` rendered on `cpu` over the whole surface,
    /// with its renderer and its fills' rasters.
    fn render(
        page: &mut TextPage,
        p: Placement,
    ) -> (SceneDesc, Target, CpuRenderer, BTreeMap<FillId, RasterId>) {
        let (mut scene, _) = page.scene(p, 0.0, 1);
        let size = scene.frame.size;
        scene.frame.damage = vec![Rect::of_surface(size)];
        let mut r = CpuRenderer::new();
        let fills: Vec<FillId> = scene.fills.keys().copied().collect();
        let prepared: Vec<_> = fills
            .iter()
            .map(|f| spinext_core::prepare(&scene.fills[f]).expect("prepare"))
            .collect();
        let ids = r.rasterize_all(&prepared).expect("rasterize");
        let map: BTreeMap<FillId, RasterId> = fills.into_iter().zip(ids).collect();
        let mut target = Target::new(size);
        r.render(
            &scene.to_frame(&map).expect("every fill"),
            TileSize::T16,
            &mut target,
        )
        .expect("render");
        (scene, target, r, map)
    }

    /// Each pixel's value: its red channel (the page is black on white,
    /// so red, green and blue are equal).
    fn values(t: &Target) -> Vec<u8> {
        let s = t.size();
        let mut v = Vec::new();
        for y in 0..s.height {
            for x in 0..s.width {
                let c = t.pixel(x, y);
                assert!(c.r == c.g && c.g == c.b, "({x}, {y}): {c:?}");
                v.push(c.r);
            }
        }
        v
    }

    /// The row `quality_row` must give for `variant` on `config`'s page,
    /// computed here from the two frames and the variant's rasters.
    fn quality_reference(config: &PageConfig, variant: Placement) -> QualityRow {
        let mut page = TextPage::new(config.clone()).expect("page");
        let (_, exact, _, _) = render(&mut page, Placement::Exact);
        let (scene, frame, mut r, map) = render(&mut page, variant);
        let (e, v) = (values(&exact), values(&frame));
        let d: Vec<u64> = e
            .iter()
            .zip(&v)
            .map(|(&a, &b)| u64::from(a.abs_diff(b)))
            .collect();
        let ink: u64 = e.iter().map(|&a| u64::from(255 - a)).sum();
        let sum_abs: u64 = d.iter().sum();
        let text = text_of(&scene);
        let fills: BTreeSet<FillId> = text.iter().map(|i| i.fill).collect();
        let (mut raster_bytes, mut cell_bytes) = (0, 0);
        for f in &fills {
            let value = r.raster_value(map[f]).expect("held");
            let (is, js): (Vec<i32>, Vec<i32>) = value.iter().map(|(i, j, _, _)| (i, j)).unzip();
            if is.is_empty() {
                raster_bytes += RasterBytes::size(0, 0);
                continue;
            }
            let (i0, i1) = (*is.iter().min().unwrap(), *is.iter().max().unwrap());
            let (j0, j1) = (*js.iter().min().unwrap(), *js.iter().max().unwrap());
            let rows = (j1 - j0 + 1) as u64;
            raster_bytes += RasterBytes::size(value.len() as u64, rows + 1);
            cell_bytes += (i1 - i0 + 1) as u64 * rows;
        }
        let (pen_max, pen_mean) = page.pen_error(variant);
        QualityRow {
            variant,
            instances: text.len() as u64,
            ink_px: e.iter().filter(|&&a| a < 255).count() as u64,
            diff_px: d.iter().filter(|&&x| x > 0).count() as u64,
            over_8: d.iter().filter(|&&x| x > 8).count() as u64,
            over_32: d.iter().filter(|&&x| x > 32).count() as u64,
            max_diff: d.iter().copied().max().unwrap_or(0),
            sum_abs,
            rel: sum_abs as f64 / ink as f64,
            pen_max,
            pen_mean,
            pen_mean_em: pen_mean / config.em_px,
            rasters: fills.len() as u64,
            raster_bytes,
            cell_bytes,
        }
    }

    /// Bad arguments to `app-counts text` are refused with status 2
    /// before anything is counted or written: no `--out`, `--out` without
    /// its directory, an unknown flag, `damage`'s `--s2`.
    ///
    /// Catches: an unknown flag or argument ignored, or `damage`'s `--s2`
    /// accepted (the sixteen-em count run into a directory nobody asked
    /// for); a missing `--out` defaulted; a parse failure reported as
    /// status 1.
    #[test]
    fn text_bad_arguments_are_status_2() {
        let dir = std::env::temp_dir().join("spinext-timing-app-counts-text-args");
        let out = dir.to_str().expect("a UTF-8 temporary directory");
        for bad in [
            &["text"][..],
            &["text", "--out"][..],
            &["text", "--out", out, "--bogus"][..],
            &["text", "--out", out, "--s2", "frames.tsv"][..],
            &["text", "extra", "--out", out][..],
        ] {
            match app_counts(&args(bad)) {
                Err((2, _)) => {}
                other => panic!("{bad:?}: {other:?}"),
            }
        }
        assert!(!dir.join("quality.tsv").exists(), "{}", dir.display());
        assert!(!dir.join("concat.tsv").exists(), "{}", dir.display());
    }

    /// `quality.tsv`'s columns, exactly and in the design's order
    /// (design/020 section 2).
    ///
    /// Catches: a column left out, renamed or moved (`rel` before
    /// `sum_abs`, the held columns before the pen columns).
    #[test]
    fn quality_columns() {
        assert_eq!(
            super::QUALITY_COLUMNS,
            [
                "em",
                "variant",
                "instances",
                "ink_px",
                "diff_px",
                "over_8",
                "over_32",
                "max_diff",
                "sum_abs",
                "rel",
                "pen_max",
                "pen_mean",
                "pen_mean_em",
                "rasters",
                "raster_bytes",
                "cell_bytes",
            ]
        );
    }

    /// `concat.tsv`'s columns: `em` (a row an em), then the design's in
    /// its order.
    ///
    /// Catches: a column left out, renamed or moved; the cost columns
    /// before the equality columns.
    #[test]
    fn concat_columns() {
        assert_eq!(
            super::CONCAT_COLUMNS,
            [
                "em",
                "lines",
                "lines_equal",
                "instances",
                "instances_differing",
                "entries_differing",
                "first_differing",
                "line_entries",
                "instance_entries",
                "shared_px",
            ]
        );
    }

    /// The sixteen ems in order, line heights ⌈1.43 em⌉ (by hand: 10 →
    /// 15, 14 → 21 (20.02), 28 → 41 (40.04), 256 → 367 (366.08)), and the
    /// page: 4096 × 2048, as many lines as fit, the font's glyphs, the
    /// variants Glyph 1, 2, 4 and Line.
    ///
    /// Catches: a rounded rather than ceiled line height (14 → 20, the
    /// units' body style); a page with a glyph count; synthetic glyphs
    /// (no ids); an em missing.
    #[test]
    fn the_ems_and_the_page() {
        assert_eq!(
            super::TEXT_EMS,
            [
                10.0, 12.0, 14.0, 16.0, 20.0, 24.0, 28.0, 32.0, 40.0, 48.0, 56.0, 64.0, 96.0,
                128.0, 192.0, 256.0
            ]
        );
        for (em, lh) in [(10.0, 15), (12.0, 18), (14.0, 21), (28.0, 41), (256.0, 367)] {
            assert_eq!(super::text_line_height(em), lh, "em {em}");
        }
        let font = PathBuf::from("NotoSans-Regular.ttf");
        let c = super::text_page(28.0, font.clone());
        assert_eq!(c.size, SurfaceSize::new(4096, 2048));
        assert_eq!(c.em_px, 28.0);
        assert_eq!(c.line_height, 41);
        assert_eq!(c.glyphs, None);
        assert_eq!(c.text, TextSource::Font(font));
        assert_eq!(
            super::QUALITY_VARIANTS,
            [
                Placement::Glyph { phases: 1 },
                Placement::Glyph { phases: 2 },
                Placement::Glyph { phases: 4 },
                Placement::Line
            ]
        );
    }

    /// `Exact` against itself differs nowhere (design/020 step a2's Must
    /// pass): every difference column 0 on a page with ink; its pen error
    /// 0; a fill and an instance a line.
    ///
    /// Catches: the variant compared against another placement's frame
    /// (Line's, or Glyph 4's), or the Exact frame drawn with rounded pens
    /// on one side; `rel` not 0 (a NaN from a blank page included).
    #[test]
    fn exact_against_itself_differs_nowhere() {
        let config = small_page(14.0);
        let mut page = TextPage::new(config.clone()).expect("page");
        let lines = page.lines() as u64;
        let row = super::quality_row(&mut page, 14.0, Placement::Exact).expect("a row");
        assert!(row.ink_px > 100, "{row:?}");
        assert_eq!(
            (
                row.diff_px,
                row.over_8,
                row.over_32,
                row.max_diff,
                row.sum_abs
            ),
            (0, 0, 0, 0, 0),
            "{row:?}"
        );
        assert_eq!(row.rel, 0.0, "{row:?}");
        assert_eq!(
            (row.pen_max, row.pen_mean, row.pen_mean_em),
            (0.0, 0.0, 0.0),
            "{row:?}"
        );
        assert_eq!((row.instances, row.rasters), (lines, lines), "{row:?}");
        assert_eq!(row, quality_reference(&config, Placement::Exact));
    }

    /// Each variant's row equals the one computed here from the frames and
    /// rasters (`quality_reference`), at 10 and 14 px: every column, the
    /// pen columns from `pen_error`; the pen error at most 1/(2P) px at
    /// P = 1, 2, 4 and 1/8 for Line; fewer rasters at fewer phases; the
    /// frames differ from Exact's at every variant (pens move).
    ///
    /// Catches: `rel` over the ink pixels' count rather than Σ (255 −
    /// value); `over_8` taken as at least 8; the variant against Line
    /// rather than Exact; `cell_bytes` from fill bounds rather than raster
    /// pixels; row starts not rows + 1; `pen_mean_em` as `pen_mean` × em;
    /// a phase off by one (P = 4's pens then up to 1/4 px off, over 1/8).
    #[test]
    fn quality_rows_equal_the_reference() {
        for em in [10.0, 14.0] {
            let config = small_page(em);
            let mut page = TextPage::new(config.clone()).expect("page");
            let mut rasters = Vec::new();
            for variant in super::QUALITY_VARIANTS {
                let row = super::quality_row(&mut page, em, variant).expect("a row");
                let want = quality_reference(&config, variant);
                assert_eq!(row, want, "em {em} {variant:?}");
                let bound = match variant {
                    Placement::Glyph { phases } => 0.5 / f64::from(phases),
                    _ => 0.125,
                };
                assert!(row.pen_max <= bound + 1e-12, "em {em} {variant:?}: {row:?}");
                assert!(
                    row.diff_px > 0 && row.rel > 0.0,
                    "em {em} {variant:?}: {row:?}"
                );
                rasters.push(row.rasters);
            }
            assert!(
                rasters[0] <= rasters[1] && rasters[1] <= rasters[2],
                "em {em}: {rasters:?}"
            );
        }
    }

    /// Each translated raster value, summed per line by `+=`, and the
    /// line's value, with the instances, pixels and shared pixels, as
    /// computed here.
    fn concat_reference(config: &PageConfig) -> (ConcatRow, bool) {
        let mut page = TextPage::new(config.clone()).expect("page");
        let (gs, gframe, mut gr, gmap) = render(&mut page, Placement::Glyph { phases: 4 });
        let (ls, lframe, mut lr, lmap) = render(&mut page, Placement::Line);
        let lines = text_of(&ls);
        let glyphs = text_of(&gs);
        let mut row = ConcatRow {
            lines: lines.len() as u64,
            instances: glyphs.len() as u64,
            ..ConcatRow::default()
        };
        let mut reach: BTreeMap<(i32, i32), u32> = BTreeMap::new();
        for line in &lines {
            let want = lr
                .raster_value(lmap[&line.fill])
                .expect("held")
                .translated(line.dx, line.dy);
            row.line_entries += want.len() as u64;
            let mut sum = RasterValue::new();
            for g in glyphs.iter().filter(|g| g.dy == line.dy) {
                let v = gr
                    .raster_value(gmap[&g.fill])
                    .expect("held")
                    .translated(g.dx, g.dy);
                row.instance_entries += v.len() as u64;
                for (i, j, _, _) in v.iter() {
                    *reach.entry((i, j)).or_default() += 1;
                }
                sum += &v;
            }
            if sum == want {
                row.lines_equal += 1;
            }
        }
        row.shared_px = reach.values().filter(|&&n| n >= 2).count() as u64;
        let frames_differ = gframe.as_bytes() != lframe.as_bytes();
        (row, frames_differ)
    }

    /// A joined fill's raster value equals its parts' translated sum
    /// (design/020 step a2's Must pass, the concatenation count's core):
    /// on a small page at 6 and 12 px every line's sum equals its Line
    /// raster's value; the counts equal those computed here. At 6 px the
    /// synthetic glyphs' sides are under a pixel apart, so the page has
    /// pixels that two glyphs of a line both reach (`shared_px` over 0,
    /// about 50), where the Glyph frame, which blends one glyph over the
    /// other, and the Line frame differ: a comparison of rendered pixels
    /// would call those lines unequal. At 12 px no two glyphs meet.
    ///
    /// Catches: a sum that overwrites a pixel two glyphs reach instead of
    /// adding (`insert` for `+=`); rendered frames compared instead of
    /// raster values; values not translated, or translated by x alone;
    /// Glyph { phases: 1 } or 2 for 4 (pens off Line's); instances grouped
    /// into the wrong line; `shared_px` counting pixel boxes, or one
    /// line's pixels only.
    #[test]
    fn a_joined_fill_is_its_parts_translated_sum() {
        for em in [6.0, 12.0] {
            let config = small_page(em);
            let (want, frames_differ) = concat_reference(&config);
            if em == 6.0 {
                assert!(want.shared_px > 0, "em {em}: no shared pixel: {want:?}");
                assert!(frames_differ, "em {em}: Glyph and Line frames equal");
            }
            assert!(
                want.lines > 1 && want.lines_equal == want.lines,
                "em {em}: {want:?}"
            );
            let mut page = TextPage::new(config).expect("page");
            let row = super::concat_row(&mut page).expect("a row");
            assert_eq!(row, want, "em {em}");
            assert_eq!(row.first_differing, None, "em {em}");
        }
    }
}

#[cfg(test)]
mod text_rulings_tests {
    use spinext_core::RasterValue;
    use spinext_testkit::textpage::Placement;

    use super::{Criterion, Differences, LineValues, QualityRow};

    /// A pixel (i, j, cover, area).
    type Px = (i32, i32, i64, i64);

    /// A raster value from (i, j, cover, area) pixels.
    fn value(px: &[Px]) -> RasterValue {
        px.iter().copied().collect()
    }

    fn line(line: &[Px], glyphs: &[(&[Px], u8)]) -> LineValues {
        LineValues {
            line: value(line),
            glyphs: glyphs.iter().map(|&(g, ph)| (value(g), ph)).collect(),
        }
    }

    /// The `variant` cells: `glyph-1`, `glyph-2`, `glyph-4`, `line`, in
    /// `QUALITY_VARIANTS`' order (the main session's ruling).
    ///
    /// Catches: `Debug` text (`Glyph { phases: 1 }`) or another spelling
    /// (`glyph1`, `Line`); the cells in another order.
    #[test]
    fn variant_cells() {
        assert_eq!(
            super::QUALITY_VARIANTS.map(super::variant_name),
            ["glyph-1", "glyph-2", "glyph-4", "line"]
        );
    }

    /// The `first_differing` cell: `-` when every line is equal, else
    /// `line,glyph,phase`.
    ///
    /// Catches: an empty cell or `None`; the tuple's `Debug` text; the
    /// fields in another order.
    #[test]
    fn first_differing_cells() {
        assert_eq!(super::first_differing_cell(None), "-");
        assert_eq!(super::first_differing_cell(Some((3, 17, 2))), "3,17,2");
    }

    /// An equal line, by hand: the Line value is (0, 0) = (1, 2) and
    /// (1, 0) = (3, 4); glyph 0 has (0, 0) = (1, 2), glyph 1 has (1, 0) =
    /// (3, 4). Their sum is the line's: one line equal, nothing differing,
    /// no first.
    ///
    /// Catches: an equal line counted as differing (a comparison of
    /// pixel counts or of the sum against each glyph alone).
    #[test]
    fn an_equal_line_differs_nowhere() {
        let lines = [line(
            &[(0, 0, 1, 2), (1, 0, 3, 4)],
            &[(&[(0, 0, 1, 2)], 0), (&[(1, 0, 3, 4)], 3)],
        )];
        assert_eq!(
            super::line_differences(&lines),
            Differences {
                lines_equal: 1,
                ..Differences::default()
            }
        );
    }

    /// One pixel differs under one instance: the line has (1, 0) = (3, 4),
    /// glyph 1 (phase 2) has (1, 0) = (3, 5). One entry, one instance,
    /// first (0, 1, 2): line 0, place 1, phase 2.
    ///
    /// Catches: the instance numbered by glyph id or by its order among
    /// differing instances rather than its place; the phase of another
    /// instance.
    #[test]
    fn a_pixel_under_one_instance() {
        let lines = [line(
            &[(0, 0, 1, 2), (1, 0, 3, 4)],
            &[(&[(0, 0, 1, 2)], 1), (&[(1, 0, 3, 5)], 2)],
        )];
        assert_eq!(
            super::line_differences(&lines),
            Differences {
                lines_equal: 0,
                entries_differing: 1,
                instances_differing: 1,
                first_differing: Some((0, 1, 2)),
            }
        );
    }

    /// One pixel two instances reach: the line has (0, 0) = (2, 2); glyph
    /// 0 (phase 3) has (1, 1) there and glyph 1 (phase 0) (1, 2), summing
    /// to (2, 3). One entry, both instances, first (0, 0, 3). Glyph 1 also
    /// reaches a second differing pixel, (4, 0) = (0, 1), which the line
    /// lacks (a pixel on one side only): two entries, and glyph 1 still
    /// counts once.
    ///
    /// Catches: a shared pixel blamed on one instance only (the last
    /// added); instances counted once a pixel rather than once; a pixel
    /// the sum has and the line lacks not counted.
    #[test]
    fn a_pixel_two_instances_reach() {
        let lines = [line(
            &[(0, 0, 2, 2)],
            &[(&[(0, 0, 1, 1)], 3), (&[(0, 0, 1, 2), (4, 0, 0, 1)], 0)],
        )];
        assert_eq!(
            super::line_differences(&lines),
            Differences {
                lines_equal: 0,
                entries_differing: 2,
                instances_differing: 2,
                first_differing: Some((0, 0, 3)),
            }
        );
    }

    /// A pixel the Line value has and no instance reaches: the line has
    /// (0, 0) = (1, 1) and (5, 0) = (1, 1), its one glyph only (0, 0) =
    /// (1, 1). One entry, no instance.
    ///
    /// READING: `first_differing` of a page whose only difference no
    /// instance reaches is not ruled (no instance to name); this test
    /// does not read it.
    ///
    /// Catches: entries counted from the instances' pixels alone (the sum
    /// side), which misses a pixel only the line has; the glyph counted
    /// because its line differs.
    #[test]
    fn a_pixel_no_instance_reaches() {
        let lines = [line(&[(0, 0, 1, 1), (5, 0, 1, 1)], &[(&[(0, 0, 1, 1)], 0)])];
        let d = super::line_differences(&lines);
        assert_eq!(
            (d.lines_equal, d.entries_differing, d.instances_differing),
            (0, 1, 0),
            "{d:?}"
        );
    }

    /// The first is by line, then by place, and the counts are over the
    /// page:
    /// - line 0 equal;
    /// - line 1: places 0 and 1 equal to the line where they are, place 2
    ///   (phase 3) off by one area at (9, 1), place 3 (phase 1) off at
    ///   (12, 1);
    /// - line 2: place 0 (phase 2) off at (0, 2).
    ///
    /// First (1, 2, 3); entries 3; instances 3; one line equal.
    ///
    /// Catches: the first taken over the page by place alone ((2, 0, 2));
    /// the last difference rather than the first; counts of the last line
    /// only.
    #[test]
    fn the_first_by_line_then_place() {
        let lines = [
            line(&[(0, 0, 1, 1)], &[(&[(0, 0, 1, 1)], 0)]),
            line(
                &[(0, 1, 1, 1), (3, 1, 1, 1), (9, 1, 1, 1), (12, 1, 1, 1)],
                &[
                    (&[(0, 1, 1, 1)], 0),
                    (&[(3, 1, 1, 1)], 1),
                    (&[(9, 1, 1, 2)], 3),
                    (&[(12, 1, 1, 2)], 1),
                ],
            ),
            line(&[(0, 2, 1, 1)], &[(&[(0, 2, 1, 2)], 2)]),
        ];
        assert_eq!(
            super::line_differences(&lines),
            Differences {
                lines_equal: 1,
                entries_differing: 3,
                instances_differing: 3,
                first_differing: Some((1, 2, 3)),
            }
        );
    }

    // ------------------------------------------------------------ criteria

    const EMS: [u32; 6] = [10, 14, 20, 28, 40, 56];

    /// A quality row with the columns the criteria read; the others 0.
    fn qrow(
        variant: Placement,
        rel: f64,
        over_32: u64,
        instances: u64,
        held: (u64, u64, u64),
    ) -> QualityRow {
        QualityRow {
            variant,
            instances,
            ink_px: 0,
            diff_px: 0,
            over_8: 0,
            over_32,
            max_diff: 0,
            sum_abs: 0,
            rel,
            pen_max: 0.0,
            pen_mean: 0.0,
            pen_mean_em: 0.0,
            rasters: held.0,
            raster_bytes: held.1,
            cell_bytes: held.2,
        }
    }

    /// What P phases hold at `em`: (rasters, raster_bytes, cell_bytes).
    fn held(p: u8, em: u32) -> (u64, u64, u64) {
        let (p, em) = (u64::from(p), u64::from(em));
        (100 * p + em, 10_000 * p + em, 1_000 * p + em)
    }

    /// Hand-made rows at six ems. The reference, `glyph-4` at 14 px: `rel`
    /// 0.10; `over_32` 2 of 100 instances, 0.02.
    ///
    /// - `glyph-2` `rel`: 0.30, 0.25, 0.09, 0.12, 0.08, 0.10: under at 20,
    ///   over at 28, under (0.10 equal) from 40: from 40.
    /// - `glyph-1` `rel`: 0.6 to 0.11, over at 56: none.
    /// - `glyph-2` `over_32`/`instances`: 50/100, 40/100, 30/100, 10/100,
    ///   2/50 (0.04, over; 2 alone is not over 2), 4/400 (0.01, under; 4
    ///   alone is over 2): from 56 by the ratio, none by `over_32` alone.
    /// - `glyph-1`: 90, 80, 70 of 100, then 1/100, 2/100 (equal), 1/100:
    ///   from 28.
    ///
    /// The `glyph-4` row at 10 px has `rel` 0.5 and 0/100, and `line` rows
    /// have `rel` 0 and 0/100: a reference taken from either moves every
    /// `from_em`.
    fn rows() -> Vec<(u32, QualityRow)> {
        let g = |phases| Placement::Glyph { phases };
        let rel2 = [0.30, 0.25, 0.09, 0.12, 0.08, 0.10];
        let rel1 = [0.60, 0.50, 0.40, 0.30, 0.20, 0.11];
        let abs2 = [
            (50, 100),
            (40, 100),
            (30, 100),
            (10, 100),
            (2, 50),
            (4, 400),
        ];
        let abs1 = [
            (90, 100),
            (80, 100),
            (70, 100),
            (1, 100),
            (2, 100),
            (1, 100),
        ];
        let mut out = Vec::new();
        for (k, &em) in EMS.iter().enumerate() {
            let (rel4, abs4) = match em {
                10 => (0.5, (0, 100)),
                14 => (0.10, (2, 100)),
                _ => (0.05, (0, 100)),
            };
            out.push((em, qrow(g(1), rel1[k], abs1[k].0, abs1[k].1, held(1, em))));
            out.push((em, qrow(g(2), rel2[k], abs2[k].0, abs2[k].1, held(2, em))));
            out.push((em, qrow(g(4), rel4, abs4.0, abs4.1, held(4, em))));
            out.push((em, qrow(Placement::Line, 0.0, 0, 100, (1, 1, 1))));
        }
        out
    }

    /// The saved figures of P at `em`: `glyph-4`'s less `glyph-P`'s.
    fn saved(p: u8, em: u32) -> (u64, u64, u64) {
        let (a, b) = (held(4, em), held(p, em));
        (a.0 - b.0, a.1 - b.1, a.2 - b.2)
    }

    fn criterion(name: &'static str, phases: u8, from_em: Option<u32>) -> Criterion {
        let s = from_em.map_or((0, 0, 0), |em| saved(phases, em));
        Criterion {
            name,
            phases,
            from_em,
            rasters_saved: s.0,
            raster_bytes_saved: s.1,
            cell_bytes_saved: s.2,
        }
    }

    /// The four criteria of the hand-made rows (see `rows`), in the ruled
    /// order, with their saved figures at `from_em` and 0 at `None`.
    ///
    /// Catches: the first em under the reference (20 for relative 2)
    /// rather than the smallest from which every larger em stays under;
    /// "under" strict (relative 2 then from none: 0.10 at 56 equals the
    /// reference; absolute 1 from 56 rather than 28); `over_32` alone for
    /// absolute (absolute 2 then none); the reference from `glyph-4` at
    /// the smallest em or from `line`; saved figures from another em, or
    /// not 0 at `None`; the entries in another order.
    #[test]
    fn criteria_of_hand_made_rows() {
        assert_eq!(
            super::criteria(&rows()).expect("the 14 px glyph-4 row is there"),
            vec![
                criterion("relative", 2, Some(40)),
                criterion("relative", 1, None),
                criterion("absolute", 2, Some(56)),
                criterion("absolute", 1, Some(28)),
            ]
        );
    }

    /// Without the `glyph-4` row at 14 px the criteria are an error, even
    /// with `glyph-4` rows at other ems.
    ///
    /// Catches: a reference taken from another em, or a default (0) that
    /// makes every `from_em` `None` without saying why.
    #[test]
    fn criteria_need_the_14_px_glyph_4_row() {
        let rows: Vec<_> = rows()
            .into_iter()
            .filter(|(em, r)| !(*em == 14 && r.variant == Placement::Glyph { phases: 4 }))
            .collect();
        assert!(super::criteria(&rows).is_err());
    }

    /// `run_text`'s criteria lines, read loosely: for each criterion a
    /// line holds its name, its phases, its `from_em` when there is one
    /// and its saved rasters; the two entries of a name are different
    /// lines. The wording is free.
    ///
    /// Catches: a criterion left out of the lines; the entries of one name
    /// merged; `from_em` or the saving not printed.
    #[test]
    fn criteria_lines_carry_each_criterion() {
        let c = [
            criterion("relative", 2, Some(40)),
            criterion("relative", 1, None),
            criterion("absolute", 2, Some(56)),
            criterion("absolute", 1, Some(28)),
        ];
        let lines = super::criteria_lines(&c);
        let mut used = Vec::new();
        for x in &c {
            let found = lines.iter().position(|l| {
                l.contains(x.name)
                    && l.contains(&x.phases.to_string())
                    && x.from_em.is_none_or(|em| l.contains(&em.to_string()))
                    && l.contains(&x.rasters_saved.to_string())
                    && !used.contains(&l.as_str())
            });
            let k = found.unwrap_or_else(|| panic!("{x:?} in {lines:#?}"));
            used.push(lines[k].as_str());
        }
    }
}

/// `app-counts ratios` (design/020 section 7) on hand-made `samples.tsv`
/// files in a temporary directory of the test's own.
#[cfg(test)]
mod ratios_tests {
    use std::path::{Path, PathBuf};

    use super::super::app_counts;
    use super::{RATIOS_COLUMNS, RatioPair, RatioRow, ratio_rows, write_ratios};
    use crate::checksum::{Checksum, checksum_file};
    use crate::tsv::{SampleRecord, SamplesFile, Table, read_table};

    const NUM: &str = "text/8k; glyph; retained; metal";
    const DEN: &str = "text/8k; line; retained; metal";
    const OTHER: &str = "text/8k; glyph; typing; metal";

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    fn pair(rows: &[&str]) -> RatioPair {
        RatioPair {
            num: NUM.into(),
            den: DEN.into(),
            rows: rows.iter().map(|r| r.to_string()).collect(),
        }
    }

    /// The samples of one block row in one run, values in order (an
    /// absent value as `None`).
    fn row(run: u32, block: &str, row: &str, values: &[Option<f64>]) -> Vec<SampleRecord> {
        values
            .iter()
            .enumerate()
            .map(|(i, &v)| SampleRecord {
                run,
                block: block.into(),
                row: row.into(),
                sample: i as u32,
                value_us: v,
                ..SampleRecord::default()
            })
            .collect()
    }

    fn some(v: &[f64]) -> Vec<Option<f64>> {
        v.iter().copied().map(Some).collect()
    }

    /// One run's `frame_wall` of NUM and DEN, as values.
    fn run_of(run: u32, num: &[f64], den: &[f64]) -> Vec<SampleRecord> {
        let mut s = row(run, NUM, "frame_wall", &some(num));
        s.extend(row(run, DEN, "frame_wall", &some(den)));
        s
    }

    /// An empty directory of the system's temporary directory for one
    /// test.
    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "spinext-timing-ratios-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Writes `dir/{side}/samples.tsv` of `samples` with the harness's
    /// writer.
    fn write_side(dir: &Path, side: &str, samples: Vec<SampleRecord>) {
        let d = dir.join(side);
        std::fs::create_dir_all(&d).unwrap();
        let file = SamplesFile {
            header: vec![("timebase".into(), "125/3".into())],
            samples,
        };
        let mut bytes = Vec::new();
        file.write(&mut bytes).unwrap();
        std::fs::write(d.join("samples.tsv"), bytes).unwrap();
    }

    fn read_ratios(out: &Path) -> Table {
        let f = std::fs::File::open(out.join("ratios.tsv")).unwrap();
        read_table(std::io::BufReader::new(f)).unwrap()
    }

    /// A row's `(runs, median, q1, q3, min, max)`.
    type Stats = (u32, f64, f64, f64, f64, f64);

    /// Makes one case's comparison directory.
    type Make = fn(&Path);

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-4 * b.abs().max(1.0)
    }

    /// `(runs, median, q1, q3, min, max)` of a row, compared within 1e-4.
    fn assert_stats(r: &RatioRow, want: Stats) {
        let got = (r.runs, r.median, r.q1, r.q3, r.min, r.max);
        let (n, m, q1, q3, lo, hi) = want;
        assert!(
            got.0 == n
                && close(got.1, m)
                && close(got.2, q1)
                && close(got.3, q3)
                && close(got.4, lo)
                && close(got.5, hi),
            "{}: got {got:?}, want {want:?}",
            r.row
        );
    }

    /// The hand-made comparison: side A runs 1 to 3, side B runs 1 and 2;
    /// `frame_wall` and `strips_wall` of NUM and DEN, beside rows the
    /// pair does not take (another block with the same row names, a
    /// probe row, an absent value). No `runs.tsv`: the tool reads
    /// `samples.tsv` only.
    ///
    /// `frame_wall`, per run, as upper medians (an even count takes the
    /// upper of the two middle values):
    ///
    /// | run | NUM samples | m | DEN samples | m | ratio |
    /// |---|---|---|---|---|---|
    /// | a1 | 20 30 40 | 30 | 10 15 (and one absent) | 15 | 2 |
    /// | a2 | 8 | 8 | 16 | 16 | 0.5 |
    /// | a3 | 50 50 | 50 | 10 25 | 25 | 2 |
    /// | b1 | 100 120 80 | 100 | 25 | 25 | 4 |
    /// | b2 | 7 7 | 7 | 7 3 9 | 7 | 1 |
    ///
    /// Sorted ratios 0.5 1 2 2 4 (n = 5): q1 at rank 1 = 1, median at
    /// rank 2 = 2, q3 at rank 3 = 2, range 0.5 to 4.
    ///
    /// `strips_wall`: NUM 3, 3, 6, 3, 12 over DEN 2 in every run, ratios
    /// 1.5 1.5 3 1.5 6, sorted 1.5 1.5 1.5 3 6: q1 1.5, median 1.5, q3
    /// 3, range 1.5 to 6.
    fn hand_made(dir: &Path) {
        let extra = |run: u32| {
            let mut s = row(run, OTHER, "frame_wall", &some(&[1000.0, 1000.0]));
            s.extend(row(run, NUM, "probe_after_wall_us", &some(&[5.0])));
            s.extend(row(run, DEN, "probe_after_wall_us", &some(&[500.0])));
            s
        };
        let strips = |run: u32, num: f64| {
            let mut s = row(run, NUM, "strips_wall", &some(&[num]));
            s.extend(row(run, DEN, "strips_wall", &some(&[2.0])));
            s
        };
        let mut a = run_of(1, &[20.0, 30.0, 40.0], &[10.0, 15.0]);
        a.extend(row(1, DEN, "frame_wall", &[None]));
        a.extend(strips(1, 3.0));
        a.extend(extra(1));
        a.extend(run_of(2, &[8.0], &[16.0]));
        a.extend(strips(2, 3.0));
        a.extend(extra(2));
        a.extend(run_of(3, &[50.0, 50.0], &[10.0, 25.0]));
        a.extend(strips(3, 6.0));
        a.extend(extra(3));
        let mut b = run_of(1, &[100.0, 120.0, 80.0], &[25.0]);
        b.extend(strips(1, 3.0));
        b.extend(extra(1));
        b.extend(run_of(2, &[7.0, 7.0], &[7.0, 3.0, 9.0]));
        b.extend(strips(2, 12.0));
        b.extend(extra(2));
        write_side(dir, "a", a);
        write_side(dir, "b", b);
    }

    /// `ratios.tsv`'s columns, exactly and in order (design/020 section
    /// 7: pair, row, runs, and the median, quartiles and range of the
    /// per-run ratios).
    ///
    /// READING: the names as [`RATIOS_COLUMNS`] documents them.
    ///
    /// Catches: a column left out, renamed or moved (the range before the
    /// quartiles, `runs` after the statistics).
    #[test]
    fn ratios_columns() {
        assert_eq!(
            RATIOS_COLUMNS,
            ["pair", "row", "runs", "median", "q1", "q3", "min", "max"]
        );
    }

    /// A pair's cell is `{num} over {den}`.
    ///
    /// Catches: the two blocks swapped (the cell reads the inverse of the
    /// ratio written); one block only.
    #[test]
    fn a_pair_is_named_num_over_den() {
        assert_eq!(pair(&[]).name(), format!("{NUM} over {DEN}"));
    }

    /// The Steps row's first test: the per-run ratios and quartiles of a
    /// hand-made samples file ([`hand_made`] gives the figures), written
    /// to `ratios.tsv` and read back, and as [`ratio_rows`] gives them.
    ///
    /// Catches: a ratio of the pooled medians (NUM's samples of all runs
    /// over DEN's: 40 over 10 = 4) or of the medians of run medians (30
    /// over 16 = 1.875) instead of the median of per-run ratios (2); a
    /// mean for a median (a1's DEN 12.5, ratio 2.4; a3's 17.5, ratio
    /// 2.86); runs keyed by number alone, A's run 1 merged with B's
    /// (NUM's median 80 over DEN's 15); the ratio inverted (median 0.5);
    /// an absent value read as 0 (a1's DEN 10, ratio 3); the other block's or a probe row's
    /// samples taken in; `runs` not 5; the rows in another order;
    /// `runs.tsv` required.
    #[test]
    fn ratios_of_a_hand_made_samples_file() {
        let d = scratch("hand-made");
        hand_made(&d);
        let out = d.join("out");
        let p = pair(&["frame_wall", "strips_wall"]);
        write_ratios(&d, &out, std::slice::from_ref(&p)).unwrap();
        let t = read_ratios(&out);
        assert_eq!(t.columns, RATIOS_COLUMNS);
        assert_eq!(t.rows.len(), 2, "{:?}", t.rows);
        let want = [
            ("frame_wall", (5, 2.0, 1.0, 2.0, 0.5, 4.0)),
            ("strips_wall", (5, 1.5, 1.5, 3.0, 1.5, 6.0)),
        ];
        for (r, (name, w)) in t.rows.iter().zip(want) {
            assert_eq!(r[0], p.name());
            assert_eq!(r[1], name);
            let f = |i: usize| r[i].parse::<f64>().unwrap_or_else(|e| panic!("{r:?}: {e}"));
            let got = RatioRow {
                pair: r[0].clone(),
                row: r[1].clone(),
                runs: r[2].parse().unwrap(),
                median: f(3),
                q1: f(4),
                q3: f(5),
                min: f(6),
                max: f(7),
            };
            assert_stats(&got, w);
        }
        let read = |side: &str| {
            let f = std::fs::File::open(d.join(side).join("samples.tsv")).unwrap();
            SamplesFile::read(std::io::BufReader::new(f))
                .unwrap()
                .samples
        };
        let rows = ratio_rows(&read("a"), &read("b"), &[p]).unwrap();
        assert_eq!(rows.len(), 2);
        assert_stats(&rows[0], want[0].1);
        assert_stats(&rows[1], want[1].1);
        assert_eq!(rows[0].row, "frame_wall");
    }

    /// The quartile rule on small counts, odd and even, with ties
    /// (READING: [`crate::stats::quartiles`]' upper convention, ranks
    /// floor(n / 4), floor(n / 2), floor(3n / 4) of the sorted ratios):
    ///
    /// | ratios (sorted) | n | q1 | median | q3 | range |
    /// |---|---|---|---|---|---|
    /// | 1 3 | 2 | 1 | 3 | 3 | 1 to 3 |
    /// | 1 2 4 | 3 | 1 | 2 | 4 | 1 to 4 |
    /// | 1 2 3 4 | 4 | 2 | 3 | 4 | 1 to 4 |
    /// | 2 2 2 5 | 4 | 2 | 2 | 5 | 2 to 5 |
    /// | 1 1 1 1 9 | 5 | 1 | 1 | 1 | 1 to 9 |
    /// | 1 1 2 2 2 3 | 6 | 1 | 2 | 2 | 1 to 3 |
    ///
    /// Each run's DEN is 1, so its ratio is its NUM; the runs are spread
    /// over both sides (A's first, then B's: every side holds the pair).
    ///
    /// Catches: a median or quartile interpolated (1 3 giving 2; 1 2 3 4
    /// giving 2.5, q1 1.5); the lower median of an even count; quartiles
    /// by another rank rule (n = 6: q1 at rank 1, q3 at rank 4); ties
    /// collapsed before ranking (2 2 2 5 as 2 5: median 5; 1 1 1 1 9 as
    /// 1 9: median 9).
    #[test]
    fn the_quartile_rule_on_small_counts() {
        let cases: [(&[f64], usize, Stats); 6] = [
            (&[3.0, 1.0], 1, (2, 3.0, 1.0, 3.0, 1.0, 3.0)),
            (&[4.0, 1.0, 2.0], 2, (3, 2.0, 1.0, 4.0, 1.0, 4.0)),
            (&[4.0, 2.0, 1.0, 3.0], 2, (4, 3.0, 2.0, 4.0, 1.0, 4.0)),
            (&[2.0, 5.0, 2.0, 2.0], 3, (4, 2.0, 2.0, 5.0, 2.0, 5.0)),
            (&[1.0, 9.0, 1.0, 1.0, 1.0], 3, (5, 1.0, 1.0, 1.0, 1.0, 9.0)),
            (
                &[2.0, 1.0, 3.0, 2.0, 1.0, 2.0],
                3,
                (6, 2.0, 1.0, 2.0, 1.0, 3.0),
            ),
        ];
        for (ratios, on_a, want) in cases {
            let (mut a, mut b) = (Vec::new(), Vec::new());
            for (k, &r) in ratios.iter().enumerate() {
                if k < on_a {
                    a.extend(run_of(k as u32 + 1, &[r], &[1.0]));
                } else {
                    b.extend(run_of((k - on_a) as u32 + 1, &[r], &[1.0]));
                }
            }
            let rows = ratio_rows(&a, &b, &[pair(&["frame_wall"])]).unwrap();
            assert_eq!(rows.len(), 1, "{ratios:?}");
            assert_stats(&rows[0], want);
        }
    }

    /// A side with fewer runs than the other, and a run that holds
    /// neither of the pair's blocks, are not errors: `runs` counts the
    /// runs holding both (A's 1 and 3, B's 1: 3 runs). A's run 2 holds
    /// only another block.
    ///
    /// Catches: runs paired across the sides by number (B has no run 3,
    /// so A's run 3 dropped: 2 runs); a run without the pair counted
    /// (4 runs) or refused; a side's missing run taken as an error.
    #[test]
    fn fewer_runs_on_a_side_are_counted() {
        let mut a = run_of(1, &[2.0], &[1.0]);
        a.extend(row(2, OTHER, "frame_wall", &some(&[9.0])));
        a.extend(run_of(3, &[6.0], &[1.0]));
        let b = run_of(1, &[4.0], &[1.0]);
        let rows = ratio_rows(&a, &b, &[pair(&["frame_wall"])]).unwrap();
        assert_eq!(rows.len(), 1);
        assert_stats(&rows[0], (3, 4.0, 2.0, 6.0, 2.0, 6.0));
    }

    /// A run that holds one of a pair's rows and not the other is
    /// status 1, naming the side's `samples.tsv`, the run and the block
    /// that lacks the row; nothing is written. Twice: B's run 2 without
    /// DEN's `frame_wall`; A's run 1 without NUM's `frame_wall` (its
    /// `strips_wall` there).
    ///
    /// READING: the message's parts as [`ratio_rows`] documents them.
    ///
    /// Catches: the run skipped quietly (a ratio over fewer runs than
    /// the comparison made); a missing median taken as 0 (a ratio of
    /// infinity or 0 written); the error naming the wrong side or block.
    #[test]
    fn a_run_lacking_a_row_is_status_1() {
        let d = scratch("lacking");
        let mut b = run_of(1, &[2.0], &[1.0]);
        b.extend(row(2, NUM, "frame_wall", &some(&[2.0])));
        write_side(&d, "a", run_of(1, &[2.0], &[1.0]));
        write_side(&d, "b", b);
        let out = d.join("out");
        match write_ratios(&d, &out, &[pair(&["frame_wall"])]) {
            Err((1, e)) => {
                assert!(e.contains("b/samples.tsv"), "{e}");
                assert!(e.contains("run 2"), "{e}");
                assert!(e.contains(DEN), "{e}");
            }
            other => panic!("{other:?}"),
        }
        assert!(!out.join("ratios.tsv").exists());

        let d = scratch("lacking-num");
        let mut a = row(1, NUM, "strips_wall", &some(&[2.0]));
        a.extend(row(1, DEN, "frame_wall", &some(&[1.0])));
        write_side(&d, "a", a);
        write_side(&d, "b", run_of(1, &[2.0], &[1.0]));
        let out = d.join("out");
        match write_ratios(&d, &out, &[pair(&["frame_wall"])]) {
            Err((1, e)) => {
                assert!(e.contains("a/samples.tsv"), "{e}");
                assert!(e.contains("run 1"), "{e}");
                assert!(e.contains(NUM), "{e}");
            }
            other => panic!("{other:?}"),
        }
        assert!(!out.join("ratios.tsv").exists());
    }

    /// A pair that one side holds and the other does not is status 1,
    /// naming the side that lacks it; nothing is written.
    ///
    /// READING: as [`ratio_rows`] documents it.
    ///
    /// Catches: a table computed from one side alone, presented as the
    /// comparison's (its `runs` half the design's).
    #[test]
    fn a_pair_on_one_side_only_is_status_1() {
        let d = scratch("one-side");
        write_side(&d, "a", run_of(1, &[2.0], &[1.0]));
        write_side(&d, "b", row(1, OTHER, "frame_wall", &some(&[1.0])));
        let out = d.join("out");
        match write_ratios(&d, &out, &[pair(&["frame_wall"])]) {
            Err((1, e)) => assert!(e.contains("b/samples.tsv"), "{e}"),
            other => panic!("{other:?}"),
        }
        assert!(!out.join("ratios.tsv").exists());
    }

    /// A pair whose blocks neither side holds gives no row, the other
    /// pairs theirs; with no pair present the table is written with its
    /// header and columns and no row (a `tile-copy` comparison has no
    /// pair, and its `ratios.tsv` is committed, design/020 section 7).
    ///
    /// Catches: an absent pair an error (one comparison a group, so every
    /// run of the command would fail); a row of zeros or `-` written for
    /// it; no file when no pair is present.
    #[test]
    fn a_pair_neither_side_holds_gives_no_row() {
        let d = scratch("absent");
        write_side(&d, "a", run_of(1, &[2.0], &[1.0]));
        write_side(&d, "b", run_of(1, &[4.0], &[1.0]));
        let absent = RatioPair {
            num: "game/whole; metal".into(),
            den: "game/remade; metal".into(),
            rows: vec!["frame_wall".into()],
        };
        let out = d.join("out");
        write_ratios(&d, &out, &[absent.clone(), pair(&["frame_wall"])]).unwrap();
        let t = read_ratios(&out);
        assert_eq!(t.rows.len(), 1, "{:?}", t.rows);
        assert_eq!(t.rows[0][0], pair(&[]).name());
        assert_eq!(t.rows[0][2], "2");

        let out = d.join("none");
        write_ratios(&d, &out, &[absent]).unwrap();
        let t = read_ratios(&out);
        assert_eq!(t.columns, RATIOS_COLUMNS);
        assert!(t.rows.is_empty(), "{:?}", t.rows);
    }

    /// The Steps row's second test: `ratios.tsv`'s header carries each
    /// side's `samples.tsv` SHA-256 and size as `compare.tsv`'s does
    /// (`a_samples_*`, `b_samples_*`; D-47), equal to
    /// [`checksum_file`]'s of each file; the two files differ, so do
    /// their records.
    ///
    /// Catches: one side's checksum recorded for both; a side left out;
    /// the checksum of another file (`runs.tsv`, the output) or of the
    /// file's parsed records; keys other than `compare.tsv`'s.
    #[test]
    fn both_checksums_in_the_header() {
        let d = scratch("checksums");
        hand_made(&d);
        let out = d.join("out");
        write_ratios(&d, &out, &[pair(&["frame_wall"])]).unwrap();
        let t = read_ratios(&out);
        let mut seen = Vec::new();
        for side in ["a", "b"] {
            let want = checksum_file(&d.join(side).join("samples.tsv")).unwrap();
            let got = Checksum::from_header(&t.header, &format!("{side}_samples"));
            assert_eq!(got.as_ref(), Some(&want), "{side}: {:?}", t.header);
            seen.push(want);
        }
        assert_ne!(seen[0], seen[1]);
    }

    /// Bad arguments to `app-counts ratios` are status 2 before anything
    /// is read or written: no `--data`, no `--out`, a flag without its
    /// value, an unknown flag, `damage`'s `--s2`, a stray word.
    ///
    /// Catches: a missing `--out` defaulted (to `--data`, say); an
    /// unknown argument ignored; a parse failure reported as status 1;
    /// `ratios` routed to `damage`'s parser.
    #[test]
    fn ratios_bad_arguments_are_status_2() {
        let d = scratch("args");
        hand_made(&d);
        let data = d.to_str().expect("a UTF-8 temporary directory");
        let out = d.join("out");
        let o = out.to_str().unwrap();
        for bad in [
            &["ratios"][..],
            &["ratios", "--data", data][..],
            &["ratios", "--out", o][..],
            &["ratios", "--data", data, "--out"][..],
            &["ratios", "--data"][..],
            &["ratios", "--data", data, "--out", o, "--bogus"][..],
            &["ratios", "--data", data, "--out", o, "--s2", "frames.tsv"][..],
            &["ratios", "extra", "--data", data, "--out", o][..],
        ] {
            match app_counts(&args(bad)) {
                Err((2, _)) => {}
                other => panic!("{bad:?}: {other:?}"),
            }
        }
        assert!(!out.join("ratios.tsv").exists());
        assert!(!d.join("ratios.tsv").exists());
    }

    /// A missing or unreadable side is status 1 and writes nothing:
    /// through the command (the fixed list of pairs) and through
    /// [`write_ratios`] with a pair. No `b/`; `b/samples.tsv` a
    /// directory; `b/samples.tsv` with other columns; `a/samples.tsv`
    /// missing beside a good B.
    ///
    /// Catches: a missing side read as empty (a table from one side,
    /// or an empty one, written with status 0); a bad file reported as
    /// bad arguments (status 2); only one side's file opened.
    #[test]
    fn a_missing_or_unreadable_side_is_status_1() {
        let cases: [(&str, Make); 4] = [
            ("no-b", |d| write_side(d, "a", run_of(1, &[2.0], &[1.0]))),
            ("b-dir", |d| {
                write_side(d, "a", run_of(1, &[2.0], &[1.0]));
                std::fs::create_dir_all(d.join("b").join("samples.tsv")).unwrap();
            }),
            ("b-columns", |d| {
                write_side(d, "a", run_of(1, &[2.0], &[1.0]));
                std::fs::create_dir_all(d.join("b")).unwrap();
                std::fs::write(d.join("b").join("samples.tsv"), "run\tblock\n1\tx\n").unwrap();
            }),
            ("no-a", |d| write_side(d, "b", run_of(1, &[2.0], &[1.0]))),
        ];
        for (name, make) in cases {
            let d = scratch(name);
            make(&d);
            let out = d.join("out");
            let o = out.to_str().unwrap();
            let data = d.to_str().unwrap();
            match app_counts(&args(&["ratios", "--data", data, "--out", o])) {
                Err((1, _)) => {}
                other => panic!("{name}: {other:?}"),
            }
            match write_ratios(&d, &out, &[pair(&["frame_wall"])]) {
                Err((1, _)) => {}
                other => panic!("{name} with a pair: {other:?}"),
            }
            assert!(!out.join("ratios.tsv").exists(), "{name}");
        }
    }

    /// No process name can reach `ratios.tsv` (D-41): a comparison whose
    /// sides and root each hold a `names.local.tsv` (this test's own,
    /// written here) naming a process with a marker string gives a
    /// `ratios.tsv`, and printed lines, without the marker; through
    /// the command and through [`write_ratios`] with a pair.
    ///
    /// Catches: the names file read and carried into the header or the
    /// lines (a "machine state" header copied from beside the samples).
    #[test]
    fn no_process_name_reaches_ratios_tsv() {
        const MARKER: &str = "a3tMarkerProcessName";
        let d = scratch("names");
        hand_made(&d);
        let names = format!("run\tphase\tkey\tvalue\n1\tstart\tfrontmost\t{MARKER}\n");
        for dir in [d.join("a"), d.join("b"), d.clone()] {
            std::fs::write(dir.join("names.local.tsv"), &names).unwrap();
        }
        let out = d.join("out");
        let mut lines = write_ratios(&d, &out, &[pair(&["frame_wall", "strips_wall"])]).unwrap();
        let text = std::fs::read_to_string(out.join("ratios.tsv")).unwrap();
        assert!(!text.contains(MARKER), "{text}");
        assert_eq!(read_ratios(&out).rows.len(), 2);
        let cmd = d.join("cmd");
        let data = d.to_str().unwrap();
        lines.extend(
            app_counts(&args(&[
                "ratios",
                "--data",
                data,
                "--out",
                cmd.to_str().unwrap(),
            ]))
            .unwrap(),
        );
        let text = std::fs::read_to_string(cmd.join("ratios.tsv")).unwrap();
        assert!(!text.contains(MARKER), "{text}");
        for l in &lines {
            assert!(!l.contains(MARKER), "{l}");
        }
    }
}

/// D-108's reading: a side of a row that is a difference of rows, the
/// pairs its two rules take, and a comparison of `text` alone.
#[cfg(test)]
mod ratios_less_building_tests {
    use super::{RatioPair, every_ratio_pair, ratio_pairs, ratio_rows};
    use crate::tsv::SampleRecord;

    const NUM: &str = "text-baselines/8k/vello_cpu-t8-atlas-full";
    const DEN: &str = "text/8k/glyph retained; simd; b2b warm";

    fn pair(row: &str) -> RatioPair {
        RatioPair {
            num: NUM.into(),
            den: DEN.into(),
            rows: vec![row.into()],
        }
    }

    /// `block`'s `row` in run 1: a value a sample, in order.
    fn row(block: &str, row: &str, values: &[Option<f64>]) -> Vec<SampleRecord> {
        (0..)
            .zip(values)
            .map(|(sample, &value_us)| SampleRecord {
                run: 1,
                block: block.into(),
                row: row.into(),
                sample,
                value_us,
                ..SampleRecord::default()
            })
            .collect()
    }

    /// `ratio_rows` of one pair over `s` on both sides: the median, if any.
    fn median(s: &[SampleRecord], row: &str) -> Result<Option<f64>, String> {
        let rows = ratio_rows(s, s, &[pair(row)])?;
        assert!(rows.iter().all(|r| r.row == row && r.runs == 2));
        Ok(rows.first().map(|r| r.median))
    }

    /// A difference is taken a sample at a time, then the median: NUM's
    /// `frame_wall` less `build_wall` is 9, 1, 5 (median 5; the medians'
    /// difference is 21 - 2 = 19), less `encode_wall` too 6, 0, 4; DEN's 2,
    /// 2, 2. NUM's first sample has no `build_wall`, so no difference. `/`
    /// separates the sides, each its own difference or a plain row. A row
    /// that neither block's run holds in all its parts gives none; one that
    /// only NUM holds is an error naming DEN.
    ///
    /// Catches: medians subtracted; samples paired by their place in the
    /// list, the absent one shifting the rest; only the first row taken off;
    /// a difference split before the sides; a missing row taken as 0.
    #[test]
    fn a_side_is_a_difference_of_rows_by_sample() {
        let v = |v: &[f64]| v.iter().copied().map(Some).collect::<Vec<_>>();
        let mut s = row(NUM, "frame_wall", &v(&[900.0, 10.0, 21.0, 7.0]));
        s.extend(row(
            NUM,
            "build_wall",
            &[None, Some(1.0), Some(20.0), Some(2.0)],
        ));
        s.extend(row(NUM, "encode_wall", &v(&[0.0, 3.0, 1.0, 1.0])));
        s.extend(row(DEN, "frame_wall", &v(&[4.0, 12.0, 3.0])));
        s.extend(row(DEN, "build_wall", &v(&[2.0, 10.0, 1.0])));
        assert_eq!(median(&s, "frame_wall-build_wall"), Ok(Some(5.0 / 2.0)));
        assert_eq!(
            median(
                &s,
                "frame_wall-build_wall-encode_wall/frame_wall-build_wall"
            ),
            Ok(Some(4.0 / 2.0))
        );
        assert_eq!(
            median(&s, "frame_wall-build_wall/frame_wall"),
            Ok(Some(5.0 / 4.0))
        );
        assert_eq!(median(&s, "frame_wall-prepare_wall"), Ok(None));
        let e = median(&s, "frame_wall-encode_wall").unwrap_err();
        assert!(
            e.contains("run 1") && e.contains(DEN) && e.contains("frame_wall-encode_wall"),
            "{e}"
        );
    }

    /// The pairs of D-108's two rules follow the others in
    /// [`every_ratio_pair`]: for each of the four units Glyph over Line of
    /// `retained` and `scroll` in place, less page-building; and with the
    /// feature `baselines` each atlas's `full` over Glyph `retained` on the
    /// renderer beside it, in both readings.
    ///
    /// Catches: a rule's pair left out, or in `ratio_pairs()`; `simd`'s
    /// block beside the hybrid's; one reading only; `encode_wall`, which no
    /// `text` block has, asked of the denominator.
    #[test]
    fn the_rules_pairs_are_taken() {
        const UNITS: [&str; 4] = [
            "2k-1280x800",
            "8k-1920x1080",
            "32k-3840x2160",
            "8k@28-3840x2160",
        ];
        let less = |p: &RatioPair| p.rows.iter().any(|r| r.contains('-'));
        assert!(!ratio_pairs().iter().any(less));
        let got: Vec<String> = every_ratio_pair()
            .into_iter()
            .filter(less)
            .flat_map(|p| {
                p.rows
                    .clone()
                    .into_iter()
                    .map(move |r| format!("{}: {r}", p.name()))
            })
            .collect();
        let mut want = Vec::new();
        for u in UNITS {
            for kind in ["retained", "scroll"] {
                want.push(format!(
                    "text/{u}/glyph {kind}; metal in place; b2b warm over \
                     text/{u}/line {kind}; metal in place; b2b warm: frame_wall-build_wall"
                ));
            }
        }
        if cfg!(feature = "baselines") {
            for u in UNITS {
                for (num, den) in [
                    ("vello_hybrid-atlas", "metal in place"),
                    ("vello_cpu-t8-atlas", "simd"),
                ] {
                    for r in [
                        "frame_wall-build_wall",
                        "frame_wall-build_wall-encode_wall/frame_wall-build_wall",
                    ] {
                        want.push(format!(
                            "text-baselines/{u}/{num}-full over \
                             text/{u}/glyph retained; {den}; b2b warm: {r}"
                        ));
                    }
                }
            }
        }
        assert_eq!(got, want);
    }

    /// A comparison of `text` alone: a `text-baselines` pair, whose
    /// denominator it holds, gives no row. The skip is for a block neither
    /// side holds: it stays an error when a run holds the numerator and not
    /// the denominator, when one side alone holds the numerator, when the
    /// numerator's block is held without the row, and for a pair of another
    /// group whose numerator is missing.
    ///
    /// Catches: the error of a run that lacks a block given for `text`
    /// alone; the skip taken for a missing row, a missing denominator, or
    /// any group.
    #[test]
    fn a_comparison_of_text_alone_gives_no_baseline_row() {
        let num = row(NUM, "frame_wall", &[Some(3.0)]);
        let den = row(DEN, "frame_wall", &[Some(2.0)]);
        let both = [num.clone(), den.clone()].concat();
        let p = [pair("frame_wall")];
        assert_eq!(ratio_rows(&den, &den, &p), Ok(Vec::new()));
        assert_eq!(ratio_rows(&both, &both, &p).map(|r| r.len()), Ok(1));
        let e = ratio_rows(&num, &num, &p).unwrap_err();
        assert!(e.contains(DEN), "{e}");
        for (a, b, side) in [(&both, &den, "b/"), (&den, &both, "a/")] {
            let e = ratio_rows(a, b, &p).unwrap_err();
            assert!(e.contains(NUM) && e.contains(side), "{e}");
        }
        let other = [row(NUM, "frame_cpu", &[Some(3.0)]), den.clone()].concat();
        let e = ratio_rows(&other, &other, &p).unwrap_err();
        assert!(e.contains(NUM), "{e}");
        let line = RatioPair {
            num: "text/8k/line retained; simd; b2b warm".into(),
            ..pair("frame_wall")
        };
        assert!(ratio_rows(&den, &den, &[line]).is_err());
    }
}

/// A pair of two units of one group, as `game`'s hills over its Tigers.
#[cfg(test)]
mod ratios_of_two_units_tests {
    use super::{RatioPair, ratio_rows};
    use crate::tsv::SampleRecord;

    const NUM: &str = "game/hills-1920x1080/whole; metal in place; b2b warm";
    const DEN: &str = "game/1920x1080/whole; metal in place; b2b warm";
    const DEN_OTHER: &str = "game/1920x1080/remade; metal in place; b2b warm";
    const NUM_OTHER: &str = "game/hills-1920x1080/remade; metal in place; b2b warm";

    fn of(blocks: &[(&str, f64)]) -> Vec<SampleRecord> {
        blocks
            .iter()
            .map(|&(block, v)| SampleRecord {
                run: 1,
                block: block.into(),
                row: "frame_wall".into(),
                value_us: Some(v),
                ..SampleRecord::default()
            })
            .collect()
    }

    /// A comparison of either unit alone gives no row; one of both gives
    /// the ratio. The skip is for a whole unit neither side holds: a block
    /// missing from a unit that is there, or a unit one side alone holds,
    /// stays an error.
    ///
    /// Catches: the skip left out for the numerator's unit, or for the
    /// denominator's; the skip taken for a missing block; the skip taken
    /// for each side alone.
    #[test]
    fn a_comparison_of_one_unit_gives_no_row_of_two() {
        let pair = [RatioPair {
            num: NUM.into(),
            den: DEN.into(),
            rows: vec!["frame_wall".into()],
        }];
        let (num, den) = (of(&[(NUM, 3.0)]), of(&[(DEN, 4.0)]));
        let both = [num.clone(), den.clone()].concat();
        assert_eq!(ratio_rows(&num, &num, &pair), Ok(Vec::new()));
        assert_eq!(ratio_rows(&den, &den, &pair), Ok(Vec::new()));
        let rows = ratio_rows(&both, &both, &pair).unwrap();
        assert_eq!((rows.len(), rows[0].median), (1, 0.75));
        let no_den = of(&[(NUM, 3.0), (DEN_OTHER, 4.0)]);
        assert!(
            ratio_rows(&no_den, &no_den, &pair)
                .unwrap_err()
                .contains(DEN)
        );
        let no_num = of(&[(NUM_OTHER, 3.0), (DEN, 4.0)]);
        assert!(
            ratio_rows(&no_num, &no_num, &pair)
                .unwrap_err()
                .contains(NUM)
        );
        for (a, b, side) in [(&both, &den, "b/"), (&num, &both, "a/")] {
            assert!(ratio_rows(a, b, &pair).unwrap_err().contains(side));
        }
    }
}
