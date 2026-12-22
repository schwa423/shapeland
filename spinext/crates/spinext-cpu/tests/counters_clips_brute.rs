// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A brute-force cross-check of `spinext/COUNTERS.md` "Group clips"
//! against `CpuRenderer::frame_counts` on generated clipped scenes.
//!
//! The counts here are computed straight from the definitions and from
//! raster values, pixel by pixel: R31's V, R32 and R33's coverage, R4's
//! div255 and R48's factor are written out again below, and every surface
//! tile is tested against every instance and every group clip. Nothing is
//! shared with the code under test but `spinext-core`'s types and its
//! written-set test (R43).

use std::collections::{BTreeMap, BTreeSet};

use spinext_core::{
    FillRule, Frame, RasterId, RasterValue, Rect, Renderer, SurfaceSize, TileSize, in_written_set,
    prepare,
};
use spinext_cpu::CpuRenderer;
use spinext_cpu::counters::FrameCounts;
use spinext_testkit::generate::{self, Options};
use spinext_testkit::rng::Rng;

/// R4: the integer nearest to v / 255. v / 255 is never halfway between
/// two integers (255 is odd), so this is ⌊(2v + 255) / 510⌋.
fn div255(v: u64) -> u64 {
    (2 * v + 255) / 510
}

/// R32, R33: the coverage of a pixel with accumulated value `v`.
fn coverage(v: i64, rule: FillRule) -> u64 {
    let a = v.unsigned_abs();
    let v = match rule {
        FillRule::NonZero => a.min(2048),
        FillRule::EvenOdd => {
            let m = a % 4096;
            if m > 2048 { 4096 - m } else { m }
        }
    };
    (255 * v + 1024) / 2048
}

/// One raster row: its entries (i, cover, area) in ascending i, and the
/// sums of their covers, `sums[n]` over the first n entries.
type PixelRow = (Vec<(i64, i64, i64)>, Vec<i64>);

/// A raster value read pixel by pixel.
struct PixelRaster {
    /// Each row j with an entry.
    rows: BTreeMap<i64, PixelRow>,
    rule: FillRule,
}

impl PixelRaster {
    fn new(value: &RasterValue, rule: FillRule) -> Self {
        let mut rows: BTreeMap<i64, PixelRow> = BTreeMap::new();
        for (i, j, cover, area) in value.iter() {
            rows.entry(i64::from(j))
                .or_default()
                .0
                .push((i64::from(i), cover, area));
        }
        for (entries, sums) in rows.values_mut() {
            entries.sort_unstable();
            sums.push(0);
            for e in entries.iter() {
                sums.push(sums.last().unwrap() + e.1);
            }
        }
        Self { rows, rule }
    }

    /// R31: V(i, j) = 64·Σ_{i' ≤ i} cover(i', j) − area(i, j).
    fn v(&self, i: i64, j: i64) -> i64 {
        let Some((entries, sums)) = self.rows.get(&j) else {
            return 0;
        };
        let n = entries.partition_point(|e| e.0 <= i);
        let area = if n > 0 && entries[n - 1].0 == i {
            entries[n - 1].2
        } else {
            0
        };
        64 * sums[n] - area
    }

    fn is_entry(&self, i: i64, j: i64) -> bool {
        self.rows
            .get(&j)
            .is_some_and(|(entries, _)| entries.binary_search_by_key(&i, |e| e.0).is_ok())
    }

    /// Whether row j has an entry right of column i.
    fn entry_right_of(&self, i: i64, j: i64) -> bool {
        self.rows
            .get(&j)
            .is_some_and(|(entries, _)| entries.last().is_some_and(|e| e.0 > i))
    }

    /// The tile of raster pixels [i0, i0 + t) × [j0, j0 + t): `Some(true,
    /// entries)` for an edge tile, `Some(false, 0)` for a span tile, `None`
    /// for neither ("Per raster").
    fn tile(&self, i0: i64, j0: i64, t: i64) -> Option<(bool, u64)> {
        // A row without entries has no entry and V = 0 everywhere, so only
        // the rows that have entries are looked at.
        let rows: Vec<i64> = self.rows.range(j0..j0 + t).map(|(&j, _)| j).collect();
        let pixels = || {
            rows.iter()
                .flat_map(move |&j| (i0..i0 + t).map(move |i| (i, j)))
        };
        let entries = pixels().filter(|&(i, j)| self.is_entry(i, j)).count() as u64;
        if entries > 0 {
            return Some((true, entries));
        }
        pixels()
            .any(|(i, j)| self.v(i, j) != 0 && self.entry_right_of(i, j))
            .then_some((false, 0))
    }
}

/// A group's case in a tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Case {
    Skipped,
    Passed,
    /// `partial`: some pixel has 0 < f_g < 255.
    Isolated {
        partial: bool,
    },
}

/// The counters of "Group clips", and `keys_damage`, which they are
/// counted over.
#[derive(Debug, Default, PartialEq, Eq)]
struct Clips {
    keys_damage: u64,
    clip_keys_all: u64,
    clip_keys_damage: u64,
    clip_edge_keys: u64,
    clip_span_keys: u64,
    clip_entries_read: u64,
    group_tiles_skipped: u64,
    group_tiles_passed: u64,
    group_tiles_isolated: u64,
    group_tiles_partial: u64,
    keys_skipped: u64,
    max_levels: u64,
}

impl Clips {
    fn of(c: &FrameCounts) -> Self {
        Self {
            keys_damage: c.keys_damage,
            clip_keys_all: c.clip_keys_all,
            clip_keys_damage: c.clip_keys_damage,
            clip_edge_keys: c.clip_edge_keys,
            clip_span_keys: c.clip_span_keys,
            clip_entries_read: c.clip_entries_read,
            group_tiles_skipped: c.group_tiles_skipped,
            group_tiles_passed: c.group_tiles_passed,
            group_tiles_isolated: c.group_tiles_isolated,
            group_tiles_partial: c.group_tiles_partial,
            keys_skipped: c.keys_skipped,
            max_levels: c.max_levels,
        }
    }
}

/// R48: each group's factor f_g = div255(c_g·o_g) at every surface pixel
/// (x, y), at index y·W + x; c_g is 255 for a group without a clip.
fn factors(rasters: &BTreeMap<RasterId, PixelRaster>, frame: &Frame) -> Vec<Vec<u64>> {
    let (w, h) = (i64::from(frame.size.width), i64::from(frame.size.height));
    frame
        .groups
        .iter()
        .map(|g| {
            let o = u64::from(g.opacity);
            (0..h)
                .flat_map(|y| (0..w).map(move |x| (x, y)))
                .map(|(x, y)| match g.clip {
                    None => o,
                    Some(clip) => {
                        let r = &rasters[&clip.raster];
                        let v = r.v(x - i64::from(clip.dx), y - i64::from(clip.dy));
                        div255(coverage(v, r.rule) * o)
                    }
                })
                .collect()
        })
        .collect()
}

/// "Group clips" computed from the definitions, pixel by pixel, with the
/// frame's [`factors`].
fn clips_per_pixel(
    rasters: &BTreeMap<RasterId, PixelRaster>,
    factors: &[Vec<u64>],
    frame: &Frame,
    damage: &[Rect],
    tile: TileSize,
) -> Clips {
    let t = i64::from(tile.pixels());
    let (w, h) = (i64::from(frame.size.width), i64::from(frame.size.height));
    let (columns, rows) = ((w + t - 1) / t, (h + t - 1) / t);
    // A tile's pixels on the surface.
    let pixels = |tx: i64, ty: i64| {
        (t * ty..(t * ty + t).min(h))
            .flat_map(move |y| (t * tx..(t * tx + t).min(w)).map(move |x| (x, y)))
    };
    let tiles = || (0..rows).flat_map(move |ty| (0..columns).map(move |tx| (tx, ty)));
    let in_dt: BTreeSet<(i64, i64)> = tiles()
        .filter(|&(tx, ty)| {
            pixels(tx, ty)
                .any(|(x, y)| in_written_set(damage, tile, frame.size, x as i32, y as i32))
        })
        .collect();

    let mut c = Clips::default();

    // Clip keys: each surface tile on which an edge or span tile of the
    // clip raster lands. The raster tile landing on (tx, ty) under the
    // clip's shift holds the raster pixels of the surface tile moved back
    // by the offset.
    for g in &frame.groups {
        let Some(clip) = g.clip else {
            continue;
        };
        let r = &rasters[&clip.raster];
        let (dx, dy) = (i64::from(clip.dx), i64::from(clip.dy));
        for (tx, ty) in tiles() {
            let Some((edge, entries)) = r.tile(t * tx - dx, t * ty - dy, t) else {
                continue;
            };
            c.clip_keys_all += 1;
            if !in_dt.contains(&(tx, ty)) {
                continue;
            }
            c.clip_keys_damage += 1;
            if edge {
                c.clip_edge_keys += 1;
                c.clip_entries_read += entries;
            } else {
                c.clip_span_keys += 1;
            }
        }
    }

    // Each group's case in each tile of D_T, from f_g at every pixel.
    let mut cases: BTreeMap<(u32, (i64, i64)), Case> = BTreeMap::new();
    for (n, f) in factors.iter().enumerate() {
        for &(tx, ty) in &in_dt {
            let at = |(x, y): (i64, i64)| f[(y * w + x) as usize];
            let case = if pixels(tx, ty).all(|p| at(p) == 0) {
                Case::Skipped
            } else if pixels(tx, ty).all(|p| at(p) == 255) {
                Case::Passed
            } else {
                Case::Isolated {
                    partial: pixels(tx, ty).any(|p| (1..255).contains(&at(p))),
                }
            };
            cases.insert((n as u32 + 1, (tx, ty)), case);
        }
    }

    // Instance keys in D_T, and the wanted pairs they make.
    let mut wanted: BTreeSet<(u32, (i64, i64))> = BTreeSet::new();
    for k in &frame.instances {
        let r = &rasters[&k.raster];
        let (dx, dy) = (i64::from(k.dx), i64::from(k.dy));
        let chain = frame.chain(k.group);
        for &(tx, ty) in &in_dt {
            let meets_clip = pixels(tx, ty).any(|(x, y)| {
                (i64::from(k.clip.x0)..i64::from(k.clip.x1)).contains(&x)
                    && (i64::from(k.clip.y0)..i64::from(k.clip.y1)).contains(&y)
            });
            if !meets_clip || r.tile(t * tx - dx, t * ty - dy, t).is_none() {
                continue;
            }
            c.keys_damage += 1;
            let mut levels = 0;
            let mut skipped = false;
            for &g in &chain {
                wanted.insert((g, (tx, ty)));
                match cases[&(g, (tx, ty))] {
                    Case::Skipped => skipped = true,
                    Case::Passed => {}
                    Case::Isolated { .. } => levels += 1,
                }
            }
            c.keys_skipped += u64::from(skipped);
            c.max_levels = c.max_levels.max(levels);
        }
    }
    for pair in &wanted {
        match cases[pair] {
            Case::Skipped => c.group_tiles_skipped += 1,
            Case::Passed => c.group_tiles_passed += 1,
            Case::Isolated { partial } => {
                c.group_tiles_isolated += 1;
                c.group_tiles_partial += u64::from(partial);
            }
        }
    }
    c
}

/// A damage list: the whole surface, none, or one to three rectangles
/// that may be empty or reach past the surface.
fn damage(g: &mut Rng, size: SurfaceSize) -> Vec<Rect> {
    let (w, h) = (i64::from(size.width), i64::from(size.height));
    match g.below(5) {
        0 => vec![Rect::of_surface(size)],
        1 => Vec::new(),
        _ => (0..g.range(1, 3))
            .map(|_| {
                let (x0, y0) = (g.range(-6, w), g.range(-6, h));
                let (dw, dh) = (g.range(0, w / 2), g.range(0, h / 2));
                Rect::new(x0 as i32, y0 as i32, (x0 + dw) as i32, (y0 + dh) as i32)
            })
            .collect(),
    }
}

/// Seeds per run: fewer in an unoptimized build, where `frame_counts` on
/// some generated scenes takes a large fraction of a second. Nearly all
/// of that time is `counters::tile_map()` building tile maps over the
/// whole extent of generated fills far larger than the surface, not the
/// clip counting or the per-pixel count this test compares against.
const SEEDS: u64 = if cfg!(debug_assertions) { 40 } else { 160 };

/// What one seed's cases add to the test's totals.
#[derive(Default)]
struct Seen {
    cases: u64,
    totals: Clips,
    two_levels: u64,
    outside: u64,
    span: u64,
    even_odd: u64,
}

impl Seen {
    fn add(&mut self, o: &Seen) {
        self.cases += o.cases;
        self.two_levels += o.two_levels;
        self.outside += o.outside;
        self.span += o.span;
        self.even_odd += o.even_odd;
        let (t, w) = (&mut self.totals, &o.totals);
        t.clip_keys_all += w.clip_keys_all;
        t.clip_keys_damage += w.clip_keys_damage;
        t.clip_edge_keys += w.clip_edge_keys;
        t.clip_span_keys += w.clip_span_keys;
        t.clip_entries_read += w.clip_entries_read;
        t.group_tiles_skipped += w.group_tiles_skipped;
        t.group_tiles_passed += w.group_tiles_passed;
        t.group_tiles_isolated += w.group_tiles_isolated;
        t.group_tiles_partial += w.group_tiles_partial;
        t.keys_skipped += w.keys_skipped;
        t.max_levels += w.max_levels;
    }
}

/// The surface sizes, one per seed in turn.
const SIZES: [SurfaceSize; 4] = [
    SurfaceSize::new(40, 30),
    SurfaceSize::new(37, 23),
    SurfaceSize::new(48, 48),
    SurfaceSize::new(17, 44),
];

/// One seed's cases: its scene, at every tile size, with the frame's
/// damage and with `drawn[k]`, the list drawn for tile size k.
fn seed_cases(seed: u64, drawn: &[Vec<Rect>]) -> Seen {
    let size = SIZES[seed as usize % SIZES.len()];
    let scene = generate::scene_with(seed, size, Options { clips: true });
    let mut r = CpuRenderer::new();
    let mut ids = BTreeMap::new();
    let mut rasters = BTreeMap::new();
    for (&f, fill) in &scene.fills {
        let prepared = prepare(fill).unwrap();
        let id = r.rasterize(&prepared).unwrap();
        let value = r.raster_value(id).unwrap();
        rasters.insert(id, PixelRaster::new(&value, prepared.rule));
        ids.insert(f, id);
    }
    let frame = scene.to_frame(&ids).unwrap();
    let mut seen = Seen {
        even_odd: u64::from(frame.groups.iter().any(|gr| {
            gr.clip
                .is_some_and(|c| rasters[&c.raster].rule == FillRule::EvenOdd)
        })),
        ..Seen::default()
    };
    let factors = factors(&rasters, &frame);
    for (k, tile) in TileSize::ALL.into_iter().enumerate() {
        for d in [frame.damage.clone(), drawn[k].clone()] {
            let got = Clips::of(&r.frame_counts(&frame, &d, tile).unwrap());
            let want = clips_per_pixel(&rasters, &factors, &frame, &d, tile);
            assert_eq!(got, want, "seed {seed}, {tile:?}, damage {d:?}");
            seen.cases += 1;
            seen.two_levels += u64::from(want.max_levels >= 2);
            seen.outside += u64::from(want.clip_keys_damage < want.clip_keys_all);
            seen.span += u64::from(want.clip_span_keys > 0);
            seen.add(&Seen {
                totals: want,
                ..Seen::default()
            });
        }
    }
    seen
}

/// The seeds' cases are independent and run on several threads, at most
/// the machine's parallelism. Every random damage list is drawn first,
/// in the order of the seeds and tile sizes, from the one generator, so
/// the cases are those of a loop over the seeds in turn. A failing case
/// fails the test with its own message (seed, tile size, damage).
#[test]
fn group_clip_counters_match_a_per_pixel_count() {
    let mut g = Rng::new(0x00c1_1b5e);
    let drawn: Vec<Vec<Vec<Rect>>> = (0..SEEDS)
        .map(|seed| {
            let size = SIZES[seed as usize % SIZES.len()];
            TileSize::ALL.map(|_| damage(&mut g, size)).to_vec()
        })
        .collect();
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(SEEDS as usize);
    // Totals over all cases, so that every counter is seen nonzero and an
    // isolated pair that is not partial is seen, and
    // the cases with two or more isolated levels on one key, with clip
    // keys outside D_T, with a clip span key, and with an even-odd clip.
    let mut seen = Seen::default();
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|t| {
                let drawn = &drawn;
                scope.spawn(move || {
                    let mut seen = Seen::default();
                    for seed in (t as u64..SEEDS).step_by(threads) {
                        seen.add(&seed_cases(seed, &drawn[seed as usize]));
                    }
                    seen
                })
            })
            .collect();
        for h in handles {
            match h.join() {
                Ok(s) => seen.add(&s),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
    });
    let Seen {
        cases,
        totals,
        two_levels,
        outside,
        span,
        even_odd,
    } = seen;
    assert_eq!(cases, SEEDS * 3 * 2);
    assert!(
        totals.clip_keys_all > 0
            && totals.clip_keys_damage > 0
            && totals.clip_edge_keys > 0
            && totals.clip_span_keys > 0
            && totals.clip_entries_read > 0
            && totals.group_tiles_skipped > 0
            && totals.group_tiles_passed > 0
            && totals.group_tiles_isolated > 0
            && totals.group_tiles_partial > 0
            && totals.group_tiles_partial < totals.group_tiles_isolated
            && totals.keys_skipped > 0
            && totals.max_levels > 0,
        "{totals:?}"
    );
    assert!(
        two_levels > 0 && outside > 0 && span > 0 && even_odd > 0,
        "{two_levels} {outside} {span} {even_odd}"
    );
}
