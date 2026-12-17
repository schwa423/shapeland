// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The model of the opaque skip (design/007, step p6: "The opaque skip
//! (R41)"), against the packed stages without it and against `cpu`.
//!
//! Every render is checked against a reading of the frame made here,
//! without the functions under test. A raster placed at an offset
//! covers a tile *fully* when, in every row of the tile on the surface,
//! it (`cpu`'s raster value) has no entry in the tile's columns and a
//! coverage of 255 (R31 to R33) from the covers left of them. A key is
//! solid in its tile when it is an instance key whose instance has
//! opacity 255 and an opaque colour, has a clip rectangle holding the
//! tile's pixels on the surface, and whose raster covers the tile
//! fully, and every group of whose chain has opacity 255 and either no
//! clip or a clip raster covering the tile fully. Its `k0` is the first
//! instance of the outermost group with a clip on its chain, or its own
//! instance. Against that reading:
//!
//! - place with the mark writes the keys and counts of place without
//!   it, and its records, except that each solid key's record (and no
//!   other) has row 0's `first` set to `RECORD_SOLID | k0`; `is_solid`,
//!   `solid_start` and `is_marked` agree with the reading and
//!   `solid_keys` counts it;
//! - segment with the skip starts each tile's range at the first key of
//!   instance `k0` of its last solid key, with the end of segment without
//!   the skip, and gives every tile with no solid key the range without
//!   the skip;
//! - the keys skipped are the sum of the starts moved;
//! - composite from the moved ranges gives `cpu`'s pixels.
//!
//! That runs on hand-made frames, whole and partly damaged, where the
//! keys skipped in each tile must also be what the frame was made for
//! (`stage_check::solid_cases`: each frame where the skip must not
//! happen differs by one property from one where it must), on the
//! per-stage scenes, and on the generated sequences and the multi-app
//! scenes (plain and rounded) at each tile size, each frame with its own
//! damage and then with the whole surface. On the generated and
//! multi-app scenes the keys skipped never exceed what
//! `testing::keys_beneath_opaque` counts for the same render. On the
//! multi-app scenes as the timing programs build them (1280 × 800), at
//! T16 over the whole surface, the skip leaves out more than a third of
//! the keys of the Glyph scene, plain and rounded.

mod common;
mod stage_check;

use std::collections::BTreeMap;

use common::{generated_cases, multiapp_cases, rounded_multiapp_cases, sequence_fills};
use spinext_core::layout::{COUNT_ERROR, RECORD_SOLID, SLOT_INSTANCE, TILE, record_words};
use spinext_core::{FillRule, Frame, PreparedFill, RasterId, Rect, Renderer, Target, TileSize};
use spinext_cpu::CpuRenderer;
use spinext_metal::model::ModelRenderer;
use spinext_metal::model::solid;
use spinext_testkit::generate::Sequence;
use spinext_testkit::multiapp::{Config, Granularity, MultiApp, WINDOW_RADIUS};
use spinext_testkit::scene::FillId;
use stage_check::{PackedStaged, SolidStaged, damages, scenes, solid_cases};

// ------------------------------------------------------------- helpers

/// A `cpu` holding `fills` as `RasterId(n)`.
fn cpu_holding(fills: &[PreparedFill]) -> CpuRenderer {
    let mut cpu = CpuRenderer::new();
    for (n, f) in fills.iter().enumerate() {
        assert_eq!(cpu.rasterize(f).expect("cpu rasterize"), RasterId(n as u32));
    }
    cpu
}

/// One raster as rows of entries: for each row j, its pixels whose
/// (cover, area) is not (0, 0), as (i, cover) in ascending i.
struct Rows {
    rule: FillRule,
    rows: BTreeMap<i32, Vec<(i32, i64)>>,
}

/// `cpu`'s raster value of each fill of `fills`, as [`Rows`].
fn raster_rows(cpu: &mut CpuRenderer, fills: &[PreparedFill]) -> Vec<Rows> {
    fills
        .iter()
        .enumerate()
        .map(|(n, f)| {
            let value = cpu.raster_value(RasterId(n as u32)).expect("held");
            let mut rows: BTreeMap<i32, Vec<(i32, i64)>> = BTreeMap::new();
            for (i, j, cover, area) in value.iter() {
                if (cover, area) != (0, 0) {
                    rows.entry(j).or_default().push((i, cover));
                }
            }
            Rows { rule: f.rule, rows }
        })
        .collect()
}

/// The coverage of accumulated value `v` under `rule` (R32, R33).
fn coverage(v: i64, rule: FillRule) -> i64 {
    let v = match rule {
        FillRule::NonZero => v.abs().min(2048),
        FillRule::EvenOdd => {
            let v = v.abs() % 4096;
            if v > 2048 { 4096 - v } else { v }
        }
    };
    (255 * v + 1024) / 2048
}

/// Whether `raster`, placed at (`dx`, `dy`), covers tile (`tx`, `ty`)
/// at tile size `t` fully on a surface of `frame`'s size: in every row of
/// the tile on the surface, no entry in the tile's T columns and a
/// coverage of 255 from the covers left of them.
fn covers_fully(frame: &Frame, raster: &Rows, dx: i32, dy: i32, tx: u32, ty: u32, t: u32) -> bool {
    let size = frame.size;
    let (x0, y0) = (i64::from(tx * t), i64::from(ty * t));
    let y1 = (y0 + i64::from(t)).min(i64::from(size.height));
    let a = x0 - i64::from(dx);
    let b = a + i64::from(t);
    (y0..y1).all(|y| {
        let j = y - i64::from(dy);
        let Some(row) = i32::try_from(j).ok().and_then(|j| raster.rows.get(&j)) else {
            return false;
        };
        if row.iter().any(|&(i, _)| (a..b).contains(&i64::from(i))) {
            return false;
        }
        let carry: i64 = row
            .iter()
            .filter(|&&(i, _)| i64::from(i) < a)
            .map(|&(_, c)| c)
            .sum();
        coverage(64 * carry, raster.rule) == 255
    })
}

/// The first instance of group `g` of `frame`: the lowest index of an
/// instance whose chain contains `g`.
fn first_of(frame: &Frame, g: u32) -> u32 {
    let in_g = |mut h: u32| {
        while h != 0 {
            if h == g {
                return true;
            }
            h = frame.groups[h as usize - 1].parent;
        }
        false
    };
    frame
        .instances
        .iter()
        .position(|i| in_g(i.group))
        .expect("a group on a chain has an instance") as u32
}

/// `Some(k0)` when instance `k` of `frame` is solid in tile (`tx`, `ty`)
/// at tile size `t`, read from the frame and `cpu`'s rasters (see the
/// module's documentation); `k0` is the first instance of the outermost
/// group with a clip on its chain, or `k`.
fn solid_here(frame: &Frame, rows: &[Rows], k: usize, tx: u32, ty: u32, t: u32) -> Option<u32> {
    let ins = &frame.instances[k];
    if ins.opacity != 255 || ins.color.a != 255 {
        return None;
    }
    let size = frame.size;
    let (x0, y0) = (i64::from(tx * t), i64::from(ty * t));
    let x1 = (x0 + i64::from(t)).min(i64::from(size.width));
    let y1 = (y0 + i64::from(t)).min(i64::from(size.height));
    let c = ins.clip;
    if i64::from(c.x0) > x0 || i64::from(c.y0) > y0 || i64::from(c.x1) < x1 || i64::from(c.y1) < y1
    {
        return None;
    }
    if !covers_fully(
        frame,
        &rows[ins.raster.0 as usize],
        ins.dx,
        ins.dy,
        tx,
        ty,
        t,
    ) {
        return None;
    }
    let mut k0 = k as u32;
    let mut g = ins.group;
    while g != 0 {
        let group = &frame.groups[g as usize - 1];
        if group.opacity != 255 {
            return None;
        }
        if let Some(clip) = group.clip {
            let raster = &rows[clip.raster.0 as usize];
            if !covers_fully(frame, raster, clip.dx, clip.dy, tx, ty, t) {
                return None;
            }
            k0 = first_of(frame, g);
        }
        g = group.parent;
    }
    Some(k0)
}

/// The skip as read from the frame, on a render without it: each
/// record's `k0` when its key is solid, and each damaged tile's moved
/// start by its index in D_T's box.
struct Expected {
    k0: Vec<Option<u32>>,
    starts: BTreeMap<usize, u32>,
    total: u64,
}

/// [`Expected`] for the render `p` of `frame`.
fn expected(p: &PackedStaged, frame: &Frame, rows: &[Rows]) -> Expected {
    let t = p.tile.pixels();
    let damage = &p.damage;
    let mut k0 = vec![None; p.placed.keys.len()];
    for &key in &p.sorted {
        let f = p.key.unpack(key);
        let (tx, ty) = (f.tx + damage.tx0, f.ty + damage.ty0);
        if f.slot == SLOT_INSTANCE {
            k0[f.record as usize] = solid_here(frame, rows, f.k as usize, tx, ty, t);
        }
    }
    let mut starts = BTreeMap::new();
    let mut total = 0u64;
    for &word in &damage.tiles {
        let tx = TILE.field("tx").get(word.into()) as u32;
        let ty = TILE.field("ty").get(word.into()) as u32;
        let n = damage.index(tx, ty);
        let unmoved = p.ranges[n];
        let fields = |at: u32| p.key.unpack(p.sorted[at as usize]);
        let last = (unmoved.start..unmoved.end)
            .rev()
            .find_map(|at| k0[fields(at).record as usize].map(|k| (at, k)));
        let start = match last {
            Some((at, k)) => (unmoved.start..=at)
                .find(|&q| fields(q).k == k)
                .unwrap_or_else(|| {
                    panic!("{}: no key of instance {k} in tile ({tx}, {ty})", p.what)
                }),
            None => unmoved.start,
        };
        starts.insert(n, start);
        total += u64::from(start - unmoved.start);
    }
    Expected { k0, starts, total }
}

/// What one render with the skip did, per damaged tile.
struct Checked {
    /// The keys skipped in each damaged tile, by (tx, ty).
    skipped: BTreeMap<(u32, u32), u32>,
    /// Their sum.
    total: u64,
    /// The keys marked solid.
    solid: u64,
}

/// Runs the stages with the skip on `frame` at `tile` and checks them
/// against the reading of the frame and against `cpu` (see the module's
/// documentation).
fn check_frame(
    what: &str,
    fills: &[PreparedFill],
    rows: &[Rows],
    cpu: &mut CpuRenderer,
    frame: &Frame,
    tile: TileSize,
) -> Checked {
    let s = SolidStaged::run(what, fills, frame, tile);
    let p = &s.packed;
    let what = &p.what;
    let t = tile.pixels();
    let words = record_words(t) as usize;
    let damage = &p.damage;
    let e = expected(p, frame, rows);

    // Place: keys and counts unchanged, records marked where solid.
    assert_eq!(s.placed.keys, p.placed.keys, "{what}: keys");
    assert_eq!(s.placed.counts, p.placed.counts, "{what}: counts");
    assert_eq!(
        s.placed.records.len(),
        p.placed.records.len(),
        "{what}: record words"
    );
    for &key in &p.sorted {
        let f = p.key.unpack(key);
        let (tx, ty) = (f.tx + damage.tx0, f.ty + damage.ty0);
        let r = f.record as usize;
        let k0 = e.k0[r];
        let unmarked = &p.placed.records[r * words..(r + 1) * words];
        let view = p.pool.view();
        assert_eq!(
            solid::is_solid(unmarked, &p.tables, &view, tx, ty, tile, p.size),
            k0.is_some(),
            "{what}: is_solid of record {r}, tile ({tx}, {ty})"
        );
        assert_eq!(
            solid::solid_start(unmarked, &p.tables, &view, tx, ty, tile, p.size),
            k0,
            "{what}: solid_start of record {r}, tile ({tx}, {ty})"
        );
        assert_eq!(
            solid::is_marked(&s.placed.records, f.record, tile),
            k0.is_some(),
            "{what}: the mark of record {r}, tile ({tx}, {ty})"
        );
        let mut want = unmarked.to_vec();
        if let Some(k0) = k0 {
            want[1] = RECORD_SOLID | k0;
        }
        assert_eq!(
            &s.placed.records[r * words..(r + 1) * words],
            &want[..],
            "{what}: record {r}, tile ({tx}, {ty})"
        );
    }
    let solid_count = e.k0.iter().filter(|k| k.is_some()).count() as u64;
    assert_eq!(s.solid, solid_count, "{what}: solid keys");
    assert_eq!(
        solid::solid_keys(&s.placed.records, tile),
        solid_count,
        "{what}: solid_keys"
    );

    // Segment: each range starts at the key of its last solid key's k0.
    assert_eq!(s.ranges.len(), p.ranges.len(), "{what}: tile ranges");
    let mut skipped = BTreeMap::new();
    for &word in &damage.tiles {
        let tx = TILE.field("tx").get(word.into()) as u32;
        let ty = TILE.field("ty").get(word.into()) as u32;
        let n = damage.index(tx, ty);
        let unmoved = p.ranges[n];
        let start = e.starts[&n];
        assert_eq!(
            (s.ranges[n].start, s.ranges[n].end),
            (start, unmoved.end),
            "{what}: the range of tile ({tx}, {ty}), {unmoved:?} without the skip"
        );
        skipped.insert((tx, ty), start - unmoved.start);
    }
    for (n, (got, unmoved)) in s.ranges.iter().zip(&p.ranges).enumerate() {
        if unmoved.start == unmoved.end {
            assert_eq!(got, unmoved, "{what}: the empty range {n}");
        }
    }
    let total = e.total;
    assert_eq!(s.skipped, total, "{what}: keys skipped");
    assert_eq!(
        solid::keys_skipped(&p.ranges, &s.ranges),
        total,
        "{what}: keys_skipped"
    );

    // Composite: cpu's pixels.
    assert_eq!(s.counts_out[COUNT_ERROR as usize], 0, "{what}: error word");
    let size = frame.size;
    let mut want = Target::new(size);
    cpu.render(frame, tile, &mut want).expect("cpu render");
    let bytes = want.as_bytes();
    for &word in &damage.tiles {
        let tx = TILE.field("tx").get(word.into()) as u32;
        let ty = TILE.field("ty").get(word.into()) as u32;
        for y in ty * t..((ty + 1) * t).min(size.height) {
            for x in tx * t..((tx + 1) * t).min(size.width) {
                let q = (y * size.width + x) as usize;
                assert_eq!(
                    s.target_out[q].to_le_bytes(),
                    bytes[4 * q..4 * q + 4],
                    "{what}: pixel ({x}, {y}) differs from cpu's"
                );
            }
        }
    }
    Checked {
        skipped,
        total,
        solid: solid_count,
    }
}

/// A sequence's prepared fills in id order, and the raster id of each:
/// fill `n` is `RasterId(n)`.
fn sequence_held(
    sequence: &Sequence,
) -> (
    Vec<PreparedFill>,
    BTreeMap<spinext_testkit::scene::FillId, RasterId>,
) {
    let mut fills = Vec::new();
    let mut ids = BTreeMap::new();
    for (n, (id, fill)) in sequence_fills(sequence).into_iter().enumerate() {
        fills.push(spinext_core::prepare(&fill).expect("a valid fill"));
        ids.insert(id, RasterId(n as u32));
    }
    (fills, ids)
}

/// Each frame of `sequence` with its own damage (frame 0 the whole
/// surface), then its last frame again with the whole surface.
fn sequence_frames(
    sequence: &Sequence,
    ids: &BTreeMap<spinext_testkit::scene::FillId, RasterId>,
) -> Vec<Frame> {
    let mut frames: Vec<Frame> = sequence
        .scenes()
        .enumerate()
        .map(|(k, scene)| {
            let mut f = scene.to_frame(ids).expect("every fill held");
            if k == 0 {
                f.damage = vec![Rect::of_surface(f.size)];
            }
            f
        })
        .collect();
    let mut last = frames.last().expect("a frame").clone();
    last.damage = vec![Rect::of_surface(last.size)];
    frames.push(last);
    frames
}

/// Checks every frame of `sequence` at every tile size, and that the keys
/// skipped never exceed `keys_beneath_opaque` of the same render on
/// `ModelRenderer`; returns the keys skipped and the damaged tiles, over
/// all of them.
fn check_sequence(name: &str, sequence: &Sequence) -> (u64, u64) {
    let (fills, ids) = sequence_held(sequence);
    let mut cpu = cpu_holding(&fills);
    let rows = raster_rows(&mut cpu, &fills);
    let frames = sequence_frames(sequence, &ids);
    let mut m = ModelRenderer::new();
    for (n, f) in fills.iter().enumerate() {
        assert_eq!(m.rasterize(f).expect("model rasterize"), RasterId(n as u32));
    }
    let (mut skipped, mut tiles) = (0, 0);
    for tile in TileSize::ALL {
        for (k, frame) in frames.iter().enumerate() {
            let what = format!("{name}, frame {k}, T{}", tile.pixels());
            let c = check_frame(&what, &fills, &rows, &mut cpu, frame, tile);
            let mut target = Target::new(frame.size);
            m.render(frame, tile, &mut target).expect("model render");
            let beneath = m.keys_beneath_opaque(tile, frame.size);
            assert!(
                c.total <= beneath,
                "{what}: {} keys skipped, {beneath} beneath opaque root keys",
                c.total
            );
            skipped += c.total;
            tiles += c.skipped.len() as u64;
        }
    }
    (skipped, tiles)
}

// ------------------------------------------------------ hand-made frames

/// Each hand-made frame at every tile size, with the whole surface
/// damaged and with a damage of part of it: every check of the module,
/// and the keys skipped in each damaged tile are the case's.
///
/// The cases where the skip must not happen (in some or all tiles):
/// opacity 254; a colour of alpha 254; a clip rectangle cutting the
/// bottom tiles; the opaque fill as a group's clip; a raster covering
/// all of a tile but one pixel; even-odd with winding 2 and non-zero
/// with winding 0 in the upper rows; an entry beyond the surface's right
/// edge; a group of opacity 254; a group whose clip cuts the bottom
/// tiles; a pass-through group nested in a group of opacity 254. Where
/// it must: an opaque instance over the translucent one; a clip
/// rectangle that is the surface; non-zero with winding 2 and even-odd
/// with winding 3; a solid key under an almost opaque one; opaque over
/// opaque (the range starts at the last, both marked); a solid key under
/// a translucent one; a full tile from an open raster's carry alone;
/// tiles partly beyond the surface; on a surface whose partial bottom
/// and right tiles hold rows and columns beyond it, an opaque fill and a
/// group's clip each ending exactly at the bottom edge; a pass-through
/// group without a clip,
/// nested in another, and with a clip covering every tile; nested
/// clipped groups and a clipped group with an earlier instance, where
/// the range starts at the outermost group's clip key. 22 cases skip in
/// some tile and 5 in none.
#[test]
fn hand_made_frames_skip_exactly_where_they_must() {
    let mut must = 0;
    let mut must_not = 0;
    for case in solid_cases() {
        let mut cpu = cpu_holding(&case.fills);
        let rows = raster_rows(&mut cpu, &case.fills);
        let mut skipped_any = false;
        for tile in TileSize::ALL {
            let t = tile.pixels();
            for (d, damage) in [
                vec![Rect::of_surface(case.frame.size)],
                vec![Rect::new(5, 5, 20, 13)],
            ]
            .into_iter()
            .enumerate()
            {
                let mut frame = case.frame.clone();
                frame.damage = damage;
                let what = format!("{}, damage {d}", case.name);
                let c = check_frame(&what, &case.fills, &rows, &mut cpu, &frame, tile);
                assert!(!c.skipped.is_empty(), "{what}: no damaged tile");
                for (&(tx, ty), &n) in &c.skipped {
                    assert_eq!(
                        n,
                        (case.want)(t, tx, ty),
                        "{what}, T{t}: keys skipped in tile ({tx}, {ty})"
                    );
                }
                if case.name.starts_with("opaque over opaque") {
                    assert_eq!(
                        c.solid,
                        2 * c.skipped.len() as u64,
                        "{what}, T{t}: both opaque keys keep their mark"
                    );
                }
                skipped_any |= c.total > 0;
            }
        }
        if skipped_any {
            must += 1;
        } else {
            must_not += 1;
        }
    }
    assert_eq!((must, must_not), (22, 5), "cases with and without a skip");
}

// ------------------------------------------------------------- scenes

/// The per-stage scenes at every tile size and damage list: no instance
/// there is opaque, so nothing is marked or skipped, and every check
/// holds.
#[test]
fn per_stage_scenes_skip_nothing() {
    for scene in scenes() {
        let mut cpu = cpu_holding(&scene.fills);
        let rows = raster_rows(&mut cpu, &scene.fills);
        for tile in TileSize::ALL {
            for (d, damage) in damages().into_iter().enumerate() {
                let mut frame = scene.frame.clone();
                frame.damage = damage;
                let what = format!("{}, damage {d}", scene.name);
                let c = check_frame(&what, &scene.fills, &rows, &mut cpu, &frame, tile);
                assert_eq!((c.total, c.solid), (0, 0), "{what}");
            }
        }
    }
}

/// The generated sequences, half of them with group clips.
#[test]
fn skip_on_the_generated_sequences() {
    for case in generated_cases() {
        check_sequence(&case.name, &case.sequence);
    }
}

/// The multi-app scenes, plain windows: every check, and each scene
/// skips keys.
#[test]
fn skip_on_the_multiapp_scenes() {
    for case in multiapp_cases(None) {
        let (skipped, tiles) = check_sequence(&case.name, &case.sequence);
        assert!(
            skipped > 0,
            "{}: nothing skipped in {tiles} tiles",
            case.name
        );
    }
}

/// The multi-app scenes, rounded windows (clip groups): every check.
#[test]
fn skip_on_the_rounded_multiapp_scenes() {
    for case in rounded_multiapp_cases() {
        check_sequence(&case.name, &case.sequence);
    }
}

/// The multi-app scenes as the timing programs build them (1280 × 800,
/// each granularity, plain and rounded), first frame, T16, whole
/// surface: the keys the frame's reading skips, against the keys, with
/// no function under test. The Glyph scene skips more than a third,
/// plain and rounded.
#[test]
fn timing_scenes_skip_by_the_reading() {
    let tile = TileSize::T16;
    for g in Granularity::ALL {
        for radius in [None, Some(WINDOW_RADIUS)] {
            let mut app = MultiApp::new(Config {
                granularity: g,
                ..Config::default()
            })
            .expect("synthetic glyphs need no font");
            app.set_window_radius(radius);
            let desc = app.scene().0;
            let fills: Vec<PreparedFill> = desc
                .fills
                .values()
                .map(|f| spinext_core::prepare(f).expect("a valid fill"))
                .collect();
            let ids: BTreeMap<FillId, RasterId> = desc
                .fills
                .keys()
                .enumerate()
                .map(|(n, &id)| (id, RasterId(n as u32)))
                .collect();
            let mut frame = desc.to_frame(&ids).expect("every fill held");
            frame.damage = vec![Rect::of_surface(frame.size)];
            assert_eq!((frame.size.width, frame.size.height), (1280, 800));
            let mut cpu = cpu_holding(&fills);
            let rows = raster_rows(&mut cpu, &fills);
            let what = format!("{g:?}, radius {radius:?}");
            let p = PackedStaged::run(&what, &fills, &frame, tile);
            let e = expected(&p, &frame, &rows);
            let keys = p.placed.keys.len() as u64;
            println!(
                "{what}: {} of {keys} keys skipped ({:.3})",
                e.total,
                e.total as f64 / keys as f64
            );
            if g == Granularity::Glyph {
                assert!(3 * e.total > keys, "{what}: {} of {keys}", e.total);
            }
        }
    }
}
