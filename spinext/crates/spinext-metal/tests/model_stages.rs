// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The staged model's stage outputs against invariants stated from
//! design/006 ("Layouts: one source", stages 1 to 4, "Clips, groups and
//! the tile stack") and SPEC, on small hand-built scenes (clipped and
//! nested groups, open rows, partial and empty damage) and on the
//! generated sequences, at tile sizes 4, 8 and 16.
//!
//! After a rasterize, the entry list is row-major, each entry's `prefix`
//! is its row's running cover sum, the row table and header agree with
//! it, and its entries are `cpu`'s raster value. After a render:
//!
//! - the counts buffer's total is the number of keys, its error word is
//!   0 and its row words count the keys of each tile row of the box;
//! - every key decodes to a damaged tile, a layer (k, slot) and a record
//!   index below the key count, no record used twice; the record names
//!   the instance (slot 1, k its index) or the clipped group (slot 0, k
//!   its first instance) and has the edge bit exactly when a row has an
//!   entry in the tile;
//! - each record row's `n` and `carry` are the entries of that raster
//!   row inside the tile and the covers left of it, and `first` points at
//!   the first of them in the pool;
//! - the keys are exactly the expected ones: one per place item and
//!   damaged tile that meets the item's clip rectangle and the surface,
//!   where some row of the tile has an entry or a nonzero carry (open
//!   rows included);
//! - the place items are every instance in index order, each clipped
//!   group with instances just before its first instance, clipped
//!   groups tied on it in group order, with exclusive prefixes of their tile
//!   rectangles, and each key lies in its item's rectangle;
//! - the sorted keys are a stable sort of the keys on bits 21 to 63;
//! - the tile ranges are exactly the runs of equal tile in the sorted
//!   keys, and empty for the box's other tiles;
//! - in each tile a group's clip key comes before every key of an
//!   instance in its subtree, and clip keys tied on k come outermost
//!   first;
//! - the target buffer's pixels of D_T are the caller's, which are
//!   `cpu`'s.
//!
//! `expected_keys` computes the expected key set from `cpu`'s raster
//! values. `expected_keys_match_cpu_counters` shows it agrees with `cpu`'s
//! counters on the closed scenes, so that a failure of
//! `scene_stages_hold` or `generated_stages_hold` is the model's.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::{
    Step, clipped_groups_have_instances, first_instance, generated_cases, play_beside,
    render_beside,
};
use spinext_core::layout::{
    COUNT_ERROR, COUNT_ROWS, COUNT_TOTAL, KEY, KEY_SORT_LO, RULE_EVEN_ODD, RULE_NON_ZERO,
    SLOT_CLIP, SLOT_INSTANCE, WHO, record_words,
};
use spinext_core::{
    Color, FillRule, Frame, Group, GroupClip, Instance, PreparedFill, RasterId, RasterValue, Rect,
    Renderer, Segment, SurfaceSize, TileSize, grow_damage,
};
use spinext_cpu::CpuRenderer;
use spinext_metal::model::ModelRenderer;

// ------------------------------------------------------------ reference

/// A raster value by row: each row's entries as (i, cover, prefix) in
/// ascending i, `prefix` the running cover sum.
struct Rows(BTreeMap<i32, Vec<(i32, i64, i64)>>);

impl Rows {
    fn of(value: &RasterValue) -> Self {
        let mut rows: BTreeMap<i32, Vec<(i32, i64, i64)>> = BTreeMap::new();
        for (i, j, cover, _) in value.iter() {
            let row = rows.entry(j).or_default();
            let prefix = row.last().map_or(0, |e| e.2) + cover;
            row.push((i, cover, prefix));
        }
        Self(rows)
    }

    fn row(&self, j: i32) -> &[(i32, i64, i64)] {
        self.0.get(&j).map_or(&[], Vec::as_slice)
    }

    /// In row `j`, for columns [c0, c1): the index in the row of the first
    /// entry at or right of c0, the number of entries in the columns, and
    /// the covers left of c0.
    fn cell(&self, j: i32, c0: i32, c1: i32) -> (usize, u32, i64) {
        let row = self.row(j);
        let first = row.partition_point(|e| e.0 < c0);
        let end = row.partition_point(|e| e.0 < c1);
        let carry = if first > 0 { row[first - 1].2 } else { 0 };
        (first, (end - first) as u32, carry)
    }
}

/// A key as the tests compare it: tile, layer and the record's `who`
/// (with its edge bit).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Placed {
    ty: u32,
    tx: u32,
    k: u32,
    slot: u32,
    who: u32,
}

/// D_T as whole tiles (ty, tx), and its box (tx0, ty0, tx1, ty1),
/// all-zero when D_T is empty.
struct Damage {
    tiles: BTreeSet<(u32, u32)>,
    bx: (u32, u32, u32, u32),
}

impl Damage {
    fn of(frame: &Frame, tile: TileSize) -> Self {
        let t = tile.pixels() as i32;
        let mut tiles = BTreeSet::new();
        for r in grow_damage(&frame.damage, tile, frame.size) {
            for ty in r.y0 / t..(r.y1 + t - 1) / t {
                for tx in r.x0 / t..(r.x1 + t - 1) / t {
                    tiles.insert((ty as u32, tx as u32));
                }
            }
        }
        let bx = if tiles.is_empty() {
            (0, 0, 0, 0)
        } else {
            let tx0 = tiles.iter().map(|t| t.1).min().unwrap();
            let tx1 = tiles.iter().map(|t| t.1).max().unwrap() + 1;
            let ty0 = tiles.iter().map(|t| t.0).min().unwrap();
            let ty1 = tiles.iter().map(|t| t.0).max().unwrap() + 1;
            (tx0, ty0, tx1, ty1)
        };
        Self { tiles, bx }
    }

    fn box_width(&self) -> u32 {
        self.bx.2 - self.bx.0
    }

    fn box_tiles(&self) -> usize {
        (self.box_width() * (self.bx.3 - self.bx.1)) as usize
    }

    /// The tile's index in the box, row-major from its top-left tile.
    fn index(&self, tx: u32, ty: u32) -> usize {
        ((ty - self.bx.1) * self.box_width() + (tx - self.bx.0)) as usize
    }
}

fn intersect(a: Rect, b: Rect) -> Rect {
    Rect::new(
        a.x0.max(b.x0),
        a.y0.max(b.y0),
        a.x1.min(b.x1),
        a.y1.min(b.y1),
    )
}

/// The raster, offset and clip rectangle of the item a `who` names.
fn item_of(frame: &Frame, who: u32) -> (RasterId, i32, i32, Rect) {
    let index = WHO.field("index").get(u64::from(who)) as usize;
    if WHO.field("clip").get(u64::from(who)) == 1 {
        let clip = frame.groups[index - 1].clip.expect("a clipped group");
        (clip.raster, clip.dx, clip.dy, Rect::of_surface(frame.size))
    } else {
        let ins = &frame.instances[index];
        (ins.raster, ins.dx, ins.dy, ins.clip)
    }
}

/// The keys place must write for `frame` at tile size `tile`, computed
/// from the raster values (design/006, "Stage 3: place" and "Clips,
/// groups and the tile stack"): for each clipped group with an instance
/// (slot 0, k its first instance) and each instance (slot 1), each
/// damaged tile that meets the item's clip rectangle (none for a group's
/// clip) and the surface, and in which some row of the tile has an entry
/// of the raster moved by the offset, or a nonzero carry from the left.
fn expected_keys(
    frame: &Frame,
    tile: TileSize,
    values: &BTreeMap<RasterId, RasterValue>,
) -> BTreeSet<Placed> {
    let t = tile.pixels() as i32;
    let damage = Damage::of(frame, tile);
    let surface = Rect::of_surface(frame.size);
    let mut rows: BTreeMap<RasterId, Rows> = BTreeMap::new();
    let mut out = BTreeSet::new();
    let mut place = |who: u32, k: u32, slot: u32| {
        let (raster, dx, dy, clip) = item_of(frame, who);
        let rows = rows
            .entry(raster)
            .or_insert_with(|| Rows::of(&values[&raster]));
        for &(ty, tx) in &damage.tiles {
            let (x, y) = (tx as i32 * t, ty as i32 * t);
            let on = intersect(Rect::new(x, y, x + t, y + t), surface);
            if intersect(on, clip).is_empty() {
                continue;
            }
            let (mut edge, mut any) = (false, false);
            for r in 0..t {
                let (_, n, carry) = rows.cell(y + r - dy, x - dx, x - dx + t);
                edge |= n > 0;
                any |= n > 0 || carry != 0;
            }
            if any {
                let who = who | WHO.field("edge").put(u64::from(edge)) as u32;
                out.insert(Placed {
                    ty,
                    tx,
                    k,
                    slot,
                    who,
                });
            }
        }
    };
    for g in 1..=frame.groups.len() as u32 {
        if frame.group(g).unwrap().clip.is_some()
            && let Some(first) = first_instance(frame, g)
        {
            place(clip_who(g), first, SLOT_CLIP);
        }
    }
    for k in 0..frame.instances.len() as u32 {
        place(k, k, SLOT_INSTANCE);
    }
    out
}

fn clip_who(g: u32) -> u32 {
    (WHO.field("clip").put(1) | WHO.field("index").put(u64::from(g))) as u32
}

// ------------------------------------------------------------- checks

/// The raster invariants for a raster just made.
#[track_caller]
fn check_raster(what: &str, m: &ModelRenderer, id: RasterId, rule: FillRule, value: &RasterValue) {
    let h = m.raster_header(id).expect("header of a held raster");
    let entries = m.raster_entries(id).expect("entries of a held raster");
    let starts = m.raster_row_starts(id).expect("row table of a held raster");
    let what = format!("{what}, raster {id:?}");
    let want_rule = match rule {
        FillRule::NonZero => RULE_NON_ZERO,
        FillRule::EvenOdd => RULE_EVEN_ODD,
    };
    assert_eq!(h.rule, want_rule, "{what}: header rule");
    assert_eq!(starts.len(), h.rows as usize + 1, "{what}: rows + 1 starts");
    assert_eq!(starts[0], 0, "{what}: first row start");
    assert_eq!(
        *starts.last().unwrap() as usize,
        entries.len(),
        "{what}: last row start"
    );
    let mut rebuilt = RasterValue::new();
    let mut open = false;
    for r in 0..h.rows as usize {
        assert!(starts[r] <= starts[r + 1], "{what}: row starts ascend");
        let row = &entries[starts[r] as usize..starts[r + 1] as usize];
        let j = h.j0 + r as i32;
        let mut sum = 0i64;
        for (n, e) in row.iter().enumerate() {
            if n > 0 {
                assert!(row[n - 1].i < e.i, "{what}: row {j} columns ascend");
            }
            assert!(
                e.cover != 0 || e.area != 0,
                "{what}: row {j} column {}: an entry of (0, 0)",
                e.i
            );
            assert!(
                h.i0 <= e.i && e.i <= h.i1,
                "{what}: column {} in [i0, i1]",
                e.i
            );
            sum += i64::from(e.cover);
            assert_eq!(
                i64::from(e.prefix),
                sum,
                "{what}: row {j} column {}: prefix",
                e.i
            );
            rebuilt.add(e.i, j, e.cover.into(), e.area.into());
        }
        open |= sum != 0;
    }
    if !entries.is_empty() {
        assert_eq!(
            h.i0,
            entries.iter().map(|e| e.i).min().unwrap(),
            "{what}: i0"
        );
        assert_eq!(
            h.i1,
            entries.iter().map(|e| e.i).max().unwrap(),
            "{what}: i1"
        );
    }
    assert_eq!(h.open, u32::from(open), "{what}: header open");
    assert!(
        rebuilt == *value,
        "{what}: the entry list is not cpu's raster value"
    );
}

/// Every render invariant of the module comment for one render.
#[track_caller]
fn check_render(s: &Step<'_, ModelRenderer>, tile: TileSize) {
    let (m, frame, what) = (s.r, s.frame, &s.what);
    for &(id, _, rule) in s.new {
        check_raster(what, m, id, rule, &s.values[&id]);
    }
    let t = tile.pixels();
    let damage = Damage::of(frame, tile);
    let keys = m.keys();
    let records = m.records();
    let counts = m.counts();
    let words = record_words(t) as usize;
    let field = |name: &str, key: u64| KEY.field(name).get(key) as u32;

    // Counts.
    let box_rows = (damage.bx.3 - damage.bx.1) as usize;
    assert_eq!(
        counts.len(),
        COUNT_ROWS as usize + box_rows,
        "{what}: counts length"
    );
    assert_eq!(
        counts[COUNT_TOTAL as usize] as usize,
        keys.len(),
        "{what}: total"
    );
    assert_eq!(counts[COUNT_ERROR as usize], 0, "{what}: error word");
    for row in 0..box_rows {
        let ty = damage.bx.1 + row as u32;
        let n = keys.iter().filter(|&&k| field("ty", k) == ty).count();
        assert_eq!(
            counts[COUNT_ROWS as usize + row] as usize,
            n,
            "{what}: keys of tile row {ty}"
        );
    }
    assert_eq!(records.len(), keys.len() * words, "{what}: records length");

    // Each key and its record.
    let mut got = BTreeSet::new();
    let mut used = vec![false; keys.len()];
    for (p, &key) in keys.iter().enumerate() {
        let (ty, tx, k, slot) = (
            field("ty", key),
            field("tx", key),
            field("k", key),
            field("slot", key),
        );
        let record = field("record", key) as usize;
        let at = format!("{what}: key {p} {key:#018x} (tile {tx}, {ty}, k {k}, slot {slot})");
        assert!(damage.tiles.contains(&(ty, tx)), "{at}: tile not damaged");
        assert!(record < keys.len(), "{at}: record {record} out of range");
        assert!(!used[record], "{at}: record {record} used twice");
        used[record] = true;
        let rec = &records[record * words..(record + 1) * words];
        let who = rec[0];
        let index = WHO.field("index").get(u64::from(who)) as u32;
        let is_clip = WHO.field("clip").get(u64::from(who)) == 1;
        if slot == SLOT_INSTANCE {
            assert!(!is_clip, "{at}: an instance key's record names a group");
            assert_eq!(index, k, "{at}: record's instance");
            assert!(
                (k as usize) < frame.instances.len(),
                "{at}: no such instance"
            );
        } else {
            assert!(is_clip, "{at}: a clip key's record names an instance");
            let g = frame.group(index);
            assert!(
                g.is_some_and(|g| g.clip.is_some()),
                "{at}: group {index} unclipped"
            );
            assert_eq!(
                first_instance(frame, index),
                Some(k),
                "{at}: k is not the first instance"
            );
        }
        let (raster, dx, dy, _) = item_of(frame, who);
        let h = m.raster_header(raster).expect("a held raster");
        let rows = Rows::of(&s.values[&raster]);
        let mut edge = false;
        for r in 0..t {
            let row = &rec[1 + 3 * r as usize..4 + 3 * r as usize];
            let (first, n, carry) = (row[0], row[1], row[2] as i32);
            let j = (ty * t + r) as i32 - dy;
            let c0 = (tx * t) as i32 - dx;
            let (at_c0, want_n, want_carry) = rows.cell(j, c0, c0 + t as i32);
            assert_eq!(n, want_n, "{at}: row {r} n");
            assert_eq!(i64::from(carry), want_carry, "{at}: row {r} carry");
            if n > 0 {
                let start = m.raster_row_starts(raster).unwrap()[(j - h.j0) as usize];
                assert_eq!(
                    first,
                    h.entry_base + start + at_c0 as u32,
                    "{at}: row {r} first"
                );
            }
            edge |= n > 0;
        }
        assert_eq!(
            WHO.field("edge").get(u64::from(who)) == 1,
            edge,
            "{at}: edge bit"
        );
        got.insert(Placed {
            ty,
            tx,
            k,
            slot,
            who,
        });
    }
    let want = expected_keys(frame, tile, s.values);
    assert_eq!(got.len(), keys.len(), "{what}: two keys alike");
    assert!(
        got == want,
        "{what}: keys differ from the expected set\nmissing {:?}\nextra {:?}",
        want.difference(&got).collect::<Vec<_>>(),
        got.difference(&want).collect::<Vec<_>>()
    );

    // Place items.
    let items = m.place_items();
    let mut whos: Vec<u32> = Vec::new();
    for k in 0..frame.instances.len() as u32 {
        whos.extend(
            (1..=frame.groups.len() as u32)
                .filter(|&g| frame.group(g).unwrap().clip.is_some())
                .filter(|&g| first_instance(frame, g) == Some(k))
                .map(clip_who),
        );
        whos.push(k);
    }
    assert_eq!(
        items.iter().map(|i| i.who).collect::<Vec<_>>(),
        whos,
        "{what}: place items and their order"
    );
    let mut prefix = 0;
    for (n, item) in items.iter().enumerate() {
        assert_eq!(item.prefix, prefix, "{what}: item {n} prefix");
        assert!(
            item.tx0 <= item.tx1 && item.ty0 <= item.ty1,
            "{what}: item {n} rectangle"
        );
        prefix += (item.tx1 - item.tx0) * (item.ty1 - item.ty0);
        let index = WHO.field("index").get(u64::from(item.who)) as u32;
        let k = if WHO.field("clip").get(u64::from(item.who)) == 1 {
            first_instance(frame, index).unwrap()
        } else {
            index
        };
        assert_eq!(item.k, k, "{what}: item {n} k");
        for p in got
            .iter()
            .filter(|p| p.who & !WHO.field("edge").put(1) as u32 == item.who)
        {
            assert!(
                (item.tx0..item.tx1).contains(&p.tx) && (item.ty0..item.ty1).contains(&p.ty),
                "{what}: key {p:?} outside item {n}'s rectangle {item:?}"
            );
        }
    }

    // Sort.
    let mut sorted = keys.to_vec();
    sorted.sort_by_key(|k| k >> KEY_SORT_LO);
    assert!(
        m.sorted_keys() == sorted,
        "{what}: sorted keys are not a stable sort of the keys"
    );

    // Segment.
    let ranges = m.tile_ranges();
    assert_eq!(
        ranges.len(),
        damage.box_tiles(),
        "{what}: one range per box tile"
    );
    let mut runs = vec![None; damage.box_tiles()];
    let mut start = 0;
    while start < sorted.len() {
        let tile_of = |k: u64| k >> KEY.field("tx").shift;
        let end =
            start + sorted[start..].partition_point(|&k| tile_of(k) == tile_of(sorted[start]));
        let (tx, ty) = (field("tx", sorted[start]), field("ty", sorted[start]));
        runs[damage.index(tx, ty)] = Some((start as u32, end as u32));
        start = end;
    }
    for (n, (range, run)) in ranges.iter().zip(&runs).enumerate() {
        match run {
            Some((a, b)) => assert_eq!(
                (range.start, range.end),
                (*a, *b),
                "{what}: box tile {n}'s range"
            ),
            None => assert_eq!(range.start, range.end, "{what}: box tile {n} has no keys"),
        }
    }

    // Clip keys first within each tile, ties outermost first.
    for &(a, b) in runs.iter().flatten() {
        let run = &sorted[a as usize..b as usize];
        let mut clip_at: BTreeMap<u32, usize> = BTreeMap::new();
        let mut last_clip: Option<(u32, u32)> = None;
        for (p, &key) in run.iter().enumerate() {
            let who = records[field("record", key) as usize * words];
            let index = WHO.field("index").get(u64::from(who)) as u32;
            if field("slot", key) == SLOT_CLIP {
                let k = field("k", key);
                if let Some((lk, lg)) = last_clip
                    && lk == k
                {
                    assert!(
                        lg < index,
                        "{what}: tied clip keys of groups {lg} and {index} not outermost first"
                    );
                }
                last_clip = Some((k, index));
                clip_at.insert(index, p);
            } else {
                for g in frame.chain(frame.instances[index as usize].group) {
                    if let Some(&c) = clip_at.get(&g) {
                        assert!(
                            c < p,
                            "{what}: clip key of group {g} after instance {index}"
                        );
                    }
                }
            }
        }
        // A clip key seen after an instance of its subtree in this tile
        // would be missing from `clip_at` above; look again.
        for (p, &key) in run.iter().enumerate() {
            if field("slot", key) != SLOT_CLIP {
                continue;
            }
            let g = WHO
                .field("index")
                .get(u64::from(records[field("record", key) as usize * words]))
                as u32;
            for &earlier in &run[..p] {
                if field("slot", earlier) == SLOT_INSTANCE {
                    let k = field("k", earlier) as usize;
                    assert!(
                        !frame.chain(frame.instances[k].group).contains(&g),
                        "{what}: clip key of group {g} after instance {k} of its subtree"
                    );
                }
            }
        }
    }

    // Target.
    assert!(
        s.target == s.cpu_target,
        "{what}: the render differs from cpu's"
    );
    let buffer = m.target();
    let w = frame.size.width as usize;
    assert_eq!(
        buffer.len(),
        w * frame.size.height as usize,
        "{what}: target buffer size"
    );
    for &(ty, tx) in &damage.tiles {
        for y in ty * t..((ty + 1) * t).min(frame.size.height) {
            for x in tx * t..((tx + 1) * t).min(frame.size.width) {
                let want = u32::from_le_bytes(s.target.pixel(x, y).to_bytes());
                assert_eq!(
                    buffer[y as usize * w + x as usize],
                    want,
                    "{what}: target buffer at ({x}, {y})"
                );
            }
        }
    }
}

// ------------------------------------------------------------- scenes

/// Subpixels per pixel (R2).
const S: i32 = 32;

/// The clockwise rectangle [x0, x1) × [y0, y1), in pixels.
fn rect(x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<Segment> {
    let (x0, y0, x1, y1) = (x0 * S, y0 * S, x1 * S, y1 * S);
    vec![
        Segment::new(x0, y0, x1, y0),
        Segment::new(x1, y0, x1, y1),
        Segment::new(x1, y1, x0, y1),
        Segment::new(x0, y1, x0, y0),
    ]
}

fn fill(segments: Vec<Segment>, rule: FillRule) -> PreparedFill {
    PreparedFill { segments, rule }
}

/// A closed triangle with sloped edges, so pieces have area, off the
/// pixel grid.
fn triangle() -> PreparedFill {
    fill(
        vec![
            Segment::new(70, 20, 610, 300),
            Segment::new(610, 300, 40, 520),
            Segment::new(40, 520, 70, 20),
        ],
        FillRule::NonZero,
    )
}

/// Two overlapping rectangles under even-odd.
fn overlap() -> PreparedFill {
    let mut s = rect(1, 1, 12, 8);
    s.extend(rect(6, 4, 17, 11));
    fill(s, FillRule::EvenOdd)
}

/// One upward edge and no return: rows 2 to 8 do not close, so their
/// coverage runs from column 5 to the surface's right side (R31).
fn open_edge() -> PreparedFill {
    fill(
        vec![Segment::new(5 * S, 9 * S, 5 * S + 7, 2 * S)],
        FillRule::NonZero,
    )
}

fn instance(raster: RasterId, dx: i32, dy: i32, color: Color, group: u32) -> Instance {
    Instance {
        raster,
        dx,
        dy,
        color,
        opacity: 230,
        clip: Rect::new(-1 << 20, -1 << 20, 1 << 20, 1 << 20),
        group,
    }
}

fn group(parent: u32, opacity: u8, clip: Option<(RasterId, i32, i32)>) -> Group {
    Group {
        parent,
        opacity,
        clip: clip.map(|(raster, dx, dy)| GroupClip { raster, dx, dy }),
    }
}

const RED: Color = Color::new(200, 0, 0, 200);
const GREEN: Color = Color::new(0, 180, 0, 255);
const BLUE: Color = Color::new(0, 0, 255, 255);

/// A hand-built scene: its prepared fills, and its frame from their ids.
struct Scene {
    name: &'static str,
    fills: Vec<PreparedFill>,
    build: fn(&[RasterId]) -> Frame,
    /// Whether every fill is closed, so `cpu`'s counters apply.
    closed: bool,
}

/// Instances only: offsets negative, unaligned and off the surface, a
/// clip rectangle, even-odd, sloped edges. 37 × 29 is a multiple of no
/// tile size.
fn plain() -> Scene {
    Scene {
        name: "plain",
        fills: vec![
            fill(rect(3, 2, 40, 21), FillRule::NonZero),
            fill(rect(5, 3, 7, 5), FillRule::NonZero),
            triangle(),
            overlap(),
        ],
        build: |r| {
            let mut f = Frame::new(SurfaceSize::new(37, 29), Color::new(10, 10, 10, 255));
            f.instances = vec![
                instance(r[0], 0, 0, BLUE, 0),
                instance(r[0], -5, 3, RED, 0),
                instance(r[1], 13, 6, GREEN, 0),
                instance(r[2], 17, 9, RED, 0),
                instance(r[3], 21, 15, GREEN, 0),
                instance(r[3], -9, -4, BLUE, 0),
                instance(r[1], 40, 2, RED, 0),
            ];
            f.instances[1].clip = Rect::new(6, 4, 20, 15);
            f
        },
        closed: true,
    }
}

/// Clipped and nested groups: group 2 sits in group 1 and starts at the
/// same instance, so their clip keys tie on k; group 3 has opacity only;
/// group 4's clip lies partly off the surface; group 5 is clipped and has
/// only a subgroup's instance.
fn groups() -> Scene {
    Scene {
        name: "groups",
        fills: vec![
            fill(rect(3, 2, 40, 21), FillRule::NonZero),
            triangle(),
            fill(rect(2, 1, 30, 24), FillRule::NonZero),
            overlap(),
        ],
        build: |r| {
            let mut f = Frame::new(SurfaceSize::new(37, 29), Color::new(0, 0, 40, 255));
            f.groups = vec![
                group(0, 200, Some((r[2], 1, 2))),
                group(1, 255, Some((r[1], 3, 1))),
                group(0, 128, None),
                group(0, 255, Some((r[2], 20, -6))),
                group(0, 255, Some((r[3], 5, 9))),
                group(5, 180, None),
            ];
            f.instances = vec![
                instance(r[0], 0, 0, BLUE, 0),
                instance(r[0], -2, 1, RED, 2),
                instance(r[3], 4, 3, GREEN, 2),
                instance(r[1], 9, 7, BLUE, 1),
                instance(r[3], 11, 12, RED, 3),
                instance(r[0], 6, 4, GREEN, 4),
                instance(r[0], -1, 5, BLUE, 6),
                instance(r[1], 20, 14, RED, 0),
            ];
            f
        },
        closed: true,
    }
}

/// Open rows, as an instance and as a group's clip, and a clip rectangle
/// that cuts an open row.
fn open() -> Scene {
    Scene {
        name: "open",
        fills: vec![open_edge(), fill(rect(0, 0, 22, 12), FillRule::NonZero)],
        build: |r| {
            let mut f = Frame::new(SurfaceSize::new(26, 13), Color::TRANSPARENT);
            f.groups = vec![group(0, 255, Some((r[0], 4, 1)))];
            f.instances = vec![
                instance(r[0], 3, 1, RED, 0),
                instance(r[0], -6, 3, GREEN, 0),
                instance(r[1], 0, 0, BLUE, 1),
            ];
            f.instances[1].clip = Rect::new(0, 0, 17, 13);
            f
        },
        closed: false,
    }
}

fn scenes() -> Vec<Scene> {
    vec![plain(), groups(), open()]
}

/// The damage lists each scene is rendered with, in order onto one
/// target: the whole surface, two rectangles (one partly off the
/// surface, so D_T's box holds undamaged tiles), an unaligned sliver,
/// and none.
fn damages() -> Vec<Vec<Rect>> {
    vec![
        vec![Rect::new(0, 0, 1 << 13, 1 << 13)],
        vec![Rect::new(5, 3, 14, 9), Rect::new(20, 17, 45, 40)],
        vec![Rect::new(9, 10, 10, 22)],
        vec![],
    ]
}

/// Runs `each` on every render of every scene at every tile size.
fn for_each_scene<R: Renderer>(
    make: impl Fn() -> R,
    mut each: impl FnMut(&Step<'_, R>, TileSize, &Scene),
) {
    for scene in scenes() {
        for tile in TileSize::ALL {
            let mut r = make();
            let build = scene.build;
            render_beside(
                scene.name,
                &scene.fills,
                &build,
                &damages(),
                tile,
                &mut r,
                |s| {
                    each(s, tile, &scene);
                },
            );
        }
    }
}

// -------------------------------------------------------------- tests

/// The expected key set, computed from `cpu`'s raster values, agrees with
/// `cpu`'s counters on the closed scenes and on two generated sequences:
/// its instance keys number `keys_damage` (edge and span split as
/// `edge_keys` and `span_keys`) and its clip keys `clip_keys_damage`,
/// on every frame whose clipped groups have instances. Each hand-built
/// scene renders on `cpu` without error.
#[test]
fn expected_keys_match_cpu_counters() {
    let mut compared = 0;
    let mut compare = |s: &Step<'_, CpuRenderer>, tile: TileSize| {
        if !clipped_groups_have_instances(s.frame) {
            return;
        }
        let want = s
            .cpu
            .frame_counts(s.cpu_frame, &s.cpu_frame.damage, tile)
            .unwrap();
        let keys = expected_keys(s.frame, tile, s.values);
        let edge = WHO.field("edge").put(1) as u32;
        let count = |slot: u32, e: Option<bool>| {
            keys.iter()
                .filter(|p| p.slot == slot && e.is_none_or(|e| (p.who & edge != 0) == e))
                .count() as u64
        };
        let got = [
            count(SLOT_INSTANCE, None),
            count(SLOT_INSTANCE, Some(true)),
            count(SLOT_INSTANCE, Some(false)),
            count(SLOT_CLIP, None),
            count(SLOT_CLIP, Some(true)),
            count(SLOT_CLIP, Some(false)),
        ];
        let want = [
            want.keys_damage,
            want.edge_keys,
            want.span_keys,
            want.clip_keys_damage,
            want.clip_edge_keys,
            want.clip_span_keys,
        ];
        assert_eq!(
            got, want,
            "{}: expected keys against cpu's counters",
            s.what
        );
        compared += 1;
    };
    for_each_scene(CpuRenderer::new, |s, tile, scene| {
        if scene.closed {
            compare(s, tile);
        }
    });
    // The first two generated cases, one without clips and one with,
    // keep this test's time down; the model's tests use all six.
    for case in generated_cases().into_iter().take(2) {
        for tile in TileSize::ALL {
            play_beside(
                &case.name,
                &case.sequence,
                tile,
                &mut CpuRenderer::new(),
                |s| {
                    compare(s, tile);
                },
            );
        }
    }
    assert!(compared > 0, "no frame compared");
}

/// The open scene has open rows, as an instance and as a clip, and keys
/// right of their last entry; the groups scene has two clip keys tied on
/// k. So `scene_stages_hold` and `generated_stages_hold` reach those
/// cases.
#[test]
fn scenes_reach_open_rows_and_tied_clip_keys() {
    let mut open_keys = 0;
    let mut tied = 0;
    for_each_scene(CpuRenderer::new, |s, tile, scene| {
        let keys = expected_keys(s.frame, tile, s.values);
        if scene.name == "open" {
            let t = tile.pixels() as i32;
            // Right of column 5 moved by the offset, with no entry.
            let edge = WHO.field("edge").put(1) as u32;
            open_keys += keys
                .iter()
                .filter(|p| p.who & edge == 0 && p.tx as i32 * t > 5 + 4)
                .count();
        }
        let clips: Vec<_> = keys.iter().filter(|p| p.slot == SLOT_CLIP).collect();
        tied += clips
            .windows(2)
            .filter(|w| (w[0].ty, w[0].tx, w[0].k) == (w[1].ty, w[1].tx, w[1].k))
            .count();
    });
    assert!(open_keys > 0, "no span key right of an open row");
    assert!(tied > 0, "no tied clip keys");
}

/// Every stage invariant on every render of the hand-built scenes, at
/// every tile size and damage list.
#[test]
fn scene_stages_hold() {
    for_each_scene(ModelRenderer::new, |s, tile, _| check_render(s, tile));
}

/// Every stage invariant on every frame of the generated sequences
/// (retained rasters, minimal damage), at every tile size.
#[test]
fn generated_stages_hold() {
    for case in generated_cases() {
        for tile in TileSize::ALL {
            play_beside(
                &case.name,
                &case.sequence,
                tile,
                &mut ModelRenderer::new(),
                |s| {
                    check_render(s, tile);
                },
            );
        }
    }
}
