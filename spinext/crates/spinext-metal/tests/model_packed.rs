// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The model of capacity from candidates and packed keys (design/007,
//! "Capacity without a measuring pass", "Keys packed into the
//! bits a frame uses", "Rules every stage obeys"), against design/006's
//! stages run on the same frames.
//!
//! - `FrameKey` packs and unpacks at every field's width boundary,
//!   refuses values and widths that do not fit, and gives each field the
//!   fewest bits that hold its range; its sorted bits are the widths'
//!   sum, its `lo` 64 minus that, its sort passes ⌈bits / 8⌉ (4 on the
//!   Glyph scene at T16 over the whole surface, 3 over 640 × 400).
//! - A fill's bound from its segments holds its raster's entries and
//!   has its `open`; the exact bound is the header's.
//! - On the per-stage scenes (open rows, clipped and nested groups,
//!   partial and empty damage), the generated sequences (with and
//!   without clip groups) and the multi-app scenes (plain and rounded),
//!   at tile sizes 4, 8 and 16, with each step's damage and with the
//!   whole surface: the place items from bounds are design/006's items
//!   with rectangles that hold theirs; the candidates are at least the
//!   exact rectangles' and their per-row counts sum to them; the pass's
//!   key is the narrowest for the box, the instance count and the clip
//!   groups; place on packed keys writes design/006's records and counts
//!   and its keys, each unpacking to the same fields with the tile
//!   counted from the box, never more keys than candidates; the sort
//!   gives the same order; segment the same ranges; composite `cpu`'s
//!   pixels.
//! - Bands chosen from the per-row candidates at a capacity below the
//!   frame's candidates are greedy from the top, cover the box once,
//!   each fit the capacity, and drawn one after another give `cpu`'s
//!   pixels.

mod common;
mod stage_check;

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

use common::{generated_cases, multiapp_cases, rounded_multiapp_cases, sequence_fills};
use spinext_core::layout::{
    COUNT_ERROR, COUNT_TOTAL, FRAME_KEY_MAX_BITS, FRAME_KEY_RECORD_BITS, FrameKey, FrameKeyFields,
    MAX_KEY_CAPACITY, PlaceItem, SLOT_CLIP, SLOT_INSTANCE, TILE, WHO,
};
use spinext_core::{Frame, PreparedFill, RasterId, Rect, Renderer, Target, TileSize};
use spinext_cpu::CpuRenderer;
use spinext_metal::model::band::Band;
use spinext_metal::model::composite::{CompositeInputs, Rgba8};
use spinext_metal::model::packed::{self, RasterBound};
use spinext_metal::model::place::{self, Damage, unpack_key};
use spinext_metal::model::pool::RasterPool;
use spinext_metal::model::{rasterize, sort};
use spinext_testkit::generate::Sequence;
use stage_check::{banded_fills, banded_frames, damages, fill_bounds, scenes};

// ------------------------------------------------------------- helpers

/// The fewest bits that hold every value in 0..n.
fn smallest_width(n: u32) -> u32 {
    (0..=32)
        .find(|&w| u64::from(n) <= 1u64 << w)
        .expect("32 bits hold any u32 count")
}

/// An item's tile count.
fn area(i: &PlaceItem) -> u64 {
    u64::from(i.tx1 - i.tx0) * u64::from(i.ty1 - i.ty0)
}

/// Whether `item` is a clipped group's.
fn is_clip(item: &PlaceItem) -> bool {
    WHO.field("clip").get(item.who.into()) == 1
}

/// `fills` in a raster pool, fill `n` as header `n`, and their bounds.
fn hold(fills: &[PreparedFill]) -> (RasterPool, Vec<RasterBound>) {
    let mut pool = RasterPool::default();
    for (n, f) in fills.iter().enumerate() {
        let (buffers, _) =
            rasterize::rasterize(&rasterize::segments_of(f), rasterize::rule_word(f.rule));
        assert_eq!(pool.add(buffers), n as u32, "header index of fill {n}");
    }
    (pool, fill_bounds(fills))
}

/// A `cpu` holding `fills` as `RasterId(n)`.
fn cpu_holding(fills: &[PreparedFill]) -> CpuRenderer {
    let mut cpu = CpuRenderer::new();
    for (n, f) in fills.iter().enumerate() {
        assert_eq!(cpu.rasterize(f).expect("cpu rasterize"), RasterId(n as u32));
    }
    cpu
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

/// The target buffer's pixels of D_T equal `cpu`'s target's.
#[track_caller]
fn assert_dt_pixels(what: &str, target: &[u32], cpu: &Target, damage: &Damage, tile: TileSize) {
    let size = cpu.size();
    let t = tile.pixels();
    let bytes = cpu.as_bytes();
    for &word in &damage.tiles {
        let tx = TILE.field("tx").get(word.into()) as u32;
        let ty = TILE.field("ty").get(word.into()) as u32;
        for y in ty * t..((ty + 1) * t).min(size.height) {
            for x in tx * t..((tx + 1) * t).min(size.width) {
                let q = (y * size.width + x) as usize;
                assert_eq!(
                    target[q].to_le_bytes(),
                    bytes[4 * q..4 * q + 4],
                    "{what}: pixel ({x}, {y}) differs from cpu's"
                );
            }
        }
    }
}

/// `key`'s widths are the fewest that hold a box of `rows` × `columns`
/// tiles, `instances` instances and a slot exactly when `clip`; its
/// sorted bits, `lo` and sort passes follow from them.
#[track_caller]
fn assert_narrowest(
    what: &str,
    key: FrameKey,
    rows: u32,
    columns: u32,
    instances: u32,
    clip: bool,
) {
    assert_eq!(
        (
            key.row_bits,
            key.column_bits,
            key.instance_bits,
            key.slot_bits
        ),
        (
            smallest_width(rows),
            smallest_width(columns),
            smallest_width(instances),
            u32::from(clip)
        ),
        "{what}: widths for {rows} rows, {columns} columns, {instances} instances, clip {clip}"
    );
    let sum = key.row_bits + key.column_bits + key.instance_bits + key.slot_bits;
    assert_eq!(key.sorted_bits(), sum, "{what}: sorted bits");
    assert_eq!(key.lo(), 64 - sum, "{what}: lo");
    assert_eq!(key.sort_passes(), sum.div_ceil(8), "{what}: sort passes");
    assert_eq!(
        key.tile_lo(),
        64 - key.row_bits - key.column_bits,
        "{what}: the tile's lowest bit"
    );
}

/// What one frame's packed pass gave, for the caller's pixel checks.
struct PackedRun {
    damage: Damage,
}

/// Runs design/006's stages and the packed stages on `frame` at `tile`
/// and checks the packed stages against them (see the module's
/// documentation); composite writes into `target`.
fn check_frame(
    what: &str,
    pool: &RasterPool,
    bounds: &[RasterBound],
    frame: &Frame,
    tile: TileSize,
    target: &mut [u32],
) -> PackedRun {
    let size = frame.size;
    let view = pool.view();
    let tables = place::frame_tables(frame, |id| id.0);
    let damage = Damage::of(&frame.damage, tile, size);
    let instances = tables.instances.len() as u32;

    // design/006's stages, from the headers.
    let exact_items = place::place_items(&tables, view.headers, &damage, tile, size);
    let exact = place::place(
        &exact_items,
        &tables,
        &view,
        &damage,
        tile,
        MAX_KEY_CAPACITY,
    );
    let total = exact.counts[COUNT_TOTAL as usize];
    assert_eq!(
        total as usize,
        exact.keys.len(),
        "{what}: design/006's pass fits"
    );
    let exact_sorted = sort::sort_keys(&exact.keys);
    let exact_ranges = sort::segment(&exact_sorted, &damage, total);

    // The items from the bounds.
    let items = packed::place_items_from_bounds(&tables, bounds, &damage, tile, size);
    assert_eq!(items.len(), exact_items.len(), "{what}: place items");
    let mut prefix = 0u64;
    for (n, (a, e)) in items.iter().zip(&exact_items).enumerate() {
        let what = format!("{what}, item {n}");
        assert_eq!((a.who, a.header, a.k), (e.who, e.header, e.k), "{what}");
        assert_eq!(u64::from(a.prefix), prefix, "{what}: prefix");
        prefix += area(a);
        if area(a) > 0 {
            assert!(
                a.tx0 >= damage.tx0
                    && a.tx1 <= damage.tx1
                    && a.ty0 >= damage.ty0
                    && a.ty1 <= damage.ty1,
                "{what}: {a:?} outside the box of {damage:?}"
            );
        }
        if area(e) > 0 {
            assert!(
                a.tx0 <= e.tx0 && a.ty0 <= e.ty0 && a.tx1 >= e.tx1 && a.ty1 >= e.ty1,
                "{what}: {a:?} does not hold design/006's {e:?}"
            );
        }
    }
    let candidates = packed::candidates(&items);
    assert_eq!(candidates, prefix, "{what}: candidates");
    let exact_candidates: u64 = exact_items.iter().map(area).sum();
    assert!(
        candidates >= exact_candidates,
        "{what}: {candidates} candidates from bounds, {exact_candidates} from the headers"
    );
    let per_row = packed::candidates_per_row(&items, &damage);
    let want_rows: Vec<u64> = (damage.ty0..damage.ty1)
        .map(|ty| {
            items
                .iter()
                .filter(|i| (i.ty0..i.ty1).contains(&ty))
                .map(|i| u64::from(i.tx1 - i.tx0))
                .sum()
        })
        .collect();
    assert_eq!(per_row, want_rows, "{what}: candidates per tile row");
    assert_eq!(per_row.iter().sum::<u64>(), candidates, "{what}: rows' sum");
    assert_eq!(
        packed::band_candidates(&items, Band::of(&damage)),
        candidates,
        "{what}: the box's candidates"
    );
    assert_eq!(
        packed::key_capacity(candidates, MAX_KEY_CAPACITY),
        Some(candidates as u32),
        "{what}: the capacity"
    );

    // The key.
    let clip = items.iter().any(is_clip);
    assert_eq!(packed::has_clip_items(&items), clip, "{what}: clip items");
    let key = packed::frame_key(&tables, &items, &damage);
    assert_eq!(
        key,
        FrameKey::for_frame(damage.height(), damage.width(), instances, clip),
        "{what}: the pass's key"
    );
    assert_narrowest(what, key, damage.height(), damage.width(), instances, clip);

    // Place.
    let placed = packed::place_packed(&items, &tables, &view, &damage, tile, key);
    assert!(
        placed.keys.len() as u64 <= candidates,
        "{what}: {} keys from {candidates} candidates",
        placed.keys.len()
    );
    assert_eq!(placed.counts, exact.counts, "{what}: counts");
    assert_eq!(placed.keys.len(), exact.keys.len(), "{what}: key count");
    assert!(
        placed.records == exact.records,
        "{what}: records differ from design/006's"
    );
    let below_lo = 1u64.checked_shl(key.lo()).map_or(u64::MAX, |b| b - 1);
    let unused = below_lo & !((1u64 << FRAME_KEY_RECORD_BITS) - 1);
    let as_exact = |k: u64| {
        let f = key.unpack(k);
        (f.ty + damage.ty0, f.tx + damage.tx0, f.k, f.slot, f.record)
    };
    for (n, (&p, &e)) in placed.keys.iter().zip(&exact.keys).enumerate() {
        let x = unpack_key(e);
        assert_eq!(
            as_exact(p),
            (x.ty, x.tx, x.k, x.slot, x.record),
            "{what}: key {n} {p:#018x} against design/006's {e:#018x}"
        );
        assert_eq!(key.pack(key.unpack(p)), p, "{what}: key {n} round trip");
        assert_eq!(
            p & unused,
            0,
            "{what}: key {n} has bits between record and lo"
        );
    }

    // Sort.
    let sorted = packed::sort_packed(&placed.keys, key);
    let mut want = placed.keys.clone();
    if key.sorted_bits() > 0 {
        spinext_sort::sort_reference(&mut want, key.lo());
    }
    assert_eq!(sorted, want, "{what}: sort on bits lo to 63");
    for (n, (&s, &e)) in sorted.iter().zip(&exact_sorted).enumerate() {
        let x = unpack_key(e);
        assert_eq!(
            as_exact(s),
            (x.ty, x.tx, x.k, x.slot, x.record),
            "{what}: sorted key {n} out of design/006's order"
        );
    }

    // Segment.
    let ranges = packed::segment_packed(&sorted, &damage, key);
    assert_eq!(ranges, exact_ranges, "{what}: tile ranges");

    // Composite.
    let mut counts = placed.counts.clone();
    packed::composite_packed::<Rgba8>(
        &CompositeInputs {
            tile,
            size,
            background: tables.background,
            sorted_keys: &sorted,
            tile_ranges: &ranges,
            records: &placed.records,
            pool: view,
            instances: &tables.instances,
            groups: &tables.groups,
            damage: &damage,
        },
        key,
        target,
        &mut counts,
    );
    assert_eq!(counts[COUNT_ERROR as usize], 0, "{what}: error word");
    PackedRun { damage }
}

/// Draws `frame` in bands at a capacity below its candidates (the most
/// items one tile meets, or a quarter of the candidates, whichever is
/// more), checking the bands, and returns false when the frame's
/// candidates fit that capacity (no bands). Composite writes into
/// `target`.
fn check_bands(
    what: &str,
    pool: &RasterPool,
    bounds: &[RasterBound],
    frame: &Frame,
    tile: TileSize,
    target: &mut [u32],
) -> bool {
    let size = frame.size;
    let view = pool.view();
    let tables = place::frame_tables(frame, |id| id.0);
    let damage = Damage::of(&frame.damage, tile, size);
    let items = packed::place_items_from_bounds(&tables, bounds, &damage, tile, size);
    let candidates = packed::candidates(&items);
    let whole = Band::of(&damage);
    let (w, h) = (whole.width() as usize, whole.height() as usize);
    let mut per_tile = vec![0u64; w * h];
    for i in &items {
        for ty in i.ty0..i.ty1 {
            for tx in i.tx0..i.tx1 {
                per_tile[(ty - whole.ty0) as usize * w + (tx - whole.tx0) as usize] += 1;
            }
        }
    }
    let largest = per_tile.iter().copied().max().unwrap_or(0);
    let capacity = largest.max(candidates.div_ceil(4)).max(1) as u32;
    if candidates <= u64::from(capacity) {
        return false;
    }
    let what = format!("{what}, capacity {capacity} of {candidates} candidates");
    assert_eq!(packed::key_capacity(candidates, capacity), None, "{what}");
    let bands = packed::candidate_bands(&items, &damage, capacity);
    assert!(bands.len() > 1, "{what}: {bands:?}");

    // Each band in the box, fitting, in order, covering every tile once.
    let per_row = packed::candidates_per_row(&items, &damage);
    let mut covered = vec![0u32; w * h];
    for (n, b) in bands.iter().enumerate() {
        assert!(
            b.tx0 >= whole.tx0
                && b.tx1 <= whole.tx1
                && b.ty0 >= whole.ty0
                && b.ty1 <= whole.ty1
                && b.tx0 < b.tx1
                && b.ty0 < b.ty1,
            "{what}: band {n} {b:?} not a non-empty part of {whole:?}"
        );
        let mut inside = 0u64;
        for ty in b.ty0..b.ty1 {
            for tx in b.tx0..b.tx1 {
                let at = (ty - whole.ty0) as usize * w + (tx - whole.tx0) as usize;
                covered[at] += 1;
                inside += per_tile[at];
            }
        }
        assert_eq!(
            packed::band_candidates(&items, *b),
            inside,
            "{what}: band {n}'s candidates"
        );
        assert!(
            inside <= u64::from(capacity),
            "{what}: band {n} {b:?} holds {inside}"
        );
        if n > 0 {
            let a = bands[n - 1];
            assert!(
                (a.ty0, a.tx0) < (b.ty0, b.tx0),
                "{what}: band {n} {b:?} not after {a:?}"
            );
        }
        // Whole rows are grouped greedily: the next row did not fit.
        if b.tx0 == whole.tx0 && b.tx1 == whole.tx1 && b.ty1 < whole.ty1 {
            let rows: u64 = per_row[(b.ty0 - whole.ty0) as usize..(b.ty1 - whole.ty0) as usize]
                .iter()
                .sum();
            assert!(
                rows + per_row[(b.ty1 - whole.ty0) as usize] > u64::from(capacity),
                "{what}: band {n} {b:?} stops before a row that fits"
            );
        }
    }
    assert!(
        covered.iter().all(|&c| c == 1),
        "{what}: bands do not cover the box once"
    );

    // Each band's pass.
    for b in &bands {
        let bd = damage.band(*b);
        if bd.tiles.is_empty() {
            continue;
        }
        let what = format!("{what}, band {b:?}");
        let band_items = packed::place_items_from_bounds(&tables, bounds, &bd, tile, size);
        let c = packed::candidates(&band_items);
        assert!(
            c <= u64::from(capacity),
            "{what}: {c} candidates in its pass"
        );
        let key = packed::frame_key(&tables, &band_items, &bd);
        let placed = packed::place_packed(&band_items, &tables, &view, &bd, tile, key);
        assert!(
            placed.keys.len() as u64 <= c,
            "{what}: keys over candidates"
        );
        let sorted = packed::sort_packed(&placed.keys, key);
        let ranges = packed::segment_packed(&sorted, &bd, key);
        let mut counts = placed.counts.clone();
        packed::composite_packed::<Rgba8>(
            &CompositeInputs {
                tile,
                size,
                background: tables.background,
                sorted_keys: &sorted,
                tile_ranges: &ranges,
                records: &placed.records,
                pool: view,
                instances: &tables.instances,
                groups: &tables.groups,
                damage: &bd,
            },
            key,
            target,
            &mut counts,
        );
        assert_eq!(counts[COUNT_ERROR as usize], 0, "{what}: error word");
    }
    true
}

/// [`check_frame`] on every frame of `sequence` at every tile size, the
/// target carried from frame to frame beside `cpu`'s.
fn check_sequence(name: &str, sequence: &Sequence) {
    let (fills, ids) = sequence_held(sequence);
    let (pool, bounds) = hold(&fills);
    let frames = sequence_frames(sequence, &ids);
    for tile in TileSize::ALL {
        let size = frames[0].size;
        let mut cpu = cpu_holding(&fills);
        let mut cpu_target = Target::new(size);
        let mut target = vec![0u32; size.width as usize * size.height as usize];
        for (k, frame) in frames.iter().enumerate() {
            let what = format!("{name}, T{}, frame {k}", tile.pixels());
            let run = check_frame(&what, &pool, &bounds, frame, tile, &mut target);
            cpu.render(frame, tile, &mut cpu_target)
                .expect("cpu render");
            assert_dt_pixels(&what, &target, &cpu_target, &run.damage, tile);
        }
    }
}

// --------------------------------------------------------------- keys

/// Every field packs and unpacks at widths 0, 1 and its most, with
/// values 0 and the largest that fits; the record index takes 21 bits
/// at every width; a value one past its width, a clip slot at slot
/// width 0, and a width past `KEY`'s are refused.
#[test]
fn frame_key_packs_at_width_boundaries() {
    // Called outside `catch_unwind`, so that an unimplemented key fails
    // here and not as a refusal.
    let zero = FrameKey::new(0, 0, 0, 0);
    assert_eq!(
        (zero.sorted_bits(), zero.lo(), zero.sort_passes()),
        (0, 64, 0)
    );
    let record = (1u32 << FRAME_KEY_RECORD_BITS) - 1;
    let only_record = FrameKeyFields {
        ty: 0,
        tx: 0,
        k: 0,
        slot: SLOT_INSTANCE,
        record,
    };
    assert_eq!(zero.pack(only_record), u64::from(record));
    assert_eq!(zero.unpack(u64::from(record)), only_record);

    let most = [11, 11, 20, 1];
    for field in 0..4 {
        for width in [0, 1, most[field]] {
            let mut widths = [0u32; 4];
            widths[field] = width;
            let key = FrameKey::new(widths[0], widths[1], widths[2], widths[3]);
            let largest = if width == 0 { 0 } else { (1u32 << width) - 1 };
            for value in [0, largest] {
                let mut f = FrameKeyFields {
                    ty: 0,
                    tx: 0,
                    k: 0,
                    slot: SLOT_INSTANCE,
                    record: 5,
                };
                match field {
                    0 => f.ty = value,
                    1 => f.tx = value,
                    2 => f.k = value,
                    _ => f.slot = if value == 0 { SLOT_CLIP } else { SLOT_INSTANCE },
                }
                if field == 3 && width == 0 {
                    f.slot = SLOT_INSTANCE;
                }
                let what = format!("field {field} at width {width}, value {value}");
                let packed = key.pack(f);
                assert_eq!(key.unpack(packed), f, "{what}");
                assert_eq!(
                    packed.checked_shr(key.lo()).unwrap_or(0),
                    if field == 3 {
                        u64::from(f.slot) * u64::from(width)
                    } else {
                        u64::from(value)
                    },
                    "{what}: the field sits at the top"
                );
            }
            if width > 0 && field < 3 {
                let mut f = FrameKeyFields {
                    slot: SLOT_INSTANCE,
                    ..FrameKeyFields::default()
                };
                let over = if width == 32 { u32::MAX } else { 1u32 << width };
                match field {
                    0 => f.ty = over,
                    1 => f.tx = over,
                    _ => f.k = over,
                }
                assert!(
                    catch_unwind(AssertUnwindSafe(|| key.pack(f))).is_err(),
                    "field {field} at width {width}: {over} packed"
                );
            }
        }
        let mut over = most;
        over[field] += 1;
        assert!(
            catch_unwind(|| FrameKey::new(over[0], over[1], over[2], over[3])).is_err(),
            "widths {over:?} accepted"
        );
    }
    let full = FrameKey::new(11, 11, 20, 1);
    assert_eq!((full.sorted_bits(), full.lo()), (FRAME_KEY_MAX_BITS, 21));
    let f = FrameKeyFields {
        ty: 2047,
        tx: 2047,
        k: (1 << 20) - 1,
        slot: SLOT_INSTANCE,
        record,
    };
    assert_eq!(full.pack(f), u64::MAX, "every field at its largest");
    assert_eq!(full.unpack(u64::MAX), f);
    let no_slot = FrameKey::new(3, 3, 3, 0);
    let clip = FrameKeyFields {
        slot: SLOT_CLIP,
        ..FrameKeyFields::default()
    };
    assert!(
        catch_unwind(|| no_slot.pack(clip)).is_err(),
        "a clip key packed without a slot bit"
    );
    let record_over = FrameKeyFields {
        slot: SLOT_INSTANCE,
        record: 1 << FRAME_KEY_RECORD_BITS,
        ..FrameKeyFields::default()
    };
    assert!(
        catch_unwind(|| full.pack(record_over)).is_err(),
        "a record index of 2^21 packed"
    );
}

/// Packed keys sort as `KEY`s do: in (ty, tx, k, slot) order, at every
/// split of the widths.
#[test]
fn frame_keys_sort_in_key_order() {
    let key = FrameKey::new(3, 4, 5, 1);
    // A fixed linear congruential sequence of fields that fit.
    let mut x = 0x1234_5678_9abc_def0u64;
    let mut next = |m: u32| {
        x = x
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((x >> 33) % u64::from(m)) as u32
    };
    let fields: Vec<FrameKeyFields> = (0..500u32)
        .map(|r| FrameKeyFields {
            ty: next(8),
            tx: next(16),
            k: next(32),
            slot: next(2),
            record: r,
        })
        .collect();
    let mut packed: Vec<u64> = fields.iter().map(|&f| key.pack(f)).collect();
    spinext_sort::sort_reference(&mut packed, key.lo());
    let mut want = fields.clone();
    want.sort_by_key(|f| (f.ty, f.tx, f.k, f.slot));
    let got: Vec<FrameKeyFields> = packed.iter().map(|&p| key.unpack(p)).collect();
    assert_eq!(got, want, "a stable sort on bits lo to 63");
}

/// The narrowest widths, from box sizes, instance counts and the clip
/// flag at and around powers of two; the design's figures for the Glyph
/// scene at T16 (50 × 80 tiles, or 26 × 40 for the 640 × 400 damage, of
/// 2,223 instances).
#[test]
fn frame_key_widths_are_the_smallest_that_fit() {
    let counts = [
        0u32, 1, 2, 3, 4, 5, 7, 8, 9, 50, 80, 1023, 1024, 1025, 2047, 2048,
    ];
    for &rows in &counts {
        for &columns in &counts {
            for &instances in &[0u32, 1, 2, 2223, 4096, 4097, 1 << 20] {
                for clip in [false, true] {
                    let key = FrameKey::for_frame(rows, columns, instances, clip);
                    let what =
                        format!("{rows} × {columns} tiles, {instances} instances, clip {clip}");
                    assert_narrowest(&what, key, rows, columns, instances, clip);
                }
            }
        }
    }
    let whole = FrameKey::for_frame(50, 80, 2223, true);
    assert_eq!(
        (whole.sorted_bits(), whole.sort_passes()),
        (26, 4),
        "Glyph, T16, whole"
    );
    let window = FrameKey::for_frame(26, 40, 2223, true);
    assert_eq!(
        (window.sorted_bits(), window.sort_passes()),
        (24, 3),
        "Glyph, T16, 640 × 400"
    );
    let plain = FrameKey::for_frame(50, 80, 2223, false);
    assert_eq!(plain.sort_passes(), 4, "Glyph, T16, whole, no clip groups");
    assert_eq!(FrameKey::for_frame(26, 40, 2223, false).sort_passes(), 3);
}

/// The capacity is the candidate count while it fits the maximum.
#[test]
fn key_capacity_is_the_candidate_count() {
    assert_eq!(packed::key_capacity(0, MAX_KEY_CAPACITY), Some(0));
    assert_eq!(packed::key_capacity(37, MAX_KEY_CAPACITY), Some(37));
    let max = u64::from(MAX_KEY_CAPACITY);
    assert_eq!(
        packed::key_capacity(max, MAX_KEY_CAPACITY),
        Some(MAX_KEY_CAPACITY)
    );
    assert_eq!(packed::key_capacity(max + 1, MAX_KEY_CAPACITY), None);
    assert_eq!(packed::key_capacity(5, 4), None);
    assert_eq!(packed::key_capacity(4, 4), Some(4));
    assert_eq!(packed::key_capacity(u64::MAX, MAX_KEY_CAPACITY), None);
}

/// Place items for a whole-surface damage whose candidates exceed
/// u32: 1025 instances of one 8192 × 8192 raster at T4 over an 8192 ×
/// 8192 surface, 1025 · 2^22 candidates in all, build without
/// overflowing the running prefix (in a debug build too), and each
/// item's prefix is exact while it fits in u32.
///
/// Mutation checked: the running prefix back to `u32` with `+=` fails
/// this test in a debug build (an add overflow panic).
#[test]
fn place_items_from_bounds_past_u32_candidates() {
    let size = spinext_core::SurfaceSize::new(8192, 8192);
    let mut frame = Frame::new(size, spinext_core::Color::TRANSPARENT);
    let instance = spinext_core::Instance {
        raster: RasterId(0),
        dx: 0,
        dy: 0,
        color: spinext_core::Color::TRANSPARENT,
        opacity: 255,
        clip: Rect::of_surface(size),
        group: 0,
    };
    frame.instances = vec![instance; 1025];
    let tables = place::frame_tables(&frame, |_| 0);
    let bounds = [RasterBound {
        row0: 0,
        column0: 0,
        rows: 8192,
        columns: 8192,
        open: false,
    }];
    let damage = Damage::of(&frame.damage, TileSize::T4, size);
    let items = packed::place_items_from_bounds(&tables, &bounds, &damage, TileSize::T4, size);
    assert_eq!(items.len(), 1025);
    assert_eq!(packed::candidates(&items), 1025 << 22);
    assert_eq!(items[1023].prefix, 1023 << 22);
}

/// An item whose prefix is past u32 has the saturated prefix: in the
/// frame of `place_items_from_bounds_past_u32_candidates`, the last
/// item's true prefix is 1024 · 2^22 = 2^32, and its prefix is
/// `u32::MAX`.
///
/// Mutation checked: in `place_items_from_bounds()`,
/// `u32::try_from(prefix).unwrap_or(0)` fails this test in debug and in
/// release; the running prefix back to `u32` with `+=` fails it in
/// debug (an add overflow panic) and in release (the prefix wraps to 0).
#[test]
fn place_items_from_bounds_saturates_the_prefix() {
    let size = spinext_core::SurfaceSize::new(8192, 8192);
    let mut frame = Frame::new(size, spinext_core::Color::TRANSPARENT);
    let instance = spinext_core::Instance {
        raster: RasterId(0),
        dx: 0,
        dy: 0,
        color: spinext_core::Color::TRANSPARENT,
        opacity: 255,
        clip: Rect::of_surface(size),
        group: 0,
    };
    frame.instances = vec![instance; 1025];
    let tables = place::frame_tables(&frame, |_| 0);
    let bounds = [RasterBound {
        row0: 0,
        column0: 0,
        rows: 8192,
        columns: 8192,
        open: false,
    }];
    let damage = Damage::of(&frame.damage, TileSize::T4, size);
    let items = packed::place_items_from_bounds(&tables, &bounds, &damage, TileSize::T4, size);
    assert_eq!(items.len(), 1025);
    assert_eq!(items[1024].prefix, u32::MAX);
}

// ------------------------------------------------------------- bounds

/// A fill's bound from its segments holds its raster's rows and entry
/// columns and has its `open`; the bound from its header is exact.
#[test]
fn bounds_hold_the_rasters() {
    let mut sets: Vec<(String, Vec<PreparedFill>)> = scenes()
        .into_iter()
        .map(|s| (s.name.to_string(), s.fills))
        .collect();
    sets.push(("banded".into(), banded_fills()));
    for case in generated_cases()
        .into_iter()
        .chain(multiapp_cases(None))
        .chain(rounded_multiapp_cases())
    {
        sets.push((case.name.clone(), sequence_held(&case.sequence).0));
    }
    let mut open = 0;
    for (name, fills) in &sets {
        for (n, f) in fills.iter().enumerate() {
            let what = format!("{name}, fill {n}");
            let segments = rasterize::segments_of(f);
            let (raster, _) = rasterize::rasterize(&segments, rasterize::rule_word(f.rule));
            let h = raster.header;
            let b = RasterBound::of_segments(&segments);
            assert_eq!(b.open, h.open == 1, "{what}: open");
            open += usize::from(b.open);
            if h.rows > 0 {
                assert!(
                    b.row0 <= h.j0
                        && i64::from(b.row0) + i64::from(b.rows)
                            >= i64::from(h.j0) + i64::from(h.rows)
                        && b.column0 <= h.i0
                        && i64::from(b.column0) + i64::from(b.columns) > i64::from(h.i1),
                    "{what}: bound {b:?} does not hold header {h:?}"
                );
            }
            let exact = RasterBound::of_header(&h);
            let columns = if h.rows == 0 {
                0
            } else {
                (h.i1 - h.i0 + 1) as u32
            };
            assert_eq!(
                (exact.row0, exact.rows, exact.open),
                (h.j0, h.rows, h.open == 1),
                "{what}: exact rows"
            );
            if h.rows > 0 {
                assert_eq!(
                    (exact.column0, exact.columns),
                    (h.i0, columns),
                    "{what}: exact columns"
                );
            } else {
                assert_eq!(exact.columns, 0, "{what}: exact columns");
            }
        }
    }
    assert!(open > 0, "no open fill among the sets");
}

// ------------------------------------------------------------- stages

/// The per-stage scenes at every tile size and damage list.
#[test]
fn packed_stages_on_the_per_stage_scenes() {
    for scene in scenes() {
        let (pool, bounds) = hold(&scene.fills);
        for tile in TileSize::ALL {
            for (d, damage) in damages().into_iter().enumerate() {
                let what = format!("{}, T{}, damage {d}", scene.name, tile.pixels());
                let mut frame = scene.frame.clone();
                frame.damage = damage;
                let size = frame.size;
                let mut target = vec![0u32; size.width as usize * size.height as usize];
                let run = check_frame(&what, &pool, &bounds, &frame, tile, &mut target);
                let mut cpu = cpu_holding(&scene.fills);
                let mut cpu_target = Target::new(size);
                cpu.render(&frame, tile, &mut cpu_target)
                    .expect("cpu render");
                assert_dt_pixels(&what, &target, &cpu_target, &run.damage, tile);
            }
        }
    }
}

/// The generated sequences, half of them with group clips.
#[test]
fn packed_stages_on_the_generated_sequences() {
    for case in generated_cases() {
        check_sequence(&case.name, &case.sequence);
    }
}

/// The multi-app scenes, plain windows.
#[test]
fn packed_stages_on_the_multiapp_scenes() {
    for case in multiapp_cases(None) {
        check_sequence(&case.name, &case.sequence);
    }
}

/// The multi-app scenes, rounded windows (clip groups).
#[test]
fn packed_stages_on_the_rounded_multiapp_scenes() {
    for case in rounded_multiapp_cases() {
        check_sequence(&case.name, &case.sequence);
    }
}

// -------------------------------------------------------------- bands

/// Bands from the per-row candidates fit the capacity and give `cpu`'s
/// pixels: the per-stage scenes, the banded frames, every frame of the
/// generated sequences and the multi-app scenes' first frames, at every
/// tile size.
#[test]
fn bands_fit_the_capacity_and_give_cpus_pixels() {
    let mut banded = 0;
    let mut run = |what: &str, fills: &[PreparedFill], frames: &[Frame]| {
        let (pool, bounds) = hold(fills);
        for tile in TileSize::ALL {
            let size = frames[0].size;
            let mut cpu = cpu_holding(fills);
            let mut cpu_target = Target::new(size);
            let mut target = vec![0u32; size.width as usize * size.height as usize];
            for (k, frame) in frames.iter().enumerate() {
                let what = format!("{what}, T{}, frame {k}", tile.pixels());
                cpu.render(frame, tile, &mut cpu_target)
                    .expect("cpu render");
                let damage = Damage::of(&frame.damage, tile, size);
                if !check_bands(&what, &pool, &bounds, frame, tile, &mut target) {
                    // Drawn in one pass instead, so that the carried
                    // target stays comparable.
                    check_frame(&what, &pool, &bounds, frame, tile, &mut target);
                } else {
                    banded += 1;
                }
                assert_dt_pixels(&what, &target, &cpu_target, &damage, tile);
            }
        }
    };
    for scene in scenes() {
        for (d, damage) in damages().into_iter().enumerate() {
            let mut frame = scene.frame.clone();
            frame.damage = damage;
            run(
                &format!("{}, damage {d}", scene.name),
                &scene.fills,
                &[frame],
            );
        }
    }
    for damage in [
        stage_check::BandedDamage::Full,
        stage_check::BandedDamage::Part,
    ] {
        run(
            &format!("banded {damage:?}"),
            &banded_fills(),
            &banded_frames(damage),
        );
    }
    for case in generated_cases() {
        let (fills, ids) = sequence_held(&case.sequence);
        run(&case.name, &fills, &sequence_frames(&case.sequence, &ids));
    }
    for case in multiapp_cases(None)
        .into_iter()
        .chain(rounded_multiapp_cases())
    {
        let (fills, ids) = sequence_held(&case.sequence);
        let first = sequence_frames(&case.sequence, &ids).remove(0);
        run(&case.name, &fills, &[first]);
    }
    assert!(banded > 0, "no frame was drawn in bands");
}
